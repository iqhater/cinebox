//! Seedpipe HTTP client: ping, torrents, files, stream URLs, prebuffer, resume.

#![forbid(unsafe_code)]

mod auth;
mod client;
mod error;
mod probe;
mod resume;
mod server;
mod stream;
mod torrents;

pub use auth::bearer_auth_header;
pub use error::Error;
pub use probe::ping;
pub use resume::{ResumeEntry, resume_list, resume_set, set_watched};
pub use server::Server;
pub use stream::{PreloadEvent, PreloadTarget, stream_url, wait_preload};
pub use torrents::{
    AddSpec, ListedTorrent, MetaSpec, OpenedFile, OpenedTorrent, RemoteFile, add, files, list, open_magnet, remove,
    set_meta,
};
