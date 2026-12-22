//! `GET /resume` and `PUT /resume` for watch progress.

use std::time::Duration;

use cinebox_core::join_url;
use serde::{Deserialize, Serialize};

use super::client::{check_status, http_client, send_json};
use super::error::Error;
use super::server::Server;

const JSON_TIMEOUT: Duration = Duration::from_secs(10);
const RESUME_LIMIT: usize = 100;

/// One file still in progress (`GET /api/v1/resume`). File index is zero-based.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct ResumeEntry {
    pub info_hash: String,
    pub file_index: u32,
    pub path: Vec<String>,
    pub file_name: String,
    pub resume_offset: u64,
    pub resume_at: i64,
    pub resume_position_ms: Option<u64>,
    pub duration_ms: Option<u64>,
    pub percent: Option<u8>,
}

#[derive(Serialize)]
struct ResumeBody {
    position_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    duration_ms: Option<u64>,
}

fn resume_url(server: &Server, hash: &str, index: u32) -> Result<String, Error> {
    if hash.is_empty() {
        return Err(Error::EmptyHash);
    }

    let base = server.base()?;
    Ok(join_url(&base, &format!("api/v1/torrents/{hash}/files/{index}/resume")))
}

/// `GET /api/v1/resume`: files that stopped part-way and are not watched.
///
/// # Errors
///
/// Empty URL, HTTP failures, or bad JSON.
pub async fn resume_list(server: &Server) -> Result<Vec<ResumeEntry>, Error> {
    let base = server.base()?;
    let url = join_url(&base, "api/v1/resume");
    let client = http_client()?;
    let get = client.get(&url).query(&[("limit", RESUME_LIMIT)]).timeout(JSON_TIMEOUT);
    let request = server.authorize(get);

    send_json(request).await
}

/// `PUT /api/v1/torrents/{ih}/files/{index}/resume`: saves where the player stopped.
/// When `duration_ms` is known, a position near the end clears the mark and marks
/// the file watched on the server.
///
/// # Errors
///
/// Empty URL/hash or HTTP failures (including `409` for a temporary torrent).
pub async fn resume_set(
    server: &Server,
    hash: &str,
    index: u32,
    position_ms: u64,
    duration_ms: Option<u64>,
) -> Result<(), Error> {
    let url = resume_url(server, hash, index)?;
    let client = http_client()?;
    let body = ResumeBody { position_ms, duration_ms: duration_ms.filter(|duration| *duration > 0) };

    let put = client.put(&url).timeout(JSON_TIMEOUT);
    let request = server.authorize(put).json(&body);
    let response = request.send().await.map_err(Error::Request)?;
    check_status(response.status())
}

/// Marks a file watched (`PUT .../watched`) or unwatched (`DELETE .../watched`).
///
/// # Errors
///
/// Empty URL/hash or HTTP failures.
pub async fn set_watched(server: &Server, hash: &str, index: u32, watched: bool) -> Result<(), Error> {
    if hash.is_empty() {
        return Err(Error::EmptyHash);
    }

    let base = server.base()?;
    let url = join_url(&base, &format!("api/v1/torrents/{hash}/files/{index}/watched"));
    let client = http_client()?;

    let response = if watched {
        let put = client.put(&url).timeout(JSON_TIMEOUT);
        server.authorize(put).send().await
    } else {
        let delete = client.delete(&url).timeout(JSON_TIMEOUT);
        server.authorize(delete).send().await
    };

    let response = response.map_err(Error::Request)?;
    check_status(response.status())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_resume_list_fixture() {
        let fixture = r#"[
            {"info_hash":"abc","file_index":0,"path":["Show","S01E01.mkv"],"file_name":"S01E01.mkv",
             "resume_offset":1024,"resume_at":1700000000,"resume_position_ms":512250,"duration_ms":2400000,"percent":21},
            {"info_hash":"abc","file_index":2,"path":["Show","S01E02.mkv"],"resume_position_ms":null}
        ]"#;

        let rows: Vec<ResumeEntry> = serde_json::from_str(fixture).unwrap_or_else(|error| panic!("fixture: {error}"));

        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].file_index, 0);
        assert_eq!(rows[0].path, vec![String::from("Show"), String::from("S01E01.mkv")]);
        assert_eq!(rows[0].resume_position_ms, Some(512_250));
        assert_eq!(rows[1].resume_position_ms, None);
        assert_eq!(rows[1].resume_at, 0);
    }
}
