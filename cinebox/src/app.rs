//! Thin dispatcher: navigation + shared services. Screens own their state.

mod boot;
mod device;
pub(crate) mod nav;
pub(crate) mod routing;
mod shell;
mod tmdb;

use std::time::Duration;

use crate::platform::{self, DeviceEvent, Host};
use crate::screens::{
    CategoryScreen, DiscoverScreen, HomeScreen, LibraryScreen, MediaScreen, OnboardingScreen, PersonScreen,
    PlayerScreen, SearchScreen, SectionScreen, SettingsScreen, TorrentsScreen,
};
use crate::services::Services;
use crate::services::jobs;
use crate::theme::Theme;
use crate::widgets::search::SearchBar;
use crate::widgets::{chrome, focus};
use crate::window_state::DesktopWindow;

use nav::{Nav, Screen};
use tmdb::TmdbView;

pub(crate) struct App {
    nav: Nav,
    theme: Theme,
    services: Services,
    last_tmdb: TmdbView,
    home: HomeScreen,
    section: SectionScreen,
    category: CategoryScreen,
    discover: DiscoverScreen,
    library: LibraryScreen,
    search: SearchScreen,
    search_bar: SearchBar,
    settings_screen: SettingsScreen,
    onboarding: OnboardingScreen,
    media: MediaScreen,
    person: PersonScreen,
    torrents: TorrentsScreen,
    player: PlayerScreen,
    /// The window had focus last frame (see `pause_in_background`).
    foreground: bool,
    /// Taken from the device before the frame, acted on in `logic`.
    device_events: Vec<DeviceEvent>,
    /// The mouse's Forward button was pressed before this frame.
    is_forward_pressed: bool,
    /// Home was on screen last frame: a TorrServer sync starts on entering it.
    was_home: bool,
    /// Desktop window bounds saved on exit.
    window: Option<DesktopWindow>,
}

impl App {
    pub(crate) fn new(cc: &eframe::CreationContext<'_>, host: Host) -> Self {
        let platform_player = host.player.clone();
        let profile = host.profile;
        let theme = prepare(&cc.egui_ctx, host);

        let player = platform_player.or_else(|| boot::attach_mpv(cc));
        if let Some(player) = &player {
            let ctx = cc.egui_ctx.clone();
            player.on_change(Box::new(move || ctx.request_repaint()));
        }

        let mut app = Self::with_services(&cc.egui_ctx, theme, Services::boot(player));
        if profile.is_desktop_window() {
            app.window = Some(DesktopWindow::boot(cc));
        }

        app
    }

    /// The app on `host` with services made elsewhere: no settings file, database or player of its own.
    #[cfg(test)]
    pub(crate) fn for_tests(ctx: &egui::Context, host: Host, services: Services) -> Self {
        let theme = prepare(ctx, host);

        Self::with_services(ctx, theme, services)
    }

    #[cfg(test)]
    pub(crate) fn services_mut(&mut self) -> &mut Services {
        &mut self.services
    }

    #[cfg(test)]
    pub(crate) fn screen(&self) -> Screen {
        self.nav.current()
    }

    /// Home reads its shelves again, as after a change of TMDB settings.
    #[cfg(test)]
    pub(crate) fn reload_home(&mut self) {
        self.home.refresh();
    }

    fn with_services(ctx: &egui::Context, theme: Theme, mut services: Services) -> Self {
        let first_run = !services.settings.general.onboarded;
        if first_run {
            boot::adopt_system_language(&mut services);
        }

        let last_tmdb = TmdbView::from_settings(&services.settings);
        crate::i18n::apply(services.settings.general.language);

        let now = ctx.input(|i| i.time);
        services.announce_boot_problems(now);

        let mut onboarding = OnboardingScreen::default();
        if first_run {
            onboarding.open(&services, now);
        }
        let search_bar = SearchBar::with_history(boot::load_search_history(&services));

        Self {
            nav: Nav::new(),
            theme,
            services,
            last_tmdb,
            home: HomeScreen::default(),
            section: SectionScreen::default(),
            category: CategoryScreen::default(),
            discover: DiscoverScreen::default(),
            library: LibraryScreen::default(),
            search: SearchScreen::default(),
            search_bar,
            settings_screen: SettingsScreen::default(),
            onboarding,
            media: MediaScreen::default(),
            person: PersonScreen::default(),
            torrents: TorrentsScreen::default(),
            player: PlayerScreen::default(),
            foreground: true,
            device_events: Vec::new(),
            is_forward_pressed: false,
            was_home: false,
            window: None,
        }
    }

