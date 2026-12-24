//! Desktop window placement across runs: position, size and the maximized flag.
//!
//! Kept apart from `settings.json`: the bounds are needed before `eframe` creates
//! the window, while the settings are loaded once the app exists, and every
//! settings save would overwrite a value kept there.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use cinebox_core::AppDirs;
use egui::{Context, Pos2, Rect, ViewportCommand, pos2, vec2};
use serde::{Deserialize, Serialize};
use tracing::warn;

use crate::MIN_WINDOW_SIZE;

const FILE_NAME: &str = "window.json";
/// Beyond any real multi-monitor desktop; a larger coordinate is a bad file.
const POSITION_LIMIT: f32 = 100_000.0;

/// The window as the app left it: outer top-left and inner size in points.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct WindowState {
    pub position: Option<[f32; 2]>,
    pub size: Option<[f32; 2]>,
    pub maximized: bool,
}

impl WindowState {
    fn sanitized(self) -> Self {
        Self {
            position: self.position.and_then(valid_position),
            size: self.size.and_then(valid_size),
            maximized: self.maximized,
        }
    }

    fn is_empty(&self) -> bool {
        self.position.is_none() && self.size.is_none() && !self.maximized
    }

    /// Puts the saved bounds onto the window the app would open by default.
    #[cfg(not(target_os = "android"))]
    pub(crate) fn restore(self, mut viewport: egui::ViewportBuilder) -> egui::ViewportBuilder {
        if let Some([width, height]) = self.size.and_then(valid_size) {
            viewport = viewport.with_inner_size(vec2(width, height));
        }
        if let Some([x, y]) = self.position.and_then(valid_position) {
            viewport = viewport.with_position(pos2(x, y));
        }
        viewport.with_maximized(self.maximized)
    }
}

fn valid_position([x, y]: [f32; 2]) -> Option<[f32; 2]> {
    let is_sane = x.is_finite() && y.is_finite() && x.abs() <= POSITION_LIMIT && y.abs() <= POSITION_LIMIT;

    is_sane.then_some([x, y])
}

fn valid_size([width, height]: [f32; 2]) -> Option<[f32; 2]> {
    if !width.is_finite() || !height.is_finite() {
        return None;
    }

    Some([width.max(MIN_WINDOW_SIZE.x), height.max(MIN_WINDOW_SIZE.y)])
}

/// `window.json` in the config directory next to `settings.json`.
#[derive(Debug, Clone)]
pub(crate) struct WindowStateStore {
    path: PathBuf,
}

impl WindowStateStore {
    /// `None` when the platform has no config directory.
    fn system() -> Option<Self> {
        AppDirs::system().ok().map(|dirs| Self { path: dirs.config.join(FILE_NAME) })
    }

    fn path(&self) -> &Path {
        &self.path
    }

    /// The saved placement, or `None` when the file is missing or unusable.
    fn load(&self) -> Option<WindowState> {
        let json = match fs::read_to_string(&self.path) {
            Ok(json) => json,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
            Err(error) => {
                warn!(%error, path = %self.path.display(), "failed to read the window state");
                return None;
            }
        };

        match serde_json::from_str::<WindowState>(&json) {
            Ok(state) => Some(state.sanitized()),
            Err(error) => {
                warn!(%error, path = %self.path.display(), "failed to parse the window state");
                None
            }
        }
    }

    fn save(&self, state: &WindowState) -> io::Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }

        let json = serde_json::to_string_pretty(state).map_err(io::Error::other)?;
        fs::write(&self.path, json)
    }
}

/// The placement saved by the last run, if any.
#[cfg(not(target_os = "android"))]
pub(crate) fn saved() -> Option<WindowState> {
    WindowStateStore::system()?.load()
}

/// How the frame counts towards the saved bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WindowMode {
    /// Normal window: its bounds are the ones a restart restores.
    Windowed,
    /// Maximized: keep the flag, keep the bounds seen before.
    Maximized,
    /// Minimized, OS fullscreen or the player's own window stage.
    Ignored,
}

/// What one frame reports about the native window, in points.
#[derive(Debug, Clone, Copy, PartialEq)]
struct FrameGeometry {
    position: Option<[f32; 2]>,
    size: Option<[f32; 2]>,
    mode: WindowMode,
}

