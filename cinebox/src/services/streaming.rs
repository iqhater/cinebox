//! Torrent streaming backend facade: TorrServer or Seedpipe.

use std::time::Duration;

use cinebox_core::{MediaDetails, Settings, StreamBackend};

/// A configured streaming server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Server {
    TorrServer(cinebox_torrserver::Server),
    Seedpipe(cinebox_seedpipe::Server),
}

impl Server {
    /// The server selected in the settings.
    pub(crate) fn from_settings(settings: &Settings) -> Self {
        match settings.streaming {
            StreamBackend::TorrServer => {
                let torrserver = &settings.torrserver;
                Self::TorrServer(cinebox_torrserver::Server {
                    url: torrserver.url.clone(),
                    username: torrserver.username.clone(),
                    password: torrserver.password.expose().to_owned(),
                })
            }
            StreamBackend::Seedpipe => Self::Seedpipe(cinebox_seedpipe::Server {
                url: settings.seedpipe.url.clone(),
                token: settings.seedpipe.token.expose().to_owned(),
            }),
        }
    }

    /// Whether the active backend has an address.
    #[must_use]
    pub(crate) fn configured(settings: &Settings) -> bool {
        match settings.streaming {
            StreamBackend::TorrServer => !settings.torrserver.url.trim().is_empty(),
            StreamBackend::Seedpipe => !settings.seedpipe.url.trim().is_empty(),
        }
    }

    /// Identity of the server for the local sync tables; includes the backend,
    /// so 1-based TorrServer file ids cannot collide with 0-based Seedpipe indexes.
    #[must_use]
    pub(crate) fn key(&self) -> String {
        match self {
            Self::TorrServer(server) => format!("torrserver|{}", server.url),
            Self::Seedpipe(server) => format!("seedpipe|{}", server.url),
        }
    }

    /// The backend name shown in the interface.
    #[must_use]
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Self::TorrServer(_) => "TorrServer",
            Self::Seedpipe(_) => "Seedpipe",
        }
    }
}

/// Whether to wait for the server's preload before starting the player.
#[must_use]
pub(crate) fn wait_preload_enabled(settings: &Settings) -> bool {
    match settings.streaming {
        StreamBackend::TorrServer => settings.torrserver.wait_preload,
        StreamBackend::Seedpipe => settings.seedpipe.wait_preload,
    }
}

/// Whether a newly added torrent should stay on the server.
///
/// Seedpipe keeps no resume marks for temporary torrents, so tracking positions there
/// requires keeping the torrent even if the toggle was stored off.
#[must_use]
pub(crate) fn save_to_db(settings: &Settings) -> bool {
    match settings.streaming {
        StreamBackend::TorrServer => settings.torrserver.save_to_db,
        StreamBackend::Seedpipe => settings.seedpipe.tracks_position(),
    }
}

/// Whether playback positions are read from and written to the active server.
#[must_use]
pub(crate) fn tracks_position(settings: &Settings) -> bool {
    match settings.streaming {
        StreamBackend::TorrServer => settings.torrserver.is_tracking_position(),
        StreamBackend::Seedpipe => settings.seedpipe.tracks_position(),
    }
}

/// Whether torrents and positions other clients left on the active server are taken in.
#[must_use]
pub(crate) fn sync_history(settings: &Settings) -> bool {
    match settings.streaming {
        StreamBackend::TorrServer => settings.torrserver.sync_history,
        StreamBackend::Seedpipe => settings.seedpipe.sync_history,
    }
}

/// Failures of a streaming operation.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    #[error(transparent)]
    TorrServer(#[from] cinebox_torrserver::Error),
    #[error(transparent)]
    Seedpipe(#[from] cinebox_seedpipe::Error),
    #[error("this streaming server does not support the operation")]
    Unsupported,
}

/// One file inside a server torrent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FileStat {
    pub id: i32,
    pub path: String,
    pub length: i64,
}

impl From<cinebox_torrserver::FileStat> for FileStat {
    fn from(file: cinebox_torrserver::FileStat) -> Self {
        Self { id: file.id, path: file.path, length: file.length }
    }
}

/// One torrent already on the selected server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ListedTorrent {
    pub hash: String,
    pub title: String,
    pub original_title: String,
    pub poster: String,
    /// TorrServer-compatible category: `movie`, `tv`, `music` or `other`.
    pub category: String,
    /// Lampa card JSON on TorrServer; empty on Seedpipe.
    pub data: String,
    pub timestamp: i64,
    pub size_bytes: u64,
    /// The server's magnet when it has one; empty otherwise.
    pub magnet: String,
    /// Played without keeping on Seedpipe; never stored and removed once idle.
    pub temporary: bool,
    pub file_stats: Vec<FileStat>,
}

