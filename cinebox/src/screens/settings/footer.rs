//! Version, update status and controls pinned to the bottom-right of the settings drawer.

use std::borrow::Cow;

use egui::{Align, Atom, Color32, Layout, Stroke, Ui, UiBuilder, vec2};
use egui_material_icons::MaterialIcon;
use egui_material_icons::icons::{ICON_DOWNLOAD, ICON_OPEN_IN_NEW, ICON_REFRESH, ICON_SYSTEM_UPDATE};
use rust_i18n::t;

use crate::platform;
use crate::services::Services;
use crate::services::jobs;
use crate::services::updates::{UpdateMethod, UpdateOffer, UpdateState};
use crate::theme::Theme;
use crate::widgets::{button, text};

const FOOTER_H: f32 = 40.0;
const COMPACT_FOOTER_H: f32 = 52.0;
const ACTION_H: f32 = 28.0;
const GAP: f32 = 10.0;
const SPINNER: f32 = 14.0;

pub(super) fn height(ctx: &egui::Context) -> f32 {
    if platform::compact(ctx).is_some() { COMPACT_FOOTER_H } else { FOOTER_H }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Update,
    Install,
    Retry,
    OpenRelease,
}

impl Action {
    fn icon(self) -> MaterialIcon {
        match self {
            Self::Update => ICON_DOWNLOAD,
            Self::Install => ICON_SYSTEM_UPDATE,
            Self::Retry => ICON_REFRESH,
            Self::OpenRelease => ICON_OPEN_IN_NEW,
        }
    }

    fn label(self) -> Cow<'static, str> {
        match self {
            Self::Update | Self::OpenRelease => t!("updates.update"),
            Self::Install => t!("updates.install"),
            Self::Retry => t!("updates.retry"),
        }
    }
}

struct Status {
    text: String,
    color: Color32,
    detail: Option<String>,
    busy: bool,
}

/// A button measured before anything is drawn, so it can drop its label on a
/// narrow phone drawer and stay usable by its icon and tooltip.
struct ButtonPlan {
    label: Cow<'static, str>,
    icon: MaterialIcon,
    opts: button::Opts,
    pad_y: f32,
    full_w: f32,
}

impl ButtonPlan {
    fn new(ui: &Ui, theme: &Theme, base: button::Opts, icon: MaterialIcon, label: Cow<'static, str>) -> Self {
        let pad_y = button::icon_label_pad_y(ui, theme, icon, base.min_size.y);
        let opts = base.pad_y(pad_y);
        let full_w = button::icon_label_width(ui, theme, icon, label.as_ref(), opts);

        Self { label, icon, opts, pad_y, full_w }
    }

    fn render(self, ui: &mut Ui, theme: &Theme, control_h: f32, show_label: bool) -> bool {
        if show_label {
            return button::icon_label(ui, theme, self.icon, self.label.as_ref(), self.opts);
        }

        let color = match self.opts.tone {
            button::Tone::Primary => theme.btn_primary_fg,
            button::Tone::Secondary => theme.title,
            button::Tone::Link => theme.accent,
        };
        let atoms = (Atom::grow(), self.icon.rich_text().size(theme.text_icon).color(color), Atom::grow());
        let opts = match self.opts.tone {
            button::Tone::Primary => button::Opts::primary(vec2(control_h, control_h)),
            button::Tone::Secondary => button::Opts::secondary(vec2(control_h, control_h)),
            button::Tone::Link => button::Opts::link(vec2(control_h, control_h)),
        }
        .pad_y(self.pad_y);
        let response = button::add_named(ui, theme, atoms, opts, Some(self.label.as_ref()));

        response.on_hover_text(self.label.as_ref()).clicked()
    }
}