/// Remembers the last windowed bounds; other window states leave them as they were.
#[derive(Debug, Clone, Copy, PartialEq)]
struct WindowTracker {
    state: WindowState,
}

impl WindowTracker {
    fn new(restored: WindowState) -> Self {
        Self { state: restored.sanitized() }
    }

    fn observe(&mut self, frame: FrameGeometry) {
        match frame.mode {
            WindowMode::Ignored => return,
            WindowMode::Maximized => {
                self.state.maximized = true;
                return;
            }
            WindowMode::Windowed => {}
        }

        if let Some(size) = frame.size.and_then(valid_size) {
            self.state.size = Some(size);
        }
        if let Some(position) = frame.position.and_then(valid_position) {
            self.state.position = Some(position);
        }
        self.state.maximized = false;
    }

    /// What to write on exit; `None` when there is nothing to remember yet.
    fn state(&self) -> Option<WindowState> {
        (!self.state.is_empty()).then_some(self.state)
    }
}

/// The saved position, moved back onto a monitor that exists now.
#[derive(Debug, Clone, Copy)]
struct PendingMove {
    position: Pos2,
    maximized: bool,
}

/// Desktop window bounds across runs: the file they come from and the latest windowed bounds.
#[derive(Debug)]
pub(crate) struct DesktopWindow {
    store: Option<WindowStateStore>,
    tracker: WindowTracker,
    pending_move: Option<PendingMove>,
}

impl DesktopWindow {
    /// Loads the saved placement and checks the window already created for it
    /// against the current monitors.
    pub(crate) fn boot(cc: &eframe::CreationContext<'_>) -> Self {
        let store = WindowStateStore::system();
        let mut restored = store.as_ref().and_then(WindowStateStore::load).unwrap_or_default();
        let pending_move = if restored.position.is_some() { offscreen_move(cc) } else { None };
        if let Some(move_to) = pending_move {
            restored.position = Some([move_to.position.x, move_to.position.y]);
        }

        Self { store, tracker: WindowTracker::new(restored), pending_move }
    }

    /// Records the bounds each frame and applies a pending off-screen move.
    pub(crate) fn tick(&mut self, ctx: &Context, frame: &eframe::Frame, moved_by_player: bool) {
        if let Some(move_to) = self.pending_move.take() {
            if move_to.maximized {
                ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
            }
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(move_to.position));
            if move_to.maximized {
                ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
            }
            return;
        }

        if let Some(geometry) = window_geometry(ctx, frame, moved_by_player) {
            self.tracker.observe(geometry);
        }
    }

    /// Writes the last windowed bounds for the next run.
    pub(crate) fn save(&mut self) {
        let Some(store) = &self.store else {
            return;
        };
        let Some(state) = self.tracker.state() else {
            return;
        };

        if let Err(error) = store.save(&state) {
            warn!(%error, path = %store.path().display(), "failed to save the window state");
        }
    }
}

#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "window geometry in physical pixels fits `f32`"
)]
fn window_geometry(ctx: &Context, frame: &eframe::Frame, moved_by_player: bool) -> Option<FrameGeometry> {
    let window = frame.winit_window()?;
    let scale = window.scale_factor() as f32 * ctx.zoom_factor();
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }

    let inner = window.inner_size();
    let position = window.outer_position().ok().map(|at| [at.x as f32 / scale, at.y as f32 / scale]);
    // Fullscreen or floating video: the bounds are the player's, not the app's.
    let is_ignored = moved_by_player || window.is_minimized().unwrap_or(false) || window.fullscreen().is_some();
    let mode = if is_ignored {
        WindowMode::Ignored
    } else if window.is_maximized() {
        WindowMode::Maximized
    } else {
        WindowMode::Windowed
    };

    Some(FrameGeometry { position, size: Some([inner.width as f32 / scale, inner.height as f32 / scale]), mode })
}

