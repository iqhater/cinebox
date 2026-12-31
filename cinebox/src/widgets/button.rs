//! Shared buttons and clickable-row helpers.
//!
//! Never call [`egui::Button::fill`]: it freezes the background and kills hover.

use egui::{
    Atom, AtomLayoutResponse, Atoms, Color32, CornerRadius, CursorIcon, FontId, Id, Image, IntoAtoms, Response,
    RichText, Sense, Stroke, Ui, Vec2, WidgetInfo, WidgetType, vec2,
};
use egui_material_icons::MaterialIcon;

use crate::theme::Theme;
use crate::widgets::focus;
use crate::widgets::text;

pub(crate) const PAD_X: f32 = 14.0;
pub(crate) const PAD_Y: f32 = 8.0;
pub(crate) const CHIP_MIN_W: f32 = 88.0;

pub(crate) const CONTROL_H: f32 = 32.0;
pub(crate) const CHIP_H: f32 = CONTROL_H;
/// Between a chip's icon and its label, on or off.
const CHIP_GAP: f32 = 6.0;
/// A control or row a finger hits on a phone.
pub(crate) const TOUCH_H: f32 = 44.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tone {
    Primary,
    Secondary,
    Link,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Opts {
    pub tone: Tone,
    pub min_size: Vec2,
    pub selected: bool,
    pub gap: f32,
    pub pad_y: f32,
    pub is_pill: bool,
    pub is_medium: bool,
}

/// Fills of a button in each interaction state, and its outline.
#[derive(Clone, Copy)]
struct Palette {
    idle: Color32,
    hover: Color32,
    active: Color32,
    stroke: Stroke,
}

impl Opts {
    #[must_use]
    pub(crate) fn primary(min_size: Vec2) -> Self {
        Self {
            tone: Tone::Primary,
            min_size,
            selected: false,
            gap: 8.0,
            pad_y: PAD_Y,
            is_pill: false,
            is_medium: false,
        }
    }

    #[must_use]
    pub(crate) fn secondary(min_size: Vec2) -> Self {
        Self {
            tone: Tone::Secondary,
            min_size,
            selected: false,
            gap: 6.0,
            pad_y: PAD_Y,
            is_pill: false,
            is_medium: false,
        }
    }

    /// A borderless control tinted with the accent color, for inline resets.
    #[must_use]
    pub(crate) fn link(min_size: Vec2) -> Self {
        Self { tone: Tone::Link, min_size, selected: false, gap: 6.0, pad_y: PAD_Y, is_pill: false, is_medium: false }
    }

    #[must_use]
    pub(crate) fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// A capsule: the corner radius is half the control's height.
    #[must_use]
    pub(crate) fn pill(mut self) -> Self {
        self.is_pill = true;
        self
    }

    /// Sets the label in the medium face.
    #[must_use]
    pub(crate) fn medium(mut self) -> Self {
        self.is_medium = true;
        self
    }

    /// Cap vertical padding so tall glyphs (material icons) cannot outgrow `min_size.y`.
    #[must_use]
    pub(crate) fn pad_y(mut self, pad_y: f32) -> Self {
        self.pad_y = pad_y;
        self
    }

    #[must_use]
    pub(crate) fn chip(active: bool) -> Self {
        let size = vec2(CHIP_MIN_W, CHIP_H);
        let opts = if active { Self::primary(size) } else { Self::secondary(size) };

        // An icon chip keeps its icon in place as it turns on.
        Self { gap: CHIP_GAP, ..opts }
    }
}

/// Every clickable passes through here, so it also joins D-pad focus handling.
pub(crate) fn pointing(response: Response) -> Response {
    focus::track(&response);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// Vertical padding that keeps content set in `fonts` exactly `target_h` tall.
///
/// Font row heights exceed their point size (material icons especially), so
/// the default `PAD_Y` lets a control outgrow its intended height.
#[must_use]
pub(crate) fn fit_pad_y(ui: &Ui, target_h: f32, fonts: &[FontId]) -> f32 {
    let content_h = ui.ctx().fonts_mut(|f| {
        let mut tallest = 0.0_f32;
        for font in fonts {
            tallest = tallest.max(f.row_height(font));
        }
        tallest
    });

    ((target_h - content_h) / 2.0).clamp(0.0, PAD_Y)
}

/// [`fit_pad_y`] for an [`icon_label`] button: icon at `text_icon`, label at `text_body`.
#[must_use]
pub(crate) fn icon_label_pad_y(ui: &Ui, theme: &Theme, icon: MaterialIcon, target_h: f32) -> f32 {
    let icon_font = FontId::new(theme.text_icon, icon.font_family());
    let label_font = theme.ui_font(theme.text_body);

    fit_pad_y(ui, target_h, &[icon_font, label_font])
}

/// What a list row is filled with at rest and while it is the chosen one.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RowFills {
    pub idle: Color32,
    /// `Some` while the row is the selected one.
    pub selected: Option<Color32>,
}

/// A list row's fill this frame: the selected row keeps its own under the
/// pointer and the D-pad, any other lights up while [`focus::lit`].
#[must_use]
pub(crate) fn row_fill(theme: &Theme, response: &Response, fills: RowFills) -> Color32 {
    if let Some(selected) = fills.selected {
        return selected;
    }

    if focus::lit(response) {
        return theme.widget_hover;
    }

    fills.idle
}

pub(crate) fn click_rect(ui: &Ui, id: Id, rect: egui::Rect) -> Response {
    pointing(ui.interact(rect, id, Sense::click()))
}

pub(crate) fn add<'a>(ui: &mut Ui, theme: &Theme, atoms: impl IntoAtoms<'a>, opts: Opts) -> Response {
    add_named(ui, theme, atoms, opts, None)
}

