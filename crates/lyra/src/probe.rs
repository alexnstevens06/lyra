use std::io::{self, Write};
use std::path::PathBuf;

use ytm::MusicClient;

pub(crate) fn query_from_args() -> Option<String> {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some("--probe") {
        return None;
    }
    let query = args.collect::<Vec<_>>().join(" ");
    let query = query.trim().to_owned();
    if query.is_empty() {
        None
    } else {
        Some(query)
    }
}

pub(crate) fn run(query: &str) -> i32 {
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            let _ = writeln!(io::stderr(), "probe: {error}");
            return 1;
        }
    };
    match runtime.block_on(probe(query)) {
        Ok(()) => 0,
        Err(error) => {
            let _ = writeln!(io::stderr(), "probe: {error}");
            1
        }
    }
}

async fn probe(query: &str) -> Result<(), String> {
    let (session, client) = open_client().await?;
    let page = client
        .search(query)
        .await
        .map_err(|error| error.to_string())?;
    if page.songs.is_empty() {
        return Err("search returned no songs".to_owned());
    }
    let mut last = String::new();
    for track in page.songs.iter().take(4) {
        match client.probe_audio(&track.video_id).await {
            Ok(sample) => {
                let mut out = io::stdout().lock();
                writeln!(out, "session={session}").map_err(|error| error.to_string())?;
                writeln!(out, "title={}", track.title).map_err(|error| error.to_string())?;
                writeln!(out, "artist={}", track.artist).map_err(|error| error.to_string())?;
                writeln!(out, "video_id={}", track.video_id).map_err(|error| error.to_string())?;
                writeln!(out, "resolver={}", sample.resolver).map_err(|error| error.to_string())?;
                writeln!(out, "bytes={}", sample.bytes).map_err(|error| error.to_string())?;
                writeln!(out, "mime={}", sample.mime).map_err(|error| error.to_string())?;
                return Ok(());
            }
            Err(error) => {
                last = format!("{} ({}): {error}", track.title, track.video_id);
            }
        }
    }
    Err(last)
}

async fn open_client() -> Result<(String, MusicClient), String> {
    if let Some(cookie) = stored_cookie().await {
        let client = MusicClient::from_cookie(&cookie)
            .await
            .map_err(|error| error.to_string())?;
        return Ok(("cookie".to_owned(), client));
    }
    let client = MusicClient::guest()
        .await
        .map_err(|error| error.to_string())?;
    Ok(("guest".to_owned(), client))
}

async fn stored_cookie() -> Option<String> {
    if let Ok(cookie) = std::env::var("LYRA_COOKIE") {
        let cookie = cookie.trim().to_owned();
        if !cookie.is_empty() {
            return Some(cookie);
        }
    }
    let path = cookie_path()?;
    let cookie = tokio::fs::read_to_string(path).await.ok()?;
    let cookie = cookie.trim().to_owned();
    if cookie.is_empty() {
        None
    } else {
        Some(cookie)
    }
}

fn cookie_path() -> Option<PathBuf> {
    directories::ProjectDirs::from("com", "Lyra", "lyra")
        .map(|dirs| dirs.config_dir().join("cookie.txt"))
}
