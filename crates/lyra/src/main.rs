#![allow(missing_docs, reason = "Lyra is an application binary, not a library")]
#![allow(unreachable_pub, reason = "modules share the binary crate")]

mod app;
mod audio;
mod mpris;
mod probe;
mod theme;

use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::Instant;

use tracing_subscriber::EnvFilter;

static STARTED: OnceLock<Instant> = OnceLock::new();

const HELP: &str = "\
lyra 0.1.0
Native YouTube Music client.

Usage:
  lyra
  lyra --probe <query>
  lyra --help
  lyra --version

  --probe <query>   Search, resolve a stream, and read the first 256 KiB.
                    No window. Uses ~/.config/lyra/cookie.txt or LYRA_COOKIE.
  --help, -h        Show this help
  --version, -V     Show the version

Keys, when a text field is not focused:
  space             play or pause
  /                 focus search
  left, right       seek by 5 seconds
  escape            back
";

fn main() -> iced::Result {
    if let Some(code) = cli() {
        std::process::exit(code);
    }
    let _ = STARTED.set(Instant::now());
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    iced::application(app::Lyra::boot, app::Lyra::update, app::Lyra::view)
        .title(app::Lyra::title)
        .theme(app::Lyra::theme)
        .subscription(app::Lyra::subscription)
        .window_size((1180.0, 760.0))
        .antialiasing(true)
        .font(include_bytes!("../../../assets/fonts/Outfit-Regular.ttf"))
        .font(include_bytes!("../../../assets/fonts/Outfit-Medium.ttf"))
        .font(include_bytes!("../../../assets/fonts/Outfit-SemiBold.ttf"))
        .font(include_bytes!("../../../assets/fonts/Fraunces-Display.ttf"))
        .run()
}

fn cli() -> Option<i32> {
    let flag = std::env::args().nth(1)?;
    let code = match flag.as_str() {
        "--help" | "-h" => {
            let _ = writeln!(std::io::stdout(), "{HELP}");
            0
        }
        "--version" | "-V" => {
            let _ = writeln!(std::io::stdout(), "lyra {}", env!("CARGO_PKG_VERSION"));
            0
        }
        "--probe" => {
            if let Some(query) = probe::query_from_args() {
                probe::run(&query)
            } else {
                let _ = writeln!(std::io::stderr(), "usage: lyra --probe \"search query\"");
                2
            }
        }
        other if other.starts_with('-') => {
            let _ = writeln!(std::io::stderr(), "unknown flag {other}\n\n{HELP}");
            2
        }
        _ => {
            let _ = writeln!(std::io::stderr(), "unexpected argument {flag}\n\n{HELP}");
            2
        }
    };
    Some(code)
}

pub(crate) fn started() -> Option<Instant> {
    STARTED.get().copied()
}

pub(crate) fn log_first_frame() {
    static LOGGED: AtomicBool = AtomicBool::new(false);
    if LOGGED.swap(true, Ordering::Relaxed) {
        return;
    }
    if let Some(started) = started() {
        tracing::info!(elapsed_ms = started.elapsed().as_millis(), "first frame");
    }
}
