//! Audio URL resolution.
//!
//! `YouTube` rotates the player script that signs stream URLs. This module does
//! not reimplement that decipher step.
//!
//! Order:
//! 1. [`rusty_ytdl`](https://docs.rs/rusty_ytdl), which extracts the current
//!    player transforms in Rust.
//! 2. An `InnerTube` `player` request. Only formats that already include a
//!    direct `url` are used. Cipher-only formats are skipped.
//! 3. If `yt-dlp` is on `PATH`, `yt-dlp -g` with an m4a-preferring format
//!    selector. Install it when the two Rust paths start failing after a
//!    player change: <https://github.com/yt-dlp/yt-dlp>.
//!
//! `AAC` in an m4a container is preferred because the playback pipeline decodes
//! it with `Symphonia`. Opus in `WebM` is kept only when nothing else is offered.

use crate::error::{Error, Result};
use crate::model::{AudioFile, Resolver};
use reqwest::header::{CONTENT_TYPE, COOKIE, ORIGIN, USER_AGENT};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Public `InnerTube` key embedded in the music.youtube.com web client.
const INNERTUBE_KEY: &str = "AIzaSyC9XL3ZjWddXya6X74dJoCTL-WEYFDNX30";
const PLAYER_URL: &str = "https://music.youtube.com/youtubei/v1/player";
pub(crate) const BROWSER_UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