pub(super) fn paint(ui: &mut Ui, svc: &mut Services, theme: &Theme) {
    let rect = ui.max_rect();
    let ctx = ui.ctx().clone();
    let compact = platform::compact(&ctx).is_some();
    let control_h = if compact { button::TOUCH_H } else { ACTION_H };

    ui.painter().hline(rect.x_range(), rect.top(), theme.edge());

    let state = svc.updates.state();
    if let UpdateState::Downloading { received, total: Some(total), .. } = &state
        && *total > 0
    {
        let width = rect.width() * (f32::from(percent_of(*received, *total)) / 100.0);
        ui.painter().hline(rect.left()..=rect.left() + width, rect.top() + 1.0, Stroke::new(2.0, theme.accent));
    }

    let inner = rect.shrink2(vec2(0.0, 3.0));
    let mut row = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::right_to_left(Align::Center)));
    row.spacing_mut().item_spacing.x = GAP;

    let version = format!("v{}", crate::services::updates::CURRENT_VERSION);
    let status = status_for(&state, theme);
    let action = action_for(&state);

    let version_w = text_width(&row, theme, &version);
    let status_w = status.as_ref().map_or(0.0, |status| text_width(&row, theme, &status.text));
    let status_extra = if status.is_some() { GAP + status_w } else { 0.0 };
    let spinner_extra = if status.as_ref().is_some_and(|status| status.busy) { GAP + SPINNER } else { 0.0 };
    let available = inner.width();
    let used = version_w + status_extra + spinner_extra;

    let check_plan = state.can_check().then(|| {
        let base = button::Opts::secondary(vec2(0.0, control_h)).medium();
        let plan = ButtonPlan::new(&row, theme, base, ICON_REFRESH, t!("updates.check"));
        let show_label = used + GAP + plan.full_w <= available;

        (plan, show_label)
    });
    let action_plan = action.map(|action| {
        let base = button::Opts::primary(vec2(0.0, control_h)).medium();
        let plan = ButtonPlan::new(&row, theme, base, action.icon(), action.label());
        let show_label = used + GAP + plan.full_w <= available;

        (action, plan, show_label)
    });

    // Right to left: the version, the status beside it, then the buttons.
    row.label(text::plain(version.as_str(), theme.text_small, theme.muted_bright));

    if let Some(status) = status {
        let label = row.label(text::plain(status.text.as_str(), theme.text_small, status.color));
        if let Some(detail) = status.detail {
            label.on_hover_text(detail);
        }

        if status.busy {
            row.add(egui::Spinner::new().size(SPINNER).color(theme.muted));
        }
    }

    let check_clicked = check_plan.map(|(plan, show_label)| plan.render(&mut row, theme, control_h, show_label));
    let action_clicked = action_plan.map(|(_, plan, show_label)| plan.render(&mut row, theme, control_h, show_label));

    if let Some(true) = check_clicked {
        let net = jobs::net_config(&svc.settings);
        svc.updates.check_now(&ctx, &net);
        ctx.request_repaint();
    }

    if let Some(true) = action_clicked
        && let Some(action) = action
    {
        run_action(action, &state, svc, &ctx);
    }
}

fn run_action(action: Action, state: &UpdateState, svc: &mut Services, ctx: &egui::Context) {
    match action {
        Action::Update => {
            let net = jobs::net_config(&svc.settings);
            svc.updates.start_download(ctx, &net);
        }
        Action::Install => svc.updates.install(ctx),
        Action::Retry => {
            let net = jobs::net_config(&svc.settings);
            svc.updates.retry(ctx, &net);
        }
        Action::OpenRelease => {
            if let Some(offer) = available_offer(state) {
                ctx.open_url(egui::OpenUrl::new_tab(&offer.release_url));
            }
        }
    }
}

fn available_offer(state: &UpdateState) -> Option<&UpdateOffer> {
    if let UpdateState::Available { offer } = state {
        return Some(offer);
    }

    None
}

fn action_for(state: &UpdateState) -> Option<Action> {
    match state {
        UpdateState::Available { offer } => Some(match offer.method {
            UpdateMethod::ReleasePage => Action::OpenRelease,
            UpdateMethod::WindowsZip | UpdateMethod::AppImage { .. } | UpdateMethod::Android { .. } => Action::Update,
        }),
        UpdateState::Ready(_) => Some(Action::Install),
        UpdateState::UpdateFailed { .. } => Some(Action::Retry),
        UpdateState::Idle
        | UpdateState::Checking
        | UpdateState::UpToDate
        | UpdateState::Downloading { .. }
        | UpdateState::Installing { .. }
        | UpdateState::CheckFailed { .. } => None,
    }
}

fn status_for(state: &UpdateState, theme: &Theme) -> Option<Status> {
    match state {
        UpdateState::Idle => None,
        UpdateState::Checking => {
            Some(Status { text: t!("updates.checking").into_owned(), color: theme.muted, detail: None, busy: true })
        }
        UpdateState::UpToDate => {
            Some(Status { text: t!("updates.up_to_date").into_owned(), color: theme.ok, detail: None, busy: false })
        }
        UpdateState::Available { offer } => Some(Status {
            text: t!("updates.available", version = offer.version.as_str()).into_owned(),
            color: theme.accent,
            detail: None,
            busy: false,
        }),
        UpdateState::Downloading { received, total, .. } => {
            let text = match total {
                Some(total) if *total > 0 => {
                    t!("updates.downloading_percent", percent = percent_of(*received, *total)).into_owned()
                }
                _ => t!("updates.downloading", mb = format_mb(*received)).into_owned(),
            };
            Some(Status { text, color: theme.muted_bright, detail: None, busy: false })
        }
        UpdateState::Ready(_) => {
            Some(Status { text: t!("updates.ready").into_owned(), color: theme.ok, detail: None, busy: false })
        }
        UpdateState::Installing { .. } => Some(Status {
            text: t!("updates.installing").into_owned(),
            color: theme.muted_bright,
            detail: None,
            busy: true,
        }),
        UpdateState::CheckFailed { message, .. } => Some(Status {
            text: t!("updates.check_failed").into_owned(),
            color: theme.err,
            detail: Some(message.clone()),
            busy: false,
        }),
        UpdateState::UpdateFailed { message, .. } => Some(Status {
            text: t!("updates.update_failed").into_owned(),
            color: theme.err,
            detail: Some(message.clone()),
            busy: false,
        }),
    }
}

