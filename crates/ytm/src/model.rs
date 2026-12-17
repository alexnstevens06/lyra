use std::time::Duration;

/// How the session is authenticated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SessionKind {
    /// Search and public playback, with no account.
    Guest,
    /// Browser cookie taken from music.youtube.com.
    Cookie,
    /// OAuth device flow. The user supplies their own client id.
    Oauth,
}

/// Which resolver produced a stream URL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Resolver {
    /// Pure Rust decipher via the `rusty_ytdl` crate.
    RustyYtdl,
    /// Direct `url` fields on an `InnerTube` `player` response.
    ///
    /// Signed URLs (signature cipher, no `url`) are skipped. This path does
    /// not reimplement deciphering.
    InnerTube,
    /// `yt-dlp -g` on the machine, when the binary is installed.
    YtDlp,
    /// A file already in the local audio cache.
    Cache,
}

impl std::fmt::Display for Resolver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::RustyYtdl => "rusty_ytdl",
            Self::InnerTube => "innertube",
            Self::YtDlp => "yt-dlp",
            Self::Cache => "cache",
        })
    }
}

/// A playable track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    /// `YouTube` video id.
    pub video_id: String,
    /// Song title.
    pub title: String,
    /// Display artist. Several names are joined with commas.
    pub artist: String,
    /// Album title, when the API sent one.
    pub album: String,
    /// Clock label such as `3:42`, or another short byline.
    pub duration_label: String,
    /// Largest thumbnail URL.
    pub art_url: Option<String>,
}

/// Album row in search or on an artist page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumSummary {
    /// Browse id passed back to [`crate::MusicClient::album`].
    pub album_id: String,
    /// Album title.
    pub title: String,
    /// Album artist.
    pub artist: String,
    /// Release year label.
    pub year: String,
    /// Cover URL.
    pub art_url: Option<String>,
}

/// Artist row in search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistSummary {
    /// Channel id passed back to [`crate::MusicClient::artist`].
    pub artist_id: String,
    /// Artist name.
    pub name: String,
    /// Subscriber line, when present.
    pub subscribers: String,
    /// Avatar URL.
    pub art_url: Option<String>,
}

/// Playlist row in a signed-in library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistSummary {
    /// Playlist id.
    pub playlist_id: String,
    /// Playlist title.
    pub title: String,
    /// Owner line.
    pub author: String,
    /// Track-count line from the API.
    pub tracks: String,
    /// Cover URL.
    pub art_url: Option<String>,
}

/// Combined search response.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SearchPage {
    /// Song hits.
    pub songs: Vec<Track>,
    /// Album hits.
    pub albums: Vec<AlbumSummary>,
    /// Artist hits.
    pub artists: Vec<ArtistSummary>,
}

/// Album or playlist opened for playback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collection {
    /// Heading.
    pub title: String,
    /// Artist, year, or owner.
    pub subtitle: String,
    /// Cover URL.
    pub art_url: Option<String>,
    /// Tracks in play order.
    pub tracks: Vec<Track>,
}

/// Artist page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistPage {
    /// Artist name.
    pub name: String,
    /// Subscriber line.
    pub subscribers: String,
    /// Header image.
    pub art_url: Option<String>,
    /// Top songs.
    pub songs: Vec<Track>,
    /// Albums and singles shown on the artist page.
    pub albums: Vec<AlbumSummary>,
}

/// Signed-in library.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Library {
    /// Playlists the account can open.
    pub playlists: Vec<PlaylistSummary>,
    /// Liked songs.
    pub liked: Vec<Track>,
}

/// A short prefix of a resolved stream, used by the headless probe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeSample {
    /// Resolver that produced the URL.
    pub resolver: Resolver,
    /// Bytes actually read, at most 256 KiB.
    pub bytes: u64,
    /// Mime type reported for the chosen format.
    pub mime: String,
}

/// Downloaded audio ready for a local decoder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioFile {
    /// Cache path. The container is m4a when a resolver could supply one.
    pub path: std::path::PathBuf,
    /// Resolver that produced the URL.
    pub resolver: Resolver,
}

/// Device-code challenge for the OAuth sign-in flow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OauthChallenge {
    /// Page the user opens to approve the app.
    pub url: String,
    /// Short code shown on that page.
    pub user_code: String,
}

/// Parses a `m:ss` or `h:mm:ss` label.
///
/// Returns [`None`] when the text is not a clock, for example a play count.
#[must_use]
pub fn parse_clock(label: &str) -> Option<Duration> {
    let label = label.trim();
    if label.is_empty() || label.chars().any(|ch| !(ch.is_ascii_digit() || ch == ':')) {
        return None;
    }
    let mut parts = [0_u64; 3];
    let mut count = 0_usize;
    for part in label.split(':') {
        if count == 3 {
            return None;
        }
        parts[count] = part.parse().ok()?;
        count += 1;
    }
    let seconds = match count {
        1 => parts[0],
        2 => parts[0].checked_mul(60)?.checked_add(parts[1])?,
        3 => parts[0]
            .checked_mul(3600)?
            .checked_add(parts[1].checked_mul(60)?)?
            .checked_add(parts[2])?,
        _ => return None,
    };
    Some(Duration::from_secs(seconds))
}

/// Formats a duration as `m:ss` or `h:mm:ss`.
#[must_use]
pub fn format_clock(duration: Duration) -> String {
    let total = duration.as_secs();
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let seconds = total % 60;
    if hours == 0 {
        format!("{minutes}:{seconds:02}")
    } else {
        format!("{hours}:{minutes:02}:{seconds:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::{format_clock, parse_clock};
    use std::time::Duration;

    #[test]
    fn parses_minutes_and_hours() {
        assert_eq!(parse_clock("3:05"), Some(Duration::from_secs(185)));
        assert_eq!(parse_clock("1:02:03"), Some(Duration::from_secs(3723)));
        assert_eq!(parse_clock(" 0:09 "), Some(Duration::from_secs(9)));
    }

    #[test]
    fn rejects_play_counts() {
        assert_eq!(parse_clock("1.2M plays"), None);
        assert_eq!(parse_clock(""), None);
        assert_eq!(parse_clock("3:05:07:01"), None);
    }

    #[test]
    fn formats_without_a_leading_zero_hour() {
        assert_eq!(format_clock(Duration::from_secs(185)), "3:05");
        assert_eq!(format_clock(Duration::from_secs(3723)), "1:02:03");
    }
}