const MAX_BYTES: u64 = 40 * 1024 * 1024;
const MIN_BYTES: u64 = 16 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
struct StreamCandidate {
    url: String,
    mime: String,
    bitrate: u64,
    audio_only: bool,
    user_agent: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum AudioRank {
    Other,
    Webm,
    Aac,
}

/// Downloads the best audio for `video_id` into `cache_dir`.
///
/// A file already in the cache is reused. `cookie` is the raw `Cookie` header
/// from a signed-in browser session, used for uploads and age-gated tracks.
///
/// # Errors
///
/// Returns [`Error::NoStream`] when every resolver fails, or [`Error::Download`]
/// when the URL responds with something that is not an audio file.
pub(crate) async fn download_audio(
    http: &reqwest::Client,
    video_id: &str,
    cookie: Option<&str>,
    cache_dir: &Path,
) -> Result<AudioFile> {
    if let Some(path) = cached(cache_dir, video_id) {
        return Ok(AudioFile {
            path,
            resolver: Resolver::Cache,
        });
    }
    tokio::fs::create_dir_all(cache_dir).await?;

    let visitor = visitor_data(http, cookie).await;
    let mut failures = Vec::new();
    for step in [
        ResolveStep::RustyYtdl,
        ResolveStep::InnerTube,
        ResolveStep::YtDlp,
    ] {
        let resolved = match step {
            ResolveStep::RustyYtdl => resolve_rusty_ytdl(video_id, cookie).await,
            ResolveStep::InnerTube => {
                resolve_innertube(http, video_id, cookie, visitor.as_deref()).await
            }
            ResolveStep::YtDlp => resolve_ytdlp(video_id, cookie).await,
        };
        match resolved {
            Ok(stream) => match fetch_stream(http, &stream, cookie, cache_dir, video_id).await {
                Ok(path) => {
                    tracing::info!(resolver = %stream.resolver, %video_id, "audio ready");
                    return Ok(AudioFile {
                        path,
                        resolver: stream.resolver,
                    });
                }
                Err(error) => failures.push(format!("{}: {error}", stream.resolver)),
            },
            Err(error) => failures.push(error),
        }
    }
    Err(Error::NoStream(failures.join("; ")))
}

#[derive(Clone, Copy)]
enum ResolveStep {
    RustyYtdl,
    InnerTube,
    YtDlp,
}

struct Resolved {
    candidate: StreamCandidate,
    resolver: Resolver,
}

async fn resolve_rusty_ytdl(
    video_id: &str,
    cookie: Option<&str>,
) -> std::result::Result<Resolved, String> {
    use rusty_ytdl::{Video, VideoOptions, VideoQuality, VideoSearchOptions};

    let options = VideoOptions {
        quality: VideoQuality::HighestAudio,
        filter: VideoSearchOptions::Audio,
        request_options: rusty_ytdl::RequestOptions {
            cookies: cookie.map(str::to_owned),
            ..rusty_ytdl::RequestOptions::default()
        },
        ..VideoOptions::default()
    };
    let video = Video::new_with_options(video_id, options).map_err(|error| error.to_string())?;
    let info = tokio::time::timeout(Duration::from_secs(25), video.get_info())
        .await
        .map_err(|_| "rusty_ytdl timed out".to_owned())?
        .map_err(|error| error.to_string())?;
    let candidates = info
        .formats
        .iter()
        .filter(|format| !format.url.is_empty())
        .map(|format| StreamCandidate {
            url: format.url.clone(),
            mime: format!(
                "{}/{}",
                format.mime_type.mime.type_(),
                format.mime_type.mime.subtype()
            ),
            bitrate: format.bitrate,
            audio_only: format.has_audio && !format.has_video,
            user_agent: BROWSER_UA.to_owned(),
        })
        .collect::<Vec<_>>();
    let candidate =
        choose_stream(&candidates).ok_or_else(|| "rusty_ytdl returned no audio url".to_owned())?;
    Ok(Resolved {
        candidate: candidate.clone(),
        resolver: Resolver::RustyYtdl,
    })
}

async fn visitor_data(http: &reqwest::Client, cookie: Option<&str>) -> Option<String> {
    let mut request = http
        .get("https://music.youtube.com/")
        .header(USER_AGENT, BROWSER_UA)
        .timeout(Duration::from_secs(10));
    if let Some(cookie) = cookie.filter(|cookie| !cookie.is_empty()) {
        request = request.header(COOKIE, cookie);
    }
    let response = request.send().await.ok()?;
    let html = response.text().await.ok()?;
    let marker = "\"visitorData\":\"";
    let start = html.find(marker)? + marker.len();
    let end = html.get(start..)?.find('"')? + start;
    Some(html[start..end].to_owned())
}

async fn resolve_innertube(
    http: &reqwest::Client,
    video_id: &str,
    cookie: Option<&str>,
    visitor: Option<&str>,
) -> std::result::Result<Resolved, String> {
    let profiles = [
        ClientProfile {
            name: "ANDROID",
            version: "20.10.38",
            user_agent: "com.google.android.youtube/20.10.38 (Linux; U; Android 14) gzip",
            android_sdk: Some(34),
        },
        ClientProfile {
            name: "IOS",
            version: "20.10.4",
            user_agent:
                "com.google.ios.youtube/20.10.4 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X;)",
            android_sdk: None,
        },
    ];
    let mut notes = Vec::new();
    for profile in profiles {
        match player_streams(http, video_id, cookie, visitor, profile).await {
            Ok(candidates) => {
                if let Some(candidate) = choose_stream(&candidates) {
                    return Ok(Resolved {
                        candidate: candidate.clone(),
                        resolver: Resolver::InnerTube,
                    });
                }
                notes.push(format!("{}: no direct audio url", profile.name));
            }
            Err(error) => notes.push(format!("{}: {error}", profile.name)),
        }
    }
    Err(notes.join("; "))
}

#[derive(Clone, Copy)]
struct ClientProfile {
    name: &'static str,
    version: &'static str,
    user_agent: &'static str,
    android_sdk: Option<i32>,
}

async fn player_streams(
    http: &reqwest::Client,
    video_id: &str,
    cookie: Option<&str>,
    visitor: Option<&str>,
    profile: ClientProfile,
) -> std::result::Result<Vec<StreamCandidate>, String> {
    let mut client = serde_json::json!({
        "clientName": profile.name,
        "clientVersion": profile.version,
        "hl": "en",
        "gl": "US"
    });
    if let Some(sdk) = profile.android_sdk {
        client["androidSdkVersion"] = serde_json::json!(sdk);
    }
    if let Some(visitor) = visitor {
        client["visitorData"] = serde_json::json!(visitor);
    }
    let body = serde_json::json!({
        "videoId": video_id,
        "contentCheckOk": true,
        "racyCheckOk": true,
        "context": { "client": client }
    });
    let url = format!("{PLAYER_URL}?key={INNERTUBE_KEY}&prettyPrint=false");
    let mut request = http
        .post(url)
        .header(USER_AGENT, profile.user_agent)
        .header(ORIGIN, "https://music.youtube.com")
        .header(CONTENT_TYPE, "application/json")
        .body(body.to_string())
        .timeout(Duration::from_secs(15));
    if let Some(cookie) = cookie {
        request = request.header(COOKIE, cookie);
    }
    let response = request.send().await.map_err(|error| error.to_string())?;
    let status = response.status();
    let text = response.text().await.map_err(|error| error.to_string())?;
    if !status.is_success() {
        return Err(format!("player http {status}"));
    }
    streams_from_player_json(&text, profile.user_agent)
}

fn streams_from_player_json(
    body: &str,
    user_agent: &str,
) -> std::result::Result<Vec<StreamCandidate>, String> {
    let player: PlayerResponse = serde_json::from_str(body).map_err(|error| error.to_string())?;
    if let Some(status) = player.playability_status {
        let name = status.status.unwrap_or_default();
        if !name.is_empty() && name != "OK" {
            let reason = status.reason.unwrap_or_default();
            return Err(format!("{name} {reason}").trim().to_owned());
        }
    }
    let Some(streaming) = player.streaming_data else {
        return Err("player response has no streaming data".to_owned());
    };
    let mut formats = streaming.formats;
    formats.extend(streaming.adaptive_formats);
    Ok(formats
        .into_iter()
        .filter_map(|format| {
            let url = format.url.filter(|url| !url.is_empty())?;
            let mime = format.mime_type.unwrap_or_default();
            let audio_only =
                mime.starts_with("audio/") || format.width.is_none() && mime.contains("audio");
            Some(StreamCandidate {
                url,
                mime,
                bitrate: format.bitrate.unwrap_or(0),
                audio_only,
                user_agent: user_agent.to_owned(),
            })
        })
        .collect())
}

#[derive(Debug, Deserialize)]
struct PlayerResponse {
    #[serde(default, rename = "streamingData")]
    streaming_data: Option<StreamingData>,
    #[serde(default, rename = "playabilityStatus")]
    playability_status: Option<Playability>,
}

#[derive(Debug, Deserialize)]
struct StreamingData {
    #[serde(default)]
    formats: Vec<RawFormat>,
    #[serde(default, rename = "adaptiveFormats")]
    adaptive_formats: Vec<RawFormat>,
}

#[derive(Debug, Deserialize)]
struct RawFormat {
    url: Option<String>,
    #[serde(rename = "mimeType")]
    mime_type: Option<String>,
    bitrate: Option<u64>,
    width: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct Playability {
    status: Option<String>,
    reason: Option<String>,
}

async fn resolve_ytdlp(
    video_id: &str,
    cookie: Option<&str>,
) -> std::result::Result<Resolved, String> {
    let mut command = tokio::process::Command::new("yt-dlp");
    command
        .arg("-f")
        .arg("ba[ext=m4a]/ba[acodec^=mp4a]/bestaudio[ext=m4a]/bestaudio")
        .arg("-g")
        .arg("--no-warnings")
        .arg("--no-playlist")
        .arg(format!("https://music.youtube.com/watch?v={video_id}"));
    if let Some(cookie) = cookie.filter(|cookie| !cookie.is_empty()) {
        command.arg("--add-header").arg(format!("Cookie: {cookie}"));
    }
    let output = command.output().await.map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            "yt-dlp is not installed".to_owned()
        } else {
            error.to_string()
        }
    })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stderr = redact(&stderr, cookie);
        let stderr = clip(&stderr, 280);
        return Err(format!("yt-dlp exited {}: {stderr}", output.status));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let url = stdout
        .lines()
        .find(|line| line.starts_with("http"))
        .ok_or_else(|| "yt-dlp printed no stream url".to_owned())?;
    Ok(Resolved {
        candidate: StreamCandidate {
            url: url.to_owned(),
            mime: "audio/mp4".to_owned(),
            bitrate: u64::MAX,
            audio_only: true,
            user_agent: BROWSER_UA.to_owned(),
        },
        resolver: Resolver::YtDlp,
    })
}

