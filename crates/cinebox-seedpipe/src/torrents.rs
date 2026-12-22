//! Torrent operations: list, add, files, open, metadata and removal.

use std::time::Duration;

use cinebox_core::join_url;
use serde::{Deserialize, Serialize};

use super::client::{check_status, http_client, send_json};
use super::error::Error;
use super::server::Server;

const JSON_TIMEOUT: Duration = Duration::from_secs(20);
const ADD_TIMEOUT: Duration = Duration::from_secs(25);
const ADD_POLL_INTERVAL: Duration = Duration::from_secs(2);
const ADD_POLL_MAX: u32 = 40;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct SummaryRaw {
    info_hash: Option<String>,
    name: Option<String>,
    title: Option<String>,
    original_title: Option<String>,
    poster_url: Option<String>,
    category: Option<String>,
    description_url: Option<String>,
    added_at: Option<i64>,
    size_bytes: Option<u64>,
    magnet_uri: Option<String>,
    file_count: Option<usize>,
    temporary: Option<bool>,
}

/// One torrent in the Seedpipe library (`GET /api/v1/torrents`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedTorrent {
    pub hash: String,

    /// The user's title, else the torrent's own name.
    pub title: String,

    pub original_title: String,

    pub poster: String,

    /// Seedpipe category: `movie`, `series`, `music`, `other` or `none`.
    pub category: String,

    pub description_url: String,

    /// When the torrent was added, unix seconds; `0` when unknown.
    pub timestamp: i64,

    pub size_bytes: u64,

    /// The server's magnet with the torrent's trackers.
    pub magnet: String,

    /// Played without keeping: never stored and removed once idle.
    pub temporary: bool,

    pub file_count: usize,
}

/// Fields for `POST /api/v1/torrents` with a link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddSpec {
    pub link: String,
    pub title: String,
    pub original_title: String,
    pub poster: String,
    /// Seedpipe category: `movie`, `series`, `music`, `other` or `none`.
    pub category: String,
    /// When false the torrent is added as temporary and is not kept on the server.
    pub save_to_db: bool,
}

#[derive(Serialize)]
struct AddBody<'a> {
    link: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    title: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    original_title: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    poster_url: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    category: &'a str,
    temporary: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    wait_seconds: Option<u64>,
}

/// Fields for `PATCH /api/v1/torrents/{ih}`.
///
/// Omitted or empty fields keep their values; Seedpipe accepts title,
/// original title, poster URL and category here.
#[derive(Debug, Clone, Copy)]
pub struct MetaSpec<'a> {
    pub hash: &'a str,
    pub title: &'a str,
    pub original_title: &'a str,
    pub poster: &'a str,
    pub category: &'a str,
}

#[derive(Serialize)]
struct MetaBody<'a> {
    #[serde(skip_serializing_if = "str::is_empty")]
    title: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    original_title: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    poster_url: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    category: &'a str,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct FileRaw {
    index: u32,
    path: Vec<String>,
    bytes: u64,
    stream: String,
    resume_position_ms: Option<u64>,
    resume_finished: Option<bool>,
    resume_in_progress: Option<bool>,
    watched: bool,
}

/// One file as `GET /api/v1/torrents/{ih}/files` returns it. The index is zero-based.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteFile {
    pub index: u32,
    pub path: String,
    pub length: u64,
    pub stream: String,
    pub timecode: f64,
    pub watched: bool,
}

/// One playable file after add, with optional resume timecode.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenedFile {
    pub id: i32,
    pub path: String,
    pub length: u64,
    pub timecode: f64,
}

/// Torrent ready to show as a file/episode list.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenedTorrent {
    pub hash: String,
    pub files: Vec<OpenedFile>,
    pub resume_id: Option<i32>,
}

fn torrents_url(server: &Server) -> Result<String, Error> {
    Ok(join_url(&server.base()?, "api/v1/torrents"))
}

fn torrent_url(server: &Server, hash: &str) -> Result<String, Error> {
    let base = server.base()?;
    Ok(join_url(&base, &format!("api/v1/torrents/{hash}")))
}

/// `GET /api/v1/torrents`: every torrent in the library.
///
/// # Errors
///
/// Empty URL, HTTP failures, or JSON that is not an array of summaries.
pub async fn list(server: &Server) -> Result<Vec<ListedTorrent>, Error> {
    let url = torrents_url(server)?;
    let client = http_client()?;
    let get = client.get(&url).timeout(Duration::from_secs(15));
    let request = server.authorize(get);

    let parsed: Vec<SummaryRaw> = send_json(request).await?;
    Ok(parsed.into_iter().filter_map(listed_from).collect())
}

