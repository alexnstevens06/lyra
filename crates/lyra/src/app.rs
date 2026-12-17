mod view;

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::AsyncWriteExt;

use iced::advanced::widget::operation::focusable::Focusable;
use iced::advanced::widget::operation::{Operation, Outcome};
use iced::keyboard::{self, key, Key};
use iced::widget::image;
use iced::{Animation, Element, Rectangle, Subscription, Task, Theme};
use tokio::sync::Mutex;
use ytm::{
    format_clock, parse_clock, ArtistPage, AudioFile, Collection, Library, MusicClient, SearchPage,
    SessionKind, Track,
};

use crate::audio::{Phase, Player};
use crate::mpris::Mpris;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Page {
    Search,
    Collection,
    Artist,
    Library,
    Now,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Activity {
    Booting,
    Idle,
    Searching,
    Loading,
    SigningIn,
}

#[derive(Debug, Clone)]
pub(crate) enum Message {
    Ready(Result<(), String>),
    QueryChanged(String),
    SubmitSearch,
    SearchDone {
        token: u64,
        result: Result<SearchPage, String>,
    },
    OpenAlbum(String),
    OpenArtist(String),
    OpenPlaylist {
        id: String,
        title: String,
        subtitle: String,
    },
    CollectionDone {
        token: u64,
        result: Result<Collection, String>,
    },
    ArtistDone {
        token: u64,
        result: Result<ArtistPage, String>,
    },
    LibraryDone {
        token: u64,
        result: Result<Library, String>,
    },
    Navigate(Page),
    Back,
    PlayTracks {
        tracks: Vec<Track>,
        index: usize,
    },
    AudioReady {
        token: u64,
        result: Result<AudioFile, String>,
    },
    Toggle,
    Next,
    Previous,
    SeekDrag(f32),
    SeekCommit,
    Volume(f32),
    Tick,
    ArtReady {
        url: String,
        bytes: Result<Arc<[u8]>, String>,
    },
    PrefetchReady {
        video_id: String,
        result: Result<PathBuf, String>,
    },
    Shortcut {
        action: Action,
        focus: Typing,
    },
    CookieChanged(String),
    CookiePathChanged(String),
    SaveCookie,
    LoadCookieFile,
    AuthDone {
        token: u64,
        result: Result<AuthOutcome, String>,
    },
    StartOauth,
    FinishOauth,
    OpenOauthUrl,
    SignOut,
    Key(keyboard::Event),
}

#[derive(Debug, Clone)]
pub(crate) enum AuthOutcome {
    Session(SessionKind),
    Oauth { url: String, code: String },
}

struct Boot {
    client: MusicClient,
    cache_dir: PathBuf,
    config_dir: PathBuf,
}

pub(crate) struct Lyra {
    backend: Option<Arc<Mutex<MusicClient>>>,
    cache_dir: PathBuf,
    config_dir: PathBuf,
    auth: SessionKind,
    page: Page,
    return_to: Page,
    behind_now: Page,
    activity: Activity,
    query: String,
    search: SearchPage,
    collection: Option<Collection>,
    artist: Option<ArtistPage>,
    library: Option<Library>,
    queue: Vec<Track>,
    index: Option<usize>,
    play_token: u64,
    load_token: u64,
    ended_for: Option<u64>,
    status: String,
    volume: f32,
    drag_secs: Option<f32>,
    player: Player,
    mpris: Option<Mpris>,
    mpris_key: String,
    mpris_cleared: bool,
    art: HashMap<String, image::Handle>,
    art_inflight: HashSet<String>,
    cookie_input: String,
    cookie_path: String,
    oauth_url: String,
    oauth_code: String,
    autoplay_pending: bool,
    page_mix: Animation<bool>,
    art_mix: Animation<bool>,
    next_file: Option<(String, PathBuf)>,
    prefetch_for: Option<String>,
    follow: Follow,
}

impl Lyra {
    pub(crate) fn boot() -> (Self, Task<Message>) {
        let mpris = match Mpris::start() {
            Ok(mpris) => Some(mpris),
            Err(error) => {
                tracing::warn!(%error, "media keys are unavailable");
                None
            }
        };
        let app = Self {
            backend: None,
            cache_dir: PathBuf::new(),
            config_dir: PathBuf::new(),
            auth: SessionKind::Guest,
            page: Page::Search,
            return_to: Page::Search,
            behind_now: Page::Search,
            activity: Activity::Booting,
            query: String::new(),
            search: SearchPage::default(),
            collection: None,
            artist: None,
            library: None,
            queue: Vec::new(),
            index: None,
            play_token: 0,
            load_token: 0,
            ended_for: None,
            status: String::new(),
            volume: 0.85,
            drag_secs: None,
            player: Player::spawn(),
            mpris,
            mpris_key: String::new(),
            mpris_cleared: false,
            art: HashMap::new(),
            art_inflight: HashSet::new(),
            cookie_input: String::new(),
            cookie_path: String::new(),
            oauth_url: String::new(),
            oauth_code: String::new(),
            autoplay_pending: env_flag("LYRA_AUTOPLAY"),
            page_mix: Animation::new(true).quick(),
            art_mix: Animation::new(true).quick(),
            next_file: None,
            prefetch_for: None,
            follow: Follow::default(),
        };
        (app, Task::perform(restore(), Message::Ready))
    }

    pub(crate) fn title(&self) -> String {
        match self.current() {
            Some(track) => format!("{} — {}", track.title, track.artist),
            None => "Lyra".to_owned(),
        }
    }

    pub(crate) fn theme(&self) -> Theme {
        let _ = self.page;
        crate::theme::palette()
    }

    pub(crate) fn subscription(&self) -> Subscription<Message> {
        let _ = self.page;
        let now = iced::time::Instant::now();
        let lively = self.player.phase() == Phase::Playing
            || self.page_mix.is_animating(now)
            || self.art_mix.is_animating(now);
        let step = if lively {
            Duration::from_millis(40)
        } else {
            Duration::from_millis(250)
        };
        Subscription::batch([
            iced::time::every(step).map(|_| Message::Tick),
            keyboard::listen().map(Message::Key),
        ])
    }

    pub(crate) fn view(&self) -> Element<'_, Message> {
        crate::log_first_frame();
        view::view(self)
    }

    pub(crate) fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Ready(result) => self.ready(result),
            Message::QueryChanged(query) => {
                self.query = query;
                Task::none()
            }
            Message::SubmitSearch => self.submit_search(),
            Message::SearchDone { token, result } => self.search_done(token, result),
            Message::OpenAlbum(id) => self.open_album(id),
            Message::OpenArtist(id) => self.open_artist(id),
            Message::OpenPlaylist {
                id,
                title,
                subtitle,
            } => self.open_playlist(id, title, subtitle),
            Message::CollectionDone { token, result } => self.collection_done(token, result),
            Message::ArtistDone { token, result } => self.artist_done(token, result),
            Message::LibraryDone { token, result } => self.library_done(token, result),
            Message::Navigate(page) => self.navigate(page),
            Message::Back => {
                self.back();
                Task::none()
            }
            Message::PlayTracks { tracks, index } => self.play_tracks(tracks, index),
            Message::AudioReady { token, result } => self.audio_ready(token, result),
            Message::Toggle => self.toggle(),
            Message::Next => self.next_track(),
            Message::Previous => self.previous_track(),
            Message::SeekDrag(secs) => {
                self.drag_secs = Some(secs);
                Task::none()
            }
            Message::SeekCommit => {
                if let Some(secs) = self.drag_secs.take() {
                    self.player
                        .seek(Duration::try_from_secs_f32(secs).unwrap_or(Duration::ZERO));
                }
                Task::none()
            }
            Message::Volume(volume) => {
                self.volume = volume.clamp(0.0, 1.0);
                self.player.set_volume(self.volume);
                if let Some(mpris) = &self.mpris {
                    mpris.set_volume(f64::from(self.volume));
                }
                self.save_queue();
                Task::none()
            }
            Message::Tick => self.tick(),
            Message::ArtReady { url, bytes } => {
                self.art_inflight.remove(&url);
                if let Ok(bytes) = bytes {
                    self.art
                        .insert(url, image::Handle::from_bytes(bytes.to_vec()));
                }
                Task::none()
            }
            Message::PrefetchReady { video_id, result } => self.prefetch_ready(video_id, result),
            Message::Shortcut { action, focus } => self.shortcut(action, focus),
            Message::CookieChanged(value) => {
                self.cookie_input = value;
                Task::none()
            }
            Message::CookiePathChanged(value) => {
                self.cookie_path = value;
                Task::none()
            }
            Message::SaveCookie => self.save_cookie(),
            Message::LoadCookieFile => self.load_cookie_file(),
            Message::AuthDone { token, result } => self.auth_done(token, result),
            Message::StartOauth => self.start_oauth(),
            Message::FinishOauth => self.finish_oauth(),
            Message::OpenOauthUrl => {
                if !self.oauth_url.is_empty() {
                    let _ = std::process::Command::new("xdg-open")
                        .arg(&self.oauth_url)
                        .spawn();
                }
                Task::none()
            }
            Message::SignOut => self.sign_out(),
            Message::Key(event) => self.key(&event),
        }
    }

    fn ready(&mut self, result: Result<(), String>) -> Task<Message> {
        match result {
            Ok(()) => {
                let Some(boot) = take_boot() else {
                    self.activity = Activity::Idle;
                    self.say("startup state was lost");
                    return Task::none();
                };
                self.auth = boot.client.kind();
                if let Some(json) = boot.client.oauth_json() {
                    let path = boot.config_dir.join("oauth.json");
                    let json = json.to_owned();
                    let _ = write_secret_blocking(&path, &json);
                }
                self.cache_dir = boot.cache_dir;
                self.config_dir = boot.config_dir;
                self.backend = Some(Arc::new(Mutex::new(boot.client)));
                self.activity = Activity::Idle;
                self.status.clear();
                let restored = self.restore_queue();
                if let Ok(query) = std::env::var("LYRA_QUERY") {
                    if !query.trim().is_empty() {
                        self.query = query;
                        return Task::batch([restored, self.submit_search()]);
                    }
                }
                let focus = iced::advanced::widget::operate(
                    iced::advanced::widget::operation::focusable::focus(
                        iced::advanced::widget::Id::new("search"),
                    ),
                );
                Task::batch([restored, focus])
            }
            Err(error) => {
                self.activity = Activity::Idle;
                self.status = error;
                Task::none()
            }
        }
    }

    fn submit_search(&mut self) -> Task<Message> {
        let query = self.query.trim().to_owned();
        if query.is_empty() {
            return Task::none();
        }
        let Some(backend) = self.backend.clone() else {
            return Task::none();
        };
        self.activity = Activity::Searching;
        self.say("Searching…");
        self.load_token = self.load_token.wrapping_add(1);
        let token = self.load_token;
        self.set_page(Page::Search);
        Task::perform(
            async move {
                let client = backend.lock().await;
                client
                    .search(&query)
                    .await
                    .map_err(|error| error.to_string())
            },
            move |result| Message::SearchDone { token, result },
        )
    }

    fn search_done(&mut self, token: u64, result: Result<SearchPage, String>) -> Task<Message> {
        if token != self.load_token {
            return Task::none();
        }
        self.activity = Activity::Idle;
        match result {
            Ok(page) => {
                self.status.clear();
                let urls = art_urls_from_search(&page);
                self.search = page;
                let art = self.fetch_art(urls);
                if self.autoplay_pending {
                    self.autoplay_pending = false;
                    if !self.search.songs.is_empty() {
                        let tracks = self.search.songs.clone();
                        let play = self.play_tracks(tracks, 0);
                        if env_flag("LYRA_NOW") {
                            self.open_now();
                        }
                        return Task::batch([art, play]);
                    }
                }
                art
            }
            Err(error) => {
                self.status = error;
                Task::none()
            }
        }
    }

    fn open_album(&mut self, id: String) -> Task<Message> {
        self.remember_return();
        self.set_page(Page::Collection);
        self.load_detail(Detail::Album(id))
    }

    fn open_artist(&mut self, id: String) -> Task<Message> {
        self.remember_return();
        self.set_page(Page::Artist);
        self.load_detail(Detail::Artist(id))
    }

    fn open_playlist(&mut self, id: String, title: String, subtitle: String) -> Task<Message> {
        self.remember_return();
        self.set_page(Page::Collection);
        self.load_detail(Detail::Playlist {
            id,
            title,
            subtitle,
        })
    }

    fn load_detail(&mut self, detail: Detail) -> Task<Message> {
        let Some(backend) = self.backend.clone() else {
            return Task::none();
        };
        self.activity = Activity::Loading;
        self.say("Opening…");
        self.load_token = self.load_token.wrapping_add(1);
        let token = self.load_token;
        match detail {
            Detail::Album(id) => Task::perform(
                async move {
                    let client = backend.lock().await;
                    client.album(&id).await.map_err(|error| error.to_string())
                },
                move |result| Message::CollectionDone { token, result },
            ),
            Detail::Artist(id) => Task::perform(
                async move {
                    let client = backend.lock().await;
                    client.artist(&id).await.map_err(|error| error.to_string())
                },
                move |result| Message::ArtistDone { token, result },
            ),
            Detail::Playlist {
                id,
                title,
                subtitle,
            } => Task::perform(
                async move {
                    let client = backend.lock().await;
                    client
                        .playlist(&id, &title, &subtitle)
                        .await
                        .map_err(|error| error.to_string())
                },
                move |result| Message::CollectionDone { token, result },
            ),
        }
    }

    fn collection_done(&mut self, token: u64, result: Result<Collection, String>) -> Task<Message> {
        if token != self.load_token {
            return Task::none();
        }
        self.activity = Activity::Idle;
        match result {
            Ok(collection) => {
                self.status.clear();
                let urls: Vec<String> = collection
                    .tracks
                    .iter()
                    .filter_map(|track| track.art_url.clone())
                    .chain(collection.art_url.clone())
                    .collect();
                self.collection = Some(collection);
                self.fetch_art(urls)
            }
            Err(error) => {
                self.status = error;
                Task::none()
            }
        }
    }

    fn artist_done(&mut self, token: u64, result: Result<ArtistPage, String>) -> Task<Message> {
        if token != self.load_token {
            return Task::none();
        }
        self.activity = Activity::Idle;
        match result {
            Ok(artist) => {
                self.status.clear();
                let urls: Vec<String> = artist
                    .songs
                    .iter()
                    .filter_map(|track| track.art_url.clone())
                    .chain(
                        artist
                            .albums
                            .iter()
                            .filter_map(|album| album.art_url.clone()),
                    )
                    .chain(artist.art_url.clone())
                    .collect();
                self.artist = Some(artist);
                self.fetch_art(urls)
            }
            Err(error) => {
                self.status = error;
                Task::none()
            }
        }
    }

    fn library_done(&mut self, token: u64, result: Result<Library, String>) -> Task<Message> {
        if token != self.load_token {
            return Task::none();
        }
        self.activity = Activity::Idle;
        match result {
            Ok(library) => {
                self.status.clear();
                let urls: Vec<String> = library
                    .playlists
                    .iter()
                    .filter_map(|playlist| playlist.art_url.clone())
                    .chain(
                        library
                            .liked
                            .iter()
                            .filter_map(|track| track.art_url.clone()),
                    )
                    .collect();
                self.library = Some(library);
                self.fetch_art(urls)
            }
            Err(error) => {
                self.status = error;
                Task::none()
            }
        }
    }

    fn navigate(&mut self, page: Page) -> Task<Message> {
        if page == Page::Now {
            self.open_now();
            return Task::none();
        }
        self.set_page(page);
        if page == Page::Library && self.library.is_none() && self.auth != SessionKind::Guest {
            return self.fetch_library();
        }
        Task::none()
    }

    fn fetch_library(&mut self) -> Task<Message> {
        let Some(backend) = self.backend.clone() else {
            return Task::none();
        };
        self.activity = Activity::Loading;
        self.load_token = self.load_token.wrapping_add(1);
        let token = self.load_token;
        Task::perform(
            async move {
                let client = backend.lock().await;
                client.library().await.map_err(|error| error.to_string())
            },
            move |result| Message::LibraryDone { token, result },
        )
    }

    fn play_tracks(&mut self, tracks: Vec<Track>, index: usize) -> Task<Message> {
        if tracks.get(index).is_none() {
            return Task::none();
        }
        self.queue = tracks;
        self.index = Some(index);
        self.start_current()
    }

    fn start_current(&mut self) -> Task<Message> {
        let Some(track) = self.current().cloned() else {
            return Task::none();
        };
        self.play_token = self.play_token.wrapping_add(1);
        let token = self.play_token;
        self.ended_for = None;
        self.follow = Follow::default();
        self.reveal_art();
        self.save_queue();
        let hint = parse_clock(&track.duration_label).unwrap_or(Duration::ZERO);
        if let Some(url) = track.art_url.clone() {
            let _ = self.fetch_art([url]);
        }
        if self
            .next_file
            .as_ref()
            .is_some_and(|(id, _)| id == &track.video_id)
        {
            let Some((_, path)) = self.next_file.take() else {
                return Task::none();
            };
            self.play_local(path, hint);
            return self.arm_prefetch();
        }
        if self.prefetch_for.as_deref() == Some(track.video_id.as_str()) {
            self.follow.when_ready = true;
            self.status = format!("Fetching {}…", track.title);
            return Task::none();
        }
        let Some(backend) = self.backend.clone() else {
            return Task::none();
        };
        let cache = self.cache_dir.clone();
        self.status = format!("Fetching {}…", track.title);
        let video_id = track.video_id;
        let download = Task::perform(
            async move {
                let client = backend.lock().await;
                client
                    .download_audio(&video_id, &cache)
                    .await
                    .map_err(|error| error.to_string())
            },
            move |result| Message::AudioReady { token, result },
        );
        Task::batch([download, self.arm_prefetch()])
    }

    fn audio_ready(&mut self, token: u64, result: Result<AudioFile, String>) -> Task<Message> {
        if token != self.play_token {
            return Task::none();
        }
        match result {
            Ok(audio) => {
                self.status.clear();
                let hint = self
                    .current()
                    .and_then(|track| parse_clock(&track.duration_label))
                    .unwrap_or(Duration::ZERO);
                self.player.play_file(audio.path, self.volume, hint);
                self.sync_mpris();
                Task::none()
            }
            Err(error) => {
                self.status = error;
                self.player.stop();
                Task::none()
            }
        }
    }

    fn toggle(&mut self) -> Task<Message> {
        match self.player.phase() {
            Phase::Playing => {
                self.player.pause();
                Task::none()
            }
            Phase::Paused => {
                self.player.resume();
                Task::none()
            }
            Phase::Ended => {
                self.player.seek(Duration::ZERO);
                self.player.resume();
                Task::none()
            }
            Phase::Idle | Phase::Failed => {
                if self.current().is_some() {
                    self.start_current()
                } else {
                    Task::none()
                }
            }
        }
    }

    fn next_track(&mut self) -> Task<Message> {
        let Some(index) = self.index else {
            return Task::none();
        };
        let next = index.saturating_add(1);
        if next >= self.queue.len() {
            return Task::none();
        }
        self.index = Some(next);
        self.start_current()
    }

    fn previous_track(&mut self) -> Task<Message> {
        if self.player.position() > Duration::from_secs(3) {
            self.player.seek(Duration::ZERO);
            if self.player.phase() != Phase::Playing {
                self.player.resume();
            }
            return Task::none();
        }
        let Some(index) = self.index else {
            return Task::none();
        };
        if index == 0 {
            self.player.seek(Duration::ZERO);
            return Task::none();
        }
        self.index = Some(index - 1);
        self.start_current()
    }

    fn tick(&mut self) -> Task<Message> {
        let mut follow_up = Task::none();
        if self.player.take_handoff() {
            follow_up = self.note_handoff();
        } else if self.player.phase() == Phase::Ended && self.ended_for != Some(self.play_token) {
            self.ended_for = Some(self.play_token);
            let Some(index) = self.index else {
                return self.finish_tick();
            };
            if index.saturating_add(1) < self.queue.len() {
                follow_up = self.next_track();
            }
        } else if self.player.phase() == Phase::Playing && !self.follow.armed {
            follow_up = self.maybe_queue_next();
        }
        if self.player.phase() == Phase::Failed {
            let error = self.player.error();
            if !error.is_empty() {
                self.status = error;
            }
        }
        let keys = self.media_keys();
        self.sync_mpris();
        Task::batch([follow_up, keys])
    }

    fn finish_tick(&mut self) -> Task<Message> {
        let keys = self.media_keys();
        self.sync_mpris();
        keys
    }

    fn media_keys(&mut self) -> Task<Message> {
        let Some(mpris) = &self.mpris else {
            return Task::none();
        };
        let events = mpris.poll();
        let mut tasks = Vec::new();
        for event in events {
            match event {
                souvlaki::MediaControlEvent::Play => {
                    if self.player.phase() == Phase::Paused {
                        self.player.resume();
                    }
                }
                souvlaki::MediaControlEvent::Pause | souvlaki::MediaControlEvent::Stop => {
                    self.player.pause();
                }
                souvlaki::MediaControlEvent::Toggle => tasks.push(self.toggle()),
                souvlaki::MediaControlEvent::Next => tasks.push(self.next_track()),
                souvlaki::MediaControlEvent::Previous => tasks.push(self.previous_track()),
                souvlaki::MediaControlEvent::Seek(souvlaki::SeekDirection::Forward)
                | souvlaki::MediaControlEvent::SeekBy(souvlaki::SeekDirection::Forward, _) => {
                    self.nudge(&Duration::from_secs(10), &Nudge::Forward);
                }
                souvlaki::MediaControlEvent::Seek(souvlaki::SeekDirection::Backward)
                | souvlaki::MediaControlEvent::SeekBy(souvlaki::SeekDirection::Backward, _) => {
                    self.nudge(&Duration::from_secs(10), &Nudge::Backward);
                }
                souvlaki::MediaControlEvent::SetPosition(souvlaki::MediaPosition(position)) => {
                    self.player.seek(position);
                }
                souvlaki::MediaControlEvent::SetVolume(volume) => {
                    self.volume = unit_to_f32(volume);
                    self.player.set_volume(self.volume);
                    if let Some(mpris) = &self.mpris {
                        mpris.set_volume(f64::from(self.volume));
                    }
                }
                souvlaki::MediaControlEvent::Raise => self.open_now(),
                _ => {}
            }
        }
        Task::batch(tasks)
    }

    fn nudge(&mut self, by: &Duration, direction: &Nudge) {
        let position = self.player.position();
        let next = match direction {
            Nudge::Forward => position.saturating_add(*by),
            Nudge::Backward => position.saturating_sub(*by),
        };
        self.player.seek(next);
    }

    fn sync_mpris(&mut self) {
        let Some(mpris) = &self.mpris else {
            return;
        };
        let Some(track) = self.current().cloned() else {
            if !self.mpris_cleared {
                mpris.stopped();
                self.mpris_cleared = true;
                self.mpris_key.clear();
            }
            return;
        };
        self.mpris_cleared = false;
        let playing = self.player.phase() == Phase::Playing;
        let position = self.player.position();
        let duration = self.shown_duration();
        let second = position.as_secs();
        let key = format!("{}:{playing}:{second}", track.video_id);
        if key == self.mpris_key {
            return;
        }
        let track_changed = self.mpris_key.split(':').next() != Some(track.video_id.as_str());
        self.mpris_key = key;
        if track_changed {
            mpris.set_metadata(
                &track.title,
                &track.artist,
                &track.album,
                track.art_url.as_deref().unwrap_or(""),
                duration,
            );
        }
        let transport = if playing {
            crate::mpris::Transport::Playing
        } else {
            crate::mpris::Transport::Paused
        };
        mpris.set_playback(&transport, position);
    }

    fn save_cookie(&mut self) -> Task<Message> {
        let cookie = self.cookie_input.trim().to_owned();
        if cookie.is_empty() {
            self.say("Paste a Cookie header first.");
            return Task::none();
        }
        let path = self.config_dir.join("cookie.txt");
        let oauth = self.config_dir.join("oauth.json");
        self.exchange_auth(move |backend| async move {
            write_secret(&path, &cookie).await?;
            let _ = tokio::fs::remove_file(oauth).await;
            let mut client = backend.lock().await;
            client_from_cookie(&mut client, &cookie).await?;
            Ok(AuthOutcome::Session(client.kind()))
        })
    }

    fn load_cookie_file(&mut self) -> Task<Message> {
        let path = PathBuf::from(self.cookie_path.trim());
        if self.cookie_path.trim().is_empty() {
            self.say("Enter the path to a cookie file.");
            return Task::none();
        }
        let stored = self.config_dir.join("cookie.txt");
        let oauth = self.config_dir.join("oauth.json");
        self.exchange_auth(move |backend| async move {
            let cookie = tokio::fs::read_to_string(&path)
                .await
                .map_err(|error| error.to_string())?;
            write_secret(&stored, &cookie).await?;
            let _ = tokio::fs::remove_file(oauth).await;
            let mut client = backend.lock().await;
            client_from_cookie(&mut client, &cookie).await?;
            Ok(AuthOutcome::Session(client.kind()))
        })
    }

    fn start_oauth(&mut self) -> Task<Message> {
        let client_id = std::env::var("LYRA_OAUTH_CLIENT_ID").unwrap_or_default();
        let client_secret = std::env::var("LYRA_OAUTH_CLIENT_SECRET").unwrap_or_default();
        self.exchange_auth(move |backend| async move {
            let mut client = backend.lock().await;
            let challenge = client
                .begin_oauth(&client_id, &client_secret)
                .await
                .map_err(|error| error.to_string())?;
            Ok(AuthOutcome::Oauth {
                url: challenge.url,
                code: challenge.user_code,
            })
        })
    }

    fn finish_oauth(&mut self) -> Task<Message> {
        let path = self.config_dir.join("oauth.json");
        self.exchange_auth(move |backend| async move {
            let mut client = backend.lock().await;
            client
                .finish_oauth()
                .await
                .map_err(|error| error.to_string())?;
            if let Some(json) = client.oauth_json() {
                write_secret(&path, json).await?;
            }
            let _ =
                tokio::fs::remove_file(path.parent().unwrap_or(Path::new(".")).join("cookie.txt"))
                    .await;
            Ok(AuthOutcome::Session(client.kind()))
        })
    }

    fn sign_out(&mut self) -> Task<Message> {
        let config = self.config_dir.clone();
        self.library = None;
        self.exchange_auth(move |backend| async move {
            let _ = tokio::fs::remove_file(config.join("oauth.json")).await;
            let _ = tokio::fs::remove_file(config.join("cookie.txt")).await;
            let mut client = backend.lock().await;
            client.sign_out().await.map_err(|error| error.to_string())?;
            Ok(AuthOutcome::Session(client.kind()))
        })
    }

    fn exchange_auth<F, Fut>(&mut self, work: F) -> Task<Message>
    where
        F: FnOnce(Arc<Mutex<MusicClient>>) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = Result<AuthOutcome, String>> + Send + 'static,
    {
        let Some(backend) = self.backend.clone() else {
            self.say("Still connecting.");
            return Task::none();
        };
        self.activity = Activity::SigningIn;
        self.load_token = self.load_token.wrapping_add(1);
        let token = self.load_token;
        Task::perform(work(backend), move |result| Message::AuthDone {
            token,
            result,
        })
    }

    fn auth_done(&mut self, token: u64, result: Result<AuthOutcome, String>) -> Task<Message> {
        if token != self.load_token {
            return Task::none();
        }
        self.activity = Activity::Idle;
        match result {
            Ok(AuthOutcome::Session(kind)) => {
                self.auth = kind;
                self.say(match kind {
                    SessionKind::Guest => "Signed out.",
                    _ => "Signed in.",
                });
                self.oauth_url.clear();
                if kind != SessionKind::Guest && self.page == Page::Library {
                    return self.fetch_library();
                }
                Task::none()
            }
            Ok(AuthOutcome::Oauth { url, code }) => {
                self.oauth_url = url;
                self.oauth_code = code;
                self.say("Approve the code, then finish sign-in.");
                Task::none()
            }
            Err(error) => {
                self.status = error;
                Task::none()
            }
        }
    }

    fn key(&mut self, event: &keyboard::Event) -> Task<Message> {
        let action = match event {
            keyboard::Event::KeyPressed {
                key: Key::Named(key::Named::Escape),
                ..
            } => {
                self.back();
                return Task::none();
            }
            keyboard::Event::KeyPressed {
                key,
                modifiers,
                repeat,
                ..
            } => {
                if modifiers.control() || modifiers.alt() || modifiers.logo() {
                    return Task::none();
                }
                match key {
                    Key::Named(key::Named::Space) if !repeat => Action::Toggle,
                    Key::Character(value) if !repeat && value.as_str() == "/" => Action::Search,
                    Key::Named(key::Named::ArrowLeft) => Action::SeekBack,
                    Key::Named(key::Named::ArrowRight) => Action::SeekForward,
                    _ => return Task::none(),
                }
            }
            _ => return Task::none(),
        };
        iced::advanced::widget::operate(any_text_focused()).map(move |typing| {
            let focus = if typing { Typing::Field } else { Typing::Free };
            Message::Shortcut { action, focus }
        })
    }

    fn shortcut(&mut self, action: Action, focus: Typing) -> Task<Message> {
        if matches!(focus, Typing::Field) {
            return Task::none();
        }
        match action {
            Action::Toggle => self.toggle(),
            Action::Search => {
                self.set_page(Page::Search);
                iced::advanced::widget::operate(
                    iced::advanced::widget::operation::focusable::focus(
                        iced::advanced::widget::Id::new("search"),
                    ),
                )
            }
            Action::SeekBack => {
                self.nudge(&Duration::from_secs(5), &Nudge::Backward);
                Task::none()
            }
            Action::SeekForward => {
                self.nudge(&Duration::from_secs(5), &Nudge::Forward);
                Task::none()
            }
        }
    }

    fn say(&mut self, text: &str) {
        self.status.clear();
        self.status.push_str(text);
    }

    fn back(&mut self) {
        let page = match self.page {
            Page::Now => self.behind_now,
            Page::Collection | Page::Artist => self.return_to,
            Page::Library | Page::Search => Page::Search,
        };
        self.set_page(page);
    }

    fn open_now(&mut self) {
        if self.page != Page::Now {
            self.behind_now = self.page;
        }
        self.set_page(Page::Now);
    }

    fn set_page(&mut self, page: Page) {
        if self.page == page {
            return;
        }
        self.page = page;
        self.page_mix = fade_in();
    }

    fn remember_return(&mut self) {
        if matches!(self.page, Page::Search | Page::Artist | Page::Library) {
            self.return_to = self.page;
        }
    }

    fn fetch_art(&mut self, urls: impl IntoIterator<Item = String>) -> Task<Message> {
        let Some(backend) = self.backend.clone() else {
            return Task::none();
        };
        let mut tasks = Vec::new();
        for url in urls.into_iter().filter(|url| !url.is_empty()).take(32) {
            if self.art.contains_key(&url) || self.art_inflight.contains(&url) {
                continue;
            }
            self.art_inflight.insert(url.clone());
            let backend = Arc::clone(&backend);
            let request_url = url;
            tasks.push(Task::perform(
                async move {
                    let http = {
                        let client = backend.lock().await;
                        client.http()
                    };
                    let result = async {
                        let response = http
                            .get(&request_url)
                            .send()
                            .await
                            .map_err(|error| error.to_string())?;
                        if !response.status().is_success() {
                            return Err(format!("art http {}", response.status()));
                        }
                        let bytes = response.bytes().await.map_err(|error| error.to_string())?;
                        Ok(Arc::<[u8]>::from(bytes.as_ref()))
                    }
                    .await;
                    (request_url, result)
                },
                |(url, bytes)| Message::ArtReady { url, bytes },
            ));
        }
        Task::batch(tasks)
    }

    fn play_local(&mut self, path: PathBuf, hint: Duration) {
        self.status.clear();
        self.player.play_file(path, self.volume, hint);
        self.sync_mpris();
    }

    fn arm_prefetch(&mut self) -> Task<Message> {
        let Some(index) = self.index else {
            return Task::none();
        };
        let Some(track) = self.queue.get(index.saturating_add(1)) else {
            self.prefetch_for = None;
            return Task::none();
        };
        let video_id = track.video_id.clone();
        if self
            .next_file
            .as_ref()
            .is_some_and(|(id, _)| id == &video_id)
        {
            return Task::none();
        }
        if self.prefetch_for.as_deref() == Some(video_id.as_str()) {
            return Task::none();
        }
        let Some(backend) = self.backend.clone() else {
            return Task::none();
        };
        let cache = self.cache_dir.clone();
        self.prefetch_for = Some(video_id.clone());
        let label = video_id.clone();
        Task::perform(
            async move {
                let client = backend.lock().await;
                client
                    .download_audio(&video_id, &cache)
                    .await
                    .map(|audio| audio.path)
                    .map_err(|error| error.to_string())
            },
            move |result| Message::PrefetchReady {
                video_id: label,
                result,
            },
        )
    }

    fn prefetch_ready(
        &mut self,
        video_id: String,
        result: Result<PathBuf, String>,
    ) -> Task<Message> {
        if self.prefetch_for.as_deref() == Some(video_id.as_str()) {
            self.prefetch_for = None;
        }
        let path = match result {
            Ok(path) => path,
            Err(error) => {
                if self.follow.when_ready
                    && self
                        .current()
                        .is_some_and(|track| track.video_id == video_id)
                {
                    self.follow.when_ready = false;
                    self.status = error;
                }
                return Task::none();
            }
        };
        let play_now = self.follow.when_ready
            && self
                .current()
                .is_some_and(|track| track.video_id == video_id);
        if play_now {
            self.follow.when_ready = false;
            let hint = self
                .current()
                .and_then(|track| parse_clock(&track.duration_label))
                .unwrap_or(Duration::ZERO);
            self.play_local(path, hint);
            return self.arm_prefetch();
        }
        let still_next = self
            .index
            .and_then(|index| self.queue.get(index.saturating_add(1)))
            .is_some_and(|track| track.video_id == video_id);
        if still_next {
            self.next_file = Some((video_id, path));
        }
        Task::none()
    }

    fn maybe_queue_next(&mut self) -> Task<Message> {
        let duration = self.shown_duration();
        let position = self.player.position();
        let remaining = duration.saturating_sub(position);
        if remaining > Duration::from_secs(3) || remaining < Duration::from_millis(250) {
            return Task::none();
        }
        let Some(index) = self.index else {
            return Task::none();
        };
        let Some(next) = self.queue.get(index.saturating_add(1)) else {
            return Task::none();
        };
        let Some((id, path)) = self.next_file.clone() else {
            return Task::none();
        };
        if id != next.video_id {
            return Task::none();
        }
        let hint = parse_clock(&next.duration_label).unwrap_or(Duration::ZERO);
        self.player.append_file(path, hint);
        self.follow.armed = true;
        Task::none()
    }

    fn note_handoff(&mut self) -> Task<Message> {
        let Some(index) = self.index else {
            return Task::none();
        };
        let next = index.saturating_add(1);
        if next >= self.queue.len() {
            return Task::none();
        }
        self.index = Some(next);
        self.follow.armed = false;
        self.ended_for = None;
        self.play_token = self.play_token.wrapping_add(1);
        if self
            .next_file
            .as_ref()
            .is_some_and(|(id, _)| self.current().is_some_and(|track| track.video_id == *id))
        {
            self.next_file = None;
        }
        self.reveal_art();
        self.save_queue();
        self.sync_mpris();
        let art = match self.current().and_then(|track| track.art_url.clone()) {
            Some(url) => self.fetch_art([url]),
            None => Task::none(),
        };
        Task::batch([art, self.arm_prefetch()])
    }

    fn save_queue(&self) {
        if self.config_dir.as_os_str().is_empty() {
            return;
        }
        let path = self.config_dir.join("queue.json");
        if self.queue.is_empty() {
            let _ = std::fs::remove_file(path);
            return;
        }
        let body = queue_json(&self.queue, self.index.unwrap_or(0), self.volume);
        let _ = std::fs::write(path, body);
    }

    fn restore_queue(&mut self) -> Task<Message> {
        let path = self.config_dir.join("queue.json");
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Task::none();
        };
        let Some(saved) = parse_queue(&text) else {
            return Task::none();
        };
        self.volume = saved.volume.clamp(0.0, 1.0);
        self.player.set_volume(self.volume);
        if let Some(mpris) = &self.mpris {
            mpris.set_volume(f64::from(self.volume));
        }
        self.queue = saved.tracks;
        self.index = if self.queue.is_empty() {
            None
        } else {
            Some(saved.index.min(self.queue.len() - 1))
        };
        let urls: Vec<String> = self
            .queue
            .iter()
            .filter_map(|track| track.art_url.clone())
            .take(12)
            .collect();
        self.fetch_art(urls)
    }

    fn reveal_art(&mut self) {
        self.art_mix = fade_in();
    }

    pub(crate) fn page_shift(&self) -> f32 {
        self.page_mix
            .interpolate(16.0, 0.0, iced::time::Instant::now())
    }

    pub(crate) fn art_fade(&self) -> f32 {
        self.art_mix
            .interpolate(0.0, 1.0, iced::time::Instant::now())
    }

    pub(crate) fn current(&self) -> Option<&Track> {
        self.index.and_then(|index| self.queue.get(index))
    }

    pub(crate) fn shown_duration(&self) -> Duration {
        let decoded = self.player.duration();
        if decoded.is_zero() {
            self.current()
                .and_then(|track| parse_clock(&track.duration_label))
                .unwrap_or(Duration::ZERO)
        } else {
            decoded
        }
    }

    pub(crate) fn shown_position(&self) -> Duration {
        if let Some(secs) = self.drag_secs {
            return Duration::try_from_secs_f32(secs).unwrap_or(Duration::ZERO);
        }
        self.player.position()
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Follow {
    when_ready: bool,
    armed: bool,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Typing {
    Field,
    Free,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Action {
    Toggle,
    Search,
    SeekBack,
    SeekForward,
}

enum Detail {
    Album(String),
    Artist(String),
    Playlist {
        id: String,
        title: String,
        subtitle: String,
    },
}

enum Nudge {
    Forward,
    Backward,
}

fn art_urls_from_search(page: &SearchPage) -> Vec<String> {
    page.songs
        .iter()
        .filter_map(|track| track.art_url.clone())
        .chain(page.albums.iter().filter_map(|album| album.art_url.clone()))
        .chain(
            page.artists
                .iter()
                .filter_map(|artist| artist.art_url.clone()),
        )
        .collect()
}

fn fade_in() -> Animation<bool> {
    let mut mix = Animation::new(false)
        .easing(iced::animation::Easing::EaseOut)
        .duration(Duration::from_millis(240));
    mix.go_mut(true, iced::time::Instant::now());
    mix
}

struct SavedQueue {
    tracks: Vec<Track>,
    index: usize,
    volume: f32,
}

fn queue_json(tracks: &[Track], index: usize, volume: f32) -> String {
    let tracks = tracks
        .iter()
        .map(|track| {
            serde_json::json!({
                "video_id": track.video_id,
                "title": track.title,
                "artist": track.artist,
                "album": track.album,
                "duration_label": track.duration_label,
                "art_url": track.art_url,
            })
        })
        .collect::<Vec<_>>();
    serde_json::json!({
        "index": index,
        "volume": volume,
        "tracks": tracks,
    })
    .to_string()
}

fn parse_queue(text: &str) -> Option<SavedQueue> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let tracks = value.get("tracks")?.as_array()?;
    let mut parsed = Vec::new();
    for item in tracks {
        let video_id = item.get("video_id")?.as_str()?.to_owned();
        if video_id.is_empty() {
            continue;
        }
        parsed.push(Track {
            video_id,
            title: json_string(item, "title"),
            artist: json_string(item, "artist"),
            album: json_string(item, "album"),
            duration_label: json_string(item, "duration_label"),
            art_url: item
                .get("art_url")
                .and_then(serde_json::Value::as_str)
                .filter(|url| !url.is_empty())
                .map(str::to_owned),
        });
    }
    if parsed.is_empty() {
        return None;
    }
    let index = value
        .get("index")
        .and_then(serde_json::Value::as_u64)
        .and_then(|index| usize::try_from(index).ok())
        .unwrap_or(0);
    let volume = value
        .get("volume")
        .and_then(serde_json::Value::as_f64)
        .map_or(0.85, unit_to_f32);
    Some(SavedQueue {
        tracks: parsed,
        index,
        volume,
    })
}

fn json_string(item: &serde_json::Value, key: &str) -> String {
    item.get(key)
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_owned()
}

fn any_text_focused() -> impl Operation<bool> {
    struct AnyFocused {
        found: bool,
    }

    impl Operation<bool> for AnyFocused {
        fn focusable(
            &mut self,
            id: Option<&iced::widget::Id>,
            _bounds: Rectangle,
            state: &mut dyn Focusable,
        ) {
            if id.is_some() && state.is_focused() {
                self.found = true;
            }
        }

        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<bool>)) {
            operate(self);
        }

        fn finish(&self) -> Outcome<bool> {
            Outcome::Some(self.found)
        }
    }

    AnyFocused { found: false }
}