fn choose_stream(candidates: &[StreamCandidate]) -> Option<&StreamCandidate> {
    candidates
        .iter()
        .filter(|candidate| candidate.audio_only && !candidate.url.is_empty())
        .max_by_key(|candidate| (rank(&candidate.mime), candidate.bitrate))
}

fn rank(mime: &str) -> AudioRank {
    let mime = mime.to_ascii_lowercase();
    if mime.contains("audio/mp4") || mime.contains("audio/m4a") || mime.contains("mp4a") {
        AudioRank::Aac
    } else if mime.contains("audio/webm") || mime.contains("opus") {
        AudioRank::Webm
    } else {
        AudioRank::Other
    }
}

const PROBE_BYTES: usize = 256 * 1024;

pub(crate) struct ProbePrefix {
    pub(crate) resolver: Resolver,
    pub(crate) bytes: u64,
    pub(crate) mime: String,
}

pub(crate) async fn probe_prefix(
    http: &reqwest::Client,
    video_id: &str,
    cookie: Option<&str>,
) -> Result<ProbePrefix> {
    let visitor = visitor_data(http, cookie).await;
    let mut failures = Vec::new();
    for step in [
        ResolveStep::RustyYtdl,
        ResolveStep::InnerTube,
        ResolveStep::YtDlp,
    ] {
        let resolved = match step {
            ResolveStep::RustyYtdl => resolve_rusty_ytdl(video_id, cookie).await,
            ResolveStep::InnerTube => {
                resolve_innertube(http, video_id, cookie, visitor.as_deref()).await
            }
            ResolveStep::YtDlp => resolve_ytdlp(video_id, cookie).await,
        };
        match resolved {
            Ok(stream) => match read_prefix(http, &stream, cookie).await {
                Ok(bytes) => {
                    return Ok(ProbePrefix {
                        resolver: stream.resolver,
                        bytes,
                        mime: stream.candidate.mime,
                    });
                }
                Err(error) => failures.push(format!("{}: {error}", stream.resolver)),
            },
            Err(error) => failures.push(error),
        }
    }
    Err(Error::NoStream(failures.join("; ")))
}

