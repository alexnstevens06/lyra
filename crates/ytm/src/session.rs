use crate::error::{Error, Result};
use crate::model::{
    AlbumSummary, ArtistPage, ArtistSummary, AudioFile, Collection, Library, OauthChallenge,
    PlaylistSummary, ProbeSample, SearchPage, SessionKind, Track,
};
use crate::stream::{download_audio, probe_prefix};
use std::path::Path;
use ytmapi_rs::auth::noauth::NoAuthToken;
use ytmapi_rs::auth::oauth::OAuthDeviceCode;
use ytmapi_rs::auth::{BrowserToken, OAuthToken};
use ytmapi_rs::common::{AlbumID, ArtistChannelID, PlaylistID, YoutubeID};
use ytmapi_rs::parse::{
    AlbumSong, ArtistSong, GetAlbum, GetArtist, PlaylistItem, PlaylistSong, PlaylistUploadSong,
    PlaylistVideo, SearchResultAlbum, SearchResultArtist, SearchResultSong, TableListSong,
};
use ytmapi_rs::{auth::LoggedIn, YtMusic};

enum Session {
    Guest(YtMusic<NoAuthToken>),
    Browser(YtMusic<BrowserToken>),
    Oauth(YtMusic<OAuthToken>),
}

struct PendingOauth {
    client_id: String,
    client_secret: String,
    device_code: OAuthDeviceCode,
}

/// A reusable `YouTube` Music session.
///
/// Build it with [`MusicClient::guest`], a browser cookie, or `OAuth`. The
/// `InnerTube` connection pool lives inside the client, so keep one for the
/// life of the process.
pub struct MusicClient {
    session: Session,
    http: reqwest::Client,
    cookie: Option<String>,
    oauth_json: Option<String>,
    pending_oauth: Option<PendingOauth>,
}

impl std::fmt::Debug for MusicClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MusicClient")
            .field("auth", &self.kind())
            .finish_non_exhaustive()
    }
}

impl MusicClient {
    /// Opens an anonymous session.
    ///
    /// Search and playback of public tracks work in this mode. Library calls
    /// return [`Error::SignInRequired`].
    ///
    /// # Errors
    ///
    /// Returns an error when the HTTP client or the visitor bootstrap fails.
    pub async fn guest() -> Result<Self> {
        let http = http_client()?;
        let session = YtMusic::new_unauthenticated().await?;
        Ok(Self {
            session: Session::Guest(session),
            http,
            cookie: None,
            oauth_json: None,
            pending_oauth: None,
        })
    }

    /// Signs in with the raw `Cookie` header from a signed-in music.youtube.com tab.
    ///
    /// The header must contain `SAPISID`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when the cookie is missing `SAPISID` or `YouTube`
    /// rejects it.
    pub async fn from_cookie(cookie: &str) -> Result<Self> {
        let cookie = normalize_cookie(cookie)?;
        let http = http_client()?;
        let session = YtMusic::from_cookie(&cookie).await?;
        Ok(Self {
            session: Session::Browser(session),
            http,
            cookie: Some(cookie),
            oauth_json: None,
            pending_oauth: None,
        })
    }

    /// Signs in from a file that contains the raw `Cookie` header.
    ///
    /// # Errors
    ///
    /// Returns an error when the file cannot be read or the cookie is rejected.
    pub async fn from_cookie_file(path: &Path) -> Result<Self> {
        let cookie = tokio::fs::read_to_string(path).await?;
        Self::from_cookie(&cookie).await
    }

    /// Restores an OAuth token previously produced by [`Self::finish_oauth`].
    ///
    /// The token is refreshed when Google still accepts the refresh token.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when `json` is not a token, and an API error
    /// when refresh fails hard enough that no session can be built.
    pub async fn from_oauth_json(json: &str) -> Result<Self> {
        let token: OAuthToken =
            serde_json::from_str(json).map_err(|error| Error::Auth(error.to_string()))?;
        let http = http_client()?;
        let mut session = YtMusic::from_auth_token(token);
        let oauth_json = match session.refresh_token().await {
            Ok(fresh) => {
                serde_json::to_string(&fresh).map_err(|error| Error::Auth(error.to_string()))?
            }
            Err(error) => {
                tracing::warn!(%error, "oauth refresh failed; keeping the stored token");
                json.to_owned()
            }
        };
        Ok(Self {
            session: Session::Oauth(session),
            http,
            cookie: None,
            oauth_json: Some(oauth_json),
            pending_oauth: None,
        })
    }