impl From<cinebox_torrserver::ListedTorrent> for ListedTorrent {
    fn from(torrent: cinebox_torrserver::ListedTorrent) -> Self {
        let file_stats = torrent.file_stats.into_iter().map(FileStat::from).collect();

        Self {
            hash: torrent.hash,
            title: torrent.title,
            original_title: String::new(),
            poster: torrent.poster,
            category: torrent.category,
            data: torrent.data,
            timestamp: torrent.timestamp,
            size_bytes: torrent.size_bytes,
            magnet: String::new(),
            temporary: false,
            file_stats,
        }
    }
}

impl From<cinebox_seedpipe::ListedTorrent> for ListedTorrent {
    fn from(torrent: cinebox_seedpipe::ListedTorrent) -> Self {
        Self {
            hash: torrent.hash,
            title: torrent.title,
            original_title: torrent.original_title,
            poster: torrent.poster,
            category: app_category(&torrent.category).to_owned(),
            data: String::new(),
            timestamp: torrent.timestamp,
            size_bytes: torrent.size_bytes,
            magnet: torrent.magnet,
            temporary: torrent.temporary,
            file_stats: Vec::new(),
        }
    }
}

/// Fields for adding a torrent to the selected server.
#[derive(Debug, Clone)]
pub(crate) struct AddSpec {
    pub link: String,
    pub title: String,
    pub original_title: String,
    pub poster: String,
    /// App category: `tv` or `movie`.
    pub category: String,
    /// Lampa card JSON for TorrServer; empty when there are no details.
    pub data: String,
    pub save_to_db: bool,
}

impl AddSpec {
    #[must_use]
    pub(crate) fn new(link: String, title: String, poster: String, category: &str, save_to_db: bool) -> Self {
        Self {
            link,
            title,
            original_title: String::new(),
            poster,
            category: category.to_owned(),
            data: String::new(),
            save_to_db,
        }
    }

    #[must_use]
    pub(crate) fn with_details(mut self, details: Option<&MediaDetails>) -> Self {
        let Some(details) = details else { return self };

        let card = cinebox_torrserver::TorrCard::from_details(details, &self.poster);
        self.data = cinebox_torrserver::encode_data(&card);
        self.original_title = card.original_title;
        self
    }
}

/// One playable file after add, with optional resume timecode.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct OpenedFile {
    pub id: i32,
    pub path: String,
    pub length: u64,
    pub timecode: f64,
}

impl From<cinebox_torrserver::OpenedFile> for OpenedFile {
    fn from(file: cinebox_torrserver::OpenedFile) -> Self {
        Self { id: file.id, path: file.path, length: file.length, timecode: file.timecode }
    }
}

impl From<cinebox_seedpipe::OpenedFile> for OpenedFile {
    fn from(file: cinebox_seedpipe::OpenedFile) -> Self {
        Self { id: file.id, path: file.path, length: file.length, timecode: file.timecode }
    }
}

/// Torrent ready to show as a file/episode list.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct OpenedTorrent {
    pub hash: String,
    pub files: Vec<OpenedFile>,
    pub resume_id: Option<i32>,
}

impl From<cinebox_torrserver::OpenedTorrent> for OpenedTorrent {
    fn from(opened: cinebox_torrserver::OpenedTorrent) -> Self {
        Self {
            hash: opened.hash,
            files: opened.files.into_iter().map(OpenedFile::from).collect(),
            resume_id: opened.resume_id,
        }
    }
}

/// One watch position from the server.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Viewed {
    pub hash: String,
    pub file_index: i32,
    pub timecode: f64,
    /// File path when the server gives one with the position (Seedpipe resume list).
    pub path: Option<String>,
}

impl From<cinebox_torrserver::Viewed> for Viewed {
    fn from(viewed: cinebox_torrserver::Viewed) -> Self {
        Self { hash: viewed.hash, file_index: viewed.file_index, timecode: viewed.timecode, path: None }
    }
}

/// Fields for updating a server torrent's metadata.
#[derive(Debug, Clone, Copy)]
pub(crate) struct MetaSpec<'a> {
    pub hash: &'a str,
    pub title: &'a str,
    pub original_title: &'a str,
    pub poster: &'a str,
    pub category: &'a str,
    pub data: &'a str,
}

