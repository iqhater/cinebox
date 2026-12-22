//! `GET /api/v1/status` (ping) and the version from `/metrics`.

use std::time::Duration;

use cinebox_core::join_url;

use super::client::{check_status, http_client};
use super::error::Error;
use super::server::Server;

const STATUS_TIMEOUT: Duration = Duration::from_secs(10);
const METRICS_TIMEOUT: Duration = Duration::from_secs(5);

/// `GET /api/v1/status` with auth: validates the address and token. Returns the
/// version the status reports, else the `seedpipe_build_info` label from `/metrics`,
/// else `"Seedpipe"`.
///
/// # Errors
///
/// Empty URL, HTTP failures, or an empty status.
pub async fn ping(server: &Server) -> Result<String, Error> {
    let base = server.base()?;
    let url = join_url(&base, "api/v1/status");
    let client = http_client()?;
    let get = client.get(&url).timeout(STATUS_TIMEOUT);
    let response = server.authorize(get).send().await.map_err(Error::Request)?;

    let status = response.status();
    check_status(status)?;
    let body = response.bytes().await.map_err(Error::Request)?;
    if body.is_empty() {
        return Err(Error::EmptyStatus);
    }

    let version = match status_version(&body) {
        Some(version) => Some(version),
        None => version(&client, &base, server).await,
    };
    Ok(version.map_or_else(|| String::from("Seedpipe"), |version| format!("Seedpipe {version}")))
}

fn status_version(body: &[u8]) -> Option<String> {
    let status: serde_json::Value = serde_json::from_slice(body).ok()?;
    let version = status.get("version")?.as_str()?;

    (!version.is_empty()).then(|| version.to_owned())
}

async fn version(client: &reqwest::Client, base: &str, server: &Server) -> Option<String> {
    let url = join_url(base, "metrics");
    let get = client.get(&url).timeout(METRICS_TIMEOUT);
    let response = server.authorize(get).send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }

    let text = response.text().await.ok()?;
    version_from_metrics(&text).map(str::to_owned)
}

fn version_from_metrics(text: &str) -> Option<&str> {
    for line in text.lines() {
        let Some(rest) = line.strip_prefix("seedpipe_build_info{") else { continue };
        let Some((labels, _)) = rest.split_once('}') else { continue };

        for label in labels.split(',') {
            let Some(value) = label.trim().strip_prefix("version=\"") else { continue };
            let Some(value) = value.strip_suffix('"') else { continue };
            if !value.is_empty() {
                return Some(value);
            }
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_version_label() {
        let metrics =
            "# HELP seedpipe_build_info\nseedpipe_build_info{version=\"1.2.1\",commit=\"\",profile=\"desktop\"} 1\n";

        assert_eq!(version_from_metrics(metrics), Some("1.2.1"));
    }

    #[test]
    fn reads_the_version_from_status_json() {
        assert_eq!(status_version(br#"{"version":"1.5.0","uptime_seconds":1}"#).as_deref(), Some("1.5.0"));
        assert_eq!(status_version(br#"{"version":""}"#), None);
        assert_eq!(status_version(br#"{"uptime_seconds":1}"#), None);
        assert_eq!(status_version(b"not json"), None);
    }

    #[test]
    fn missing_build_info_reads_as_none() {
        assert_eq!(version_from_metrics("seedpipe_engine_uptime_seconds 1\n"), None);
    }
}