fn take_boot() -> Option<Boot> {
    PENDING_BOOT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take()
}

fn store_boot(boot: Boot) {
    *PENDING_BOOT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(boot);
}

static PENDING_BOOT: std::sync::Mutex<Option<Boot>> = std::sync::Mutex::new(None);

async fn restore() -> Result<(), String> {
    let dirs = directories::ProjectDirs::from("com", "Lyra", "lyra")
        .ok_or_else(|| "no home directory".to_owned())?;
    let config_dir = dirs.config_dir().to_path_buf();
    let cache_dir = dirs.cache_dir().join("audio");
    tokio::fs::create_dir_all(&config_dir)
        .await
        .map_err(|error| error.to_string())?;
    tokio::fs::create_dir_all(&cache_dir)
        .await
        .map_err(|error| error.to_string())?;
    let oauth = config_dir.join("oauth.json");
    let cookie = config_dir.join("cookie.txt");
    if tokio::fs::try_exists(&oauth).await.unwrap_or(false) {
        let json = tokio::fs::read_to_string(&oauth)
            .await
            .map_err(|error| error.to_string())?;
        match MusicClient::from_oauth_json(&json).await {
            Ok(client) => {
                store_boot(Boot {
                    client,
                    cache_dir,
                    config_dir,
                });
                return Ok(());
            }
            Err(error) => tracing::warn!(%error, "stored oauth token was rejected"),
        }
    }
    if tokio::fs::try_exists(&cookie).await.unwrap_or(false) {
        match MusicClient::from_cookie_file(&cookie).await {
            Ok(client) => {
                store_boot(Boot {
                    client,
                    cache_dir,
                    config_dir,
                });
                return Ok(());
            }
            Err(error) => tracing::warn!(%error, "stored cookie was rejected"),
        }
    }
    let client = MusicClient::guest()
        .await
        .map_err(|error| error.to_string())?;
    store_boot(Boot {
        client,
        cache_dir,
        config_dir,
    });
    Ok(())
}