/// Progress while a preload wait is running.
#[derive(Clone, Copy, Debug)]
pub(crate) enum PreloadEvent {
    Progress {
        #[expect(dead_code, reason = "the app plots only the percent")]
        preloaded_bytes: i64,
        #[expect(dead_code, reason = "the app plots only the percent")]
        preload_size: i64,
        percent: f64,
    },
}

impl From<cinebox_torrserver::PreloadEvent> for PreloadEvent {
    fn from(event: cinebox_torrserver::PreloadEvent) -> Self {
        let cinebox_torrserver::PreloadEvent::Progress { preloaded_bytes, preload_size, percent } = event;
        Self::Progress { preloaded_bytes, preload_size, percent }
    }
}

impl From<cinebox_seedpipe::PreloadEvent> for PreloadEvent {
    fn from(event: cinebox_seedpipe::PreloadEvent) -> Self {
        let cinebox_seedpipe::PreloadEvent::Progress { preloaded_bytes, preload_size, percent } = event;
        Self::Progress { preloaded_bytes, preload_size, percent }
    }
}

/// File a preload wait targets.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PreloadTarget<'a> {
    pub file_path: &'a str,
    pub hash: &'a str,
    pub index: i32,
}

/// Where the player reads a stream and which headers to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StreamLink {
    pub url: String,
    pub headers: Vec<String>,
}

/// Progress while a speed test is running.
#[derive(Clone, Copy, Debug)]
pub(crate) enum SpeedEvent {
    Testing,
    Sample {
        mbps: f64,
        #[expect(dead_code, reason = "the dial plots only the speed")]
        elapsed: Duration,
        #[expect(dead_code, reason = "the dial plots only the speed")]
        bytes: u64,
    },
}

impl From<cinebox_torrserver::SpeedEvent> for SpeedEvent {
    fn from(event: cinebox_torrserver::SpeedEvent) -> Self {
        match event {
            cinebox_torrserver::SpeedEvent::Testing => Self::Testing,
            cinebox_torrserver::SpeedEvent::Sample { mbps, elapsed, bytes } => Self::Sample { mbps, elapsed, bytes },
        }
    }
}

/// TorrServer categories use `tv`, Seedpipe uses `series`; the app uses `tv`.
fn app_category(category: &str) -> &str {
    match category {
        "series" => "tv",
        "none" => "",
        other => other,
    }
}

fn server_category(category: &str) -> &str {
    if category == "tv" { "series" } else { category }
}

/// Lists torrents on the selected server.
pub(crate) async fn list(server: &Server) -> Result<Vec<ListedTorrent>, Error> {
    match server {
        Server::TorrServer(server) => {
            let listed = cinebox_torrserver::list(server).await?;
            Ok(listed.into_iter().map(ListedTorrent::from).collect())
        }
        Server::Seedpipe(server) => {
            let listed = cinebox_seedpipe::list(server).await?;
            Ok(listed.into_iter().map(ListedTorrent::from).collect())
        }
    }
}

/// Adds a magnet, waits for its files and reads resume timecodes.
pub(crate) async fn open_magnet(server: &Server, spec: &AddSpec, track_timecode: bool) -> Result<OpenedTorrent, Error> {
    match server {
        Server::TorrServer(server) => {
            let spec = cinebox_torrserver::AddSpec {
                link: spec.link.clone(),
                title: spec.title.clone(),
                poster: spec.poster.clone(),
                category: spec.category.clone(),
                data: spec.data.clone(),
                save_to_db: spec.save_to_db,
            };
            Ok(cinebox_torrserver::open_magnet(server, &spec, track_timecode).await?.into())
        }
        Server::Seedpipe(server) => {
            let spec = cinebox_seedpipe::AddSpec {
                link: spec.link.clone(),
                title: spec.title.clone(),
                original_title: spec.original_title.clone(),
                poster: spec.poster.clone(),
                category: server_category(&spec.category).to_owned(),
                save_to_db: spec.save_to_db,
            };
            let opened = cinebox_seedpipe::open_magnet(server, &spec, track_timecode).await?;
            Ok(opened_torrent(opened))
        }
    }
}

/// Keeps video files the same way TorrServer does, falling back to every non-empty file.
fn opened_torrent(opened: cinebox_seedpipe::OpenedTorrent) -> OpenedTorrent {
    let files: Vec<OpenedFile> = opened.files.into_iter().map(OpenedFile::from).collect();
    let videos: Vec<OpenedFile> =
        files.iter().filter(|file| cinebox_torrserver::is_playable_path(&file.path)).cloned().collect();
    let files = if videos.is_empty() { files.into_iter().filter(|file| file.length > 0).collect() } else { videos };

    let resume_id = files.iter().find(|file| file.timecode > 0.0).map(|file| file.id);
    OpenedTorrent { hash: opened.hash, files, resume_id }
}

