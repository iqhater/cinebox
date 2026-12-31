//! Discover: a TMDB `discover` grid scoped to one section, with genre, country, platform, studio, decade, rating,
//! and sort filters.

mod countries;

use cinebox_core::{MediaKind, Section, UiLanguage, tmdb_image_url};
use cinebox_tmdb::{
    BrandLogos, Date, DiscoverQuery, DiscoverSort, PLATFORMS, Platform, STUDIOS, Studio, genres_for, tv_status,
};
use egui::{Align, Color32, Image, Layout, Rect, RichText, Sense, Ui, Vec2, WidgetInfo, WidgetType, pos2, vec2};
use egui_async::Bind;
use egui_material_icons::icons::{ICON_CLOSE, ICON_REFRESH, ICON_TUNE};
use rust_i18n::t;

use super::gate;
use crate::app::nav::NavAction;
use crate::platform;
use crate::screens::paged::{GridView, PagedGrid};
use crate::services::Services;
use crate::services::images::ImageCache;
use crate::services::jobs;
use crate::theme::Theme;
use crate::widgets::button::{self, Opts};
use crate::widgets::combo::Choices;
use crate::widgets::drawer::Overlay;
use crate::widgets::heading;
use crate::widgets::text;
use crate::widgets::{self, chips, combo, multiselect, scroll};

pub(super) const FILTERS_BTN_W: f32 = 152.0;
const RATINGS: [u8; 3] = [6, 7, 8];
/// Rating filters without a vote floor surface titles rated by a handful of people.
const RATING_FILTER_MIN_VOTES: u32 = 50;
const TOGGLE_W: f32 = 44.0;
const TOGGLE_H: f32 = 26.0;
/// Max logo box in the filter chips; wide studio wordmarks fit beside the label.
const FILTER_LOGO: Vec2 = vec2(32.0, 16.0);

/// Logo textures available to the filter chips.
#[derive(Clone, Copy)]
struct BrandLook<'a> {
    images: &'a ImageCache,
    logos: Option<&'a BrandLogos>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Decade {
    From(i32),
    Before1980,
}

impl Decade {
    pub(crate) const ALL: [Self; 6] =
        [Self::From(2020), Self::From(2010), Self::From(2000), Self::From(1990), Self::From(1980), Self::Before1980];

    fn range(self) -> (Option<Date>, Option<Date>) {
        match self {
            Self::From(year) => (Some(Date::jan1(year)), Some(Date::dec31(year + 9))),
            Self::Before1980 => (None, Some(Date::dec31(1979))),
        }
    }

    fn label(self) -> String {
        match self {
            Self::From(year) => t!("discover.decade_n", year = year).into_owned(),
            Self::Before1980 => t!("discover.earlier").into_owned(),
        }
    }
}

/// Whether the selected countries are shown or filtered out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum CountryMode {
    #[default]
    Include,
    Exclude,
}

/// "Completed series only" only applies to series and anime series.
fn supports_completed(section: Section, kind: MediaKind) -> bool {
    kind == MediaKind::Tv && matches!(section, Section::Tv | Section::Anime)
}

/// TMDB takes one watch region per request. Russian catalogues only list local services,
/// so use RU only when every chosen platform is Russian; otherwise US.
fn movie_watch_region(platforms: &[Platform]) -> &'static str {
    if platforms.iter().all(|platform| platform.region == "RU") { "RU" } else { "US" }
}

/// User-chosen filters. Section scoping (animation, anime language) is added by [`Self::query`].
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DiscoverFilters {
    pub kind: MediaKind,
    pub genres: Vec<u32>,
    pub decade: Option<Decade>,
    pub min_vote: Option<u8>,
    pub countries: Vec<&'static str>,
    pub country_mode: CountryMode,
    pub platforms: Vec<Platform>,
    pub studios: Vec<Studio>,
    pub completed_only: bool,
    pub hide_watched: bool,
    pub sort: DiscoverSort,
}

impl DiscoverFilters {
    pub(crate) fn new(kind: MediaKind) -> Self {
        Self {
            kind,
            genres: Vec::new(),
            decade: None,
            min_vote: None,
            countries: Vec::new(),
            country_mode: CountryMode::Include,
            platforms: Vec::new(),
            studios: Vec::new(),
            completed_only: false,
            hide_watched: false,
            sort: DiscoverSort::Popular,
        }
    }

    pub(crate) fn with_genre(kind: MediaKind, genre: u32) -> Self {
        Self { genres: vec![genre], ..Self::new(kind) }
    }

