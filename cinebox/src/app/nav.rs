use cinebox_core::{CatalogItem, CreditPerson, LibraryList, MediaKind, Section, TmdbId};
use cinebox_tmdb::ShelfId;

use crate::screens::discover::DiscoverFilters;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Screen {
    Home,
    Section { section: Section },
    Category { id: ShelfId },
    Discover { section: Section },
    Library,
    Search,
    Media { kind: MediaKind, id: TmdbId },
    Person { id: TmdbId },
    Torrents { kind: MediaKind, id: TmdbId },
    Player { kind: MediaKind, id: TmdbId },
}

/// A movie or series a detail screen shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MediaRef {
    pub(crate) kind: MediaKind,
    pub(crate) id: TmdbId,
}

/// Top-level destination in the side rail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RailEntry {
    Home,
    Section(Section),
    Library,
}

impl Screen {
    /// Browse screens get the side rail on phones and tablets; desktop and TV keep it on every screen but playback.
    #[must_use]
    pub(crate) const fn shows_rail(self) -> bool {
        matches!(
            self,
            Self::Home
                | Self::Section { .. }
                | Self::Category { .. }
                | Self::Discover { .. }
                | Self::Library
                | Self::Search
        )
    }

    #[must_use]
    pub(crate) const fn is_player(self) -> bool {
        matches!(self, Self::Player { .. })
    }

    /// Opened from the side menu itself rather than from another screen.
    #[must_use]
    pub(crate) const fn is_rail_destination(self) -> bool {
        matches!(self, Self::Home | Self::Section { .. } | Self::Library)
    }

    /// Rail entry highlighted while this screen is shown.
    #[must_use]
    pub(crate) const fn rail_entry(self) -> Option<RailEntry> {
        match self {
            Self::Home => Some(RailEntry::Home),
            Self::Section { section } | Self::Discover { section } => Some(RailEntry::Section(section)),
            Self::Category { id } => Some(shelf_rail_entry(id)),
            Self::Library => Some(RailEntry::Library),
            Self::Search | Self::Media { .. } | Self::Person { .. } | Self::Torrents { .. } | Self::Player { .. } => {
                None
            }
        }
    }
}

/// A shelf opened in full stays under the menu entry it came from.
const fn shelf_rail_entry(id: ShelfId) -> RailEntry {
    match id {
        ShelfId::Home(_) => RailEntry::Home,
        ShelfId::Section(section, _) => RailEntry::Section(section),
    }
}

/// Settings page that a "fix it" button on an error or empty state jumps to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingsPage {
    General,
    Parser,
    TorrServer,
    Tmdb,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum NavAction {
    OpenSettings,
    OpenSettingsAt(SettingsPage),
    OpenOnboarding,
    GoBack,
    GoForward,
    OpenRail(RailEntry),
    OpenCategory { id: ShelfId, items: Vec<CatalogItem> },
    OpenDiscover { section: Section, filters: DiscoverFilters, open_filters: bool },
    SetDiscoverFilters { section: Section, filters: DiscoverFilters },
    OpenLibrary { list: LibraryList },
    OpenSearch { query: String },
    OpenMedia { item: CatalogItem },
    OpenPerson { person: CreditPerson },
    WatchTorrents,
}

/// What a screen needs to be shown again when Forward returns to it.
///
/// Most screens keep their state while in history; media and person pages
/// share one screen each, so visiting another title replaces the page.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Restore {
    None,
    Media(CatalogItem),
    Person(CreditPerson),
}

#[derive(Debug, Clone)]
struct Entry {
    screen: Screen,
    /// Widget focused on this screen when the next one opened, so Back on a remote
    /// and Forward land where the user left off.
    focus: Option<egui::Id>,
    restore: Restore,
}

#[derive(Debug, Clone)]
pub(crate) struct Nav {
    history: Vec<Entry>,
    /// Where in `history` the current screen sits; entries after it are Forward's.
    index: usize,
}

impl Nav {
    pub(crate) fn new() -> Self {
        let home = Entry { screen: Screen::Home, focus: None, restore: Restore::None };
        Self { history: vec![home], index: 0 }
    }

    pub(crate) fn current(&self) -> Screen {
        self.history.get(self.index).map_or(Screen::Home, |entry| entry.screen)
    }

    /// Nothing to go back to.
    pub(crate) fn is_root(&self) -> bool {
        self.index == 0
    }

    pub(crate) fn push(&mut self, screen: Screen) {
        self.push_restore(screen, Restore::None);
    }

