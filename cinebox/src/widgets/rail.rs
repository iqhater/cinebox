//! Left navigation rail: icons only, widening over the content with labels while hovered.

use cinebox_core::Section;
use egui::{Area, Color32, CornerRadius, Id, Order, Rect, Sense, Ui, WidgetInfo, WidgetType, pos2, vec2};
use egui_material_icons::MaterialIcon;
use egui_material_icons::icons::{
    ICON_ARROW_BACK, ICON_AUTO_AWESOME, ICON_BOOKMARKS, ICON_HOME, ICON_LIVE_TV, ICON_MOVIE, ICON_SETTINGS, ICON_TOYS,
};
use rust_i18n::t;

use crate::app::nav::{NavAction, RailEntry};
use crate::platform;
use crate::theme::Theme;
use crate::widgets::button::click_rect;
use crate::widgets::focus;

/// Width of the icon column while collapsed.
const WIDTH: f32 = 60.0;
const EXPANDED_W: f32 = 216.0;
const ITEM_H: f32 = 44.0;
const ITEM_GAP: f32 = 4.0;
const ITEM_INSET: f32 = 8.0;
/// Gap under the settings item, where the app info entry will go later.
const BOTTOM_INSET: f32 = 8.0;
/// Thickness of the bar that marks the active item.
pub(crate) const ACCENT_W: f32 = 3.0;
const EXPAND_SECS: f32 = 0.16;
/// The title bar's 1px bottom rule spans `bottom - 1.5 ..= bottom - 0.5`. The rail covers it
/// and starts its own edge at the rule's top, so bar and rail meet in one clean corner.
const BAR_RULE_TOP: f32 = 1.5;
const BAR_RULE_BOTTOM: f32 = 0.5;

const ENTRIES: [RailEntry; 6] = [
    RailEntry::Home,
    RailEntry::Section(Section::Movies),
    RailEntry::Section(Section::Cartoons),
    RailEntry::Section(Section::Tv),
    RailEntry::Section(Section::Anime),
    RailEntry::Library,
];
/// The settings item's id comes right after the [`ENTRIES`] ids.
const SETTINGS_INDEX: usize = ENTRIES.len();
const BACK_INDEX: usize = SETTINGS_INDEX + 1;

pub(crate) fn icon(entry: RailEntry) -> MaterialIcon {
    match entry {
        RailEntry::Home => ICON_HOME,
        RailEntry::Section(Section::Movies) => ICON_MOVIE,
        RailEntry::Section(Section::Cartoons) => ICON_TOYS,
        RailEntry::Section(Section::Tv) => ICON_LIVE_TV,
        RailEntry::Section(Section::Anime) => ICON_AUTO_AWESOME,
        RailEntry::Library => ICON_BOOKMARKS,
    }
}

pub(crate) fn label(entry: RailEntry) -> std::borrow::Cow<'static, str> {
    match entry {
        RailEntry::Home => t!("rail.home"),
        RailEntry::Section(section) => crate::i18n::section_title(section),
        RailEntry::Library => t!("rail.library"),
    }
}

/// Room the collapsed rail takes from the left edge; content is laid out against this.
#[must_use]
pub(crate) fn collapsed_width(ctx: &egui::Context) -> f32 {
    platform::edge_inset(ctx).leftf() + WIDTH
}

/// What the rail highlights and offers around its menu entries this frame.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct RailState {
    pub active: Option<RailEntry>,
    pub is_settings_open: bool,
    pub show_back: bool,
}