    pub(crate) fn query(&self, section: Section) -> DiscoverQuery {
        let mut query = DiscoverQuery::for_section(section, self.kind);
        query.genres.extend_from_slice(&self.genres);
        query.sort = self.sort;

        if let Some(decade) = self.decade {
            (query.released_from, query.released_to) = decade.range();
        }

        if let Some(vote) = self.min_vote {
            query.vote_min = Some(f32::from(vote));
            query.vote_count_min = Some(RATING_FILTER_MIN_VOTES);
        }

        match self.country_mode {
            CountryMode::Include => query.origin_countries.extend(self.countries.iter().copied()),
            CountryMode::Exclude => {
                let others = countries::ALL_TMDB.iter().copied().filter(|code| !self.countries.contains(code));
                query.origin_countries.extend(others);
                query.exclude_origin_countries.extend(self.countries.iter().copied());
            }
        }

        if !self.platforms.is_empty() {
            match self.kind {
                MediaKind::Tv => query.networks.extend(self.platforms.iter().map(|platform| platform.network_id)),
                MediaKind::Movie | MediaKind::Person => {
                    query.watch_providers.extend(self.platforms.iter().map(|platform| platform.provider_id));
                    query.watch_region = Some(movie_watch_region(&self.platforms));
                }
            }
        }

        query.companies.extend(self.studios.iter().flat_map(|studio| studio.company_ids.iter().copied()));

        if self.completed_only && supports_completed(section, self.kind) {
            query.tv_status = Some(tv_status::ENDED);
        }

        query
    }

    /// Filters set away from the section's defaults, for the button badge.
    pub(super) fn filter_count(&self, section: Section) -> usize {
        usize::from(self.kind != section.primary_kind())
            + usize::from(!self.genres.is_empty())
            + usize::from(self.decade.is_some())
            + usize::from(self.min_vote.is_some())
            + usize::from(!self.countries.is_empty())
            + usize::from(!self.platforms.is_empty())
            + usize::from(!self.studios.is_empty())
            + usize::from(self.completed_only && supports_completed(section, self.kind))
            + usize::from(self.hide_watched)
    }

    /// Back to the panel's defaults, keeping the chosen sort.
    fn reset_filters(&mut self, section: Section) {
        let sort = self.sort;
        *self = Self::new(section.primary_kind());
        self.sort = sort;
    }

    /// Drop choices the current kind cannot use (TV genres differ; TV has no box office).
    fn fit_kind(&mut self, section: Section) {
        let offered = genres_for(self.kind);
        self.genres.retain(|genre| offered.contains(genre));

        if !DiscoverSort::available(self.kind).contains(&self.sort) {
            self.sort = DiscoverSort::Popular;
        }

        if !supports_completed(section, self.kind) {
            self.completed_only = false;
        }
    }
}

pub(crate) struct DiscoverScreen {
    section: Option<Section>,
    filters: DiscoverFilters,
    grid: PagedGrid,
    drawer: Overlay,
    lang: Option<UiLanguage>,
    is_scroll_reset: bool,
    logos: Bind<BrandLogos, jobs::JobError>,
}

impl Default for DiscoverScreen {
    fn default() -> Self {
        Self {
            section: None,
            filters: DiscoverFilters::new(MediaKind::Movie),
            grid: PagedGrid::default(),
            drawer: Overlay::default(),
            lang: None,
            is_scroll_reset: false,
            logos: Bind::new(true),
        }
    }
}

impl DiscoverScreen {
    pub(crate) fn seed(&mut self, section: Section, filters: DiscoverFilters) {
        self.section = Some(section);
        self.filters = filters;
        self.grid.reset();
        self.drawer.snap_shut();
        self.is_scroll_reset = true;
    }

    /// Escape / Back closes the filter drawer first.
    pub(crate) fn on_back(&mut self, now: f64) -> bool {
        self.drawer.on_back(now)
    }

    pub(crate) fn open_filters(&mut self, now: f64) {
        self.drawer.begin_open(now);
    }

    /// Filters kept for `section`, so a section page can show the same controls and badge.
    pub(crate) fn filters_for(&self, section: Section) -> Option<&DiscoverFilters> {
        (self.section == Some(section)).then_some(&self.filters)
    }

