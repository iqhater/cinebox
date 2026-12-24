//! What a [`NavAction`] does to the screen stack, and where Back leads.

use egui::{Context, Key, Ui};
use tracing::error;

use super::App;
use super::nav::{NavAction, RailEntry, Restore, Screen};
use crate::platform;
use crate::services::db_block_on;
use crate::widgets::{focus, rail};

impl App {
    pub(super) fn apply_nav(&mut self, action: NavAction, now: f64, ctx: &Context) {
        let before = self.nav.current();
        self.nav.mark_focus(ctx.memory(egui::Memory::focused));
        self.apply_nav_action(action, now, ctx);

        let returned = self.nav.current() != before;
        if let Some(id) = self.nav.focus_mark().filter(|_| returned) {
            focus::return_to(ctx, id);
        }
    }

    fn apply_nav_action(&mut self, action: NavAction, now: f64, ctx: &Context) {
        match action {
            NavAction::OpenSettings => self.settings_screen.toggle(now),
            NavAction::OpenSettingsAt(page) => self.settings_screen.open_at(page, now),
            NavAction::OpenOnboarding => {
                self.settings_screen.close(now);
                self.onboarding.open(&self.services, now);
            }
            NavAction::GoBack => self.go_back(now, ctx),
            NavAction::GoForward => self.go_forward(),
            NavAction::OpenRail(entry) => {
                let screen = match entry {
                    RailEntry::Home => Screen::Home,
                    RailEntry::Section(section) => Screen::Section { section },
                    RailEntry::Library => Screen::Library,
                };
                self.nav.switch_top(screen);
            }
            NavAction::OpenCategory { id, items } => {
                self.nav.push(Screen::Category { id });
                self.category.seed(id, items);
            }
            NavAction::OpenDiscover { section, filters, open_filters } => {
                self.nav.push(Screen::Discover { section });
                self.discover.seed(section, filters);
                if open_filters {
                    self.discover.open_filters(now);
                }
            }
            NavAction::SetDiscoverFilters { section, filters } => self.discover.seed(section, filters),
            NavAction::OpenLibrary { list } => {
                self.nav.push(Screen::Library);
                self.library.seed(list);
            }
            NavAction::OpenSearch { query } => {
                self.search_bar.remember(&query);
                if let Some(db) = &self.services.db {
                    if let Err(error) = db_block_on(db.record_search(&query)) {
                        error!(%error, "failed to record search");
                    }
                }

                self.search.seed(&query);
                if matches!(self.nav.current(), Screen::Search) {
                    self.nav.clear_forward();
                } else {
                    self.nav.push(Screen::Search);
                }
            }
            NavAction::OpenMedia { item } => {
                self.nav.push_restore(Screen::Media { kind: item.kind, id: item.id }, Restore::Media(item.clone()));
                self.media.seed(item);
            }
            NavAction::OpenPerson { person } => {
                self.nav.push_restore(Screen::Person { id: person.id }, Restore::Person(person.clone()));
                self.person.seed(person);
            }
            NavAction::WatchTorrents => {
                let Screen::Media { kind, id } = self.nav.current() else {
                    return;
                };
                let Some(details) = self.media.ready() else {
                    return;
                };

                self.torrents.ensure_open(details, &self.services.settings.parser.default_quality);
                self.nav.push(Screen::Torrents { kind, id });
            }
        }
    }

    fn go_back(&mut self, now: f64, ctx: &Context) {
        if self.settings_screen.on_back(now) {
            return;
        }

        if self.nav.current().is_player() {
            let played = self.player.stop(&mut self.services, ctx);
            self.nav.pop_and_forget();
            if matches!(self.nav.current(), Screen::Torrents { .. }) {
                self.torrents.after_playback(&self.services, played);
            }
            return;
        }

        let on_media = matches!(self.nav.current(), Screen::Media { .. });
        if on_media && self.media.on_back() {
            return;
        }

        let on_discover = matches!(self.nav.current(), Screen::Discover { .. });
        if on_discover && self.discover.on_back(now) {
            return;
        }

        if self.torrents.on_back(now) {
            return;
        }

        if back_to_rail(ctx, self.nav.current()) {
            return;
        }

        let system_back = platform::profile(ctx).has_system_back();
        if self.nav.is_root() && system_back {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }

        let leaving_torrents = matches!(self.nav.current(), Screen::Torrents { .. });
        self.nav.pop();
        if leaving_torrents {
            self.media.back_from_torrents();
        }
    }

