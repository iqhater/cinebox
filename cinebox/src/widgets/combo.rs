//! `ComboBox` chrome shared by settings and torrent filters.

use egui::style::StyleModifier;
use egui::{Color32, ComboBox, CursorIcon, FontId, Margin, RichText, TextStyle, Ui, vec2};
use egui_material_icons::icons::ICON_CHECK;

use super::button::{self, PAD_X, PAD_Y};

use crate::platform;
use crate::theme::Theme;
use crate::widgets::flyout;
use crate::widgets::focus;

pub(crate) const HEIGHT: f32 = button::CONTROL_H;
/// The open list keeps this far from the screen's edges.
const SCREEN_GAP: f32 = 8.0;

/// What a dropdown offers and how each option reads.
pub(crate) struct Choices<'a, T, L> {
    pub options: &'a [T],
    pub label: L,
}

/// The closed box: its state's id and its height.
#[derive(Clone, Copy)]
pub(crate) struct Closed<'a> {
    pub id: &'a str,
    pub height: f32,
    pub is_pill: bool,
    pub is_medium: bool,
}

pub(crate) fn apply_visuals(ui: &mut Ui, theme: &Theme) {
    apply_sized_visuals(ui, theme, HEIGHT, false);
}

/// [`apply_visuals`] for a closed box `height` tall.
fn apply_sized_visuals(ui: &mut Ui, theme: &Theme, height: f32, is_pill: bool) {
    ui.spacing_mut().interact_size.y = height;
    ui.spacing_mut().button_padding = vec2(PAD_X, pad_y(ui, height));
    ui.style_mut().interaction.selectable_labels = false;

    let radius = if is_pill { theme.rounding(height / 2.0) } else { theme.rounding(theme.radius_card) };
    let stroke = theme.edge();
    let widgets = &mut ui.visuals_mut().widgets;

    widgets.inactive.weak_bg_fill = theme.input_bg;
    widgets.inactive.bg_fill = theme.input_bg;
    widgets.inactive.bg_stroke = stroke;
    widgets.inactive.corner_radius = radius;
    widgets.inactive.expansion = 0.0;
    widgets.hovered.weak_bg_fill = theme.widget_hover;
    widgets.hovered.bg_fill = theme.widget_hover;
    widgets.hovered.bg_stroke = stroke;
    widgets.hovered.corner_radius = radius;
    widgets.hovered.expansion = 0.0;
    widgets.active.weak_bg_fill = theme.widget_active;
    widgets.active.bg_fill = theme.widget_active;
    widgets.active.corner_radius = radius;
    widgets.active.expansion = 0.0;
    widgets.open.weak_bg_fill = theme.input_bg;
    widgets.open.bg_stroke = stroke;
    widgets.open.corner_radius = radius;
}

/// Vertical padding that keeps the closed combo exactly `height` tall:
/// `max(text row, arrow icon) + 2 * PAD_Y` would overshoot [`HEIGHT`]. A taller
/// box splits its extra height between both pads, since egui adds the rest
/// below the text.
fn pad_y(ui: &Ui, height: f32) -> f32 {
    let text_font = TextStyle::Button.resolve(ui.style());
    let text_h = ui.ctx().fonts_mut(|f| f.row_height(&text_font));
    let content_h = text_h.max(ui.spacing().icon_width);
    let max_pad = PAD_Y + (height - HEIGHT) / 2.0;

    ((height - content_h) / 2.0).clamp(0.0, max_pad)
}

/// The closed combo's width for the longest of `labels`, so it fits every choice and keeps its size on a new one.
#[must_use]
pub(crate) fn fit_width(ui: &Ui, labels: impl IntoIterator<Item = String>) -> f32 {
    let font = TextStyle::Button.resolve(ui.style());

    fit_width_in(ui, font, labels)
}

/// [`fit_width`] for a closed box drawn in `font`.
#[must_use]
pub(crate) fn fit_width_in(ui: &Ui, font: FontId, labels: impl IntoIterator<Item = String>) -> f32 {
    let mut widest = 0.0_f32;
    for label in labels {
        let galley = ui.painter().layout_no_wrap(label, font.clone(), Color32::WHITE);
        widest = widest.max(galley.size().x);
    }

    let spacing = ui.spacing();
    let arrow = spacing.icon_spacing + spacing.icon_width;

    widest + arrow + (2.0 * PAD_X)
}

pub(crate) fn popup_style(theme: &Theme) -> StyleModifier {
    let fill = theme.panel_elevated;
    let hover = theme.widget_hover;

    StyleModifier::new(move |style| {
        style.visuals.window_fill = fill;
        style.visuals.panel_fill = fill;
        style.visuals.extreme_bg_color = fill;
        style.visuals.faint_bg_color = fill;
        style.visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        style.visuals.widgets.inactive.bg_fill = Color32::TRANSPARENT;
        style.visuals.widgets.hovered.weak_bg_fill = hover;
        style.visuals.widgets.hovered.bg_fill = hover;
        style.interaction.selectable_labels = false;
        style.visuals.interact_cursor = Some(CursorIcon::PointingHand);
        style.spacing.item_spacing.y = 4.0;
        style.spacing.button_padding = vec2(PAD_X, PAD_Y);
        style.spacing.menu_margin = Margin::same(flyout::PAD);
    })
}