#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "monitor geometry in physical pixels fits `f32`"
)]
fn offscreen_move(cc: &eframe::CreationContext<'_>) -> Option<PendingMove> {
    let window = cc.winit_window()?;
    let monitors: Vec<Rect> = window
        .available_monitors()
        .map(|monitor| {
            let at = monitor.position();
            let size = monitor.size();
            Rect::from_min_size(pos2(at.x as f32, at.y as f32), vec2(size.width as f32, size.height as f32))
        })
        .collect();

    let at = window.outer_position().ok()?;
    let size = window.outer_size();
    let outer = Rect::from_min_size(pos2(at.x as f32, at.y as f32), vec2(size.width as f32, size.height as f32));
    let fixed = fit_to_monitors(outer, &monitors)?;

    let scale = window.scale_factor() as f32 * cc.egui_ctx.zoom_factor();
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }

    Some(PendingMove { position: pos2(fixed.x / scale, fixed.y / scale), maximized: window.is_maximized() })
}

/// Where to move a window that meets no monitor: centred on the first monitor,
/// kept inside it where it fits. A partly visible window stays where it is.
fn fit_to_monitors(window: Rect, monitors: &[Rect]) -> Option<Pos2> {
    let monitor = *monitors.first()?;
    if monitors.iter().any(|other| window.intersect(*other).is_positive()) {
        return None;
    }

    let centred = monitor.center() - window.size() * 0.5;
    let max_x = (monitor.right() - window.width()).max(monitor.left());
    let max_y = (monitor.bottom() - window.height()).max(monitor.top());
    Some(pos2(centred.x.clamp(monitor.left(), max_x), centred.y.clamp(monitor.top(), max_y)))
}

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    fn temp_path() -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_nanos());

        std::env::temp_dir().join(format!("cinebox-window-{nanos}.json"))
    }

    fn placed(position: [f32; 2], size: [f32; 2]) -> FrameGeometry {
        FrameGeometry { position: Some(position), size: Some(size), mode: WindowMode::Windowed }
    }

    fn windowed() -> WindowState {
        WindowState { position: Some([100.0, 50.0]), size: Some([1280.0, 800.0]), maximized: false }
    }

    #[test]
    fn save_then_load_roundtrips() -> io::Result<()> {
        let path = temp_path();
        let store = WindowStateStore { path: path.clone() };
        let state = WindowState { position: Some([120.0, 80.0]), size: Some([1024.0, 720.0]), maximized: true };

        store.save(&state)?;
        let loaded = store.load();
        fs::remove_file(&path)?;

        assert_eq!(loaded, Some(state));
        Ok(())
    }

    #[test]
    fn missing_file_has_no_state() {
        let store = WindowStateStore { path: temp_path() };

        assert_eq!(store.load(), None);
    }

    #[test]
    fn broken_file_starts_fresh() -> io::Result<()> {
        let path = temp_path();
        let store = WindowStateStore { path: path.clone() };
        fs::write(&path, "not json")?;

        let loaded = store.load();
        fs::remove_file(&path)?;

        assert_eq!(loaded, None);
        Ok(())
    }

    #[test]
    fn partial_file_keeps_defaults() -> io::Result<()> {
        let path = temp_path();
        let store = WindowStateStore { path: path.clone() };
        fs::write(&path, r#"{"size":[1000.0,700.0],"maximized":true}"#)?;

        let loaded = store.load();
        fs::remove_file(&path)?;

        assert_eq!(loaded, Some(WindowState { position: None, size: Some([1000.0, 700.0]), maximized: true }));
        Ok(())
    }

    #[test]
    fn small_size_is_raised_to_the_minimum() {
        let state = WindowState { position: None, size: Some([10.0, 20.0]), maximized: false }.sanitized();

        assert_eq!(state.size, Some([MIN_WINDOW_SIZE.x, MIN_WINDOW_SIZE.y]));
    }

    #[test]
    fn unreasonable_position_is_dropped() {
        let infinite = WindowState { position: Some([f32::INFINITY, 0.0]), ..WindowState::default() }.sanitized();
        let far = WindowState { position: Some([1.0e9, 0.0]), ..WindowState::default() }.sanitized();

        assert_eq!(infinite.position, None);
        assert_eq!(far.position, None);
    }

    #[test]
    fn restore_applies_saved_bounds() {
        let state = WindowState { position: Some([100.0, 50.0]), size: Some([1600.0, 900.0]), maximized: true };

        let restored = state.restore(egui::ViewportBuilder::default().with_inner_size([1280.0, 800.0]));

        assert_eq!(restored.inner_size, Some(vec2(1600.0, 900.0)));
        assert_eq!(restored.position, Some(pos2(100.0, 50.0)));
        assert_eq!(restored.maximized, Some(true));
    }

    #[test]
    fn restore_without_state_keeps_the_default_size() {
        let restored =
            WindowState::default().restore(egui::ViewportBuilder::default().with_inner_size([1280.0, 800.0]));

        assert_eq!(restored.inner_size, Some(vec2(1280.0, 800.0)));
        assert_eq!(restored.position, None);
        assert_eq!(restored.maximized, Some(false));
    }

    #[test]
    fn maximized_keeps_the_windowed_bounds() {
        let mut tracker = WindowTracker::new(WindowState::default());
        tracker.observe(placed([100.0, 50.0], [1280.0, 800.0]));
        tracker.observe(FrameGeometry { mode: WindowMode::Maximized, ..placed([0.0, 0.0], [1920.0, 1080.0]) });

        let state = tracker.state().expect("the windowed frame was observed");
        assert_eq!(state.position, Some([100.0, 50.0]));
        assert_eq!(state.size, Some([1280.0, 800.0]));
        assert!(state.maximized);
    }

    #[test]
    fn unmaximizing_updates_the_bounds_and_clears_the_flag() {
        let mut tracker = WindowTracker::new(windowed());
        tracker.observe(FrameGeometry { mode: WindowMode::Maximized, ..placed([0.0, 0.0], [1920.0, 1080.0]) });
        tracker.observe(placed([120.0, 60.0], [1280.0, 800.0]));

        let state = tracker.state().expect("the windowed frame was observed");
        assert_eq!(state.position, Some([120.0, 60.0]));
        assert!(!state.maximized);
    }

    #[test]
    fn other_modes_do_not_touch_the_bounds() {
        let frame = FrameGeometry { mode: WindowMode::Ignored, ..placed([1700.0, 700.0], [400.0, 225.0]) };
        let mut tracker = WindowTracker::new(WindowState::default());
        tracker.observe(placed([100.0, 50.0], [1280.0, 800.0]));
        tracker.observe(frame);

        assert_eq!(tracker.state(), Some(windowed()));
    }

    #[test]
    fn without_a_position_the_size_is_still_kept() {
        let mut tracker = WindowTracker::new(WindowState::default());
        tracker.observe(FrameGeometry { position: None, ..placed([0.0, 0.0], [1280.0, 800.0]) });

        let state = tracker.state().expect("the size was observed");
        assert_eq!(state.size, Some([1280.0, 800.0]));
        assert_eq!(state.position, None);
    }

    #[test]
    fn empty_tracker_saves_nothing() {
        assert_eq!(WindowTracker::new(WindowState::default()).state(), None);
    }

    #[test]
    fn fit_to_monitors_moves_only_a_window_on_no_monitor() {
        let primary = Rect::from_min_size(pos2(0.0, 0.0), vec2(1920.0, 1080.0));
        let left = Rect::from_min_size(pos2(-2560.0, 0.0), vec2(2560.0, 1440.0));
        let on_primary = Rect::from_min_size(pos2(100.0, 50.0), vec2(1280.0, 800.0));
        let on_left = Rect::from_min_size(pos2(-2000.0, 100.0), vec2(1280.0, 800.0));
        let gone = Rect::from_min_size(pos2(5000.0, 300.0), vec2(1280.0, 800.0));

        assert_eq!(fit_to_monitors(on_primary, &[primary]), None);
        assert_eq!(fit_to_monitors(on_left, &[primary, left]), None);
        assert_eq!(fit_to_monitors(gone, &[primary]), Some(pos2(320.0, 140.0)));
        assert_eq!(fit_to_monitors(gone, &[]), None);
    }

    #[test]
    fn oversized_window_fits_the_monitor_origin() {
        let primary = Rect::from_min_size(pos2(0.0, 0.0), vec2(1920.0, 1080.0));
        let huge = Rect::from_min_size(pos2(5000.0, 300.0), vec2(3000.0, 2000.0));

        assert_eq!(fit_to_monitors(huge, &[primary]), Some(pos2(0.0, 0.0)));
    }
}
