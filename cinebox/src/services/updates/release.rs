//! GitHub Releases query, version comparison and platform asset selection.

use std::cmp::Ordering;
use std::fmt;
use std::time::Duration;

use cinebox_net::{NetConfig, send_resilient};
use serde::Deserialize;

use super::UpdateError;
use super::state::{CheckOutcome, ReleaseAsset, UpdateMethod, UpdateOffer};

const LATEST_RELEASE_URL: &str = "https://api.github.com/repos/dexsper/cinebox/releases/latest";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);

/// The running build's version, from the workspace `Cargo.toml`.
pub(crate) const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// A release version, enough of `SemVer` for `vMAJOR.MINOR.PATCH[-prerelease]`.
///
/// A stable release outranks any prerelease of the same core version, which is
/// all the updater needs: `/releases/latest` only serves stable releases.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Version {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Option<String>,
}

impl Version {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let text = text.strip_prefix('v').or_else(|| text.strip_prefix('V')).unwrap_or(text);
        let text = text.split('+').next()?;
        let (core, pre) = match text.split_once('-') {
            Some((core, pre)) => (core, Some(pre.to_owned())),
            None => (text, None),
        };
        let mut parts = core.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts.next()?.parse().ok()?;
        if parts.next().is_some() {
            return None;
        }

        let pre = pre.filter(|pre| !pre.is_empty());
        Some(Self { major, minor, patch, pre })
    }
}

impl fmt::Display for Version {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if let Some(pre) = &self.pre {
            write!(formatter, "-{pre}")?;
        }

        Ok(())
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch).cmp(&(other.major, other.minor, other.patch)).then_with(|| {
            match (&self.pre, &other.pre) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(left), Some(right)) => left.cmp(right),
            }
        })
    }
}

#[derive(Debug, Deserialize)]
struct ReleaseJson {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    assets: Vec<AssetJson>,
}

#[derive(Debug, Deserialize)]
struct AssetJson {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: Option<u64>,
    #[serde(default)]
    digest: Option<String>,
}

/// Asks GitHub for the latest stable release and turns it into an outcome the
/// state machine accepts.
pub(crate) async fn check_latest(net: &NetConfig, method: UpdateMethod) -> Result<CheckOutcome, UpdateError> {
    let release = fetch_release(net).await?;
    offer_from_release(release, &method)
}

async fn fetch_release(net: &NetConfig) -> Result<ReleaseJson, UpdateError> {
    let response = send_resilient(net, CONNECT_TIMEOUT, None, |client| {
        client
            .get(LATEST_RELEASE_URL)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .timeout(REQUEST_TIMEOUT)
    })
    .await
    .map_err(|error| UpdateError::Network(error.to_string()))?;

    let status = response.status();
    if !status.is_success() {
        return Err(UpdateError::Http(status.as_u16()));
    }

    response.json::<ReleaseJson>().await.map_err(|error| UpdateError::Response(error.to_string()))
}

fn offer_from_release(release: ReleaseJson, method: &UpdateMethod) -> Result<CheckOutcome, UpdateError> {
    let latest = Version::parse(&release.tag_name)
        .ok_or_else(|| UpdateError::Response(format!("unexpected release tag {:?}", release.tag_name)))?;
    let current = Version::parse(CURRENT_VERSION)
        .ok_or_else(|| UpdateError::Response(format!("unexpected build version {CURRENT_VERSION:?}")))?;

    if latest <= current {
        return Ok(CheckOutcome::UpToDate);
    }

    let version = latest.to_string();
    let (asset_name, checksum_name) = expected_assets(method, &version);
    let asset = asset_name.and_then(|name| release.assets.iter().find(|entry| entry.name == name));
    let checksum = checksum_name.and_then(|name| release.assets.iter().find(|entry| entry.name == name));

    let (method, asset) = match asset {
        Some(asset) => {
            let digest = asset
                .digest
                .as_deref()
                .and_then(|digest| digest.strip_prefix("sha256:"))
                .filter(|hex| is_sha256_hex(hex))
                .map(str::to_ascii_lowercase);
            let checksum_url = checksum.map(|checksum| checksum.browser_download_url.clone());
            if digest.is_none() && checksum_url.is_none() {
                (UpdateMethod::ReleasePage, None)
            } else {
                (
                    method.clone(),
                    Some(ReleaseAsset {
                        name: asset.name.clone(),
                        url: asset.browser_download_url.clone(),
                        size: asset.size,
                        digest,
                        checksum_url,
                    }),
                )
            }
        }
        None => (UpdateMethod::ReleasePage, None),
    };

    Ok(CheckOutcome::Available(UpdateOffer {
        version,
        tag: release.tag_name,
        release_url: release.html_url,
        method,
        asset,
    }))
}