fn listed_from(row: SummaryRaw) -> Option<ListedTorrent> {
    let hash = row.info_hash.filter(|hash| !hash.is_empty())?;
    let title = row.title.unwrap_or_default().trim().to_owned();
    let name = row.name.unwrap_or_default();

    Some(ListedTorrent {
        hash,
        title: if title.is_empty() { name } else { title },
        original_title: row.original_title.unwrap_or_default(),
        poster: row.poster_url.unwrap_or_default(),
        category: row.category.unwrap_or_default(),
        description_url: row.description_url.unwrap_or_default(),
        timestamp: row.added_at.unwrap_or(0),
        size_bytes: row.size_bytes.unwrap_or(0),
        magnet: row.magnet_uri.unwrap_or_default(),
        temporary: row.temporary.unwrap_or(false),
        file_count: row.file_count.unwrap_or(0),
    })
}

/// `POST /api/v1/torrents` with a link. The server waits for a new magnet's
/// metadata, so the answer is often `503` while it is still resolving.
///
/// # Errors
///
/// Empty URL/link, HTTP failures, or a response without an info hash.
pub async fn add(server: &Server, spec: &AddSpec) -> Result<ListedTorrent, Error> {
    add_with_wait(server, spec, None).await
}

async fn add_with_wait(server: &Server, spec: &AddSpec, wait_seconds: Option<u64>) -> Result<ListedTorrent, Error> {
    if spec.link.trim().is_empty() {
        return Err(Error::EmptyLink);
    }

    let url = torrents_url(server)?;
    let client = http_client()?;
    let body = AddBody {
        link: spec.link.trim(),
        title: spec.title.as_str(),
        original_title: spec.original_title.as_str(),
        poster_url: spec.poster.as_str(),
        category: spec.category.as_str(),
        temporary: !spec.save_to_db,
        wait_seconds,
    };

    let post = client.post(&url).timeout(ADD_TIMEOUT);
    let request = server.authorize(post).json(&body);
    let parsed: SummaryRaw = send_json(request).await?;
    listed_from(parsed).ok_or(Error::EmptyHash)
}

/// `GET /api/v1/torrents/{ih}/files`: all non-padding files, zero-based.
///
/// # Errors
///
/// Empty URL/hash, 404, or HTTP/JSON failures.
pub async fn files(server: &Server, hash: &str) -> Result<Vec<RemoteFile>, Error> {
    if hash.is_empty() {
        return Err(Error::EmptyHash);
    }

    let url = join_url(&torrent_url(server, hash)?, "files");
    let client = http_client()?;
    let get = client.get(&url).timeout(JSON_TIMEOUT);
    let request = server.authorize(get);

    let raw: Vec<FileRaw> = send_json(request).await?;
    Ok(raw.into_iter().map(remote_from).collect())
}

fn remote_from(file: FileRaw) -> RemoteFile {
    let finished = file.watched || file.resume_finished == Some(true) || file.resume_in_progress == Some(false);
    let timecode = if finished { 0.0 } else { file.resume_position_ms.map_or(0.0, millis_to_secs) };

    RemoteFile {
        index: file.index,
        path: file.path.join("/"),
        length: file.bytes,
        stream: file.stream,
        timecode,
        watched: file.watched,
    }
}

#[expect(clippy::cast_precision_loss, reason = "a playback position needs far less than the 52 bits `f64` keeps")]
fn millis_to_secs(ms: u64) -> f64 {
    ms as f64 / 1000.0
}

/// `PATCH /api/v1/torrents/{ih}`: replaces title, original title, poster and category.
///
/// # Errors
///
/// Empty URL/hash or HTTP failures.
pub async fn set_meta(server: &Server, meta: MetaSpec<'_>) -> Result<(), Error> {
    if meta.hash.is_empty() {
        return Err(Error::EmptyHash);
    }

    let url = torrent_url(server, meta.hash)?;
    let client = http_client()?;
    let body = MetaBody {
        title: meta.title,
        original_title: meta.original_title,
        poster_url: meta.poster,
        category: meta.category,
    };

    let patch = client.patch(&url).timeout(JSON_TIMEOUT);
    let request = server.authorize(patch).json(&body);
    let response = request.send().await.map_err(Error::Request)?;
    check_status(response.status())
}

/// `DELETE /api/v1/torrents/{ih}`: removes a torrent or cancels a resolving add.
///
/// # Errors
///
/// Empty URL/hash or HTTP failures.
pub async fn remove(server: &Server, hash: &str) -> Result<(), Error> {
    if hash.is_empty() {
        return Err(Error::EmptyHash);
    }

    let url = torrent_url(server, hash)?;
    let client = http_client()?;
    let delete = client.delete(&url).timeout(JSON_TIMEOUT);
    let request = server.authorize(delete);
    let response = request.send().await.map_err(Error::Request)?;
    check_status(response.status())
}

/// Add a magnet, wait for metadata (retrying while Seedpipe resolves it), and
/// read the file list with the resume positions when `track_timecode` is on.
///
/// # Errors
///
/// Empty URL/link, HTTP failures, or metadata/file timeout.
pub async fn open_magnet(server: &Server, spec: &AddSpec, track_timecode: bool) -> Result<OpenedTorrent, Error> {
    let added = add_with_retry(server, spec).await?;
    let hash = added.hash;
    let files = files(server, &hash).await?;

    Ok(opened_from(hash, files, track_timecode))
}

