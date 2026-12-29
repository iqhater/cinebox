//! Normalization and format checks applied when a settings field commits.

use std::net::{Ipv4Addr, Ipv6Addr};

use cinebox_core::settings::TmdbSettings;
use cinebox_tmdb::ProxyProbe;

/// How a committed text field is cleaned up before it reaches [`cinebox_core::Settings`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InputKind {
    /// Kept byte for byte (passwords).
    Raw,
    Plain,
    /// An address of a service usually on the local network; a bare host gets `http://`.
    Url,
    /// A TMDB proxy address, which carries the viewer's key; a bare host gets `https://`.
    TmdbUrl,
    Key,
}

impl InputKind {
    /// Which on-screen keyboard layout suits the field.
    #[must_use]
    pub(crate) fn text_purpose(self) -> crate::platform::TextPurpose {
        match self {
            Self::Plain => crate::platform::TextPurpose::Text,
            Self::Url | Self::TmdbUrl => crate::platform::TextPurpose::Url,
            Self::Raw | Self::Key => crate::platform::TextPurpose::Verbatim,
        }
    }
}

/// Problem with a TMDB key that is visible without a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeyHint {
    /// A v4 read access token (`eyJ…`) pasted where the v3 key belongs.
    AccessToken,
    /// Not 32 hex characters.
    BadFormat,
}

const TMDB_KEY_LEN: usize = 32;

/// Names that only resolve on this machine or through mDNS on the local network.
const LOCAL_SUFFIXES: [&str; 2] = [".localhost", ".local"];

#[must_use]
pub(crate) fn normalize(kind: InputKind, raw: &str) -> String {
    match kind {
        InputKind::Raw => raw.to_owned(),
        InputKind::Plain => raw.trim().to_owned(),
        InputKind::Url => normalize_url(raw),
        InputKind::TmdbUrl => normalize_url_with(raw, "https://"),
        InputKind::Key => normalize_key(raw),
    }
}

/// The normalized committed draft, or `None` when nothing was committed or
/// normalization lands on the value already stored.
#[must_use]
pub(crate) fn changed_value(draft: Option<String>, kind: InputKind, current: &str) -> Option<String> {
    let next = normalize(kind, &draft?);
    if next == current {
        return None;
    }

    Some(next)
}

/// Trim, default to `http://` when no scheme is given, drop trailing slashes.
#[must_use]
pub(crate) fn normalize_url(raw: &str) -> String {
    normalize_url_with(raw, "http://")
}

/// Like [`normalize_url`], with `default_scheme` (`http://` or `https://`) for an address given without one.
fn normalize_url_with(raw: &str, default_scheme: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let bare = trimmed.trim_end_matches('/');
    if bare.contains("://") {
        return bare.to_owned();
    }

    format!("{default_scheme}{bare}")
}

/// Drop every whitespace character; pasted keys often carry a newline or a space.
#[must_use]
pub(crate) fn normalize_key(raw: &str) -> String {
    raw.chars().filter(|c| !c.is_whitespace()).collect()
}

#[must_use]
pub(crate) fn tmdb_key_hint(key: &str) -> Option<KeyHint> {
    if key.is_empty() {
        return None;
    }

    if key.starts_with("eyJ") {
        return Some(KeyHint::AccessToken);
    }

    let hex = key.len() == TMDB_KEY_LEN && key.chars().all(|c| c.is_ascii_hexdigit());
    if hex {
        return None;
    }

    Some(KeyHint::BadFormat)
}

/// DNS-over-HTTPS needs an `https://` endpoint; empty means "use the built-in resolvers".
#[must_use]
pub(crate) fn doh_url_ok(url: &str) -> bool {
    url.is_empty() || url.starts_with("https://")
}

/// A TMDB address goes over `https://`, or over `http://` only to a host on this machine or the local network.
/// Empty means the official TMDB.
#[must_use]
pub(crate) fn tmdb_url_ok(url: &str) -> bool {
    if url.is_empty() {
        return true;
    }

    // Parse like the HTTP client does: a manual split on `/` and `@` reads
    // `http://remote.example\@localhost` as local, while the client connects to `remote.example`.
    let Ok(parsed) = reqwest::Url::parse(url) else { return false };

    match parsed.scheme() {
        "https" => parsed.host_str().is_some(),
        "http" => parsed.host_str().is_some_and(is_local_host),
        _ => false,
    }
}