    /// A sync with TorrServer starts on every entry to home, the first frame included, and its result is
    /// taken in on whatever screen it finishes.
    fn sync_torrserver(&mut self, ctx: &egui::Context) {
        self.services.poll_torrserver_sync();

        let is_home = matches!(self.nav.current(), Screen::Home);
        let is_entering = is_home && !self.was_home;
        self.was_home = is_home;

        if is_entering {
            self.services.start_torrserver_sync(ctx.input(|i| i.time));
        }
    }

    /// Records the desktop window's windowed bounds; the player's fullscreen
    /// and floating stages leave them as they were.
    fn track_window(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        let profile = platform::profile(ctx);
        if !profile.is_desktop_window() {
            return;
        }

        let moved_by_player = self.player.fills_screen(profile);
        let Some(window) = &mut self.window else {
            return;
        };
        window.tick(ctx, frame, moved_by_player);
    }
}

/// Platform, theme, fonts and the async runtime, before anything else needs them.
fn prepare(ctx: &egui::Context, host: Host) -> Theme {
    let theme = Theme::dark().for_profile(host.profile);
    let fonts = host.fonts.clone();

    platform::install(ctx, host);
    theme.apply(ctx);

    crate::theme::fonts::install(ctx, &fonts);
    ctx.plugin_or_default::<egui_async::EguiAsyncPlugin>();

    theme
}

impl eframe::App for App {
    /// Clear wherever nothing is painted, so a video layer below the window shows there.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        chrome::release_after_os_grab(ctx, raw_input);
        let input = platform::take_input(ctx, raw_input);
        self.device_events.extend(input.events);
        self.is_forward_pressed |= input.is_forward;
        focus::begin_frame(ctx, raw_input);
    }

    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        platform::begin_frame(ctx);
        platform::set_overscan(ctx, self.services.settings.general.overscan);
        if !platform::profile(ctx).is_desktop_window() {
            self.pause_in_background(ctx);
        }

        self.handle_device_events(ctx);
        let net = jobs::net_config(&self.services.settings);
        let auto_check = self.services.settings.general.auto_check_updates;
        self.services.updates.maybe_check_on_startup(auto_check, &net, ctx);
        self.services.images.poll(ctx, &net, &self.services.settings.tmdb.proxy_url);

        self.services.drop_refused_keyless();
        self.sync_tmdb();
        self.sync_torrserver(ctx);

        if self.services.take_tmdb_reset() {
            self.forget_live_tmdb();
        }

        if self.services.take_home_refresh() {
            self.home.refresh();
        }

        if self.nav.current().is_player() {
            self.player.tick(&mut self.services, ctx);
            ctx.request_repaint_after(Duration::from_millis(250));
        }

        self.track_window(ctx, frame);
    }

    /// Writes the last windowed bounds for the next run.
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(window) = &mut self.window {
            window.save();
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        ui.ctx().plugin_or_default::<egui_async::EguiAsyncPlugin>();

        let theme = self.theme.clone();
        let escape = self.back_on_escape(ui);
        let forward = self.take_forward(ui);
        let window = self.show_window(ui, &theme);
        let action = window.chrome.or(escape).or(forward).or(window.screen);

        let ctx = ui.ctx().clone();
        self.onboarding.ui(&ctx, &mut self.services, &theme);

        self.services.toasts.show(&ctx, &theme);
        focus::end_frame(&ctx, &theme);
        platform::end_frame(&ctx);

        self.take_pending_play(&ctx);
        if let Some(action) = action {
            self.apply_nav(action, ui.input(|i| i.time), &ctx);
        }

        self.services.images.end_frame();
    }
}