    pub(crate) fn ui(&mut self, ui: &mut Ui, svc: &mut Services, theme: &Theme, section: Section) -> Option<NavAction> {
        if let Some(problem) = gate::tmdb_key_problem(&svc.settings) {
            return gate::tmdb_key(ui, theme, problem);
        }

        if self.section != Some(section) {
            self.seed(section, DiscoverFilters::new(section.primary_kind()));
        }

        let lang = svc.settings.general.language;
        if self.lang.is_some_and(|seen| seen != lang) {
            self.grid.reset();
        }

        self.lang = Some(lang);
        if self.filters.hide_watched {
            self.grid.items.retain(|item| !svc.is_hidden_watched(item.kind, item.id));
        }

        let need_logos =
            self.drawer.is_open() || !self.filters.platforms.is_empty() || !self.filters.studios.is_empty();
        let brand_logos = if need_logos {
            self.logos
                .read_or_request(|| jobs::load_brand_logos(svc.tmdb_ctx(), svc.db.clone()))
                .and_then(|result| result.as_ref().ok())
                .cloned()
        } else {
            None
        };

        let before = self.filters.clone();
        let filters = &mut self.filters;
        let look = BrandLook { images: &svc.images, logos: brand_logos.as_ref() };

        let drawer = &mut self.drawer;
        let view = GridView {
            scroll_salt: ("discover-page", section.as_key()),
            is_scroll_reset: std::mem::take(&mut self.is_scroll_reset),
            header: |header_ui: &mut Ui| header(header_ui, section, filters, drawer, theme),
        };

        let out = self.grid.ui(ui, svc, theme, view);
        let mut overlay = std::mem::take(&mut self.drawer);
        let mut close_requested = false;

        overlay.paint(ui, theme, "cinebox-discover-filters", |ui, theme| {
            close_requested = filters_drawer(ui, section, &mut self.filters, look, theme);
        });

        self.drawer = overlay;
        if close_requested {
            self.drawer.begin_close(ui.input(|i| i.time));
        }

        if self.filters != before {
            self.filters.fit_kind(section);
            self.grid.reset();
            self.is_scroll_reset = true;
            return out.action;
        }

        if out.is_page_wanted {
            let tmdb = svc.tmdb_ctx();
            let query = self.filters.query(section);
            let watched = self.filters.hide_watched.then(|| svc.watched_snapshot());
            self.grid.request(move |page| jobs::load_discover_page(tmdb, query, page, watched));
        }

        out.action
    }
}

impl super::LiveTmdb for DiscoverScreen {
    fn forget_live(&mut self) {
        self.lang = None;
        self.grid.reset();
        self.logos.clear();
    }
}

fn header(ui: &mut Ui, section: Section, filters: &mut DiscoverFilters, drawer: &mut Overlay, theme: &Theme) {
    ui.add_space(heading::PAGE_TOP);
    ui.horizontal(|ui| {
        ui.label(text::title(theme, t!("discover.title").as_ref(), theme.text_heading));
        ui.label(
            RichText::new(crate::i18n::section_title(section).as_ref())
                .font(theme.title_font(theme.text_heading))
                .color(theme.muted),
        );
    });

    ui.add_space(10.0);
    scroll::horizontal(ui, ("discover-strip", section.as_key()), |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if section.kinds().len() > 1 {
                kind_chips(ui, theme, section, &mut filters.kind);
                ui.separator();
            }
            genre_chips(ui, theme, filters);
        });
    });

    ui.add_space(8.0);
    widgets::horizontal_rule(ui, theme);
    ui.add_space(8.0);
    filter_bar(ui, section, filters, drawer, theme);
    ui.add_space(12.0);
}

/// Applied filters, then sort and the filters button to their right.
/// A phone is too narrow for both, so the controls take their own row above the chips.
fn filter_bar(ui: &mut Ui, section: Section, filters: &mut DiscoverFilters, drawer: &mut Overlay, theme: &Theme) {
    let is_compact = platform::compact(ui.ctx()).is_some();
    let count = filters.filter_count(section);

    if is_compact {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            sort_combo(ui, theme, &mut filters.sort, filters.kind, button::TOUCH_H);
            if filters_button(ui, theme, drawer.is_open(), count, vec2(button::CHIP_MIN_W, button::TOUCH_H)) {
                drawer.toggle(ui.input(|i| i.time));
            }
        });

        if count > 0 {
            ui.add_space(6.0);
            chips::row(ui, |ui| active_filter_line(ui, section, filters, theme));
        }
        return;
    }

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if count > 0 {
            active_filter_line(ui, section, filters, theme);
            ui.add_space(10.0);
        }

        sort_combo(ui, theme, &mut filters.sort, filters.kind, combo::HEIGHT);
        if filters_button(ui, theme, drawer.is_open(), count, vec2(FILTERS_BTN_W, combo::HEIGHT)) {
            drawer.toggle(ui.input(|i| i.time));
        }
    });
}

fn kind_chips(ui: &mut Ui, theme: &Theme, section: Section, kind: &mut MediaKind) {
    for option in section.kinds() {
        let label = crate::i18n::kind_label(*option);
        if filter_chip(ui, theme, label.as_ref(), *kind == *option) {
            *kind = *option;
        }
    }
}