    /// The refreshed OAuth token, when this session used OAuth.
    #[must_use]
    pub fn oauth_json(&self) -> Option<&str> {
        self.oauth_json.as_deref()
    }

    /// How this session authenticates.
    #[must_use]
    pub fn kind(&self) -> SessionKind {
        match self.session {
            Session::Guest(_) => SessionKind::Guest,
            Session::Browser(_) => SessionKind::Cookie,
            Session::Oauth(_) => SessionKind::Oauth,
        }
    }

    /// Clones the HTTP client used for artwork and audio downloads.
    #[must_use]
    pub fn http(&self) -> reqwest::Client {
        self.http.clone()
    }

    /// Searches songs, albums, and artists.
    ///
    /// # Errors
    ///
    /// Returns an `API` error when `YouTube` Music does not answer.
    pub async fn search(&self, query: &str) -> Result<SearchPage> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(SearchPage::default());
        }
        match &self.session {
            Session::Guest(yt) => search_with(yt, query).await,
            Session::Browser(yt) => search_with(yt, query).await,
            Session::Oauth(yt) => search_with(yt, query).await,
        }
    }

    /// Loads an album and its tracks.
    ///
    /// # Errors
    ///
    /// Returns an API error when the album id is unknown or the response
    /// cannot be parsed.
    pub async fn album(&self, album_id: &str) -> Result<Collection> {
        match &self.session {
            Session::Guest(yt) => album_with(yt, album_id).await,
            Session::Browser(yt) => album_with(yt, album_id).await,
            Session::Oauth(yt) => album_with(yt, album_id).await,
        }
    }

    /// Loads an artist's top songs and albums.
    ///
    /// # Errors
    ///
    /// Returns an API error when the artist id is unknown.
    pub async fn artist(&self, artist_id: &str) -> Result<ArtistPage> {
        match &self.session {
            Session::Guest(yt) => artist_with(yt, artist_id).await,
            Session::Browser(yt) => artist_with(yt, artist_id).await,
            Session::Oauth(yt) => artist_with(yt, artist_id).await,
        }
    }

    /// Loads a playlist's tracks.
    ///
    /// # Errors
    ///
    /// Returns an API error when the playlist cannot be read. Public playlists
    /// work without sign-in. Private ones need a session that can see them.
    pub async fn playlist(
        &self,
        playlist_id: &str,
        title: &str,
        subtitle: &str,
    ) -> Result<Collection> {
        match &self.session {
            Session::Guest(yt) => playlist_with(yt, playlist_id, title, subtitle).await,
            Session::Browser(yt) => playlist_with(yt, playlist_id, title, subtitle).await,
            Session::Oauth(yt) => playlist_with(yt, playlist_id, title, subtitle).await,
        }
    }

    /// Liked songs and library playlists.
    ///
    /// # Errors
    ///
    /// Returns [`Error::SignInRequired`] for a guest session, or an API error
    /// when the library page cannot be parsed.
    pub async fn library(&self) -> Result<Library> {
        match &self.session {
            Session::Guest(_) => Err(Error::SignInRequired),
            Session::Browser(yt) => library_with(yt).await,
            Session::Oauth(yt) => library_with(yt).await,
        }
    }

    /// Resolves and downloads audio for a video id into `cache_dir`.
    ///
    /// See the `stream` module for the resolver order and the `yt-dlp` fallback.
    ///
    /// # Errors
    ///
    /// Returns [`Error::NoStream`] or [`Error::Download`] when no playable file
    /// could be stored.
    pub async fn download_audio(&self, video_id: &str, cache_dir: &Path) -> Result<AudioFile> {
        download_audio(&self.http, video_id, self.cookie.as_deref(), cache_dir).await
    }

    /// Resolves a stream and reads at most 256 KiB, without saving a file.
    ///
    /// A cookie from [`Self::from_cookie`] is sent on the player request and on
    /// the media request. That is the same header the window uses for playback.
    ///
    /// # Errors
    ///
    /// Returns [`Error::NoStream`] when every resolver fails or the bytes are
    /// not audio.
    pub async fn probe_audio(&self, video_id: &str) -> Result<ProbeSample> {
        let sample = probe_prefix(&self.http, video_id, self.cookie.as_deref()).await?;
        Ok(ProbeSample {
            resolver: sample.resolver,
            bytes: sample.bytes,
            mime: sample.mime,
        })
    }

    /// Starts the OAuth device flow.
    ///
    /// `client_id` and `client_secret` come from a Google Cloud OAuth client
    /// the user owns. Lyra does not ship one. After the user approves the
    /// code, call [`Self::finish_oauth`].
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when Google rejects the client id.
    pub async fn begin_oauth(
        &mut self,
        client_id: &str,
        client_secret: &str,
    ) -> Result<OauthChallenge> {
        let client_id = client_id.trim();
        let client_secret = client_secret.trim();
        if client_id.is_empty() || client_secret.is_empty() {
            return Err(Error::Auth(
                "set LYRA_OAUTH_CLIENT_ID and LYRA_OAUTH_CLIENT_SECRET to a Google OAuth client you own"
                    .to_owned(),
            ));
        }
        let http = ytmapi_rs::Client::new()?;
        let (device_code, url) = ytmapi_rs::generate_oauth_code_and_url(&http, client_id).await?;
        let user_code = url.split("user_code=").nth(1).unwrap_or("").to_owned();
        self.pending_oauth = Some(PendingOauth {
            client_id: client_id.to_owned(),
            client_secret: client_secret.to_owned(),
            device_code,
        });
        Ok(OauthChallenge { url, user_code })
    }

    /// Completes a device flow started with [`Self::begin_oauth`].
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when no flow is in progress or Google has not
    /// approved the code yet.
    pub async fn finish_oauth(&mut self) -> Result<()> {
        let pending = self
            .pending_oauth
            .take()
            .ok_or_else(|| Error::Auth("start the OAuth flow before finishing it".to_owned()))?;
        let http = ytmapi_rs::Client::new()?;
        let token = ytmapi_rs::generate_oauth_token(
            &http,
            pending.device_code,
            pending.client_id,
            pending.client_secret,
        )
        .await?;
        let json = serde_json::to_string(&token).map_err(|error| Error::Auth(error.to_string()))?;
        self.session = Session::Oauth(YtMusic::from_auth_token(token));
        self.cookie = None;
        self.oauth_json = Some(json);
        Ok(())
    }

    /// Drops the account session and continues as a guest.
    ///
    /// # Errors
    ///
    /// Returns an error when a new anonymous session cannot be opened.
    pub async fn sign_out(&mut self) -> Result<()> {
        *self = Self::guest().await?;
        Ok(())
    }
}

