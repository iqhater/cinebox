//! Where the platform meets egui: each frame's input and upkeep, and the
//! on-screen keyboard behind text fields.

pub(crate) mod text_input;

use egui::{Context, Key, RawInput};

use super::{DeviceEvent, Windowing, device, profile, take_covered_edges};

/// What the frame's input left for the app after the platform's conversion.
#[derive(Debug, Default)]
pub(crate) struct FrameInput {
    /// Device events the app itself acts on.
    pub(crate) events: Vec<DeviceEvent>,
    /// The mouse's Forward button was pressed this frame.
    pub(crate) is_forward: bool,
}

/// Before egui sees the frame's input: the OS Back and the mouse's side buttons
/// become keys, which popups, fields and navigation already handle, and on-screen
/// keyboard edits wait for their field. Returns what the app itself acts on.
pub(crate) fn take_input(ctx: &Context, raw_input: &mut RawInput) -> FrameInput {
    if profile(ctx).windowing == Windowing::System {
        back_is_escape(raw_input);
    }
    let is_forward = mouse_history_buttons(raw_input);

    let device = device(ctx);
    let mut events = Vec::new();
    while let Some(event) = device.poll_event() {
        match event {
            DeviceEvent::Text(text) => text_input::feed(ctx, raw_input, text),
            DeviceEvent::Back => press_escape(raw_input),
            DeviceEvent::Media(_) | DeviceEvent::Speech(_) | DeviceEvent::SearchKey => events.push(event),
        }
    }

    FrameInput { events, is_forward }
}

fn back_is_escape(raw_input: &mut RawInput) {
    for event in &mut raw_input.events {
        let egui::Event::Key { key, .. } = event else {
            continue;
        };

        if *key == Key::BrowserBack {
            *key = Key::Escape;
        }
    }
}

/// Mouse Back acts like the OS Back (Escape); mouse Forward is reported to the
/// app. The extra buttons never reach widgets as clicks.
fn mouse_history_buttons(raw_input: &mut RawInput) -> bool {
    let mut taps = Vec::new();
    let mut is_forward = false;
    raw_input.events.retain(|event| {
        let egui::Event::PointerButton { button, pressed, .. } = event else {
            return true;
        };

        match *button {
            egui::PointerButton::Extra1 => {
                if *pressed {
                    taps.push(Key::Escape);
                }
                false
            }
            egui::PointerButton::Extra2 => {
                is_forward |= *pressed;
                false
            }
            egui::PointerButton::Primary | egui::PointerButton::Secondary | egui::PointerButton::Middle => true,
        }
    });

    for key in taps {
        tap_key(raw_input, key);
    }

    is_forward
}

fn press_escape(raw_input: &mut RawInput) {
    tap_key(raw_input, Key::Escape);
}

fn tap_key(raw_input: &mut RawInput, key: Key) {
    for pressed in [true, false] {
        raw_input.events.push(egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
    }
}

/// Per-frame upkeep before the app's own logic.
pub(crate) fn begin_frame(ctx: &Context) {
    if let Some(width) = profile(ctx).layout_width {
        fit_layout_width(ctx, width);
    }

    take_covered_edges(ctx);
}

/// After every widget of the frame is shown.
pub(crate) fn end_frame(ctx: &Context) {
    text_input::sync(ctx);
}

fn fit_layout_width(ctx: &Context, layout_points: f32) {
    let Some(native) = ctx.input(|i| i.viewport().native_pixels_per_point) else {
        return;
    };

    if native <= 0.0 {
        return;
    }

    let window_pixels = ctx.content_rect().width() * ctx.pixels_per_point();
    if window_pixels <= 0.0 {
        return;
    }

    let zoom = window_pixels / layout_points / native;
    if (ctx.zoom_factor() - zoom).abs() > 0.01 {
        ctx.set_zoom_factor(zoom);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(key: Key, pressed: bool) -> egui::Event {
        egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE }
    }

    #[test]
    fn back_becomes_escape_both_ways() {
        let events = vec![key(Key::BrowserBack, true), key(Key::BrowserBack, false)];
        let mut raw = RawInput { events, ..Default::default() };

        back_is_escape(&mut raw);

        let all_escape = raw.events.iter().all(|event| {
            let egui::Event::Key { key, .. } = event else {
                return false;
            };

            *key == Key::Escape
        });
        assert!(all_escape);
    }

    #[test]
    fn mouse_side_buttons_become_history_input() {
        let button = |button: egui::PointerButton, pressed: bool| egui::Event::PointerButton {
            pos: egui::pos2(0.0, 0.0),
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let clicked = button(egui::PointerButton::Primary, true);
        let events = vec![
            clicked,
            button(egui::PointerButton::Extra1, true),
            button(egui::PointerButton::Extra1, false),
            button(egui::PointerButton::Extra2, true),
            button(egui::PointerButton::Extra2, false),
        ];
        let mut raw = RawInput { events, ..Default::default() };

        let is_forward = mouse_history_buttons(&mut raw);

        assert!(is_forward);
        assert!(matches!(
            raw.events.first(),
            Some(egui::Event::PointerButton { button: egui::PointerButton::Primary, .. })
        ));
        let keys: Vec<_> = raw
            .events
            .iter()
            .filter_map(|event| {
                let egui::Event::Key { key, pressed, .. } = event else {
                    return None;
                };

                Some((*key, *pressed))
            })
            .collect();
        assert_eq!(keys, [(Key::Escape, true), (Key::Escape, false)]);
    }
}
