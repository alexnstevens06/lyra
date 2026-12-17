# Lyra

A native YouTube Music client for Ubuntu. Search, album art, and playback talk to the same InnerTube API that [music.youtube.com](https://music.youtube.com) uses. The window is [iced](https://iced.rs) 0.14 on wgpu. Audio is decoded with Symphonia and played with rodio. MPRIS (via souvlaki) is how GNOME media keys reach the player.

Lyra is a client. It does not block, skip, or rewrite ads.

The backend lives in the `ytm` crate. Another UI can depend on that crate without taking iced with it.

## What you need

Ubuntu 24.04, Rust 1.88 or newer (iced’s minimum).

Build libraries:

```bash
sudo apt update
sudo apt install -y pkg-config libasound2-dev libssl-dev libxkbcommon-dev \
  libwayland-dev libx11-dev libxcb1-dev libxcursor-dev libxi-dev \
  libvulkan-dev libdbus-1-dev
```

Runtime packages, if you install the `.deb` or run the binary on another machine:

```bash
sudo apt install -y libasound2t64 libssl3 libxkbcommon0 libxkbcommon-x11-0 \
  libwayland-client0 libx11-6 libvulkan1 libdbus-1-3
```

Optional, and worth installing. YouTube changes the script that signs stream URLs. Lyra tries, in order:

1. `rusty_ytdl` (pure Rust)
2. InnerTube `player` responses that already contain a direct `url` (cipher-only formats are skipped; Lyra does not reimplement deciphering)
3. `yt-dlp` on `PATH`, if it is installed

```bash
sudo apt install -y yt-dlp
```

Prefer an AAC/m4a stream. Opus in WebM is accepted only when nothing else is offered, and Symphonia’s Opus support is the fragile one.

## Run

```bash
cargo run --release
```

Type a query and press Enter. Click a song. Play, pause, seek, next, previous, and volume are on the bar at the bottom. Escape goes back. When a text field is not focused, Space plays or pauses, `/` focuses search, and the left and right arrows seek by 5 seconds. The queue and volume are written to `~/.config/lyra/queue.json` and restored on the next launch, paused. The next track is fetched while the current one plays and is queued onto the output near the end, so the changeover does not wait on the network. Media keys still go through MPRIS (`org.mpris.MediaPlayer2.lyra`).

Headless check, no window:

```bash
lyra --help
lyra --probe "daft punk get lucky"
```

That searches, resolves a stream, and reads the first 256 KiB. It prints `resolver=` for the path that worked (`rusty_ytdl`, `innertube`, `yt-dlp`, or `cache` is not used here). If `~/.config/lyra/cookie.txt` or `LYRA_COOKIE` is set, that cookie is sent on the player request and on the media request. The same cookie is attached for normal playback.

Guest search and playback do not need an account. Some networks, including many datacenter addresses, get `LOGIN_REQUIRED` / “Sign in to confirm you’re not a bot” from the player endpoint. A cookie from a normal browser session is the reliable fix there. Search still works without it.

## Sign in

Library, liked songs, and your playlists need a session. Credentials stay in `~/.config/lyra/` with mode `0600`.

**Cookie.** In a browser where you are signed in to music.youtube.com, copy the request `Cookie` header. It has to include `SAPISID`. Paste it on the Library page, or point Lyra at a file that contains that header. A Netscape cookie jar is not parsed; use the raw header string. Playback and `lyra --probe` send that header to the player endpoint and to the media host.

**OAuth.** Lyra does not ship a Google client secret. Create an OAuth client you own and export it before starting the app:

```bash
export LYRA_OAUTH_CLIENT_ID="….apps.googleusercontent.com"
export LYRA_OAUTH_CLIENT_SECRET="…"
```

Library → Start OAuth → approve the device code → Finish sign-in. The refreshable token is `~/.config/lyra/oauth.json`.

OAuth does not produce a browser cookie. Stream resolution only attaches a cookie when you signed in with one, so a private or age-gated upload can 403 under OAuth even though the library listing works.

## Package

From the repo root, after a release build:

```bash
cargo install cargo-deb
cargo deb -p lyra --no-build
```

The package installs `lyra`, `lyra.desktop`, and the hicolor icons. The `.deb` lands in `target/debian/`.

## Measured on this machine

Release binary, wgpu on lavapipe (software Vulkan) under Xvfb. Cold start is the `first frame` tracing line, from process start. RSS is `ps` resident set with the window up and a search on screen, before any audio device was opened.

| | |
| --- | --- |
| Cold start to first frame | 171 ms |
| Later launch, page cache warm | 66 ms |
| RSS at rest | 154 MB (157,500 KB) |

## Screenshots

![Search](docs/screenshots/search.png)

![Now playing](docs/screenshots/now.png)

Headless capture used `xvfb-run` and ImageMagick `import`. `LYRA_QUERY` fills the search box and runs the search on launch. `LYRA_AUTOPLAY=1` plays the first song. `LYRA_NOW=1` opens the now-playing page. Those variables exist so the window can be captured; they are not a remote-control API.

## Layout

- `crates/ytm` — InnerTube metadata (`ytmapi-rs`), stream resolution, and the audio download.
- `crates/lyra` — iced UI, rodio playback, MPRIS.
- Audio cache: `~/.cache/lyra/audio`.

## Choices

- Name and binary: Lyra, `lyra`.
- GPU UI: iced 0.14, default wgpu renderer.
- Metadata: `ytmapi-rs` 0.4. Anonymous guest is the default.
- Playback device opens on the first song, so startup does not need a sound card.
- Queue is in memory for the session. There is no gapless playback and no lyrics.
- Release profile: thin LTO, one codegen unit, symbols stripped.

## Known gaps

- This VM’s address is blocked by YouTube’s player bot check. Search against the live API succeeded, and the window showed real album art. `rusty_ytdl`, the InnerTube player call, and `yt-dlp` 2026.12.12 all returned “Sign in to confirm you’re not a bot” for Get Lucky (`sYJs5fWm2yE` and others). No YouTube audio was decoded. A one-second square wave played through rodio into PulseAudio’s null sink; a recording of that sink had RMS 1838, so the output path is not silent. That was not a YouTube stream.
- Cipher-only formats are not deciphered in-tree. When `rusty_ytdl` and the direct URLs both go stale, install `yt-dlp`.
- Opus/WebM is a fallback, not the preferred path.
- OAuth does not attach a cookie to stream requests.
- The queue is not saved, and there is no playlist search.