/// "All genres" plus one toggle per genre; lays out in whatever row or wrap the caller opened.
fn genre_chips(ui: &mut Ui, theme: &Theme, filters: &mut DiscoverFilters) {
    let all = t!("discover.all_genres");
    if filter_chip(ui, theme, all.as_ref(), filters.genres.is_empty()) {
        filters.genres.clear();
    }

    for genre in genres_for(filters.kind) {
        let name = crate::i18n::genre_name(*genre);
        let active = filters.genres.contains(genre);
        if filter_chip(ui, theme, name.as_ref(), active) {
            chips::toggle(&mut filters.genres, *genre);
        }
    }
}

fn filter_chip(ui: &mut Ui, theme: &Theme, label: &str, active: bool) -> bool {
    button::label(ui, theme, label, Opts::chip(active).pill().medium())
}

/// Removable chips for the drawer filters, with a link that clears them all.
pub(super) fn active_filter_line(ui: &mut Ui, section: Section, filters: &mut DiscoverFilters, theme: &Theme) {
    if let Some(decade) = filters.decade
        && removable_chip(ui, theme, &decade.label())
    {
        filters.decade = None;
    }

    if let Some(vote) = filters.min_vote
        && removable_chip(ui, theme, &format!("{vote}+"))
    {
        filters.min_vote = None;
    }

    if filters.filter_count(section) == 0 {
        return;
    }

    let label = t!("discover.reset_all");
    let pad_y = button::icon_label_pad_y(ui, theme, ICON_REFRESH, button::CHIP_H);
    let opts = Opts::link(vec2(0.0, button::CHIP_H)).pill().pad_y(pad_y).medium();
    if button::icon_label(ui, theme, ICON_REFRESH, label.as_ref(), opts) {
        filters.reset_filters(section);
    }
}

fn removable_chip(ui: &mut Ui, theme: &Theme, label: &str) -> bool {
    let pad_y = button::icon_label_pad_y(ui, theme, ICON_CLOSE, button::CHIP_H);
    let opts = Opts::secondary(vec2(button::CHIP_MIN_W, button::CHIP_H)).pill().pad_y(pad_y).medium();

    button::label_icon(ui, theme, label, ICON_CLOSE, opts)
}

pub(super) fn filters_button(ui: &mut Ui, theme: &Theme, open: bool, count: usize, size: Vec2) -> bool {
    let title = t!("discover.filters");
    let pad_y = button::icon_label_pad_y(ui, theme, ICON_TUNE, size.y);
    let opts = Opts::secondary(size).selected(open).pill().pad_y(pad_y).medium();

    if count == 0 {
        return button::icon_label(ui, theme, ICON_TUNE, title.as_ref(), opts);
    }

    let badged = button::Badged { icon: ICON_TUNE, label: title.as_ref(), count };
    button::icon_label_badge(ui, theme, &badged, opts)
}

pub(super) fn sort_combo(ui: &mut Ui, theme: &Theme, sort: &mut DiscoverSort, kind: MediaKind, height: f32) -> bool {
    let options = DiscoverSort::available(kind);
    let labels = options.iter().map(|&option| crate::i18n::discover_sort_label(option).into_owned());
    let width = combo::fit_width_in(ui, &theme.medium_font(theme.text_body), labels);
    let choices = Choices { options, label: |option| crate::i18n::discover_sort_label(option).into_owned() };
    let closed = combo::Closed { id: "discover-sort", height, is_pill: true, is_medium: true };
    let mut changed = false;

    ui.allocate_ui_with_layout(vec2(width, height), Layout::left_to_right(Align::Center), |ui| {
        changed = combo::show_sized_checked(ui, theme, closed, sort, choices);
    });

    changed
}