/// Builds the player streams URL and its auth headers.
pub(crate) fn stream_link(server: &Server, hash: &str, file_path: &str, file_id: i32) -> Result<StreamLink, Error> {
    match server {
        Server::TorrServer(server) => {
            let flag = cinebox_torrserver::StreamFlag::Play;
            let url = cinebox_torrserver::stream_url(&server.url, file_path, hash, file_id, flag)?;
            let headers =
                cinebox_torrserver::basic_auth_header(&server.username, &server.password).into_iter().collect();

            Ok(StreamLink { url, headers })
        }
        Server::Seedpipe(server) => {
            let index = u32::try_from(file_id).map_err(|_| cinebox_seedpipe::Error::BadIndex)?;
            let url = cinebox_seedpipe::stream_url(&server.url, file_path, hash, index)?;
            let headers = cinebox_seedpipe::bearer_auth_header(&server.token).into_iter().collect();

            Ok(StreamLink { url, headers })
        }
    }
}

/// Waits until preload has buffered the start of the file.
pub(crate) async fn wait_preload(
    server: &Server,
    target: PreloadTarget<'_>,
    mut on_event: impl FnMut(PreloadEvent) + Send,
) -> Result<(), Error> {
    match server {
        Server::TorrServer(server) => {
            let target = cinebox_torrserver::PreloadTarget {
                file_path: target.file_path,
                hash: target.hash,
                index: target.index,
            };
            cinebox_torrserver::wait_preload(server, target, |event| on_event(event.into())).await?;
        }
        Server::Seedpipe(server) => {
            let index = u32::try_from(target.index).map_err(|_| cinebox_seedpipe::Error::BadIndex)?;
            let target = cinebox_seedpipe::PreloadTarget { hash: target.hash, index, start_bytes: 0 };
            cinebox_seedpipe::wait_preload(server, target, |event| on_event(event.into())).await?;
        }
    }

    Ok(())
}

/// Waits until preload has buffered from a mid-file resume offset.
pub(crate) async fn wait_preload_at_bytes(
    server: &Server,
    target: PreloadTarget<'_>,
    offset_bytes: u64,
    mut on_event: impl FnMut(PreloadEvent) + Send,
) -> Result<(), Error> {
    match server {
        Server::TorrServer(server) => {
            let target = cinebox_torrserver::PreloadTarget {
                file_path: target.file_path,
                hash: target.hash,
                index: target.index,
            };
            cinebox_torrserver::wait_preload_at_bytes(server, target, offset_bytes, |event| on_event(event.into()))
                .await?;
        }
        Server::Seedpipe(server) => {
            let index = u32::try_from(target.index).map_err(|_| cinebox_seedpipe::Error::BadIndex)?;
            let target = cinebox_seedpipe::PreloadTarget { hash: target.hash, index, start_bytes: offset_bytes };
            cinebox_seedpipe::wait_preload(server, target, |event| on_event(event.into())).await?;
        }
    }

    Ok(())
}

/// Every position the selected server knows.
pub(crate) async fn viewed_all(server: &Server) -> Result<Vec<Viewed>, Error> {
    match server {
        Server::TorrServer(server) => {
            let rows = cinebox_torrserver::viewed_all(server).await?;
            Ok(rows.into_iter().map(Viewed::from).collect())
        }
        Server::Seedpipe(server) => {
            let rows = cinebox_seedpipe::resume_list(server).await?;
            Ok(rows
                .into_iter()
                .filter_map(|row| {
                    let file_index = i32::try_from(row.file_index).ok()?;
                    let timecode = row.resume_position_ms.map(millis_to_secs)?;

                    Some(Viewed { hash: row.info_hash, file_index, timecode, path: Some(row.path.join("/")) })
                })
                .collect())
        }
    }
}

/// Saves the current playback position on the selected server.
pub(crate) async fn viewed_set(
    server: &Server,
    hash: &str,
    file_id: i32,
    time: f64,
    duration: f64,
) -> Result<(), Error> {
    match server {
        Server::TorrServer(server) => {
            cinebox_torrserver::viewed_set(server, hash, file_id, time).await?;
        }
        Server::Seedpipe(server) => {
            let index = u32::try_from(file_id).map_err(|_| cinebox_seedpipe::Error::BadIndex)?;
            let duration_ms = (duration > 0.0).then(|| seconds_to_ms(duration));
            cinebox_seedpipe::resume_set(server, hash, index, seconds_to_ms(time), duration_ms).await?;
        }
    }

    Ok(())
}