async fn add_with_retry(server: &Server, spec: &AddSpec) -> Result<ListedTorrent, Error> {
    for attempt in 0..ADD_POLL_MAX {
        let wait_seconds = (attempt > 0).then_some(0);
        match add_with_wait(server, spec, wait_seconds).await {
            Ok(added) => return Ok(added),
            Err(Error::Http(503)) if attempt + 1 < ADD_POLL_MAX => {
                tokio::time::sleep(ADD_POLL_INTERVAL).await;
            }
            Err(Error::Http(503 | 504)) => return Err(Error::FilesTimeout),
            Err(error) => return Err(error),
        }
    }

    Err(Error::FilesTimeout)
}

fn opened_from(hash: String, files: Vec<RemoteFile>, track_timecode: bool) -> OpenedTorrent {
    let files: Vec<OpenedFile> = files
        .into_iter()
        .filter_map(|file| {
            let id = i32::try_from(file.index).ok()?;

            Some(OpenedFile {
                id,
                path: file.path,
                length: file.length,
                timecode: if track_timecode { file.timecode } else { 0.0 },
            })
        })
        .collect();

    let resume_id = files.iter().find(|file| file.timecode > 0.0).map(|file| file.id);

    OpenedTorrent { hash, files, resume_id }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_summary_with_details() {
        let json = r#"[{
            "info_hash":"ab","name":"Dune.2021.1080p","title":"Дюна","original_title":"Dune",
            "poster_url":"https://p/x.jpg","category":"movie","added_at":1700000000,
            "size_bytes":2048,"magnet_uri":"magnet:?xt=urn:btih:ab&dn=Dune","file_count":2
        }]"#;

        let rows: Vec<SummaryRaw> = serde_json::from_str(json).unwrap_or_else(|error| panic!("fixture: {error}"));
        let listed: Vec<ListedTorrent> = rows.into_iter().filter_map(listed_from).collect();

        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].hash, "ab");
        assert_eq!(listed[0].title, "Дюна");
        assert_eq!(listed[0].original_title, "Dune");
        assert_eq!(listed[0].poster, "https://p/x.jpg");
        assert_eq!(listed[0].category, "movie");
        assert_eq!(listed[0].timestamp, 1_700_000_000);
        assert_eq!(listed[0].size_bytes, 2048);
        assert!(!listed[0].temporary);
        assert_eq!(listed[0].file_count, 2);
    }

    #[test]
    fn summary_without_title_uses_the_torrent_name() {
        let row = SummaryRaw {
            info_hash: Some(String::from("ab")),
            name: Some(String::from("Show.S01")),
            ..SummaryRaw::default()
        };

        let listed = listed_from(row);
        assert_eq!(listed.map(|torrent| torrent.title), Some(String::from("Show.S01")));
    }

    #[test]
    fn files_keep_zero_based_indexes_and_resume_timecode() {
        let json = r#"[
            {"index":0,"path":["Show","S01E01.mkv"],"bytes":10,"stream":"/stream/ab/0/S01E01.mkv",
             "resume_position_ms":1500,"resume_in_progress":true,"watched":false},
            {"index":2,"path":["Show","S01E02.mkv"],"bytes":20,"stream":"/stream/ab/2/S01E02.mkv",
             "resume_position_ms":5000,"watched":true}
        ]"#;

        let raw: Vec<FileRaw> = serde_json::from_str(json).unwrap_or_else(|error| panic!("fixture: {error}"));
        let files: Vec<RemoteFile> = raw.into_iter().map(remote_from).collect();

        assert_eq!(files[0].index, 0);
        assert_eq!(files[0].path, "Show/S01E01.mkv");
        assert!((files[0].timecode - 1.5).abs() < f64::EPSILON);
        assert_eq!(files[1].index, 2);
        assert!(files[1].watched);
        assert!(files[1].timecode.abs() < f64::EPSILON);
    }

    #[test]
    fn resume_is_first_started_file() {
        let files = vec![
            RemoteFile {
                index: 0,
                path: String::from("a.mkv"),
                length: 10,
                stream: String::new(),
                timecode: 0.0,
                watched: false,
            },
            RemoteFile {
                index: 1,
                path: String::from("b.mkv"),
                length: 10,
                stream: String::new(),
                timecode: 12.5,
                watched: false,
            },
        ];

        let opened = opened_from(String::from("ab"), files, true);
        assert_eq!(opened.resume_id, Some(1));
        assert!((opened.files[1].timecode - 12.5).abs() < f64::EPSILON);
        assert!(opened_from(String::from("ab"), Vec::new(), true).resume_id.is_none());
    }

    #[test]
    fn positions_are_ignored_when_tracking_is_off() {
        let files = vec![RemoteFile {
            index: 0,
            path: String::from("a.mkv"),
            length: 10,
            stream: String::new(),
            timecode: 42.0,
            watched: false,
        }];

        let opened = opened_from(String::from("ab"), files, false);
        assert_eq!(opened.resume_id, None);
        assert!(opened.files[0].timecode.abs() < f64::EPSILON);
    }
}