pub(crate) fn add_named<'a>(
    ui: &mut Ui,
    theme: &Theme,
    atoms: impl IntoAtoms<'a>,
    opts: Opts,
    name: Option<&str>,
) -> Response {
    add_layout(ui, theme, atoms, opts, name).response
}

fn add_layout<'a>(
    ui: &mut Ui,
    theme: &Theme,
    atoms: impl IntoAtoms<'a>,
    opts: Opts,
    name: Option<&str>,
) -> AtomLayoutResponse {
    let palette = palette(theme, &opts);

    // Styled in place rather than in `ui.scope`: a child Ui cannot move to the parent's
    // next row, so chips in `horizontal_wrapped` would overflow instead of wrapping.
    let style = ui.style().clone();
    paint_visuals(ui, theme, palette, &opts);
    let mut layout = egui::Button::new(atoms)
        .stroke(palette.stroke)
        .gap(opts.gap)
        .corner_radius(control_radius(theme, &opts))
        .min_size(opts.min_size)
        .wrap_mode(egui::TextWrapMode::Extend)
        .atom_ui(ui);
    ui.set_style(style);
    layout.response = pointing(layout.response);

    let Some(name) = name else {
        return layout;
    };

    layout.response = announce(layout.response, name);
    layout
}

fn control_radius(theme: &Theme, opts: &Opts) -> CornerRadius {
    if opts.is_pill && opts.min_size.y > 0.0 {
        return theme.rounding(opts.min_size.y / 2.0);
    }

    theme.rounding(theme.radius_card)
}

fn announce(response: Response, label: &str) -> Response {
    let enabled = response.enabled();
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, label));
    response
}

/// Width [`icon_label`] takes before it is laid out: both paddings, the icon,
/// the label, and the gaps between its four atoms (two of them empty fillers).
#[must_use]
pub(crate) fn icon_label_width(ui: &Ui, theme: &Theme, icon: MaterialIcon, label: &str, opts: Opts) -> f32 {
    const GAPS: f32 = 3.0;

    let icon_font = FontId::new(theme.text_icon, icon.font_family());
    let icon_w = ui.painter().layout_no_wrap(icon.codepoint.to_owned(), icon_font, Color32::WHITE).size().x;
    let label_font = theme.ui_font(theme.text_body);
    let label_w = ui.painter().layout_no_wrap(label.to_owned(), label_font, Color32::WHITE).size().x;
    let content_w = icon_w + label_w + GAPS * opts.gap;

    (content_w + PAD_X * 2.0).max(opts.min_size.x)
}

