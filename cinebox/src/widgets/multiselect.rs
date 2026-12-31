//! `ComboBox` that keeps several values checked.

use egui::{Atoms, Color32, ComboBox, Image, PopupCloseBehavior, RichText, TextStyle, Ui};
use egui_material_icons::icons::ICON_CHECK;
use rust_i18n::t;

use super::button;
use super::chips;
use super::combo;
use crate::theme::Theme;
use crate::widgets::focus;

/// The closed box: its state's id and the text shown while nothing is selected.
#[derive(Clone, Copy)]
pub(crate) struct Closed<'a> {
    pub id: &'a str,
    pub any_label: Option<&'a str>,
}

pub(crate) fn show_with<T: Copy + PartialEq>(
    ui: &mut Ui,
    theme: &Theme,
    id: &str,
    selected: &mut Vec<T>,
    choices: combo::Choices<'_, T, impl Fn(T) -> String>,
) -> bool {
    show(ui, theme, Closed { id, any_label: None }, selected, choices)
}

pub(crate) fn show<T: Copy + PartialEq>(
    ui: &mut Ui,
    theme: &Theme,
    state: Closed<'_>,
    selected: &mut Vec<T>,
    choices: combo::Choices<'_, T, impl Fn(T) -> String>,
) -> bool {
    show_with_logo(ui, theme, state, selected, choices, no_logo::<T>)
}

fn no_logo<T>(_: T) -> Option<Image<'static>> {
    None
}

/// [`show`] with an optional logo before each option's label.
#[expect(clippy::too_many_arguments, reason = "one parameter per existing multiselect input plus the logo lookup")]
pub(crate) fn show_with_logo<'a, T: Copy + PartialEq>(
    ui: &mut Ui,
    theme: &Theme,
    state: Closed<'_>,
    selected: &mut Vec<T>,
    choices: combo::Choices<'_, T, impl Fn(T) -> String>,
    logo: impl Fn(T) -> Option<Image<'a>>,
) -> bool {
    let Closed { id, any_label } = state;
    let combo::Choices { options, label } = choices;
    let mut changed = false;
    let width = ui.available_width();
    let any_label = any_label.map_or_else(|| t!("filter.any").into_owned(), str::to_owned);
    let closed_text = closed_label(selected, &label, &any_label);
    let selected_text = RichText::new(closed_text).color(theme.label);

    ui.scope(|ui| {
        combo::apply_look(ui, theme, combo::HEIGHT, true, true);
        // Several values: picking one keeps the list open for the next.
        let closing = PopupCloseBehavior::CloseOnClickOutside;
        let closed = ComboBox::from_id_salt(id).width(width).selected_text(selected_text).close_behavior(closing);
        let combo = combo::fit_popup(ui, theme, closed).show_ui(ui, |ui| {
            focus::trap(ui);
            ui.style_mut().text_styles.insert(TextStyle::Button, theme.medium_font(theme.text_body));
            ui.visuals_mut().selection.bg_fill = theme.accent;
            let opening = focus::focused_layer(ui.ctx()) != Some(ui.layer_id());
            let first_on = options.iter().position(|opt| selected.contains(opt));
            let entry = first_on.unwrap_or(0);
            for (index, opt) in options.iter().enumerate() {
                let on = selected.contains(opt);
                let (check_color, text_color) =
                    if on { (theme.btn_primary_fg, theme.btn_primary_fg) } else { (Color32::TRANSPARENT, theme.label) };
                let check = ICON_CHECK.rich_text().size(theme.text_icon).color(check_color);
                let mut atoms = Atoms::new(check);
                if let Some(logo) = logo(*opt) {
                    atoms.push_right(logo);
                }
                atoms.push_right(RichText::new(label(*opt)).color(text_color));
                let row = ui.selectable_label(on, atoms);
                focus::track(&row);
                if opening && index == entry {
                    focus::enter_popup(&row);
                }

                if !row.clicked() {
                    continue;
                }

                chips::toggle(selected, *opt);
                changed = true;
            }
        });
        button::pointing(combo.response);
    });

    changed
}

fn closed_label<T: Copy>(selected: &[T], label: &impl Fn(T) -> String, any_label: &str) -> String {
    if selected.is_empty() {
        return any_label.to_owned();
    }

    if let [only] = selected {
        return label(*only);
    }

    format!("{} {}", selected.len(), t!("filter.selected"))
}