fn http_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(crate::stream::BROWSER_UA)
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(45))
        .build()
        .map_err(|error| Error::Download(error.to_string()))
}

fn normalize_cookie(cookie: &str) -> Result<String> {
    let cookie = cookie.trim().trim_matches('"').trim().to_owned();
    if !cookie.contains("SAPISID=") {
        return Err(Error::Auth(
            "that cookie has no SAPISID. In a browser where you are signed in, open music.youtube.com, copy the Cookie request header, and paste it here."
                .to_owned(),
        ));
    }
    Ok(cookie)
}

async fn search_with<A>(yt: &YtMusic<A>, query: &str) -> Result<SearchPage>
where
    A: ytmapi_rs::auth::AuthToken,
{
    let broad_query: ytmapi_rs::query::SearchQuery<'_, ytmapi_rs::query::search::BasicSearch> =
        query.into();
    let (broad, songs) = tokio::join!(yt.query(broad_query), yt.search_songs(query));
    let broad = broad?;
    let songs = match songs {
        Ok(songs) => songs,
        Err(error) => {
            tracing::warn!(%error, "song filter failed; using the mixed search");
            broad.songs.clone()
        }
    };
    Ok(SearchPage {
        songs: songs
            .into_iter()
            .take(24)
            .map(track_from_search_song)
            .collect(),
        albums: broad
            .albums
            .into_iter()
            .take(12)
            .map(album_from_search)
            .collect(),
        artists: broad
            .artists
            .into_iter()
            .take(8)
            .map(artist_from_search)
            .collect(),
    })
}