pub(crate) fn icon_label(ui: &mut Ui, theme: &Theme, icon: MaterialIcon, label: &str, opts: Opts) -> bool {
    icon_label_response(ui, theme, icon, label, opts).clicked()
}

fn label_text(theme: &Theme, text: &str, color: Color32, opts: &Opts) -> RichText {
    if opts.is_medium {
        return RichText::new(text).font(theme.medium_font(theme.text_body)).color(color);
    }

    text::plain(text, theme.text_body, color)
}

/// The icon, label and count of a button with a badge.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Badged<'a> {
    pub icon: MaterialIcon,
    pub label: &'a str,
    pub count: usize,
}

/// An icon, a label and a count badge on one line; the badge is a filled capsule.
pub(crate) fn icon_label_badge(ui: &mut Ui, theme: &Theme, badged: &Badged<'_>, opts: Opts) -> bool {
    icon_label_badge_response(ui, theme, badged, opts).clicked()
}

/// [`icon_label_badge`] keeping the response, for focus handling and tooltips.
pub(crate) fn icon_label_badge_response(ui: &mut Ui, theme: &Theme, badged: &Badged<'_>, opts: Opts) -> Response {
    let Badged { icon, label, count } = *badged;
    let fg = foreground(theme, opts.tone);
    let badge_id = ui.id().with(("button-badge", label));
    let badge_text = count.to_string();
    let font = theme.medium_font(theme.text_small);
    let badge_h = (opts.min_size.y * 0.625).clamp(18.0, 24.0);
    let badge_fg = theme.btn_primary_fg;
    let text_w = ui.painter().layout_no_wrap(badge_text.clone(), font.clone(), badge_fg).size().x;
    let badge_w = (text_w + 10.0).max(badge_h);
    let atoms = (
        Atom::grow(),
        icon.rich_text().size(theme.text_icon).color(fg),
        label_text(theme, label, fg, &opts),
        Atom::custom(badge_id, vec2(badge_w, badge_h)),
        Atom::grow(),
    );
    let layout = add_layout(ui, theme, atoms, opts, Some(label));

    if let Some(rect) = layout.rect(badge_id) {
        let radius = theme.rounding(badge_h / 2.0);
        ui.painter().rect_filled(rect, radius, theme.accent);
        let galley = ui.painter().layout_no_wrap(badge_text, font, badge_fg);
        let pos = rect.center() - galley.size() * 0.5;
        ui.painter().galley(pos, galley, badge_fg);
    }

    layout.response
}

/// A label followed by an icon, such as a removable filter chip.
pub(crate) fn label_icon(ui: &mut Ui, theme: &Theme, label: &str, icon: MaterialIcon, opts: Opts) -> bool {
    let fg = foreground(theme, opts.tone);
    let atoms = (
        Atom::grow(),
        label_text(theme, label, fg, &opts),
        icon.rich_text().size(theme.text_icon).color(fg),
        Atom::grow(),
    );

    add_named(ui, theme, atoms, opts, Some(label)).clicked()
}

/// A removable chip with an optional logo on the left of its label.
pub(crate) struct LogoLabel<'a> {
    pub logo: Option<Image<'a>>,
    pub label: &'a str,
    pub icon: MaterialIcon,
}

pub(crate) fn logo_label_icon(ui: &mut Ui, theme: &Theme, face: LogoLabel<'_>, opts: Opts) -> bool {
    let LogoLabel { logo, label, icon } = face;
    let fg = foreground(theme, opts.tone);
    let mut atoms = Atoms::default();
    atoms.push_right(Atom::grow());
    if let Some(logo) = logo {
        atoms.push_right(logo);
    }
    atoms.push_right(label_text(theme, label, fg, &opts));
    atoms.push_right(icon.rich_text().size(theme.text_icon).color(fg));
    atoms.push_right(Atom::grow());

    add_named(ui, theme, atoms, opts, Some(label)).clicked()
}

pub(crate) fn icon_label_response(ui: &mut Ui, theme: &Theme, icon: MaterialIcon, label: &str, opts: Opts) -> Response {
    let glyph = icon.rich_text().size(theme.text_icon).color(foreground(theme, opts.tone));

    glyph_label(ui, theme, glyph, label, opts)
}