fn is_local_host(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase();
    let is_local_name = host == "localhost" || LOCAL_SUFFIXES.iter().any(|suffix| host.ends_with(suffix));
    if is_local_name {
        return true;
    }

    if let Ok(ip) = host.parse::<Ipv4Addr>() {
        return ip.is_loopback() || ip.is_private();
    }

    if let Ok(ip) = host.parse::<Ipv6Addr>() {
        return ip.is_loopback() || ip.is_unique_local();
    }

    false
}

/// Applies what the `/info` probe learned. An unreachable server leaves `keyless` as it was:
/// one timed-out probe must not switch off a keyless proxy.
pub(crate) fn adopt_proxy_info(tmdb: &mut TmdbSettings, probe: &ProxyProbe) {
    match probe {
        ProxyProbe::Proxy(info) => tmdb.keyless = !info.key_required,
        ProxyProbe::NotProxy => tmdb.keyless = false,
        ProxyProbe::Unavailable => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_gets_scheme_and_loses_trailing_slash() {
        assert_eq!(normalize_url("  127.0.0.1:9117/ "), "http://127.0.0.1:9117");
        assert_eq!(normalize_url("https://jac.red//"), "https://jac.red");
        assert_eq!(normalize_url("http://host/path/"), "http://host/path");
    }

    #[test]
    fn empty_url_stays_empty() {
        assert_eq!(normalize_url("   "), "");
    }

    #[test]
    fn key_drops_all_whitespace() {
        assert_eq!(normalize_key(" abc\ndef \t"), "abcdef");
    }

    #[test]
    fn tmdb_key_hints() {
        let valid = "0123456789abcdef0123456789ABCDEF";
        let token = "eyJhbGciOiJIUzI1NiJ9";
        let not_hex = "0123456789abcdef0123456789abcdeg";

        assert_eq!(tmdb_key_hint(""), None);
        assert_eq!(tmdb_key_hint(valid), None);
        assert_eq!(tmdb_key_hint(token), Some(KeyHint::AccessToken));
        assert_eq!(tmdb_key_hint("0123"), Some(KeyHint::BadFormat));
        assert_eq!(tmdb_key_hint(not_hex), Some(KeyHint::BadFormat));
    }

    #[test]
    fn doh_requires_https() {
        assert!(doh_url_ok(""));
        assert!(doh_url_ok("https://dns.example/dns-query"));
        assert!(!doh_url_ok("http://dns.example/dns-query"));
    }

    #[test]
    fn a_failed_proxy_probe_keeps_keyless_mode() {
        let mut tmdb = TmdbSettings { keyless: true, ..TmdbSettings::default() };

        adopt_proxy_info(&mut tmdb, &ProxyProbe::Unavailable);
        assert!(tmdb.keyless, "an unreachable probe says nothing about the proxy");

        adopt_proxy_info(&mut tmdb, &ProxyProbe::NotProxy);
        assert!(!tmdb.keyless, "a server that is not a Cinebox proxy requires a key");
    }

    #[test]
    fn tmdb_url_allows_https_and_local_http() {
        assert!(tmdb_url_ok(""));
        assert!(tmdb_url_ok("https://tmdb.example"));
        assert!(tmdb_url_ok("https://tmdb.example:8443/api"));
        assert!(tmdb_url_ok("http://localhost:8080"));
        assert!(tmdb_url_ok("http://example.localhost:8080"));
        assert!(tmdb_url_ok("http://127.0.0.1:8080"));
        assert!(tmdb_url_ok("http://192.168.1.10:8080"));
        assert!(tmdb_url_ok("http://[::1]:8080"));
        assert!(tmdb_url_ok("http://user:pass@localhost:8080"));
    }

    #[test]
    fn tmdb_url_rejects_remote_http() {
        assert!(!tmdb_url_ok("http://tmdb.example"));
        assert!(!tmdb_url_ok("http://localhost.example.com"));
        assert!(!tmdb_url_ok("http://192.168.1.10.example.com"));
        assert!(!tmdb_url_ok("ftp://localhost/"));
        assert!(!tmdb_url_ok("tmdb.example"));
    }

    #[test]
    fn tmdb_url_rejects_a_backslash_before_an_at_sign_hiding_the_real_host() {
        assert!(!tmdb_url_ok("http://tmdb.example\\@localhost"));
        assert!(!tmdb_url_ok("http://tmdb.example\\@127.0.0.1:8080"));
    }
}