/// Paint the rail along the left edge of `body`, which starts at the title bar's bottom edge.
/// Returns the navigation clicked this frame.
pub(crate) fn show(parent: &Ui, body: Rect, theme: &Theme, state: RailState) -> Option<NavAction> {
    let RailState { active, is_settings_open, show_back } = state;
    let ctx = parent.ctx();
    let id = Id::new("cinebox-rail");
    let is_hovered = ctx.read_response(id).is_some_and(|response| response.contains_pointer());
    let reveal = ctx.animate_bool_with_time(id.with("expand"), is_hovered || focused(ctx), EXPAND_SECS);
    // Desktop and TV keep Back and settings in the rail; phones and tablets leave them out of it.
    let shows_extras = !platform::profile(ctx).is_handheld();
    // The background runs to the screen edge; the items keep clear of it.
    let edge = platform::edge_inset(ctx).leftf();
    let column_w = egui::lerp(WIDTH..=EXPANDED_W, reveal);
    let width = edge + column_w;
    let rail_top = body.top() - BAR_RULE_TOP - BAR_RULE_BOTTOM;
    let rect = Rect::from_min_max(pos2(body.left(), rail_top), pos2(body.left() + width, body.bottom()));
    let edge_top = body.top() - BAR_RULE_TOP;
    let mut clicked = None;

    Area::new(id.with("area")).order(Order::Middle).fixed_pos(rect.min).constrain(false).show(ctx, |ui| {
        // Area hit-testing uses its content size, so claim the whole strip.
        ui.set_min_size(rect.size());
        ui.interact(rect, id, Sense::hover());

        if reveal > 0.0 {
            let color = theme.overlay_at(reveal);
            let shadow = egui::epaint::Shadow { offset: [0, 0], blur: 24, spread: 0, color };
            // Only over the content: never onto the title bar or back over the rail.
            let content = Rect::from_min_max(pos2(rect.right(), body.top() - BAR_RULE_BOTTOM), body.right_bottom());
            ui.painter().with_clip_rect(content).add(shadow.as_shape(rect, CornerRadius::ZERO));
        }

        ui.set_clip_rect(rect);
        ui.painter().rect_filled(rect, 0.0, theme.chrome_bg);
        ui.painter().vline(rect.right() - 0.5, edge_top..=rect.bottom(), theme.edge());

        let column_left = rect.left() + edge;
        let mut top = body.top() + ITEM_INSET;
        let item_size = vec2(column_w - ITEM_INSET * 2.0, ITEM_H);

        if shows_extras && show_back {
            let back = Item {
                rect: Rect::from_min_size(pos2(column_left + ITEM_INSET, top), item_size),
                id: back_id(),
                icon: ICON_ARROW_BACK,
                text: t!("nav.back"),
                is_active: false,
                reveal,
            };
            if item_ui(ui, &back, theme) {
                clicked = Some(NavAction::GoBack);
            }
            top += ITEM_H + ITEM_GAP;
        }

        for (index, entry) in ENTRIES.into_iter().enumerate() {
            if entry == RailEntry::Library {
                let y = top + ITEM_GAP;
                let x_range = (column_left + ITEM_INSET)..=(rect.right() - ITEM_INSET);
                ui.painter().hline(x_range, y, theme.edge());
                top += ITEM_GAP * 3.0;
            }

            let item_rect = Rect::from_min_size(pos2(column_left + ITEM_INSET, top), item_size);
            let item = Item {
                rect: item_rect,
                id: item_id(index),
                icon: icon(entry),
                text: label(entry),
                is_active: active == Some(entry),
                reveal,
            };
            if item_ui(ui, &item, theme) {
                clicked = Some(NavAction::OpenRail(entry));
            }

            top += ITEM_H + ITEM_GAP;
        }

        let settings_top = rect.bottom() - BOTTOM_INSET - ITEM_H;
        if shows_extras && settings_top >= top {
            let settings = Item {
                rect: Rect::from_min_size(pos2(column_left + ITEM_INSET, settings_top), item_size),
                id: settings_id(),
                icon: ICON_SETTINGS,
                text: t!("nav.settings"),
                is_active: is_settings_open,
                reveal,
            };
            if item_ui(ui, &settings, theme) {
                clicked = Some(NavAction::OpenSettings);
            }
        }

        let active_index = ENTRIES.iter().position(|entry| Some(*entry) == active);
        if let Some(index) = active_index {
            let mut members: Vec<Id> = (0..ENTRIES.len()).map(item_id).collect();
            if shows_extras {
                members.push(settings_id());
                if show_back {
                    members.push(back_id());
                }
            }
            focus::group(ctx, members, item_id(index));
        }
    });

    clicked
}