fn filters_drawer(
    ui: &mut Ui,
    section: Section,
    filters: &mut DiscoverFilters,
    look: BrandLook<'_>,
    theme: &Theme,
) -> bool {
    let is_compact = platform::compact(ui.ctx()).is_some();
    let control_h = if is_compact { button::TOUCH_H } else { combo::HEIGHT };
    let mut close = false;

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.label(ICON_TUNE.rich_text().size(theme.text_icon_lg).color(theme.title));
        heading::drawer(ui, theme, t!("discover.filters").as_ref());

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let close_hint = t!("window.close");
            let ghost = button::Ghost {
                icon: ICON_CLOSE,
                icon_size: theme.text_icon_md,
                hint: close_hint.as_ref(),
                size: vec2(control_h, control_h),
                radius: control_h / 2.0,
                idle: Color32::TRANSPARENT,
                hover: theme.widget_hover,
                is_enabled: true,
            };
            if button::pointing(button::ghost(ui, theme, &ghost)).clicked() {
                close = true;
            }

            if filters.filter_count(section) > 0 {
                let reset = t!("discover.reset");
                let pad_y = button::icon_label_pad_y(ui, theme, ICON_REFRESH, control_h);
                let opts = Opts::link(vec2(0.0, control_h)).pill().pad_y(pad_y).medium();
                if button::icon_label(ui, theme, ICON_REFRESH, reset.as_ref(), opts) {
                    filters.reset_filters(section);
                }
            }
        });
    });

    ui.add_space(12.0);
    scroll::vertical(ui, "discover-filters", |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;

        if section.kinds().len() > 1 {
            section_label(ui, theme, t!("discover.type").as_ref());
            chips::row(ui, |ui| kind_chips(ui, theme, section, &mut filters.kind));
            section_divider(ui, theme);
        }

        section_label(ui, theme, t!("discover.genres").as_ref());
        chips::row(ui, |ui| genre_chips(ui, theme, filters));

        section_divider(ui, theme);
        section_label(ui, theme, t!("discover.decade").as_ref());
        let all_years = t!("discover.all_years");
        chips::row(ui, |ui| {
            let decades = Choices { options: &Decade::ALL, label: Decade::label };
            optional_chips(ui, theme, &mut filters.decade, &all_years, &decades);
        });

        section_divider(ui, theme);
        section_label(ui, theme, t!("discover.rating").as_ref());
        let any = t!("discover.any");
        chips::row(ui, |ui| {
            let ratings = Choices { options: &RATINGS, label: |vote| format!("{vote}+") };
            optional_chips(ui, theme, &mut filters.min_vote, &any, &ratings);
        });

        section_divider(ui, theme);
        section_label(ui, theme, t!("discover.country").as_ref());
        country_filter(ui, theme, filters);

        section_divider(ui, theme);
        section_label(ui, theme, t!("discover.platforms").as_ref());
        platform_filter(ui, theme, filters, look);

        section_divider(ui, theme);
        section_label(ui, theme, t!("discover.studios").as_ref());
        studio_filter(ui, theme, filters, look);

        section_divider(ui, theme);
        section_label(ui, theme, t!("discover.additional").as_ref());
        if supports_completed(section, filters.kind) {
            let completed = t!("discover.only_completed");
            toggle_row(ui, theme, completed.as_ref(), &mut filters.completed_only);
        }
        let watched = t!("discover.hide_watched");
        toggle_row(ui, theme, watched.as_ref(), &mut filters.hide_watched);
    });

    close
}

fn country_filter(ui: &mut Ui, theme: &Theme, filters: &mut DiscoverFilters) {
    let modes = [CountryMode::Include, CountryMode::Exclude];
    chips::pill_single_row(ui, theme, &mut filters.country_mode, &modes, |mode| match mode {
        CountryMode::Include => t!("discover.country_include"),
        CountryMode::Exclude => t!("discover.country_exclude"),
    });

    ui.add_space(2.0);
    let mut options = countries::ALL.to_vec();
    options.sort_by_cached_key(|&code| crate::i18n::country_name(code));
    let choices = Choices { options: &options, label: |code| crate::i18n::country_name(code) };
    let any = t!("discover.all_countries");
    let closed = multiselect::Closed { id: "discover-country", any_label: Some(any.as_ref()) };
    multiselect::show(ui, theme, closed, &mut filters.countries, choices);

    if !filters.countries.is_empty() {
        ui.add_space(2.0);
        selected_country_chips(ui, theme, &mut filters.countries);
    }
}

fn selected_country_chips(ui: &mut Ui, theme: &Theme, countries: &mut Vec<&'static str>) {
    let mut remove = None;
    chips::row(ui, |ui| {
        for &code in countries.iter() {
            let name = crate::i18n::country_name(code);
            if removable_chip(ui, theme, &name) {
                remove = Some(code);
            }
        }
    });

    if let Some(code) = remove {
        countries.retain(|item| *item != code);
    }
}

fn platform_name(platform: Platform) -> String {
    match platform.id {
        "kinopoisk" => t!("discover.platform_kinopoisk").into_owned(),
        "ivi" => t!("discover.platform_ivi").into_owned(),
        _ => platform.name.to_owned(),
    }
}

