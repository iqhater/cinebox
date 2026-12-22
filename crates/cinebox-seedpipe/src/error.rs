//! Failures talking to Seedpipe. Never includes tokens.

/// HTTP / JSON failures. Display and logs must not contain credentials.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("seedpipe url is empty")]
    EmptyUrl,
    #[error("torrent link is empty")]
    EmptyLink,
    #[error("torrent hash is empty")]
    EmptyHash,
    #[error("torrent file index is invalid")]
    BadIndex,
    #[error("failed to build http client")]
    Client(#[source] reqwest::Error),
    #[error("seedpipe request failed")]
    Request(#[source] reqwest::Error),
    #[error("seedpipe returned HTTP {0}")]
    Http(u16),
    #[error("torrent not found")]
    NotFound,
    #[error("seedpipe returned empty status")]
    EmptyStatus,
    #[error("torrent files did not appear in time")]
    FilesTimeout,
    #[error("preload did not finish in time")]
    PreloadTimeout,
    #[error("seedpipe returned unexpected json")]
    BadJson(#[source] serde_json::Error),
}