fn item_id(index: usize) -> Id {
    Id::new(("cinebox-rail-item", index))
}

fn settings_id() -> Id {
    item_id(SETTINGS_INDEX)
}

fn back_id() -> Id {
    item_id(BACK_INDEX)
}

/// The D-pad is on the rail: it opens with labels, as under the pointer.
#[must_use]
pub(crate) fn focused(ctx: &egui::Context) -> bool {
    let focused = ctx.memory(egui::Memory::focused);
    focused.is_some_and(is_item)
}

/// The D-pad was on the rail when this frame's keys arrived.
#[must_use]
pub(crate) fn had_focus(ctx: &egui::Context) -> bool {
    focus::focused_before_input(ctx).is_some_and(is_item)
}

pub(crate) fn is_item(id: Id) -> bool {
    (0..=BACK_INDEX).any(|index| item_id(index) == id)
}

pub(crate) fn focus(ctx: &egui::Context, entry: RailEntry) {
    let Some(index) = ENTRIES.iter().position(|item| *item == entry) else {
        return;
    };

    ctx.memory_mut(|mem| mem.request_focus(item_id(index)));
}

struct Item {
    rect: Rect,
    id: Id,
    icon: MaterialIcon,
    text: std::borrow::Cow<'static, str>,
    is_active: bool,
    /// How far the rail has widened, from 0 (icons only) to 1 (full labels).
    reveal: f32,
}

/// The fill of a menu item: lit under the focus mark, raised while it is the current page.
pub(crate) fn item_fill(response: &egui::Response, is_active: bool, theme: &Theme) -> Color32 {
    if focus::own_mark(response) {
        return theme.widget_hover;
    }

    if is_active { theme.widget_active } else { Color32::TRANSPARENT }
}

fn item_ui(ui: &Ui, item: &Item, theme: &Theme) -> bool {
    let Item { rect, id, icon, text, is_active, reveal } = item;
    let (rect, id, is_active, reveal) = (*rect, *id, *is_active, *reveal);
    let text = text.as_ref();
    let response = click_rect(ui, id, rect);
    // Open, the rail covers the page's first column: the D-pad measures from its closed edge.
    let collapsed = Rect::from_min_size(rect.min, vec2(WIDTH - ITEM_INSET * 2.0, ITEM_H));
    focus::rest_at(ui.ctx(), response.id, collapsed);
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, is_active, text));

    let painter = ui.painter();
    painter.rect_filled(rect, theme.rounding(theme.radius_card), item_fill(&response, is_active, theme));

    if is_active {
        let accent_top = rect.center().y - ITEM_H * 0.25;
        let accent = Rect::from_min_size(pos2(rect.left(), accent_top), vec2(ACCENT_W, ITEM_H * 0.5));
        painter.rect_filled(accent, theme.rounding(ACCENT_W), theme.title);
    }

    let foreground = if is_active { theme.title } else { theme.muted_bright };
    let icon_center = pos2(rect.left() + (WIDTH - ITEM_INSET * 2.0) * 0.5, rect.center().y);
    let icon_font = egui::FontId::new(theme.text_icon_lg, icon.font_family());
    let icon = painter.layout_no_wrap(icon.codepoint.to_owned(), icon_font, foreground);
    let icon_pos = pos2(icon_center.x - icon.mesh_bounds.center().x, icon_center.y - icon.mesh_bounds.center().y);
    painter.galley(icon_pos, icon, foreground);

    if reveal > 0.0 {
        let color = foreground.gamma_multiply(reveal);
        let text = painter.layout_no_wrap(text.to_owned(), theme.medium_font(theme.text_section), color);
        let text_pos = pos2(rect.left() + WIDTH - ITEM_INSET, rect.center().y - text.size().y * 0.5);
        painter.with_clip_rect(rect).galley(text_pos, text, color);
    }

    response.clicked()
}