/// On a phone the options are tap-sized and the list fits the screen above
/// or below the box, scrolling when there are more; elsewhere as styled.
pub(crate) fn fit_popup(ui: &Ui, theme: &Theme, combo: ComboBox) -> ComboBox {
    let ctx = ui.ctx();
    if platform::compact(ctx).is_none() {
        return combo.popup_style(popup_style(theme));
    }

    let edge = platform::edge_inset(ctx);
    let covered = platform::keyboard_inset(ctx).max(edge.bottomf());
    let usable_h = ctx.content_rect().height() - edge.topf() - covered;
    let menu_margin = f32::from(flyout::PAD) * 2.0;
    let room = (usable_h - HEIGHT) / 2.0 - menu_margin - SCREEN_GAP;
    let height = ui.spacing().combo_height.min(room).max(button::TOUCH_H);

    let base = popup_style(theme);
    let style = StyleModifier::new(move |style| {
        base.apply(style);
        style.spacing.interact_size.y = button::TOUCH_H;
    });

    combo.popup_style(style).height(height)
}

pub(crate) fn show<T: Copy + PartialEq + std::fmt::Display>(
    ui: &mut Ui,
    theme: &Theme,
    id: &str,
    value: &mut T,
    options: &[T],
) -> bool {
    show_with(ui, theme, id, value, Choices { options, label: |opt: T| opt.to_string() })
}

pub(crate) fn show_with<T: Copy + PartialEq>(
    ui: &mut Ui,
    theme: &Theme,
    id: &str,
    value: &mut T,
    choices: Choices<'_, T, impl Fn(T) -> String>,
) -> bool {
    show_sized(ui, theme, Closed { id, height: HEIGHT, is_pill: false, is_medium: false }, value, choices)
}

/// [`show_with`] for a closed box of another height, as beside tap-sized buttons.
pub(crate) fn show_sized<T: Copy + PartialEq>(
    ui: &mut Ui,
    theme: &Theme,
    closed: Closed<'_>,
    value: &mut T,
    choices: Choices<'_, T, impl Fn(T) -> String>,
) -> bool {
    let Closed { id, height, is_pill, is_medium } = closed;
    let look = Look { id, height, is_pill, is_medium, checks_selected: false };

    show_sized_impl(ui, theme, look, value, choices)
}

/// [`show_sized`] that marks the picked option with a check on its left.
pub(crate) fn show_sized_checked<T: Copy + PartialEq>(
    ui: &mut Ui,
    theme: &Theme,
    closed: Closed<'_>,
    value: &mut T,
    choices: Choices<'_, T, impl Fn(T) -> String>,
) -> bool {
    let Closed { id, height, is_pill, is_medium } = closed;
    let look = Look { id, height, is_pill, is_medium, checks_selected: true };

    show_sized_impl(ui, theme, look, value, choices)
}

#[derive(Clone, Copy)]
struct Look<'a> {
    id: &'a str,
    height: f32,
    is_pill: bool,
    is_medium: bool,
    checks_selected: bool,
}

fn show_sized_impl<T: Copy + PartialEq>(
    ui: &mut Ui,
    theme: &Theme,
    look: Look<'_>,
    value: &mut T,
    choices: Choices<'_, T, impl Fn(T) -> String>,
) -> bool {
    let Look { id, height, is_pill, is_medium, checks_selected } = look;
    let Choices { options, label } = choices;
    let mut changed = false;
    let width = ui.available_width();
    let selected = RichText::new(label(*value)).color(theme.label);

    ui.scope(|ui| {
        if is_medium {
            ui.style_mut().text_styles.insert(TextStyle::Button, theme.medium_font(theme.text_body));
        }
        apply_sized_visuals(ui, theme, height, is_pill);
        let unstyled = ComboBox::from_id_salt(id).width(width).selected_text(selected);
        let combo = fit_popup(ui, theme, unstyled).show_ui(ui, |ui| {
            focus::trap(ui);
            if is_medium {
                ui.style_mut().text_styles.insert(TextStyle::Button, theme.medium_font(theme.text_body));
            }
            if checks_selected {
                ui.visuals_mut().selection.bg_fill = theme.accent;
            }
            let opening = focus::focused_layer(ui.ctx()) != Some(ui.layer_id());
            for opt in options {
                let current = *value == *opt;
                let clicked = if checks_selected {
                    let (check_color, text_color) = if current {
                        (theme.btn_primary_fg, theme.btn_primary_fg)
                    } else {
                        (Color32::TRANSPARENT, theme.label)
                    };
                    let check = ICON_CHECK.rich_text().size(theme.text_icon).color(check_color);
                    let text = RichText::new(label(*opt)).color(text_color);
                    ui.selectable_value(value, *opt, (check, text))
                } else {
                    ui.selectable_value(value, *opt, label(*opt))
                };
                focus::track(&clicked);
                if opening && current {
                    focus::enter_popup(&clicked);
                }
                changed |= clicked.changed();
            }
        });
        button::pointing(combo.response);
    });

    changed
}
