//! Chips and the rows they wrap in: tabs, filters, toggles.

use egui::{Image, TextureHandle, Ui, Vec2};
use rust_i18n::t;

use super::button::{self, Opts};
use crate::services::images::ImageSlot;
use crate::theme::Theme;

/// Between chips in a row.
const GAP: f32 = 6.0;

pub(crate) fn toggle<T: Copy + PartialEq>(selected: &mut Vec<T>, value: T) {
    if let Some(index) = selected.iter().position(|item| *item == value) {
        selected.remove(index);
        return;
    }

    selected.push(value);
}

/// Chips side by side that go on to a new line when they run out of width.
pub(crate) fn row<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let shown = ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(GAP);
        add(ui)
    });

    shown.inner
}

/// A text chip, filled while `active`; `true` when clicked.
pub(crate) fn chip(ui: &mut Ui, theme: &Theme, label: &str, active: bool) -> bool {
    button::label(ui, theme, label, Opts::chip(active))
}

/// A rounded pill chip with the medium face, as in the filter panels.
pub(crate) fn pill_chip(ui: &mut Ui, theme: &Theme, label: &str, active: bool) -> bool {
    button::label(ui, theme, label, Opts::chip(active).pill().medium())
}

/// One chip per option, the current one filled; `true` when the choice changed.
pub(crate) fn single_row<T: Copy + PartialEq, L: AsRef<str>>(
    ui: &mut Ui,
    theme: &Theme,
    value: &mut T,
    options: &[T],
    label: impl Fn(T) -> L,
) -> bool {
    row(ui, |ui| {
        let mut changed = false;
        for option in options {
            let is_on = *value == *option;
            if chip(ui, theme, label(*option).as_ref(), is_on) && !is_on {
                *value = *option;
                changed = true;
            }
        }

        changed
    })
}

/// [`single_row`] in the pill style used by filter panels.
pub(crate) fn pill_single_row<T: Copy + PartialEq, L: AsRef<str>>(
    ui: &mut Ui,
    theme: &Theme,
    value: &mut T,
    options: &[T],
    label: impl Fn(T) -> L,
) -> bool {
    row(ui, |ui| {
        let mut changed = false;
        for option in options {
            let is_on = *value == *option;
            if pill_chip(ui, theme, label(*option).as_ref(), is_on) && !is_on {
                *value = *option;
                changed = true;
            }
        }

        changed
    })
}

/// "Any" and a toggle per option; none selected means any.
pub(crate) fn multi_row<T: Copy + PartialEq>(
    ui: &mut Ui,
    theme: &Theme,
    selected: &mut Vec<T>,
    options: &[T],
    label: impl Fn(T) -> String,
) -> bool {
    row(ui, |ui| {
        let mut changed = false;
        let any_on = selected.is_empty();
        let any_clicked = chip(ui, theme, t!("filter.any").as_ref(), any_on);

        if any_clicked && !any_on {
            selected.clear();
            changed = true;
        }

        for opt in options {
            let active = selected.contains(opt);
            if !chip(ui, theme, &label(*opt), active) {
                continue;
            }

            toggle(selected, *opt);
            changed = true;
        }

        changed
    })
}

/// Logo size that fits `texture` into `max` without stretching it.
pub(crate) fn fit_logo(texture: &TextureHandle, max: Vec2) -> Vec2 {
    let size = texture.size_vec2();
    if size.x <= 0.0 || size.y <= 0.0 {
        return Vec2::ZERO;
    }

    let scale = (max.x / size.x).min(max.y / size.y);
    size * scale
}

/// A loaded logo sized to fit `max`, for buttons and option rows.
pub(crate) fn logo_image(slot: ImageSlot<'_>, max: Vec2) -> Option<Image<'_>> {
    let ImageSlot::Ready(texture) = slot else { return None };
    let size = fit_logo(texture, max);
    if size.x <= 0.0 || size.y <= 0.0 {
        return None;
    }

    Some(Image::new(texture).fit_to_exact_size(size))
}

/// [`multi_row`] in the pill style used by filter panels.
pub(crate) fn pill_multi_row<T: Copy + PartialEq>(
    ui: &mut Ui,
    theme: &Theme,
    selected: &mut Vec<T>,
    options: &[T],
    label: impl Fn(T) -> String,
) -> bool {
    row(ui, |ui| {
        let mut changed = false;
        let any_on = selected.is_empty();
        let any_clicked = pill_chip(ui, theme, t!("filter.any").as_ref(), any_on);

        if any_clicked && !any_on {
            selected.clear();
            changed = true;
        }

        for opt in options {
            let active = selected.contains(opt);
            if !pill_chip(ui, theme, &label(*opt), active) {
                continue;
            }

            toggle(selected, *opt);
            changed = true;
        }

        changed
    })
}