/// The release asset this installation would install, and its checksum file.
fn expected_assets(method: &UpdateMethod, version: &str) -> (Option<String>, Option<String>) {
    let name = match method {
        UpdateMethod::WindowsZip => format!("cinebox-{version}-windows-x64.zip"),
        UpdateMethod::AppImage { .. } => format!("cinebox-{version}-linux-x86_64.AppImage"),
        UpdateMethod::Android { .. } => format!("cinebox-{version}-android.apk"),
        UpdateMethod::ReleasePage => return (None, None),
    };

    let checksum = format!("{name}.sha256");
    (Some(name), Some(checksum))
}

pub(crate) fn is_sha256_hex(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release_json(tag: &str, assets: &[(&str, &str, Option<&str>)]) -> ReleaseJson {
        ReleaseJson {
            tag_name: tag.to_owned(),
            html_url: format!("https://github.com/dexsper/cinebox/releases/tag/{tag}"),
            assets: assets
                .iter()
                .map(|(name, url, digest)| AssetJson {
                    name: (*name).to_owned(),
                    browser_download_url: (*url).to_owned(),
                    size: Some(1024),
                    digest: digest.map(str::to_owned),
                })
                .collect(),
        }
    }

    #[test]
    fn parses_tags_and_orders_stable_after_prerelease() {
        let current = Version::parse("0.15.3").unwrap();
        let next = Version::parse("v0.16.0").unwrap();
        let beta = Version::parse("0.16.0-beta.1").unwrap();
        let meta = Version::parse("v0.16.0+build.7").unwrap();

        assert!(next > current);
        assert!(next > beta);
        assert_eq!(next, meta);
        assert_eq!(next.to_string(), "0.16.0");
        assert_eq!(beta.to_string(), "0.16.0-beta.1");
        assert!(Version::parse("not-a-version").is_none());
        assert!(Version::parse("1.2").is_none());
    }

    #[test]
    fn picks_the_platform_asset_and_its_checksum() -> Result<(), UpdateError> {
        let release = release_json(
            "v99.0.0",
            &[
                (
                    "cinebox-99.0.0-windows-x64.zip",
                    "https://example.com/win.zip",
                    Some("sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
                ),
                ("cinebox-99.0.0-windows-x64.zip.sha256", "https://example.com/win.zip.sha256", None),
            ],
        );

        let outcome = offer_from_release(release, &UpdateMethod::WindowsZip)?;
        let CheckOutcome::Available(offer) = outcome else {
            panic!("a newer release must be offered");
        };

        assert_eq!(offer.version, "99.0.0");
        assert_eq!(offer.method, UpdateMethod::WindowsZip);
        let asset = offer.asset.unwrap_or_else(|| panic!("asset"));
        assert_eq!(asset.name, "cinebox-99.0.0-windows-x64.zip");
        assert_eq!(asset.checksum_url.as_deref(), Some("https://example.com/win.zip.sha256"));
        assert_eq!(asset.digest.as_deref(), Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"));
        Ok(())
    }

    #[test]
    fn falls_back_to_the_release_page_when_asset_or_checksum_is_missing() -> Result<(), UpdateError> {
        let missing_checksum =
            release_json("v99.0.0", &[("cinebox-99.0.0-android.apk", "https://example.com/a.apk", None)]);
        let outcome = offer_from_release(missing_checksum, &UpdateMethod::Android { staging_dir: "/tmp".into() })?;
        let CheckOutcome::Available(offer) = outcome else {
            panic!("a newer release must be offered");
        };

        assert_eq!(offer.method, UpdateMethod::ReleasePage);
        assert!(offer.asset.is_none());

        let empty = release_json("v99.0.0", &[]);
        let empty_outcome = offer_from_release(empty, &UpdateMethod::WindowsZip)?;
        let CheckOutcome::Available(empty_offer) = empty_outcome else {
            panic!("a newer release must be offered");
        };
        assert_eq!(empty_offer.method, UpdateMethod::ReleasePage);
        Ok(())
    }

    #[test]
    fn current_or_older_release_is_up_to_date() -> Result<(), UpdateError> {
        let release = release_json("v0.0.1", &[]);
        let outcome = offer_from_release(release, &UpdateMethod::WindowsZip)?;

        assert_eq!(outcome, CheckOutcome::UpToDate);
        Ok(())
    }
}