async fn album_with<A>(yt: &YtMusic<A>, album_id: &str) -> Result<Collection>
where
    A: ytmapi_rs::auth::AuthToken,
{
    let album: GetAlbum = yt.get_album(owned_id::<AlbumID<'static>>(album_id)).await?;
    let artist = join_names(album.artists.iter().map(|artist| artist.name.as_str()));
    let art_url = best_art(&album.thumbnails);
    let title = album.title.clone();
    let year = album.year;
    let subtitle = if year.is_empty() {
        artist.clone()
    } else {
        format!("{artist} · {year}")
    };
    let tracks = album
        .tracks
        .into_iter()
        .map(|song| track_from_album_song(song, &artist, &title, art_url.clone()))
        .collect();
    Ok(Collection {
        title,
        subtitle,
        art_url,
        tracks,
    })
}

async fn artist_with<A>(yt: &YtMusic<A>, artist_id: &str) -> Result<ArtistPage>
where
    A: ytmapi_rs::auth::AuthToken,
{
    let artist: GetArtist = yt
        .get_artist(owned_id::<ArtistChannelID<'static>>(artist_id))
        .await?;
    let art_url = best_art(&artist.thumbnails);
    let songs = artist
        .top_releases
        .songs
        .map(|songs| songs.results)
        .unwrap_or_default()
        .into_iter()
        .map(|song| track_from_artist_song(song, art_url.clone()))
        .collect();
    let mut albums = albums_from_group(artist.top_releases.albums);
    albums.extend(albums_from_group(artist.top_releases.singles));
    Ok(ArtistPage {
        name: artist.name,
        subscribers: artist.subscribers.unwrap_or_default(),
        art_url,
        songs,
        albums,
    })
}

fn albums_from_group(group: Option<ytmapi_rs::parse::GetArtistAlbums>) -> Vec<AlbumSummary> {
    group
        .map(|group| {
            group
                .results
                .into_iter()
                .map(|album| AlbumSummary {
                    album_id: album.album_id.get_raw().to_owned(),
                    title: album.title,
                    artist: String::new(),
                    year: album.year,
                    art_url: best_art(&album.thumbnails),
                })
                .collect()
        })
        .unwrap_or_default()
}

async fn playlist_with<A>(
    yt: &YtMusic<A>,
    playlist_id: &str,
    title: &str,
    subtitle: &str,
) -> Result<Collection>
where
    A: ytmapi_rs::auth::AuthToken,
{
    let items = yt
        .get_playlist_tracks(owned_id::<PlaylistID<'static>>(playlist_id))
        .await?;
    let tracks = items
        .into_iter()
        .filter_map(track_from_playlist_item)
        .collect::<Vec<_>>();
    let art_url = tracks.first().and_then(|track| track.art_url.clone());
    Ok(Collection {
        title: title.to_owned(),
        subtitle: subtitle.to_owned(),
        art_url,
        tracks,
    })
}

async fn library_with<A>(yt: &YtMusic<A>) -> Result<Library>
where
    A: LoggedIn,
{
    let (playlists, liked) = tokio::join!(yt.get_library_playlists(), yt.get_library_songs());
    Ok(Library {
        playlists: playlists?.into_iter().map(playlist_summary).collect(),
        liked: liked?.into_iter().map(track_from_library_song).collect(),
    })
}

fn owned_id<T>(raw: &str) -> T
where
    T: YoutubeID<'static>,
{
    T::from_raw(raw.to_owned())
}

fn playlist_summary(playlist: ytmapi_rs::parse::LibraryPlaylist) -> PlaylistSummary {
    PlaylistSummary {
        playlist_id: playlist.playlist_id.get_raw().to_owned(),
        title: playlist.title,
        author: playlist.author,
        tracks: playlist.tracks,
        art_url: best_art(&playlist.thumbnails),
    }
}

fn track_from_search_song(song: SearchResultSong) -> Track {
    Track {
        video_id: song.video_id.get_raw().to_owned(),
        title: song.title,
        artist: song.artist,
        album: song.album.map(|album| album.name).unwrap_or_default(),
        duration_label: song.duration,
        art_url: best_art(&song.thumbnails),
    }
}

fn album_from_search(album: SearchResultAlbum) -> AlbumSummary {
    AlbumSummary {
        album_id: album.album_id.get_raw().to_owned(),
        title: album.title,
        artist: album.artist,
        year: album.year,
        art_url: best_art(&album.thumbnails),
    }
}

fn artist_from_search(artist: SearchResultArtist) -> ArtistSummary {
    ArtistSummary {
        artist_id: artist.browse_id.get_raw().to_owned(),
        name: artist.artist,
        subscribers: artist.subscribers.unwrap_or_default(),
        art_url: best_art(&artist.thumbnails),
    }
}

fn track_from_album_song(
    song: AlbumSong,
    artist: &str,
    album: &str,
    art_url: Option<String>,
) -> Track {
    Track {
        video_id: song.video_id.get_raw().to_owned(),
        title: song.title,
        artist: artist.to_owned(),
        album: album.to_owned(),
        duration_label: song.duration,
        art_url,
    }
}

fn track_from_artist_song(song: ArtistSong, art_url: Option<String>) -> Track {
    Track {
        video_id: song.video_id.get_raw().to_owned(),
        title: song.title,
        artist: join_names(song.artists.iter().map(|artist| artist.name.as_str())),
        album: song.album.name,
        duration_label: song.plays,
        art_url,
    }
}

fn track_from_library_song(song: TableListSong) -> Track {
    Track {
        video_id: song.video_id.get_raw().to_owned(),
        title: song.title,
        artist: join_names(song.artists.iter().map(|artist| artist.name.as_str())),
        album: song.album.name,
        duration_label: song.duration,
        art_url: best_art(&song.thumbnails),
    }
}

fn track_from_playlist_item(item: PlaylistItem) -> Option<Track> {
    match item {
        PlaylistItem::Song(song) => Some(track_from_playlist_song(song)),
        PlaylistItem::Video(video) => Some(track_from_playlist_video(video)),
        PlaylistItem::UploadSong(song) => Some(track_from_upload(song)),
        PlaylistItem::Episode(_) => None,
    }
}

fn track_from_playlist_song(song: PlaylistSong) -> Track {
    Track {
        video_id: song.video_id.get_raw().to_owned(),
        title: song.title,
        artist: join_names(song.artists.iter().map(|artist| artist.name.as_str())),
        album: song.album.name,
        duration_label: song.duration,
        art_url: best_art(&song.thumbnails),
    }
}

fn track_from_playlist_video(video: PlaylistVideo) -> Track {
    Track {
        video_id: video.video_id.get_raw().to_owned(),
        title: video.title,
        artist: video.channel_name,
        album: String::new(),
        duration_label: video.duration,
        art_url: best_art(&video.thumbnails),
    }
}

fn track_from_upload(song: PlaylistUploadSong) -> Track {
    Track {
        video_id: song.video_id.get_raw().to_owned(),
        title: song.title,
        artist: join_names(song.artists.iter().map(|artist| artist.name.as_str())),
        album: song.album.map(|album| album.name).unwrap_or_default(),
        duration_label: song.duration,
        art_url: best_art(&song.thumbnails),
    }
}

fn join_names<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let mut joined = String::new();
    for name in names.filter(|name| !name.is_empty()) {
        if !joined.is_empty() {
            joined.push_str(", ");
        }
        joined.push_str(name);
    }
    joined
}

fn best_art(thumbnails: &[ytmapi_rs::common::Thumbnail]) -> Option<String> {
    thumbnails
        .iter()
        .max_by_key(|thumb| thumb.width)
        .map(|thumb| normalize_url(&thumb.url))
}

fn normalize_url(url: &str) -> String {
    if let Some(rest) = url.strip_prefix("//") {
        format!("https://{rest}")
    } else {
        url.to_owned()
    }
}