/// [`icon_label_response`] with an icon styled by the caller, like a larger or tinted one.
pub(crate) fn glyph_label(ui: &mut Ui, theme: &Theme, glyph: RichText, label: &str, opts: Opts) -> Response {
    let fg = foreground(theme, opts.tone);
    let atoms = (Atom::grow(), glyph, label_text(theme, label, fg, &opts), Atom::grow());

    add_named(ui, theme, atoms, opts, Some(label))
}

/// A borderless icon button with no fill until it is hovered: the player's
/// transport and the desktop title bar.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ghost<'a> {
    pub icon: MaterialIcon,
    pub icon_size: f32,
    /// Its tooltip and accessible name.
    pub hint: &'a str,
    pub size: Vec2,
    pub radius: f32,
    pub idle: Color32,
    pub hover: Color32,
    pub is_enabled: bool,
}

/// The caller decides whether it joins D-pad focus through [`pointing`].
pub(crate) fn ghost(ui: &mut Ui, theme: &Theme, ghost: &Ghost<'_>) -> Response {
    let &Ghost { icon, icon_size, hint, size, radius, idle, hover, is_enabled } = ghost;

    let response = ui
        .scope(|ui| {
            let widgets = &mut ui.visuals_mut().widgets;
            widgets.inactive.bg_fill = idle;
            widgets.inactive.weak_bg_fill = idle;
            widgets.hovered.bg_fill = hover;
            widgets.hovered.weak_bg_fill = hover;
            widgets.active.bg_fill = hover;
            widgets.active.weak_bg_fill = hover;

            let button = egui::Button::new("").stroke(Stroke::NONE).corner_radius(theme.rounding(radius));
            // A centered layout keeps the button centered even inside right-to-left rows.
            let layout = egui::Layout::centered_and_justified(egui::Direction::LeftToRight);
            ui.allocate_ui_with_layout(size, layout, |ui| ui.add_enabled(is_enabled, button.min_size(size))).inner
        })
        .inner;

    // Center the visible glyph, whose ink box is not centered in the font's line box.
    let font = FontId::new(icon_size, icon.font_family());
    let glyph = ui.painter().layout_no_wrap(icon.codepoint.to_owned(), font, theme.title);
    let pos = response.rect.center() - glyph.mesh_bounds.center().to_vec2();
    ui.painter().galley(pos, glyph, theme.title);

    // A disabled parent turns the button off even when `is_enabled` asks for it.
    let is_response_enabled = response.enabled();
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, is_response_enabled, hint));
    response.on_hover_text(hint)
}

/// How long [`expanding_icon`] takes to open or close.
const EXPAND_SECS: f32 = 0.15;

/// A square icon button that widens to reveal its label while hovered.
pub(crate) struct ExpandingIcon<'a> {
    /// Keeps the animation stable when `label` changes (e.g. a list status).
    pub id_salt: &'a str,
    pub icon: MaterialIcon,
    pub label: &'a str,
    pub height: f32,
    pub tint: Color32,
    pub selected: bool,
}

pub(crate) fn expanding_icon(ui: &mut Ui, theme: &Theme, button: &ExpandingIcon<'_>) -> Response {
    let &ExpandingIcon { id_salt, icon, label, height, tint, selected } = button;

    let id = ui.id().with(("expanding-icon", id_salt));
    let last_frame = ui.ctx().read_response(id);
    let hovered = last_frame.is_some_and(|response| response.contains_pointer() || focus::lit(&response));

    let t = ui.ctx().animate_bool_with_time(id.with("expand"), hovered, EXPAND_SECS);

    let label_font = theme.emphasis_font(theme.text_subtitle);
    let galley = ui.painter().layout_no_wrap(label.to_owned(), label_font, theme.title);

    let expanded_w = height + galley.size().x + PAD_X;
    let width = egui::lerp(height..=expanded_w, t);

    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let response = click_rect(ui, id, rect);
    let enabled = response.enabled();
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, label));

    let opts = Opts::secondary(Vec2::ZERO).selected(selected);
    let palette = palette(theme, &opts);
    let fill = if response.is_pointer_button_down_on() {
        palette.active
    } else if focus::lit(&response) {
        palette.hover
    } else {
        palette.idle
    };

    let radius = theme.rounding(theme.radius_card);
    let painter = ui.painter();
    painter.rect(rect, radius, fill, palette.stroke, egui::StrokeKind::Inside);
    painter.text(
        egui::pos2(rect.left() + height * 0.5, rect.center().y),
        egui::Align2::CENTER_CENTER,
        icon.codepoint,
        FontId::new(theme.text_cta_icon, icon.font_family()),
        tint,
    );

    if t > 0.0 {
        let text_pos = egui::pos2(rect.left() + height - PAD_X * 0.25, rect.center().y - galley.size().y * 0.5);
        painter.with_clip_rect(rect.shrink(1.0)).galley(text_pos, galley, theme.title.gamma_multiply(t));
    }

    response
}

