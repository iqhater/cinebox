//! Update state machine: every transition is guarded, so the async jobs and the
//! UI cannot move the updater into a state the flow does not allow.

use std::path::PathBuf;

/// What the updater is doing right now. The methods on this enum are the only
/// allowed transitions.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) enum UpdateState {
    /// No check has run yet.
    #[default]
    Idle,
    /// Asking GitHub Releases for the latest version.
    Checking,
    /// This build is the newest stable release.
    UpToDate,
    /// A newer release exists; the viewer can start the update.
    Available { offer: UpdateOffer },
    /// Downloading and verifying the release asset.
    Downloading { offer: UpdateOffer, received: u64, total: Option<u64> },
    /// The asset is downloaded, verified and ready to install.
    Ready(ReadyUpdate),
    /// The desktop updater is replacing the app; the window closes next.
    Installing { offer: UpdateOffer },
    /// The last check failed. Automatic failures stay out of the footer.
    CheckFailed { automatic: bool, message: String },
    /// The download or install failed; the offer is kept for a retry.
    UpdateFailed { offer: UpdateOffer, message: String },
}

/// What a release check produced when it found nothing to install.
#[derive(Debug, Clone, PartialEq)]
#[expect(clippy::large_enum_variant, reason = "the offer is moved into the state once")]
pub(crate) enum CheckOutcome {
    UpToDate,
    Available(UpdateOffer),
}

/// A newer GitHub release and how it can be installed on this device.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct UpdateOffer {
    /// Version without the leading `v`, as in `0.16.0`.
    pub version: String,
    pub tag: String,
    /// The release page, used when this installation updates through its package manager.
    pub release_url: String,
    pub method: UpdateMethod,
    /// `None` when the update opens the release page instead of downloading.
    pub asset: Option<ReleaseAsset>,
}

/// One downloadable file of a release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReleaseAsset {
    pub name: String,
    pub url: String,
    pub size: Option<u64>,
    /// GitHub's `sha256:<hex>` digest, when the release upload carries one.
    pub digest: Option<String>,
    /// The matching `.sha256` asset's download URL.
    pub checksum_url: Option<String>,
}

/// How this installation applies an update.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(dead_code, reason = "each OS constructs only its own variant; the others stay part of the shared state type")]
pub(crate) enum UpdateMethod {
    /// Unpack the release zip over the app folder and restart.
    WindowsZip,
    /// Replace the running `AppImage` file and restart.
    AppImage { path: PathBuf },
    /// Hand the downloaded APK to Android's package installer.
    Android { staging_dir: PathBuf },
    /// The installation is managed by a package manager (deb, Flatpak) or is a
    /// development build; the update opens the release page.
    ReleasePage,
}

/// A verified payload waiting for the viewer to install it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ReadyUpdate {
    pub offer: UpdateOffer,
    pub payload: Payload,
}

/// The platform-specific payload left after a successful download.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(
    not(target_os = "windows"),
    expect(dead_code, reason = "only the Windows updater unpacks an archive into a folder")
)]
pub(crate) enum Payload {
    /// A Windows zip unpacked next to the download; `folder` holds `cinebox.exe`.
    Extracted { folder: PathBuf },
    /// One file to install: the `AppImage` or the APK.
    File { path: PathBuf },
}

impl UpdateState {
    /// Whether a check may start now: only from states that are not already
    /// downloading, staged or installing.
    #[must_use]
    pub(crate) fn can_check(&self) -> bool {
        matches!(self, Self::Idle | Self::UpToDate | Self::CheckFailed { .. })
    }

    /// `Idle`/`UpToDate`/`CheckFailed` → `Checking`.
    pub(crate) fn start_check(&mut self) -> bool {
        if !self.can_check() {
            return false;
        }

        *self = Self::Checking;
        true
    }

    /// `Checking` → the result of the GitHub query.
    pub(crate) fn finish_check(&mut self, result: Result<CheckOutcome, String>, automatic: bool) -> bool {
        if !matches!(self, Self::Checking) {
            return false;
        }

        *self = match result {
            Ok(CheckOutcome::UpToDate) => Self::UpToDate,
            Ok(CheckOutcome::Available(offer)) => Self::Available { offer },
            Err(message) => Self::CheckFailed { automatic, message },
        };

        true
    }

    /// `Available`/`UpdateFailed` → `Downloading` at zero bytes.
    pub(crate) fn start_download(&mut self) -> bool {
        let offer = match self {
            Self::Available { offer } | Self::UpdateFailed { offer, .. } => offer.clone(),
            Self::Idle
            | Self::Checking
            | Self::UpToDate
            | Self::Downloading { .. }
            | Self::Ready(_)
            | Self::Installing { .. }
            | Self::CheckFailed { .. } => return false,
        };

        let total = offer.asset.as_ref().and_then(|asset| asset.size);
        *self = Self::Downloading { offer, received: 0, total };

        true
    }

    /// Updates the progress of a running download.
    pub(crate) fn set_progress(&mut self, received: u64, total: Option<u64>) -> bool {
        if !matches!(self, Self::Downloading { .. }) {
            return false;
        }

        if let Self::Downloading { received: current, total: current_total, .. } = self {
            *current = received;
            if total.is_some() {
                *current_total = total;
            }
        }

        true
    }