fn text_width(ui: &Ui, theme: &Theme, value: &str) -> f32 {
    let font = theme.ui_font(theme.text_small);
    ui.painter().layout_no_wrap(value.to_owned(), font, Color32::WHITE).size().x
}

fn percent_of(received: u64, total: u64) -> u16 {
    if total == 0 {
        return 0;
    }

    let percent = received.min(total).saturating_mul(100) / total;
    u16::try_from(percent).unwrap_or(100).min(100)
}

#[expect(clippy::cast_precision_loss, reason = "the caption rounds megabytes for display only")]
fn format_mb(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / (1024.0 * 1024.0))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use cinebox_core::{Store, StoreError};
    use egui::accesskit::Role;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use super::*;
    use crate::services::db_block_on;

    struct FooterHarness {
        theme: Theme,
        fonts: bool,
        services: Services,
    }

    fn harness(initial: UpdateState) -> Result<Harness<'static, FooterHarness>, StoreError> {
        let db = Arc::new(db_block_on(Store::memory())?);
        let mut services = Services::offline(db);
        services.updates.set_state(initial);

        Ok(Harness::builder().with_size(vec2(420.0, 60.0)).build_ui_state(
            |ui, app: &mut FooterHarness| {
                if !app.fonts {
                    crate::theme::fonts::install(ui.ctx(), &platform::FontFiles::embedded());
                    app.theme.apply(ui.ctx());
                    app.fonts = true;
                    return;
                }

                paint(ui, &mut app.services, &app.theme);
            },
            FooterHarness { theme: Theme::dark(), fonts: false, services },
        ))
    }

    #[test]
    fn percent_stays_in_range() {
        assert_eq!(percent_of(0, 100), 0);
        assert_eq!(percent_of(50, 100), 50);
        assert_eq!(percent_of(150, 100), 100);
        assert_eq!(percent_of(5, 0), 0);
    }

    #[test]
    fn megabytes_have_one_decimal() {
        assert_eq!(format_mb(0), "0.0");
        assert_eq!(format_mb(1024 * 1024), "1.0");
        assert_eq!(format_mb(2 * 1024 * 1024 + 512 * 1024), "2.5");
    }

    #[test]
    fn footer_always_shows_the_version_and_check_button() -> Result<(), StoreError> {
        let mut harness = harness(UpdateState::Idle)?;
        harness.run();

        let version = format!("v{}", crate::services::updates::CURRENT_VERSION);
        assert!(harness.query_by_label(version.as_str()).is_some(), "version label");
        assert!(
            harness.query_by_role_and_label(Role::Button, &version).is_none(),
            "the version itself is not a button"
        );
        assert!(
            harness.query_by_role_and_label(Role::Button, t!("updates.check").as_ref()).is_some(),
            "check for updates button"
        );
        assert!(
            harness.query_by_role_and_label(Role::Button, t!("updates.update").as_ref()).is_none(),
            "no update button without a newer release"
        );
        Ok(())
    }

    #[test]
    fn up_to_date_shows_latest_version_status() -> Result<(), StoreError> {
        let mut harness = harness(UpdateState::UpToDate)?;
        harness.run();

        let status = t!("updates.up_to_date").into_owned();
        assert!(harness.query_by_label(status.as_str()).is_some(), "latest version status");
        assert!(
            harness.query_by_role_and_label(Role::Button, t!("updates.check").as_ref()).is_some(),
            "check for updates button stays available"
        );
        assert!(
            harness.query_by_role_and_label(Role::Button, t!("updates.update").as_ref()).is_none(),
            "no update button on the latest version"
        );
        Ok(())
    }

    #[test]
    fn newer_release_shows_status_and_update_button() -> Result<(), StoreError> {
        let offer = UpdateOffer {
            version: String::from("9.9.9"),
            tag: String::from("v9.9.9"),
            release_url: String::from("https://github.com/dexsper/cinebox/releases/tag/v9.9.9"),
            method: UpdateMethod::ReleasePage,
            asset: None,
        };
        let mut harness = harness(UpdateState::Available { offer })?;
        harness.run();

        let status = t!("updates.available", version = "9.9.9").into_owned();
        assert!(harness.query_by_label(status.as_str()).is_some(), "status beside the version");
        assert!(
            harness.query_by_role_and_label(Role::Button, t!("updates.update").as_ref()).is_some(),
            "update button"
        );
        assert!(
            harness.query_by_role_and_label(Role::Button, t!("updates.check").as_ref()).is_none(),
            "the update button replaces the check button"
        );
        Ok(())
    }
}