pub(crate) fn label(ui: &mut Ui, theme: &Theme, text: &str, opts: Opts) -> bool {
    label_response(ui, theme, text, opts).clicked()
}

pub(crate) fn label_response(ui: &mut Ui, theme: &Theme, text: &str, opts: Opts) -> Response {
    let fg = foreground(theme, opts.tone);
    add_named(ui, theme, label_text(theme, text, fg, &opts), opts, Some(text))
}

fn foreground(theme: &Theme, tone: Tone) -> Color32 {
    match tone {
        Tone::Primary => theme.btn_primary_fg,
        Tone::Secondary => theme.title,
        Tone::Link => theme.accent,
    }
}

fn palette(theme: &Theme, opts: &Opts) -> Palette {
    match opts.tone {
        Tone::Primary => primary_palette(theme, opts.selected),
        Tone::Secondary => secondary_palette(theme, opts.selected),
        Tone::Link => link_palette(theme),
    }
}

fn link_palette(theme: &Theme) -> Palette {
    Palette { idle: Color32::TRANSPARENT, hover: theme.widget_hover, active: theme.widget_active, stroke: Stroke::NONE }
}

fn primary_palette(theme: &Theme, selected: bool) -> Palette {
    let idle = if selected { theme.btn_primary_hover } else { theme.btn_primary_bg };

    Palette { idle, hover: theme.btn_primary_hover, active: theme.btn_primary_hover, stroke: Stroke::NONE }
}

fn secondary_palette(theme: &Theme, selected: bool) -> Palette {
    let stroke = theme.edge();
    if selected {
        return Palette { idle: theme.widget_hover, hover: theme.widget_active, active: theme.widget_active, stroke };
    }

    Palette { idle: theme.input_bg, hover: theme.widget_hover, active: theme.widget_active, stroke }
}

fn paint_visuals(ui: &mut Ui, theme: &Theme, palette: Palette, opts: &Opts) {
    let Palette { idle, hover, active, stroke } = palette;

    ui.spacing_mut().button_padding = vec2(PAD_X, opts.pad_y);
    if opts.min_size.y > 0.0 {
        ui.spacing_mut().interact_size.y = opts.min_size.y;
    }

    let radius = control_radius(theme, opts);
    let widgets = &mut ui.visuals_mut().widgets;

    widgets.inactive.weak_bg_fill = idle;
    widgets.inactive.bg_fill = idle;
    widgets.inactive.bg_stroke = stroke;
    widgets.inactive.corner_radius = radius;
    widgets.inactive.expansion = 0.0;
    widgets.hovered.weak_bg_fill = hover;
    widgets.hovered.bg_fill = hover;
    widgets.hovered.bg_stroke = stroke;
    widgets.hovered.corner_radius = radius;
    widgets.hovered.expansion = 0.0;
    widgets.active.weak_bg_fill = active;
    widgets.active.bg_fill = active;
    widgets.active.bg_stroke = stroke;
    widgets.active.corner_radius = radius;
    widgets.active.expansion = 0.0;
    widgets.open.weak_bg_fill = idle;
    widgets.open.bg_fill = idle;
    widgets.open.bg_stroke = stroke;
    widgets.open.corner_radius = radius;
}