async fn send_stream(
    http: &reqwest::Client,
    stream: &Resolved,
    cookie: Option<&str>,
    range: Option<&str>,
) -> std::result::Result<reqwest::Response, String> {
    let mut request = http
        .get(&stream.candidate.url)
        .header(USER_AGENT, &stream.candidate.user_agent)
        .header(ORIGIN, "https://music.youtube.com")
        .header(reqwest::header::REFERER, "https://music.youtube.com/")
        .timeout(Duration::from_secs(60));
    if let Some(range) = range {
        request = request.header(reqwest::header::RANGE, range);
    }
    if let Some(cookie) = cookie.filter(|cookie| !cookie.is_empty()) {
        request = request.header(COOKIE, cookie);
    }
    request.send().await.map_err(|error| error.to_string())
}

async fn read_prefix(
    http: &reqwest::Client,
    stream: &Resolved,
    cookie: Option<&str>,
) -> std::result::Result<u64, String> {
    let end = PROBE_BYTES.saturating_sub(1);
    let mut response = send_stream(http, stream, cookie, Some(&format!("bytes=0-{end}"))).await?;
    let status = response.status();
    if status != reqwest::StatusCode::PARTIAL_CONTENT && !status.is_success() {
        return Err(format!("stream http {status}"));
    }
    let mut body = Vec::new();
    while body.len() < PROBE_BYTES {
        let Some(chunk) = response.chunk().await.map_err(|error| error.to_string())? else {
            break;
        };
        let room = PROBE_BYTES - body.len();
        if chunk.len() > room {
            body.extend_from_slice(&chunk[..room]);
            break;
        }
        body.extend_from_slice(&chunk);
    }
    if body.len() < 4 || !looks_like_audio(&body) {
        return Err("response was not an audio file".to_owned());
    }
    u64::try_from(body.len()).map_err(|error| error.to_string())
}

async fn fetch_stream(
    http: &reqwest::Client,
    stream: &Resolved,
    cookie: Option<&str>,
    cache_dir: &Path,
    video_id: &str,
) -> Result<PathBuf> {
    let response = send_stream(http, stream, cookie, None)
        .await
        .map_err(Error::Download)?;
    if !response.status().is_success() {
        return Err(Error::Download(format!(
            "stream http {}",
            response.status()
        )));
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|error| Error::Download(error.to_string()))?;
    let len = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    if !(MIN_BYTES..=MAX_BYTES).contains(&len) {
        return Err(Error::Download(format!(
            "unexpected audio size {len} bytes"
        )));
    }
    if !looks_like_audio(&bytes) {
        return Err(Error::Download("response was not an audio file".to_owned()));
    }
    let ext = sniff_extension(&bytes, &stream.candidate.mime);
    let path = cache_dir.join(format!("{video_id}.{ext}"));
    let partial = cache_dir.join(format!("{video_id}.{ext}.part"));
    tokio::fs::write(&partial, &bytes).await?;
    tokio::fs::rename(&partial, &path).await?;
    Ok(path)
}