fn platform_logo(look: BrandLook<'_>, platform: Platform) -> Option<Image<'_>> {
    let path = look.logos?.platform_logo(platform)?;
    let url = tmdb_image_url(Some(path), "w185")?;

    chips::logo_image(look.images.slot(Some(url.as_str())), FILTER_LOGO)
}

fn studio_logo(look: BrandLook<'_>, studio: Studio) -> Option<Image<'_>> {
    let path = look.logos?.studio_logo(studio)?;
    let url = tmdb_image_url(Some(path), "w185")?;

    chips::logo_image(look.images.slot(Some(url.as_str())), FILTER_LOGO)
}

fn removable_brand_chip(ui: &mut Ui, theme: &Theme, logo: Option<Image<'_>>, label: &str) -> bool {
    let pad_y = button::icon_label_pad_y(ui, theme, ICON_CLOSE, button::CHIP_H);
    let opts = Opts::secondary(vec2(button::CHIP_MIN_W, button::CHIP_H)).pill().pad_y(pad_y).medium();
    let face = button::LogoLabel { logo, label, icon: ICON_CLOSE };

    button::logo_label_icon(ui, theme, face, opts)
}

fn platform_filter(ui: &mut Ui, theme: &Theme, filters: &mut DiscoverFilters, look: BrandLook<'_>) {
    let choices = Choices { options: PLATFORMS, label: |platform: Platform| platform_name(platform) };
    let any = t!("discover.all_platforms");
    let closed = multiselect::Closed { id: "discover-platform", any_label: Some(any.as_ref()) };
    multiselect::show_with_logo(ui, theme, closed, &mut filters.platforms, choices, |platform| {
        platform_logo(look, platform)
    });

    if filters.platforms.is_empty() {
        return;
    }

    ui.add_space(2.0);
    let mut remove = None;
    chips::row(ui, |ui| {
        for &platform in &filters.platforms {
            let logo = platform_logo(look, platform);
            let name = platform_name(platform);
            if removable_brand_chip(ui, theme, logo, &name) {
                remove = Some(platform);
            }
        }
    });

    if let Some(platform) = remove {
        filters.platforms.retain(|item| *item != platform);
    }
}

fn studio_filter(ui: &mut Ui, theme: &Theme, filters: &mut DiscoverFilters, look: BrandLook<'_>) {
    let choices = Choices { options: STUDIOS, label: |studio: Studio| studio.name.to_owned() };
    let any = t!("discover.all_studios");
    let closed = multiselect::Closed { id: "discover-studio", any_label: Some(any.as_ref()) };
    multiselect::show_with_logo(ui, theme, closed, &mut filters.studios, choices, |studio| studio_logo(look, studio));

    if filters.studios.is_empty() {
        return;
    }

    ui.add_space(2.0);
    let mut remove = None;
    chips::row(ui, |ui| {
        for &studio in &filters.studios {
            let logo = studio_logo(look, studio);
            if removable_brand_chip(ui, theme, logo, studio.name) {
                remove = Some(studio);
            }
        }
    });

    if let Some(studio) = remove {
        filters.studios.retain(|item| *item != studio);
    }
}

fn section_label(ui: &mut Ui, theme: &Theme, label: &str) {
    ui.label(text::title(theme, label, theme.text_section));
    ui.add_space(8.0);
}

fn section_divider(ui: &mut Ui, theme: &Theme) {
    ui.add_space(14.0);
    widgets::horizontal_rule(ui, theme);
    ui.add_space(14.0);
}

/// Switch row in the filter drawer.
fn toggle_row(ui: &mut Ui, theme: &Theme, label: &str, value: &mut bool) {
    let row_h = 32.0;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::hover());
    let response = button::pointing(ui.interact(rect, ui.id().with(("discover-toggle", label)), Sense::click()));
    let enabled = response.enabled();
    let before = *value;
    response.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, enabled, before, label));

    if response.clicked() {
        *value = !*value;
    }

    let is_on = *value;
    let galley = ui.painter().layout_no_wrap(label.to_owned(), theme.ui_font(theme.text_body), theme.label);
    ui.painter().galley(pos2(rect.left(), rect.center().y - galley.size().y * 0.5), galley, theme.label);

    let switch =
        Rect::from_min_size(pos2(rect.right() - TOGGLE_W, rect.center().y - TOGGLE_H * 0.5), vec2(TOGGLE_W, TOGGLE_H));
    let radius = theme.rounding(TOGGLE_H / 2.0);
    let fill = if is_on { theme.accent } else { theme.toggle_off };
    ui.painter().rect_filled(switch, radius, fill);

    let pad = 3.0;
    let knob_r = (TOGGLE_H - pad * 2.0) / 2.0;
    let knob_x = if is_on { switch.right() - pad - knob_r } else { switch.left() + pad + knob_r };
    ui.painter().circle_filled(pos2(knob_x, switch.center().y), knob_r, theme.title);
}

