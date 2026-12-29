//! Self-update: checks GitHub Releases at startup, downloads the platform
//! asset, verifies its SHA-256 and hands it to the installer.
//!
//! The async jobs lock [`UpdateState`] only to apply one guarded transition and
//! request a repaint; the settings footer reads the state every frame.

mod install;
mod release;
mod state;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use cinebox_net::NetConfig;
use egui_async::bind::ASYNC_RUNTIME;
use tracing::warn;

use state::{Payload, ReadyUpdate};

pub(crate) use install::{cleanup_stale, run_helper_from_args};
pub(crate) use release::CURRENT_VERSION;
pub(crate) use state::{UpdateMethod, UpdateOffer, UpdateState};

/// Why a check, download or install could not finish.
#[derive(Debug, thiserror::Error)]
pub(crate) enum UpdateError {
    #[error("network error: {0}")]
    Network(String),
    #[error("GitHub returned HTTP {0}")]
    Http(u16),
    #[error("unexpected release data: {0}")]
    Response(String),
    #[error("download failed: {0}")]
    Download(String),
    #[error("no checksum is published for {0}")]
    NoChecksum(String),
    #[error("checksum mismatch for {0}")]
    ChecksumMismatch(String),
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Other(String),
}

const PROGRESS_BYTES: u64 = 128 * 1024;
const PROGRESS_DELAY: Duration = Duration::from_millis(120);

/// Owns the update state machine and spawns the jobs that move it.
#[derive(Default)]
pub(crate) struct Updates {
    state: Arc<Mutex<UpdateState>>,
    /// Automatic checks run only in the real app, never in tests.
    armed: bool,
    auto_started: bool,
}

impl Updates {
    /// Allows the startup check once settings and the network are ready.
    pub(crate) fn arm(&mut self) {
        self.armed = true;
    }

    #[must_use]
    pub(crate) fn state(&self) -> UpdateState {
        lock_state(&self.state).clone()
    }

    #[cfg(test)]
    pub(crate) fn set_state(&mut self, state: UpdateState) {
        *lock_state(&self.state) = state;
    }

    /// Starts the automatic check on the first frame of the app, once per run.
    pub(crate) fn maybe_check_on_startup(&mut self, enabled: bool, net: &NetConfig, ctx: &egui::Context) {
        if !enabled || !self.armed || self.auto_started {
            return;
        }

        self.start_check(net, ctx, true);
    }

    /// Checks on the viewer's request, even with automatic checks turned off.
    pub(crate) fn check_now(&mut self, ctx: &egui::Context, net: &NetConfig) {
        self.start_check(net, ctx, false);
    }

    fn start_check(&mut self, net: &NetConfig, ctx: &egui::Context, automatic: bool) -> bool {
        {
            let mut state = lock_state(&self.state);
            if !state.start_check() {
                return false;
            }
        }

        self.auto_started = true;
        let target = install::current_target(ctx);
        let net = net.clone();
        let state = Arc::clone(&self.state);
        let ctx = ctx.clone();

        ASYNC_RUNTIME.spawn(async move {
            let result = release::check_latest(&net, target).await.map_err(|error| error.to_string());
            let mut current = lock_state(&state);
            current.finish_check(result, automatic);
            drop(current);
            ctx.request_repaint();
        });

        true
    }

    /// Downloads and verifies the offered release, if one is waiting.
    pub(crate) fn start_download(&mut self, ctx: &egui::Context, net: &NetConfig) {
        let offer = {
            let mut state = lock_state(&self.state);
            if !state.start_download() {
                return;
            }

            let UpdateState::Downloading { offer, .. } = &*state else {
                return;
            };
            offer.clone()
        };

        let state = Arc::clone(&self.state);
        let progress_state = Arc::clone(&self.state);
        let progress_ctx = ctx.clone();
        let ctx = ctx.clone();
        let net = net.clone();
        let mut last_bytes = 0_u64;
        let mut last_at = Instant::now();
        let on_progress = move |received: u64, total: Option<u64>| {
            let now = Instant::now();
            let is_done = total.is_some_and(|total| received >= total);
            let is_far = received.saturating_sub(last_bytes) >= PROGRESS_BYTES;
            let is_stale = now.duration_since(last_at) >= PROGRESS_DELAY;
            if !is_done && !is_far && !is_stale {
                return;
            }

            last_bytes = received;
            last_at = now;
            let mut current = lock_state(&progress_state);
            current.set_progress(received, total);
            drop(current);
            progress_ctx.request_repaint();
        };

        ASYNC_RUNTIME.spawn(async move {
            let result = install::download(&net, &offer, on_progress).await;
            let mut current = lock_state(&state);
            match result {
                Ok(payload) => {
                    current.finish_download(ReadyUpdate { offer, payload });
                }
                Err(error) => {
                    warn!(%error, "update download failed");
                    current.fail_download(error.to_string());
                }
            }
            drop(current);
            ctx.request_repaint();
        });
    }

    /// Retries whatever failed last: the check or the download.
    pub(crate) fn retry(&mut self, ctx: &egui::Context, net: &NetConfig) {
        match self.state() {
            UpdateState::CheckFailed { .. } => self.check_now(ctx, net),
            UpdateState::UpdateFailed { .. } => self.start_download(ctx, net),
            UpdateState::Idle
            | UpdateState::Checking
            | UpdateState::UpToDate
            | UpdateState::Available { .. }
            | UpdateState::Downloading { .. }
            | UpdateState::Ready(_)
            | UpdateState::Installing { .. } => {}
        }
    }

    /// Installs a verified payload. Desktop builds close the window once the
    /// helper or the new `AppImage` has started; Android shows the system installer.
    pub(crate) fn install(&mut self, ctx: &egui::Context) {
        let UpdateState::Ready(ready) = self.state() else {
            return;
        };

        if matches!(ready.offer.method, UpdateMethod::Android { .. }) {
            let path = match &ready.payload {
                Payload::File { path } => path,
                Payload::Extracted { .. } => {
                    self.fail_install(ctx, "the Android update has the wrong payload");
                    return;
                }
            };

            if !crate::platform::device(ctx).install_update(path) {
                self.fail_install(ctx, "Android did not open the package installer");
            }

            return;
        }

        {
            let mut state = lock_state(&self.state);
            if !state.start_install() {
                return;
            }
        }

        match install::install_desktop(&ready) {
            Ok(()) => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Err(error) => {
                warn!(%error, "update install failed");
                self.fail_install(ctx, &error.to_string());
            }
        }
    }

    fn fail_install(&mut self, ctx: &egui::Context, message: &str) {
        let mut state = lock_state(&self.state);
        state.fail_install(message);
        drop(state);
        ctx.request_repaint();
    }
}

fn lock_state(state: &Mutex<UpdateState>) -> MutexGuard<'_, UpdateState> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}