async fn client_from_cookie(client: &mut MusicClient, cookie: &str) -> Result<(), String> {
    let signed_in = MusicClient::from_cookie(cookie)
        .await
        .map_err(|error| error.to_string())?;
    *client = signed_in;
    Ok(())
}

async fn write_secret(path: &Path, contents: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|error| error.to_string())?;
    }
    write_secret_bytes(path, contents.as_bytes()).await
}

async fn write_secret_bytes(path: &Path, contents: &[u8]) -> Result<(), String> {
    let mut file = tokio::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .await
        .map_err(|error| error.to_string())?;
    file.write_all(contents)
        .await
        .map_err(|error| error.to_string())?;
    Ok(())
}

fn write_secret_blocking(path: &Path, contents: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .map_err(|error| error.to_string())?;
    file.write_all(contents.as_bytes())
        .map_err(|error| error.to_string())?;
    Ok(())
}

fn env_flag(name: &str) -> bool {
    std::env::var(name).is_ok_and(|value| value != "0" && !value.is_empty())
}

#[expect(
    clippy::as_conversions,
    reason = "MPRIS volume is f64 and the audio sink is f32"
)]
#[expect(
    clippy::cast_possible_truncation,
    reason = "volume is clamped to the 0..=1 range first"
)]
fn unit_to_f32(value: f64) -> f32 {
    value.clamp(0.0, 1.0) as f32
}

pub(crate) fn clock(duration: Duration) -> String {
    format_clock(duration)
}

#[cfg(test)]
mod tests {
    use super::{parse_queue, queue_json};
    use ytm::Track;

    #[test]
    fn queue_round_trip_keeps_the_current_index() {
        let tracks = vec![Track {
            video_id: "abc".to_owned(),
            title: "Get Lucky".to_owned(),
            artist: "Daft Punk".to_owned(),
            album: "Random Access Memories".to_owned(),
            duration_label: "6:09".to_owned(),
            art_url: Some("https://example.test/art.jpg".to_owned()),
        }];
        let saved = parse_queue(&queue_json(&tracks, 0, 0.4)).expect("the queue json is valid");
        assert_eq!(saved.index, 0);
        assert!((saved.volume - 0.4).abs() < 0.01);
        assert_eq!(saved.tracks[0].title, "Get Lucky");
        assert_eq!(
            saved.tracks[0].art_url.as_deref(),
            Some("https://example.test/art.jpg")
        );
    }
}