    fn go_forward(&mut self) {
        let Some(restore) = self.nav.forward() else {
            return;
        };

        match restore {
            Restore::None => {}
            Restore::Media(item) => self.media.restore(item),
            Restore::Person(person) => self.person.restore(person),
        }
    }

    /// The mouse's Forward button steps forward unless a modal or playback owns the screen.
    pub(super) fn take_forward(&mut self, ui: &Ui) -> Option<NavAction> {
        let is_forward = std::mem::take(&mut self.is_forward_pressed);
        let is_blocked = self.onboarding.is_open()
            || self.settings_screen.is_open()
            || self.nav.current().is_player()
            || egui::Popup::is_any_open(ui.ctx());

        (is_forward && !is_blocked).then_some(NavAction::GoForward)
    }

    /// Escape (Back on TV and on the mouse) goes back unless something on screen takes it first.
    pub(super) fn back_on_escape(&mut self, ui: &Ui) -> Option<NavAction> {
        let escape = ui.input(|i| i.key_pressed(Key::Escape));

        // The wizard is dismissed with its own "Set up later" button only.
        if !escape || self.onboarding.is_open() {
            return None;
        }

        let ctx = ui.ctx();
        let on_player = self.nav.current().is_player();

        // Escape closes an open dropdown; on TV, Back while typing only leaves the field.
        let popup_consumed = egui::Popup::is_any_open(ctx);
        let field_consumed = platform::profile(ctx).is_directional() && focus::was_editing(ctx);
        let search_consumed = self.search_bar.consume_escape(ctx);
        let player_consumed = on_player && self.player.consume_escape(ctx);
        let consumed = popup_consumed || field_consumed || search_consumed || player_consumed;

        (!consumed).then_some(NavAction::GoBack)
    }

    pub(super) fn take_pending_play(&mut self, ctx: &Context) {
        let req = self.torrents.take_play().or_else(|| self.media.take_play());
        let Some(req) = req else {
            return;
        };

        let id = req.card.id;
        let kind = req.card.kind;

        self.player.start(req, &mut self.services, ctx);
        self.nav.mark_focus(ctx.memory(egui::Memory::focused));
        self.nav.push(Screen::Player { kind, id });
    }
}

/// On a page opened from the side menu, Back first returns the D-pad to the
/// menu's current item, as Android TV asks of apps with side navigation.
pub(crate) fn back_to_rail(ctx: &Context, screen: Screen) -> bool {
    if !platform::profile(ctx).is_directional() {
        return false;
    }

    if !screen.is_rail_destination() {
        return false;
    }

    if rail::had_focus(ctx) {
        return false;
    }

    let Some(entry) = screen.rail_entry() else {
        return false;
    };

    rail::focus(ctx, entry);
    true
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use cinebox_core::{LibraryList, ListStatus, Store};

    use super::*;
    use crate::platform::{FontFiles, Host, NoDevice, Profile};
    use crate::services::Services;

    #[test]
    fn forward_returns_to_the_screen_left_by_back() -> Result<(), cinebox_core::StoreError> {
        let _guard = crate::i18n::lock_locale();
        let db = Arc::new(db_block_on(Store::memory())?);
        let ctx = Context::default();
        let host = Host {
            profile: Profile::desktop(),
            device: Arc::new(NoDevice),
            player: None,
            fonts: FontFiles::embedded(),
        };
        let mut app = App::for_tests(&ctx, host, Services::offline(db));

        app.apply_nav(NavAction::OpenLibrary { list: LibraryList::Status(ListStatus::Watching) }, 0.0, &ctx);
        assert_eq!(app.screen(), Screen::Library);

        app.apply_nav(NavAction::GoBack, 1.0, &ctx);
        assert_eq!(app.screen(), Screen::Home);

        app.apply_nav(NavAction::GoForward, 2.0, &ctx);
        assert_eq!(app.screen(), Screen::Library);

        Ok(())
    }
}