fn cached(cache_dir: &Path, video_id: &str) -> Option<PathBuf> {
    use std::io::Read;
    for ext in ["m4a", "mp4", "mp3", "webm"] {
        let path = cache_dir.join(format!("{video_id}.{ext}"));
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if meta.len() < MIN_BYTES {
            continue;
        }
        let Ok(file) = std::fs::File::open(&path) else {
            continue;
        };
        let mut header = [0_u8; 16];
        if file.take(16).read(&mut header).ok() == Some(16) && looks_like_audio(&header) {
            return Some(path);
        }
    }
    None
}

fn looks_like_audio(bytes: &[u8]) -> bool {
    if bytes.len() < 4 {
        return false;
    }
    if bytes.starts_with(b"<") || bytes.starts_with(b"{") || bytes.starts_with(b"<!D") {
        return false;
    }
    true
}

fn sniff_extension(bytes: &[u8], mime: &str) -> &'static str {
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        return "m4a";
    }
    if bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        return "webm";
    }
    if bytes.starts_with(b"ID3") {
        return "mp3";
    }
    extension_for(mime)
}

fn extension_for(mime: &str) -> &'static str {
    let mime = mime.to_ascii_lowercase();
    if mime.contains("webm") || mime.contains("opus") {
        "webm"
    } else if mime.contains("mpeg") || mime.contains("mp3") {
        "mp3"
    } else {
        "m4a"
    }
}

fn redact(text: &str, cookie: Option<&str>) -> String {
    match cookie {
        Some(cookie) if !cookie.is_empty() => text.replace(cookie, "[cookie]"),
        _ => text.to_owned(),
    }
}

fn clip(text: &str, max: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let end = text
        .char_indices()
        .nth(max)
        .map_or(text.len(), |(index, _)| index);
    format!("{}…", &text[..end])
}

#[cfg(test)]
mod tests {
    use super::{choose_stream, looks_like_audio, streams_from_player_json, StreamCandidate};

    fn candidate(mime: &str, bitrate: u64) -> StreamCandidate {
        StreamCandidate {
            url: format!("https://example.test/{mime}"),
            mime: mime.to_owned(),
            bitrate,
            audio_only: true,
            user_agent: "test".to_owned(),
        }
    }

    #[test]
    fn prefers_aac_over_a_higher_bitrate_webm() {
        let streams = [
            candidate("audio/webm; codecs=\"opus\"", 160_000),
            candidate("audio/mp4; codecs=\"mp4a.40.2\"", 128_000),
        ];
        let chosen = choose_stream(&streams).expect("a candidate");
        assert!(chosen.mime.contains("mp4"));
    }

    #[test]
    fn skips_video_formats() {
        let mut video = candidate("video/mp4", 4_000_000);
        video.audio_only = false;
        assert!(choose_stream(&[video]).is_none());
    }

    #[test]
    fn parses_direct_player_urls_and_skips_cipher_only_formats() {
        let body = r#"{
            "playabilityStatus": {"status": "OK"},
            "streamingData": {
                "formats": [],
                "adaptiveFormats": [
                    {"mimeType": "audio/webm; codecs=\"opus\"", "bitrate": 1000, "signatureCipher": "s=abc"},
                    {"mimeType": "audio/mp4; codecs=\"mp4a.40.2\"", "bitrate": 128000, "url": "https://example.test/audio.m4a"}
                ]
            }
        }"#;
        let streams = streams_from_player_json(body, "ua").expect("parse");
        assert_eq!(streams.len(), 1);
        assert_eq!(streams[0].url, "https://example.test/audio.m4a");
    }

    #[test]
    fn rejects_html_error_pages() {
        assert!(!looks_like_audio(b"<html>denied</html>"));
        assert!(looks_like_audio(b"\0\0\0\x1cftypisom"));
    }
}
