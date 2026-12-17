use std::error::Error as StdError;
use std::fmt::Display;

/// Failure from the `YouTube` Music backend.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// `InnerTube` rejected or could not parse a metadata query.
    #[error("YouTube Music request failed: {0}")]
    Api(#[source] ApiError),
    /// The call needs a signed-in session.
    #[error("sign in to see your library")]
    SignInRequired,
    /// Cookie or OAuth material was missing or rejected.
    #[error("{0}")]
    Auth(String),
    /// Every stream resolver failed.
    #[error("couldn't find a playable audio stream: {0}")]
    NoStream(String),
    /// The bytes at a stream URL were not audio.
    #[error("audio download failed: {0}")]
    Download(String),
    /// A local file could not be read or written.
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

/// Wrapper so [`ytmapi_rs::Error`] can sit in our error type.
///
/// The upstream error is large and not [`Clone`]. Callers that need to show
/// it in a UI should render [`Display`].
#[derive(Debug)]
pub struct ApiError(pub ytmapi_rs::Error);

impl Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        Display::fmt(&self.0, f)
    }
}

impl StdError for ApiError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        Some(&self.0)
    }
}

impl From<ytmapi_rs::Error> for Error {
    fn from(error: ytmapi_rs::Error) -> Self {
        Self::Api(ApiError(error))
    }
}

/// Library result alias.
pub type Result<T> = std::result::Result<T, Error>;
