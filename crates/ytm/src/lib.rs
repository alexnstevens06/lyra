//! `YouTube` Music backend used by native clients.
//!
//! Metadata goes through [`ytmapi_rs`], which speaks the `InnerTube` API that
//! music.youtube.com uses. Audio URLs are a separate problem: the player
//! script that signs them changes often. [`MusicClient::download_audio`]
//! tries `rusty_ytdl`, then direct `InnerTube` URLs, then `yt-dlp` if it is
//! installed. The `UI` crate depends only on this one.
//!
//! This is a client. It does not block, skip, or rewrite ads.

#![warn(missing_docs)]

mod error;
mod model;
mod session;
mod stream;

pub use error::{Error, Result};
pub use model::{
    format_clock, parse_clock, AlbumSummary, ArtistPage, ArtistSummary, AudioFile, Collection,
    Library, OauthChallenge, PlaylistSummary, ProbeSample, SearchPage, SessionKind, Track,
};
pub use session::MusicClient;