    pub(crate) fn push_restore(&mut self, screen: Screen, restore: Restore) {
        self.clear_forward();
        if self.current() == screen {
            return;
        }

        self.history.push(Entry { screen, focus: None, restore });
        self.index = self.history.len() - 1;
    }

    pub(crate) fn pop(&mut self) {
        if self.index > 0 {
            self.index -= 1;
        }
    }

    /// Back from a screen that must not be reached again by Forward (playback).
    pub(crate) fn pop_and_forget(&mut self) {
        if self.index == 0 {
            return;
        }

        self.history.truncate(self.index);
        self.index -= 1;
    }

    /// Move to the next entry after Back; `None` when there is none.
    pub(crate) fn forward(&mut self) -> Option<Restore> {
        let next = self.index + 1;
        let restore = self.history.get(next)?.restore.clone();
        self.index = next;
        Some(restore)
    }

    /// A new visit on the current screen drops what Forward could have reached.
    pub(crate) fn clear_forward(&mut self) {
        self.history.truncate(self.index + 1);
    }

    /// Jump to a top-level screen: the stack becomes `[Home, screen]`, so Back returns Home.
    pub(crate) fn switch_top(&mut self, screen: Screen) {
        self.history.truncate(1);
        self.index = 0;
        self.push(screen);
    }

    /// Remember the focused widget of the current screen.
    pub(crate) fn mark_focus(&mut self, id: Option<egui::Id>) {
        if let Some(entry) = self.history.get_mut(self.index) {
            entry.focus = id;
        }
    }

    /// Focus remembered for the current screen.
    pub(crate) fn focus_mark(&self) -> Option<egui::Id> {
        self.history.get(self.index).and_then(|entry| entry.focus)
    }
}

impl Default for Nav {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_is_root_and_back_stops_there() {
        let mut nav = Nav::new();

        assert_eq!(nav.current(), Screen::Home);

        nav.pop();
        assert_eq!(nav.current(), Screen::Home);

        let movie = Screen::Media { kind: MediaKind::Movie, id: TmdbId::new(1) };

        nav.push(movie);
        assert_eq!(nav.current(), movie);

        nav.push(movie);
        assert_eq!(nav.history.len(), 2);

        nav.pop();
        assert_eq!(nav.current(), Screen::Home);
    }

    #[test]
    fn media_and_person_stack() {
        let mut nav = Nav::new();
        let movie = Screen::Media { kind: MediaKind::Movie, id: TmdbId::new(1) };

        let person = Screen::Person { id: TmdbId::new(7) };
        let other = Screen::Media { kind: MediaKind::Tv, id: TmdbId::new(2) };

        nav.push(movie);
        nav.push(person);
        nav.push(other);
        assert_eq!(nav.current(), other);

        nav.pop();
        assert_eq!(nav.current(), person);

        nav.pop();
        assert_eq!(nav.current(), movie);

        nav.pop();
        assert_eq!(nav.current(), Screen::Home);
    }

    #[test]
    fn torrents_stack_on_media() {
        let mut nav = Nav::new();
        let movie = Screen::Media { kind: MediaKind::Movie, id: TmdbId::new(1) };

        let torrents = Screen::Torrents { kind: MediaKind::Movie, id: TmdbId::new(1) };

        nav.push(movie);
        nav.push(torrents);
        assert_eq!(nav.current(), torrents);

        nav.pop();
        assert_eq!(nav.current(), movie);
    }

    #[test]
    fn player_stacks_on_torrents() {
        let mut nav = Nav::new();
        let torrents = Screen::Torrents { kind: MediaKind::Movie, id: TmdbId::new(1) };

        let player = Screen::Player { kind: MediaKind::Movie, id: TmdbId::new(1) };

        nav.push(torrents);
        nav.push(player);
        assert_eq!(nav.current(), player);

        nav.pop();
        assert_eq!(nav.current(), torrents);
    }

    #[test]
    fn focus_mark_returns_with_its_screen() {
        let mut nav = Nav::new();
        let poster = egui::Id::new("poster");

        nav.mark_focus(Some(poster));
        nav.push(Screen::Library);
        assert_eq!(nav.focus_mark(), None);

        nav.pop();
        assert_eq!(nav.focus_mark(), Some(poster));
        assert!(nav.is_root());
    }