    /// `Downloading` → `Ready` with the verified payload.
    pub(crate) fn finish_download(&mut self, ready: ReadyUpdate) -> bool {
        if !matches!(self, Self::Downloading { .. }) {
            return false;
        }

        *self = Self::Ready(ready);
        true
    }

    /// `Downloading` → `UpdateFailed`, keeping the offer for a retry.
    pub(crate) fn fail_download(&mut self, message: impl Into<String>) -> bool {
        let offer = match self {
            Self::Downloading { offer, .. } => offer.clone(),
            Self::Idle
            | Self::Checking
            | Self::UpToDate
            | Self::Available { .. }
            | Self::Ready(_)
            | Self::Installing { .. }
            | Self::CheckFailed { .. }
            | Self::UpdateFailed { .. } => return false,
        };

        *self = Self::UpdateFailed { offer, message: message.into() };
        true
    }

    /// `Ready` → `Installing`.
    pub(crate) fn start_install(&mut self) -> bool {
        let Self::Ready(ready) = self else {
            return false;
        };

        let offer = ready.offer.clone();
        *self = Self::Installing { offer };
        true
    }

    /// `Ready`/`Installing` → `UpdateFailed`, keeping the offer for a retry.
    pub(crate) fn fail_install(&mut self, message: impl Into<String>) -> bool {
        let offer = match self {
            Self::Ready(ready) => ready.offer.clone(),
            Self::Installing { offer } => offer.clone(),
            Self::Idle
            | Self::Checking
            | Self::UpToDate
            | Self::Available { .. }
            | Self::Downloading { .. }
            | Self::CheckFailed { .. }
            | Self::UpdateFailed { .. } => return false,
        };

        *self = Self::UpdateFailed { offer, message: message.into() };
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer() -> UpdateOffer {
        UpdateOffer {
            version: String::from("0.16.0"),
            tag: String::from("v0.16.0"),
            release_url: String::from("https://github.com/dexsper/cinebox/releases/tag/v0.16.0"),
            method: UpdateMethod::ReleasePage,
            asset: None,
        }
    }

    fn ready(offer: UpdateOffer) -> ReadyUpdate {
        ReadyUpdate { offer, payload: Payload::File { path: PathBuf::from("update.bin") } }
    }

    #[test]
    fn check_runs_only_from_idle_known_or_failed() {
        let mut state = UpdateState::Idle;
        assert!(state.start_check());
        assert_eq!(state, UpdateState::Checking);
        assert!(!state.start_check(), "a second check while one is running is ignored");

        assert!(state.finish_check(Ok(CheckOutcome::UpToDate), true));
        assert!(state.start_check());

        let mut failed = UpdateState::CheckFailed { automatic: true, message: String::from("offline") };
        assert!(failed.start_check());

        let mut available = UpdateState::Available { offer: offer() };
        assert!(!available.start_check(), "an offer is kept until it is downloaded or skipped");
    }

    #[test]
    fn check_failure_remembers_whether_it_was_automatic() {
        let mut automatic = UpdateState::Checking;
        assert!(automatic.finish_check(Err(String::from("offline")), true));
        assert_eq!(automatic, UpdateState::CheckFailed { automatic: true, message: String::from("offline") });

        let mut manual = UpdateState::Checking;
        assert!(manual.finish_check(Err(String::from("offline")), false));
        assert_eq!(manual, UpdateState::CheckFailed { automatic: false, message: String::from("offline") });
    }

    #[test]
    fn download_progress_ends_ready_then_installing() {
        let mut state = UpdateState::Available { offer: offer() };
        assert!(state.start_download());
        assert!(matches!(state, UpdateState::Downloading { received: 0, .. }));

        assert!(state.set_progress(512, Some(2048)));
        assert_eq!(state, UpdateState::Downloading { offer: offer(), received: 512, total: Some(2048) });

        assert!(state.finish_download(ready(offer())));
        assert!(matches!(state, UpdateState::Ready(_)));

        assert!(state.start_install());
        assert_eq!(state, UpdateState::Installing { offer: offer() });
    }

    #[test]
    fn failed_download_keeps_offer_for_retry() {
        let mut state = UpdateState::Downloading { offer: offer(), received: 10, total: Some(100) };
        assert!(state.fail_download("checksum mismatch"));
        assert_eq!(state, UpdateState::UpdateFailed { offer: offer(), message: String::from("checksum mismatch") });

        assert!(state.start_download(), "retry restarts the download from the kept offer");
    }

    #[test]
    fn failed_install_keeps_offer_for_retry() {
        let mut state = UpdateState::Ready(ready(offer()));
        assert!(state.fail_install("cannot start installer"));
        assert!(matches!(state, UpdateState::UpdateFailed { .. }));
        assert!(state.start_download());
    }

    #[test]
    fn out_of_order_transitions_are_ignored() {
        let mut state = UpdateState::Idle;
        assert!(!state.set_progress(1, Some(2)));
        assert!(!state.finish_download(ready(offer())));
        assert!(!state.fail_download("nope"));
        assert!(!state.start_install());
        assert!(!state.fail_install("nope"));
        assert_eq!(state, UpdateState::Idle);
    }
}
