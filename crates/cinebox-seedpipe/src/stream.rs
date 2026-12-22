//! Stream URL builder and prebuffer wait.

use std::time::Duration;

use cinebox_core::{join_url, normalize_base_url};
use serde::{Deserialize, Serialize};

use super::client::{http_client, send_json};
use super::error::Error;
use super::server::Server;

const PREBUFFER_START_TIMEOUT: Duration = Duration::from_secs(25);
const PREBUFFER_POLL_TIMEOUT: Duration = Duration::from_secs(10);
const PREBUFFER_POLL_INTERVAL: Duration = Duration::from_secs(1);
const PREBUFFER_POLL_MAX: u32 = 90;
const PREBUFFER_START_RETRIES: u32 = 5;
const PREBUFFER_START_GRACE: Duration = Duration::from_secs(1);
const CANCEL_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct Prebuffer {
    ready_bytes: u64,
    target_bytes: u64,
    percent: u8,
    ready: bool,
}

#[derive(Serialize)]
struct PrebufferBody {
    #[serde(skip_serializing_if = "Option::is_none")]
    start_bytes: Option<u64>,
    seconds: &'static str,
}

/// Progress while a preload wait is running.
#[derive(Clone, Copy, Debug)]
pub enum PreloadEvent {
    Progress { preloaded_bytes: i64, preload_size: i64, percent: f64 },
}

/// File a preload wait targets: `/api/v1/torrents/{hash}/files/{index}/prebuffer`.
#[derive(Clone, Copy, Debug)]
pub struct PreloadTarget<'a> {
    pub hash: &'a str,
    pub index: u32,
    /// Where playback resumes, in file-relative bytes; `0` for the start.
    pub start_bytes: u64,
}

/// Percent-encode a path segment like JS `encodeURIComponent`.
fn encode_component(raw: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";

    let mut out = String::new();
    for &byte in raw.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(byte));
            }
            _ => {
                out.push('%');
                out.push(char::from(HEX[usize::from(byte >> 4)]));
                out.push(char::from(HEX[usize::from(byte & 0x0F)]));
            }
        }
    }

    out
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().filter(|name| !name.is_empty()).unwrap_or(path)
}

/// `GET /stream/{hash}/{index}/{fname}`.
///
/// # Errors
///
/// Empty base URL or hash.
pub fn stream_url(base_url: &str, file_path: &str, hash: &str, index: u32) -> Result<String, Error> {
    let base = normalize_base_url(base_url).map_err(|_| Error::EmptyUrl)?;
    if hash.is_empty() {
        return Err(Error::EmptyHash);
    }
    let name = encode_component(file_name(file_path));
    Ok(format!("{base}/stream/{hash}/{index}/{name}"))
}

fn prebuffer_url(server: &Server, hash: &str, index: u32) -> Result<String, Error> {
    if hash.is_empty() {
        return Err(Error::EmptyHash);
    }

    let base = server.base()?;
    Ok(join_url(&base, &format!("api/v1/torrents/{hash}/files/{index}/prebuffer")))
}

async fn start_prebuffer(server: &Server, hash: &str, index: u32, start_bytes: u64) -> Result<Prebuffer, Error> {
    let url = prebuffer_url(server, hash, index)?;
    let client = http_client()?;
    let body = PrebufferBody { start_bytes: (start_bytes > 0).then_some(start_bytes), seconds: "auto" };

    let post = client.post(&url).timeout(PREBUFFER_START_TIMEOUT).json(&body);
    let request = server.authorize(post);
    send_json(request).await
}

async fn poll_prebuffer(server: &Server, hash: &str, index: u32) -> Result<Prebuffer, Error> {
    let url = prebuffer_url(server, hash, index)?;
    let client = http_client()?;
    let get = client.get(&url).timeout(PREBUFFER_POLL_TIMEOUT);
    let request = server.authorize(get);
    send_json(request).await
}

async fn cancel_prebuffer(server: &Server, hash: &str, index: u32) {
    let Ok(url) = prebuffer_url(server, hash, index) else { return };
    let Ok(client) = http_client() else { return };
    let delete = client.delete(&url).timeout(CANCEL_TIMEOUT);
    let response = server.authorize(delete).send().await;
    drop(response);
}