    #[test]
    fn category_stacks_on_home() {
        let mut nav = Nav::new();
        let category = Screen::Category { id: ShelfId::Home(cinebox_core::HomeRowId::NowPlaying) };

        nav.push(category);
        assert_eq!(nav.current(), category);

        nav.pop();
        assert_eq!(nav.current(), Screen::Home);
    }

    mod switch_top {
        use super::*;

        #[test]
        fn back_from_switched_section_returns_home() {
            let mut nav = Nav::new();
            nav.switch_top(Screen::Section { section: Section::Movies });

            nav.push(Screen::Media { kind: MediaKind::Movie, id: TmdbId::new(1) });

            nav.switch_top(Screen::Section { section: Section::Tv });

            nav.pop();
            assert_eq!(nav.current(), Screen::Home);
        }

        #[test]
        fn switching_to_home_leaves_only_root() {
            let mut nav = Nav::new();

            nav.push(Screen::Library);
            nav.switch_top(Screen::Home);

            let screens: Vec<_> = nav.history.iter().map(|entry| entry.screen).collect();
            assert_eq!(screens, vec![Screen::Home]);
        }
    }

    #[test]
    fn search_stacks_on_home_and_does_not_duplicate() {
        let mut nav = Nav::new();

        nav.push(Screen::Search);
        assert_eq!(nav.current(), Screen::Search);
        assert_eq!(nav.history.len(), 2);

        nav.push(Screen::Search);
        assert_eq!(nav.history.len(), 2);

        nav.pop();
        assert_eq!(nav.current(), Screen::Home);
    }

    mod forward {
        use super::*;

        fn movie(id: u32) -> Screen {
            Screen::Media { kind: MediaKind::Movie, id: TmdbId::new(id) }
        }

        #[test]
        fn back_keeps_the_screen_for_forward() {
            let mut nav = Nav::new();
            let first = movie(1);
            let second = movie(2);

            nav.push(first);
            nav.push(second);
            nav.pop();
            assert!(!nav.is_root());
            assert_eq!(nav.current(), first);

            nav.forward();
            assert_eq!(nav.current(), second);
            assert_eq!(nav.forward(), None);
        }

        #[test]
        fn forward_stops_at_home_and_back_keeps_its_entries() {
            let mut nav = Nav::new();
            let first = movie(1);
            let second = movie(2);

            nav.push(first);
            nav.push(second);
            nav.pop();
            nav.pop();
            assert!(nav.is_root());
            assert_eq!(nav.current(), Screen::Home);

            nav.forward();
            assert_eq!(nav.current(), first);
            nav.forward();
            assert_eq!(nav.current(), second);
        }

        #[test]
        fn a_new_screen_drops_what_forward_could_reach() {
            let mut nav = Nav::new();
            nav.push(movie(1));
            nav.push(movie(2));
            nav.pop();

            nav.push(Screen::Library);

            assert_eq!(nav.current(), Screen::Library);
            assert_eq!(nav.forward(), None);
        }

        #[test]
        fn switch_top_drops_what_forward_could_reach() {
            let mut nav = Nav::new();
            nav.push(movie(1));
            nav.pop();

            nav.switch_top(Screen::Section { section: Section::Movies });

            assert_eq!(nav.forward(), None);
        }

        #[test]
        fn clearing_forward_keeps_the_current_screen() {
            let mut nav = Nav::new();
            let search = Screen::Search;
            nav.push(search);
            nav.push(movie(1));
            nav.pop();

            nav.clear_forward();

            assert_eq!(nav.current(), search);
            assert_eq!(nav.forward(), None);
        }

        #[test]
        fn forgotten_playback_is_not_reached_by_forward() {
            let mut nav = Nav::new();
            let torrents = Screen::Torrents { kind: MediaKind::Movie, id: TmdbId::new(1) };
            let player = Screen::Player { kind: MediaKind::Movie, id: TmdbId::new(1) };

            nav.push(torrents);
            nav.push(player);
            nav.pop_and_forget();

            assert_eq!(nav.current(), torrents);
            assert_eq!(nav.forward(), None);
        }

        #[test]
        fn forward_returns_the_restore() {
            let item = CatalogItem {
                id: TmdbId::new(1),
                kind: MediaKind::Movie,
                title: String::from("Dune"),
                year: Some(2021),
                vote: None,
                poster_path: None,
            };
            let mut nav = Nav::new();
            let screen = Screen::Media { kind: item.kind, id: item.id };
            nav.push_restore(screen, Restore::Media(item.clone()));
            nav.pop();

            assert_eq!(nav.forward(), Some(Restore::Media(item)));
        }
    }
}