/// Replaces a torrent's metadata on the selected server.
pub(crate) async fn set_meta(server: &Server, meta: MetaSpec<'_>) -> Result<(), Error> {
    match server {
        Server::TorrServer(server) => {
            let meta = cinebox_torrserver::MetaSpec {
                hash: meta.hash,
                title: meta.title,
                poster: meta.poster,
                category: meta.category,
                data: meta.data,
            };
            cinebox_torrserver::set_meta(server, meta).await?;
        }
        Server::Seedpipe(server) => {
            let meta = cinebox_seedpipe::MetaSpec {
                hash: meta.hash,
                title: meta.title,
                original_title: meta.original_title,
                poster: meta.poster,
                category: server_category(meta.category),
            };
            cinebox_seedpipe::set_meta(server, meta).await?;
        }
    }

    Ok(())
}

/// Checks that the selected server answers and returns its version string.
pub(crate) async fn ping(server: &Server) -> Result<String, Error> {
    match server {
        Server::TorrServer(server) => Ok(cinebox_torrserver::echo(server).await?),
        Server::Seedpipe(server) => Ok(cinebox_seedpipe::ping(server).await?),
    }
}

/// Measures the server's HTTP throughput. TorrServer has `/download/{n}`; Seedpipe
/// has no equivalent endpoint.
pub(crate) async fn speed_test(server: &Server, mut on_event: impl FnMut(SpeedEvent) + Send) -> Result<f64, Error> {
    match server {
        Server::TorrServer(server) => {
            let report = cinebox_torrserver::speed_test(server, |event| on_event(event.into())).await?;
            Ok(report.megabits_per_sec())
        }
        Server::Seedpipe(_) => Err(Error::Unsupported),
    }
}

#[expect(clippy::cast_precision_loss, reason = "a playback position needs far less than the 52 bits `f64` keeps")]
fn millis_to_secs(ms: u64) -> f64 {
    ms as f64 / 1000.0
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "seconds are clamped to a non-negative value below `u64::MAX` milliseconds"
)]
fn seconds_to_ms(seconds: f64) -> u64 {
    (seconds.max(0.0) * 1000.0).round() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tv_is_series_on_seedpipe_and_back() {
        assert_eq!(server_category("tv"), "series");
        assert_eq!(server_category("movie"), "movie");
        assert_eq!(app_category("series"), "tv");
        assert_eq!(app_category("movie"), "movie");
        assert_eq!(app_category("none"), "");
    }

    #[test]
    fn seedpipe_kept_torrents_track_positions() {
        let mut settings = Settings { streaming: StreamBackend::Seedpipe, ..Settings::default() };
        assert!(save_to_db(&settings));
        assert!(tracks_position(&settings));

        settings.seedpipe.save_to_db = false;
        assert!(!save_to_db(&settings));
        assert!(!tracks_position(&settings));

        settings.seedpipe.sync_history = true;
        assert!(save_to_db(&settings));
        assert!(tracks_position(&settings));
    }

    #[test]
    fn backend_flags_follow_the_selected_server() {
        let mut settings = Settings::default();
        settings.seedpipe.save_to_db = true;
        settings.seedpipe.sync_history = false;
        assert!(!tracks_position(&settings));

        settings.streaming = StreamBackend::Seedpipe;
        assert!(tracks_position(&settings));
        assert!(!sync_history(&settings));

        settings.seedpipe.sync_history = true;
        assert!(sync_history(&settings));
    }

    #[test]
    fn server_key_names_the_backend() {
        let mut settings = Settings::default();
        let torr = Server::from_settings(&settings);
        assert!(torr.key().starts_with("torrserver|"));

        settings.streaming = StreamBackend::Seedpipe;
        let seedpipe = Server::from_settings(&settings);
        assert!(seedpipe.key().starts_with("seedpipe|"));
    }

    #[test]
    fn seedpipe_files_keep_video_only() {
        let opened = cinebox_seedpipe::OpenedTorrent {
            hash: String::from("aa"),
            files: vec![
                cinebox_seedpipe::OpenedFile {
                    id: 0,
                    path: String::from("Show/S01E01.mkv"),
                    length: 10,
                    timecode: 1.0,
                },
                cinebox_seedpipe::OpenedFile { id: 1, path: String::from("Show/S01E01.srt"), length: 2, timecode: 0.0 },
            ],
            resume_id: Some(0),
        };

        let opened = opened_torrent(opened);
        assert_eq!(opened.files.len(), 1);
        assert_eq!(opened.resume_id, Some(0));
    }
}