/// `POST .../prebuffer` (starts warming), then poll `GET .../prebuffer` until
/// `ready`. The server sizes the buffer itself (`seconds: "auto"`); `start_bytes`
/// moves the window to a mid-file resume position.
///
/// `on_event` receives a [`PreloadEvent::Progress`] for every poll iteration.
///
/// # Errors
///
/// Empty URL/hash, HTTP failures, or timeout.
pub async fn wait_preload(
    server: &Server,
    target: PreloadTarget<'_>,
    mut on_event: impl FnMut(PreloadEvent) + Send,
) -> Result<(), Error> {
    let Some(mut status) = start_with_retries(server, target).await? else {
        return Err(Error::PreloadTimeout);
    };

    for attempt in 0..PREBUFFER_POLL_MAX {
        emit(&status, &mut on_event);
        if status.ready {
            return Ok(());
        }

        let last = attempt + 1 == PREBUFFER_POLL_MAX;
        if last {
            cancel_prebuffer(server, target.hash, target.index).await;
            return Err(Error::PreloadTimeout);
        }

        tokio::time::sleep(PREBUFFER_POLL_INTERVAL).await;
        match poll_prebuffer(server, target.hash, target.index).await {
            Ok(next) => status = next,
            Err(Error::NotFound) => return Err(Error::PreloadTimeout),
            Err(error) => {
                cancel_prebuffer(server, target.hash, target.index).await;
                return Err(error);
            }
        }
    }

    Err(Error::PreloadTimeout)
}

async fn start_with_retries(server: &Server, target: PreloadTarget<'_>) -> Result<Option<Prebuffer>, Error> {
    for attempt in 0..PREBUFFER_START_RETRIES {
        match start_prebuffer(server, target.hash, target.index, target.start_bytes).await {
            Ok(status) => return Ok(Some(status)),
            Err(Error::Http(503)) if attempt + 1 < PREBUFFER_START_RETRIES => {
                tokio::time::sleep(PREBUFFER_START_GRACE).await;
            }
            Err(Error::Http(503)) => return Ok(None),
            Err(error) => return Err(error),
        }
    }

    Ok(None)
}

fn emit(status: &Prebuffer, on_event: &mut (impl FnMut(PreloadEvent) + Send)) {
    let preloaded_bytes = i64::try_from(status.ready_bytes).unwrap_or(i64::MAX);
    let preload_size = i64::try_from(status.target_bytes).unwrap_or(i64::MAX);
    let percent = f64::from(status.percent.min(100));

    on_event(PreloadEvent::Progress { preloaded_bytes, preload_size, percent });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_encodes_spaces_and_basename() {
        let url = stream_url("http://127.0.0.1:7373/", r"Season 1\S01E01 Title.mkv", "abc", 2);

        let url = match url {
            Ok(url) => url,
            Err(error) => panic!("{error}"),
        };

        assert_eq!(url, "http://127.0.0.1:7373/stream/abc/2/S01E01%20Title.mkv");
    }

    #[test]
    fn empty_base_or_hash_is_an_error() {
        assert!(matches!(stream_url("", "a.mkv", "abc", 0), Err(Error::EmptyUrl)));
        assert!(matches!(stream_url("http://127.0.0.1:7373", "a.mkv", "", 0), Err(Error::EmptyHash)));
    }

    #[test]
    fn prebuffer_progress_is_reported_in_the_shared_shape() {
        let status = Prebuffer { ready_bytes: 50, target_bytes: 100, percent: 50, ready: false };
        let mut events = Vec::new();
        let mut on_event = |event| events.push(event);

        emit(&status, &mut on_event);

        let [PreloadEvent::Progress { preloaded_bytes, preload_size, percent }] = events.as_slice() else {
            panic!("one progress event");
        };
        assert_eq!((*preloaded_bytes, *preload_size), (50, 100));
        assert!((*percent - 50.0).abs() < f64::EPSILON);
    }
}
