//! Live calls against music.youtube.com.
//!
//! Run with `LYRA_LIVE=1 cargo test -p ytm --test live -- --ignored --nocapture`.

use ytm::MusicClient;

#[tokio::test]
#[ignore = "calls music.youtube.com and downloads a real audio file"]
async fn search_and_download_audio() {
    if std::env::var("LYRA_LIVE").is_err() {
        eprintln!("set LYRA_LIVE=1 to run this test");
        return;
    }
    let client = MusicClient::guest().await.expect("guest session");
    let page = client
        .search("daft punk get lucky")
        .await
        .expect("search should hit InnerTube");
    assert!(
        !page.songs.is_empty(),
        "expected song hits, got albums={} artists={}",
        page.albums.len(),
        page.artists.len()
    );
    let cache = std::env::temp_dir().join("lyra-live-test");
    let mut last_error = String::new();
    for track in page.songs.iter().take(4) {
        assert!(!track.video_id.is_empty(), "song is missing a video id");
        match client.download_audio(&track.video_id, &cache).await {
            Ok(audio) => {
                let meta = std::fs::metadata(&audio.path).expect("cached file");
                assert!(meta.len() > 16 * 1024, "audio file is implausibly small");
                eprintln!(
                    "live: {} — {} via {} ({} bytes)",
                    track.artist,
                    track.title,
                    audio.resolver,
                    meta.len()
                );
                return;
            }
            Err(error) => {
                last_error = format!("{} ({}): {error}", track.title, track.video_id);
            }
        }
    }
    panic!("audio download failed for the first songs: {last_error}");
}
