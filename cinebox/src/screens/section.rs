//! Section hub: themed shelves for movies, cartoons, TV, or anime, plus genre shortcuts.

use std::collections::HashMap;

use cinebox_core::{Section, language_key};
use cinebox_tmdb::{DiscoverSort, ShelfRow, genres_for};
use egui::{Ui, vec2};

use super::discover::{self, DiscoverFilters};
use super::gate;
use super::shelf::{Shelf, shelf};
use super::swr::{Cached, Swr};
use crate::app::nav::NavAction;
use crate::i18n::errors::UserError;
use crate::platform;
use crate::services::Services;
use crate::services::jobs;
use crate::theme::Theme;
use crate::widgets::button::{self, Opts};
use crate::widgets::heading;
use crate::widgets::page_state::{ErrorChoice, error_page};
use crate::widgets::{self, chips, scroll};

type SectionCache = Cached<Vec<ShelfRow>, (Vec<ShelfRow>, bool)>;

#[derive(Default)]
pub(crate) struct SectionScreen {
    caches: HashMap<Section, SectionCache>,
}

/// What a section page shows: its section and the filters kept for it in discover.
#[derive(Clone, Copy)]
pub(crate) struct SectionView<'a> {
    pub section: Section,
    pub filters: Option<&'a DiscoverFilters>,
}

impl SectionScreen {
    pub(crate) fn ui(
        &mut self,
        ui: &mut Ui,
        svc: &mut Services,
        theme: &Theme,
        view: SectionView<'_>,
    ) -> Option<NavAction> {
        let SectionView { section, filters: active_filters } = view;
        if let Some(problem) = gate::tmdb_key_problem(&svc.settings) {
            return gate::tmdb_key(ui, theme, problem);
        }

        let cache = self.caches.entry(section).or_default();
        cache.sync_lang(svc.settings.general.language);

        let lang = language_key(Some(svc.settings.general.language.tmdb_code())).to_owned();
        let db = svc.db.clone();
        let hydrated = cache.hydrate(async move { jobs::cached_section(db?, lang, section).await });
        if !hydrated {
            widgets::page_spinner(ui, theme);
            return None;
        }

        let fresh = cache.disk.as_ref().is_some_and(|(_, fresh)| *fresh);
        let tmdb = svc.tmdb_ctx();
        let store = svc.db.clone();
        let outcome = cache.resolve(fresh, move || jobs::load_section(tmdb, section, store));

        let rows = match outcome.view {
            Swr::Live => match cache.bind.read() {
                Some(Ok(rows)) => Some(rows.as_slice()),
                _ => None,
            },
            Swr::Disk => cache.disk.as_ref().map(|(rows, _)| rows.as_slice()),
            Swr::Failed => {
                let error = UserError::from_read(cache.bind.read().as_ref());
                let choice = error_page(ui, theme, &error);
                if choice == Some(ErrorChoice::Retry) {
                    cache.retry();
                }
                return choice.and_then(ErrorChoice::nav);
            }
            Swr::Pending => {
                widgets::page_spinner(ui, theme);
                return None;
            }
        };

        let mut action = None;
        scroll::vertical(ui, ("section-page", section.as_key()), |ui| {
            action = header(ui, section, theme, active_filters);

            for row in rows.unwrap_or_default() {
                if !row.id.is_remote() && row.items.is_empty() {
                    continue;
                }

                let section_shelf = Shelf { id: row.id, items: &row.items, error: row.error.as_deref() };
                let nav = shelf(ui, &section_shelf, svc, theme);
                if nav.is_some() {
                    action = nav;
                }
            }
        });

        action
    }
}

impl super::LiveTmdb for SectionScreen {
    fn forget_live(&mut self) {
        for cache in self.caches.values_mut() {
            cache.reset();
        }
        self.caches.clear();
    }
}

fn header(ui: &mut Ui, section: Section, theme: &Theme, active_filters: Option<&DiscoverFilters>) -> Option<NavAction> {
    let mut action = None;
    let kind = section.primary_kind();
    let filter_count = active_filters.map_or(0, |filters| filters.filter_count(section));
    let option_kind = active_filters.map_or(kind, |filters| filters.kind);
    let mut sort = active_filters.map_or(DiscoverSort::Popular, |filters| filters.sort);

    heading::page(ui, theme, crate::i18n::section_title(section).as_ref());

    scroll::horizontal(ui, ("section-genres", section.as_key()), |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;

            for genre in genres_for(kind) {
                let name = crate::i18n::genre_name(*genre);
                let active = active_filters.is_some_and(|filters| filters.genres.contains(genre));
                if button::label(ui, theme, name.as_ref(), Opts::chip(active).pill().medium()) {
                    let mut filters = DiscoverFilters::with_genre(kind, *genre);
                    filters.sort = sort;
                    action = Some(NavAction::OpenDiscover { section, filters, open_filters: false });
                }
            }
        });
    });

    ui.add_space(8.0);
    widgets::horizontal_rule(ui, theme);
    ui.add_space(8.0);

    let is_compact = platform::compact(ui.ctx()).is_some();
    let height = if is_compact { button::TOUCH_H } else { button::CHIP_H };
    let filters_min_w = if is_compact { button::CHIP_MIN_W } else { discover::FILTERS_BTN_W };

    let active_line = |row_ui: &mut Ui, out: &mut Option<NavAction>| {
        let Some(active) = active_filters else { return };
        if filter_count == 0 {
            return;
        }

        let mut draft = active.clone();
        discover::active_filter_line(row_ui, section, &mut draft, theme);
        if draft != *active {
            *out = Some(NavAction::SetDiscoverFilters { section, filters: draft });
        }
    };

    let mut controls = |row_ui: &mut Ui, out: &mut Option<NavAction>| {
        if discover::sort_combo(row_ui, theme, &mut sort, option_kind, height) {
            let mut filters = active_filters.cloned().unwrap_or_else(|| DiscoverFilters::new(option_kind));
            filters.sort = sort;
            *out = Some(NavAction::OpenDiscover { section, filters, open_filters: false });
        }

        if discover::filters_button(row_ui, theme, false, filter_count, vec2(filters_min_w, height)) {
            let filters = active_filters.cloned().unwrap_or_else(|| DiscoverFilters::new(option_kind));
            *out = Some(NavAction::OpenDiscover { section, filters, open_filters: true });
        }
    };

    if is_compact {
        ui.horizontal(|row_ui| {
            row_ui.spacing_mut().item_spacing.x = 6.0;
            controls(row_ui, &mut action);
        });
        if filter_count > 0 {
            ui.add_space(6.0);
            chips::row(ui, |row_ui| active_line(row_ui, &mut action));
        }
    } else {
        ui.horizontal(|row_ui| {
            row_ui.spacing_mut().item_spacing.x = 6.0;
            if filter_count > 0 {
                active_line(row_ui, &mut action);
                row_ui.add_space(10.0);
            }
            controls(row_ui, &mut action);
        });
    }

    action
}