/// "Any" (`any_label`) or one of `options`.
fn optional_chips<T: Copy + PartialEq>(
    ui: &mut Ui,
    theme: &Theme,
    value: &mut Option<T>,
    any_label: &str,
    choices: &Choices<'_, T, impl Fn(T) -> String>,
) {
    if filter_chip(ui, theme, any_label, value.is_none()) {
        *value = None;
    }

    for option in choices.options {
        let is_active = *value == Some(*option);
        if filter_chip(ui, theme, &(choices.label)(*option), is_active) {
            *value = Some(*option);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cinebox_tmdb::genre;

    fn platform(name: &str) -> Platform {
        match PLATFORMS.iter().find(|platform| platform.name == name) {
            Some(platform) => *platform,
            None => panic!("platform {name}"),
        }
    }

    fn studio(name: &str) -> Studio {
        match STUDIOS.iter().find(|studio| studio.name == name) {
            Some(studio) => *studio,
            None => panic!("studio {name}"),
        }
    }

    mod fit_kind {
        use super::*;

        #[test]
        fn drops_genres_the_new_kind_does_not_offer() {
            let mut filters = DiscoverFilters::with_genre(MediaKind::Movie, genre::THRILLER);
            filters.kind = MediaKind::Tv;

            filters.fit_kind(Section::Tv);

            assert_eq!(filters.genres, [] as [u32; 0]);
        }

        #[test]
        fn replaces_box_office_sort_for_tv() {
            let mut filters = DiscoverFilters::new(MediaKind::Movie);
            filters.sort = DiscoverSort::Revenue;
            filters.kind = MediaKind::Tv;

            filters.fit_kind(Section::Tv);

            assert_eq!(filters.sort, DiscoverSort::Popular);
        }

        #[test]
        fn drops_completed_only_where_series_are_not_supported() {
            let mut filters = DiscoverFilters::new(MediaKind::Tv);
            filters.completed_only = true;

            filters.fit_kind(Section::Anime);
            assert!(filters.completed_only);

            filters.fit_kind(Section::Cartoons);
            assert!(!filters.completed_only);
        }

        #[test]
        fn drops_completed_only_for_anime_films() {
            let mut filters = DiscoverFilters::new(MediaKind::Tv);
            filters.completed_only = true;
            filters.kind = MediaKind::Movie;

            filters.fit_kind(Section::Anime);

            assert!(!filters.completed_only);
        }
    }

    mod filter_count {
        use super::*;

        #[test]
        fn counts_genres_as_one_block() {
            let mut filters = DiscoverFilters::new(MediaKind::Movie);
            filters.genres = vec![genre::ACTION, genre::COMEDY];

            assert_eq!(filters.filter_count(Section::Movies), 1);
        }

        #[test]
        fn counts_decade_rating_and_changed_kind() {
            let mut filters = DiscoverFilters::new(MediaKind::Movie);
            filters.kind = MediaKind::Tv;
            filters.decade = Some(Decade::From(2020));
            filters.min_vote = Some(7);

            assert_eq!(filters.filter_count(Section::Cartoons), 3);
        }

        #[test]
        fn ignores_sort() {
            let mut filters = DiscoverFilters::new(MediaKind::Movie);
            filters.sort = DiscoverSort::Newest;

            assert_eq!(filters.filter_count(Section::Movies), 0);
        }

        #[test]
        fn counts_countries_as_one_block() {
            let mut filters = DiscoverFilters::new(MediaKind::Movie);
            filters.countries = vec!["US", "GB"];

            assert_eq!(filters.filter_count(Section::Movies), 1);
        }

        #[test]
        fn counts_platforms_and_studios() {
            let mut filters = DiscoverFilters::new(MediaKind::Movie);
            filters.platforms = vec![platform("Netflix"), platform("Okko")];
            filters.studios = vec![studio("Pixar"), studio("A24")];

            assert_eq!(filters.filter_count(Section::Movies), 2);
        }

        #[test]
        fn counts_additional_toggles() {
            let mut filters = DiscoverFilters::new(MediaKind::Tv);
            filters.completed_only = true;
            filters.hide_watched = true;

            assert_eq!(filters.filter_count(Section::Tv), 2);
        }

        #[test]
        fn ignores_completed_only_outside_series() {
            let mut filters = DiscoverFilters::new(MediaKind::Movie);
            filters.completed_only = true;

            assert_eq!(filters.filter_count(Section::Movies), 0);
        }
    }

    mod reset_filters {
        use super::*;

        #[test]
        fn clears_filters_but_keeps_sort() {
            let mut filters = DiscoverFilters::new(MediaKind::Movie);
            filters.kind = MediaKind::Tv;
            filters.genres = vec![genre::COMEDY];
            filters.decade = Some(Decade::From(2010));
            filters.min_vote = Some(8);
            filters.countries = vec!["US", "GB"];
            filters.country_mode = CountryMode::Exclude;
            filters.platforms = vec![platform("Netflix")];
            filters.studios = vec![studio("Pixar")];
            filters.completed_only = true;
            filters.hide_watched = true;
            filters.sort = DiscoverSort::Newest;

            filters.reset_filters(Section::Cartoons);

            let mut expected = DiscoverFilters::new(MediaKind::Movie);
            expected.sort = DiscoverSort::Newest;
            assert_eq!(filters, expected);
        }
    }

    mod query {
        use super::*;

        #[test]
        fn keeps_section_scope_alongside_user_genres() {
            let filters = DiscoverFilters::with_genre(MediaKind::Tv, genre::COMEDY);

            let query = filters.query(Section::Anime);

            assert_eq!(query.genres, vec![genre::ANIMATION, genre::COMEDY]);
        }

        #[test]
        fn decade_sets_release_window() {
            let mut filters = DiscoverFilters::new(MediaKind::Movie);
            filters.decade = Some(Decade::From(1990));

            let query = filters.query(Section::Movies);

            assert_eq!((query.released_from, query.released_to), (Some(Date::jan1(1990)), Some(Date::dec31(1999))));
        }

        #[test]
        fn rating_filter_adds_vote_floor() {
            let mut filters = DiscoverFilters::new(MediaKind::Movie);
            filters.min_vote = Some(7);

            let query = filters.query(Section::Movies);

            assert_eq!(query.vote_count_min, Some(RATING_FILTER_MIN_VOTES));
        }

        #[test]
        fn include_mode_sends_selected_countries() {
            let mut filters = DiscoverFilters::new(MediaKind::Movie);
            filters.countries = vec!["US", "GB"];

            let query = filters.query(Section::Movies);

            assert_eq!(query.origin_countries, vec!["US", "GB"]);
            assert_eq!(query.exclude_origin_countries, [] as [&str; 0]);
        }

        #[test]
        fn exclude_mode_sends_every_other_country() {
            let mut filters = DiscoverFilters::new(MediaKind::Tv);
            filters.countries = vec!["US"];
            filters.country_mode = CountryMode::Exclude;

            let query = filters.query(Section::Tv);

            assert_eq!(query.origin_countries.len(), countries::ALL_TMDB.len() - 1);
            assert!(query.origin_countries.contains(&"GB"));
            assert!(!query.origin_countries.contains(&"US"));
            assert_eq!(query.exclude_origin_countries, vec!["US"]);
        }

        #[test]
        fn completed_only_sets_ended_status_for_series() {
            let mut filters = DiscoverFilters::new(MediaKind::Tv);
            filters.completed_only = true;

            let query = filters.query(Section::Tv);

            assert_eq!(query.tv_status, Some(tv_status::ENDED));
        }

        #[test]
        fn completed_only_is_ignored_outside_series() {
            let mut filters = DiscoverFilters::new(MediaKind::Movie);
            filters.completed_only = true;

            let query = filters.query(Section::Movies);

            assert_eq!(query.tv_status, None);
        }

        #[test]
        fn movie_platforms_send_watch_providers_and_region() {
            let mut filters = DiscoverFilters::new(MediaKind::Movie);
            filters.platforms = vec![platform("Netflix"), platform("Okko")];

            let query = filters.query(Section::Movies);

            assert_eq!(query.watch_providers, vec![8, 523]);
            assert_eq!(query.watch_region, Some("US"));
            assert_eq!(query.networks, [] as [u32; 0]);
        }

        #[test]
        fn russian_platforms_use_the_russian_region() {
            let mut filters = DiscoverFilters::new(MediaKind::Movie);
            filters.platforms = vec![platform("Kinopoisk"), platform("Ivi")];

            let query = filters.query(Section::Movies);

            assert_eq!(query.watch_region, Some("RU"));
        }

        #[test]
        fn tv_platforms_send_networks() {
            let mut filters = DiscoverFilters::new(MediaKind::Tv);
            filters.platforms = vec![platform("Netflix"), platform("Max / HBO")];

            let query = filters.query(Section::Tv);

            assert_eq!(query.networks, vec![213, 49]);
            assert_eq!(query.watch_providers, [] as [u32; 0]);
            assert_eq!(query.watch_region, None);
        }

        #[test]
        fn studios_send_all_company_ids() {
            let mut filters = DiscoverFilters::new(MediaKind::Movie);
            filters.studios = vec![studio("DC"), studio("Pixar")];

            let query = filters.query(Section::Movies);

            assert_eq!(query.companies, vec![9993, 128_064, 3]);
        }
    }
}
