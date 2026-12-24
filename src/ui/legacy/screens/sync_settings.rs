//! Sync settings overlay - data-driven from `AppState::sync` +
//! `AppState::sync_status`.
//!
//! Three top-level shapes:
//! - **Connected**: shows account / file / last-sync, with Sync now + Disconnect.
//! - **Reconnect required**: refresh token expired; offers Reconnect button.
//! - **Disconnected**: vault is local-only; offers Connect button (sends
//!   user back through the Connect overlay).
//!
//! The activity log + behavior-toggles sections from the original mockup
//! were removed because they were 100% static demo data - re-introducing
//! them as live data is a future job (would need a sync-event log).

use gpui::{
    AnyElement, ClickEvent, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _,
    px,
};
use gpui_component::{Sizable as _, h_flex, v_flex};

use crate::app::actions::{OpenConnect, OpenReconnect};
use crate::app::time::relative_time_label;
use crate::app::{SyncBinding, SyncChangeKind, SyncHistoryEntry, SyncQuestion, SyncStatus};
use crate::keepass::limits::KdfCost;
use crate::tr;
use crate::ui::app_shell::AppShell;
use crate::ui::icons::AppIcon;
use crate::ui::palette;
use crate::ui::widgets::atoms::{ChipTone, chip, line, plural};
use crate::ui::widgets::interaction::Interaction as _;

/// Render the Sync tab body - content only, no chrome. The unified
/// Settings overlay (`screens::settings`) wraps this with the sidebar
/// and header. The three Connected / Reconnect / Disconnected shapes
/// are picked from `AppState::sync_binding` + `sync_status`.
pub fn render_tab_body(shell: &AppShell, cx: &mut Context<AppShell>) -> AnyElement {
    let state_handle = shell.state().clone();
    let snapshot = state_handle.read(cx);
    let binding = snapshot.sync_binding().cloned_for_render();
    let status = SyncStatusView::of(snapshot.sync_status());
    let history: Vec<SyncHistoryEntry> = snapshot.sync_history().to_vec();
    let remote_kdf = snapshot.remote_kdf_confirmation_for_active();

    match sync_tab_mode(binding.is_some(), &status) {
        SyncTabMode::Reconnect => render_reconnect(status.detail.as_deref(), cx),
        SyncTabMode::Connected => render_connected(
            binding.as_ref().expect("connected mode requires a binding"),
            &status,
            &history,
            shell.disconnect_armed(),
            remote_kdf,
            cx,
        ),
        SyncTabMode::Restoring => render_restore(&status, cx),
        SyncTabMode::Disconnected => render_disconnected(cx),
    }
}

/// Everything this tab renders about the sync status, taken before the
/// `AppState` borrow ends.
///
/// The borrow is why the status used to be cloned here, and a `SyncStatus`
/// clone deep-copies two decrypted databases in its `Conflict` variant, once
/// per render of this tab. Nothing below needs those, only a label, a tone
/// and a line of text.
struct SyncStatusView {
    kind: SyncStatusKind,
    /// The status line under the provider name, already written for a person.
    summary: String,
    /// The failure or reconnect message, when there is one.
    detail: Option<String>,
}

/// The `SyncStatus` variants, without their payloads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SyncStatusKind {
    Idle,
    Synced,
    Syncing,
    Failed,
    Waiting,
    Conflict,
    Connecting,
    Restoring,
    Disconnected,
    Reconnect,
}

impl SyncStatusView {
    fn of(status: &SyncStatus) -> Self {
        let kind = match status {
            SyncStatus::Idle => SyncStatusKind::Idle,
            SyncStatus::Synced { .. } => SyncStatusKind::Synced,
            SyncStatus::Syncing => SyncStatusKind::Syncing,
            SyncStatus::Failed(_) | SyncStatus::Question { .. } => SyncStatusKind::Failed,
            SyncStatus::Waiting => SyncStatusKind::Waiting,
            SyncStatus::Conflict(_) => SyncStatusKind::Conflict,
            SyncStatus::Connecting => SyncStatusKind::Connecting,
            SyncStatus::Restoring => SyncStatusKind::Restoring,
            SyncStatus::Disconnected => SyncStatusKind::Disconnected,
            SyncStatus::Reconnect { .. } => SyncStatusKind::Reconnect,
        };
        let summary = match status {
            SyncStatus::Synced { at, auto_merged } => {
                let base = format!("Last synced at {}", at.format("%H:%M:%S"));
                if *auto_merged > 0 {
                    // Counts both fresh remote-only entries AND existing
                    // entries where remote had a strictly newer
                    // last_modification (the merge module auto-resolves
                    // those). "merged" covers both cases; "pulled in N new
                    // entries" was misleading after last-write-wins landed.
                    let merged = plural(*auto_merged, "entry", "entries");
                    format!("{base} · merged {merged} from remote")
                } else {
                    base
                }
            }
            // The message is already written for a person: `note_sync_failure`
            // classifies the error where the type is still available, so this
            // does not have to guess from the text.
            SyncStatus::Failed(message) => message.clone(),
            SyncStatus::Waiting => tr!("save.sync_waits").to_string(),
            SyncStatus::Question { about, .. } => question(about).into(),
            SyncStatus::Syncing => "Syncing now…".into(),
            SyncStatus::Connecting => "Connecting…".into(),
            SyncStatus::Conflict(_) => "Awaiting conflict resolution".into(),
            _ => "-".into(),
        };
        let detail = match status {
            SyncStatus::Failed(message) => Some(message.clone()),
            SyncStatus::Question { about, .. } => Some(question(about).into()),
            SyncStatus::Reconnect { detail } => detail.clone(),
            _ => None,
        };
        Self {
            kind,
            summary,
            detail,
        }
    }

    fn chip(&self) -> (SharedString, ChipTone) {
        let (word, tone) = match self.kind {
            SyncStatusKind::Idle => ("Idle", ChipTone::Gray),
            SyncStatusKind::Synced => ("Synced", ChipTone::Green),
            SyncStatusKind::Syncing => ("Syncing", ChipTone::Blue),
            SyncStatusKind::Failed => ("Failed", ChipTone::Orange),
            SyncStatusKind::Waiting => return (tr!("save.sync_waiting"), ChipTone::Gray),
            SyncStatusKind::Conflict => ("Conflict", ChipTone::Orange),
            SyncStatusKind::Connecting | SyncStatusKind::Restoring => {
                ("Connecting", ChipTone::Blue)
            }
            SyncStatusKind::Disconnected | SyncStatusKind::Reconnect => ("Off", ChipTone::Gray),
        };
        (word.into(), tone)
    }
}

/// A question in the words of a failed sync.
pub(super) fn question(about: &SyncQuestion) -> &'static str {
    match about {
        SyncQuestion::Cost { .. } => {
            "The synced vault now takes longer to unlock. Review it in Settings → Sync."
        }
        SyncQuestion::OtherPassword => {
            "Remote file uses a different master password - cannot merge automatically."
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SyncTabMode {
    Connected,
    Restoring,
    Reconnect,
    Disconnected,
}

fn sync_tab_mode(has_binding: bool, status: &SyncStatusView) -> SyncTabMode {
    match (has_binding, status.kind) {
        (_, SyncStatusKind::Reconnect) => SyncTabMode::Reconnect,
        (true, _) => SyncTabMode::Connected,
        // A restore starts only after the per-vault config was loaded from
        // disk. Until token refresh succeeds there is deliberately no live
        // SyncBinding yet, so treating this as "local-only" is misleading.
        // A binding-less failure is the corresponding failed restore and
        // should retain that context instead of offering a fresh Connect.
        (false, SyncStatusKind::Restoring | SyncStatusKind::Failed) => SyncTabMode::Restoring,
        (false, _) => SyncTabMode::Disconnected,
    }
}

// --------------- bodies ---------------

fn render_connected(
    binding: &BindingSnapshot,
    status: &SyncStatusView,
    history: &[SyncHistoryEntry],
    disconnect_armed: bool,
    remote_kdf: Option<KdfCost>,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let provider_name = match binding.provider {
        crate::sync::config::SyncProvider::SharePoint => "SharePoint",
        crate::sync::config::SyncProvider::ICloudDrive => "iCloud Drive",
    };
    let (chip_label, chip_tone) = status.chip();
    let status_chip = chip(chip_label, chip_tone);
    let last_sync = status.summary.clone();

    v_flex()
        .gap_4()
        .child(
            v_flex()
                .gap_4()
                .p_4()
                .rounded(px(10.))
                .bg(palette::blue_soft())
                .border_1()
                .border_color(palette::blue_border())
                .child(
                    h_flex()
                        .gap_3p5()
                        .items_center()
                        .child(
                            div()
                                .size(px(44.))
                                .rounded(px(9.))
                                .bg(palette::panel())
                                .border_1()
                                .border_color(palette::blue_border())
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    gpui_component::Icon::from(AppIcon::Cloud)
                                        .with_size(gpui_component::Size::Size(px(22.)))
                                        .text_color(palette::blue()),
                                ),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .gap_0p5()
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .items_center()
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_weight(gpui::FontWeight::BOLD)
                                                .child(provider_name),
                                        )
                                        .child(status_chip),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(palette::text_muted())
                                        .font_family("JetBrains Mono")
                                        .child(binding.account_email.clone()),
                                ),
                        )
                        .child(disconnect_button(cx)),
                )
                .when(disconnect_armed, |this| {
                    this.child(disconnect_confirmation(binding, provider_name, cx))
                })
                .when_some(remote_kdf, |this, cost| {
                    this.child(remote_kdf_confirmation(&cost, cx))
                })
                .child(file_card(binding))
                // Reassures the user the sign-in is being kept alive: with
                // auto-sync on, the grant is refreshed in the background, so
                // a long-lived connection here is healthy, not a warning.
                .when_some(
                    connected_since_label(binding.authenticated_at),
                    |this, label| {
                        this.child(
                            div()
                                .text_xs()
                                .text_color(palette::text_faint())
                                .child(label),
                        )
                    },
                )
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(palette::text_muted())
                                .child(last_sync),
                        )
                        .child(div().flex_shrink_0().child(sync_now_button(cx))),
                ),
        )
        .when(!history.is_empty(), |this| {
            this.child(history_section(history, cx))
        })
        .into_any_element()
}

/// "Connected since 12 May 2026" from the stored interactive-sign-in
/// timestamp. `None` when the config predates the field (pre-feature
/// connect) or the timestamp is unrepresentable - the line is simply
/// omitted in that case rather than showing a placeholder date.
fn connected_since_label(authenticated_at: Option<u64>) -> Option<SharedString> {
    let secs = authenticated_at?;
    let when = chrono::DateTime::from_timestamp(secs as i64, 0)?.with_timezone(&chrono::Local);
    Some(SharedString::from(format!(
        "Connected since {}",
        when.format("%-d %b %Y")
    )))
}

fn history_section(history: &[SyncHistoryEntry], cx: &mut Context<AppShell>) -> AnyElement {
    let total = history.len();
    let now = chrono::Local::now();
    // Most recent first - visually matches the "latest at the top" reading
    // order users expect from activity logs.
    let rows: Vec<AnyElement> = history
        .iter()
        .rev()
        .enumerate()
        .map(|(idx, entry)| history_row(idx, entry, now, cx))
        .collect();
    let header_meta: Option<SharedString> = if total > 0 {
        Some(plural(total, "change", "changes").into())
    } else {
        None
    };

    v_flex()
        .gap_2()
        .child(
            h_flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_xs()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(palette::text_muted())
                        .child("Recent activity"),
                )
                .when_some(header_meta, |this, meta| {
                    this.child(
                        div()
                            .text_xs()
                            .text_color(palette::text_faint())
                            .child(meta),
                    )
                }),
        )
        .child(
            v_flex()
                .id("sync-history-list")
                .gap_1()
                .max_h(px(240.))
                .overflow_y_scroll()
                .pr_1()
                .children(rows),
        )
        .into_any_element()
}

fn history_row(
    idx: usize,
    entry: &SyncHistoryEntry,
    now: chrono::DateTime<chrono::Local>,
    cx: &mut Context<AppShell>,
) -> AnyElement {
    let (dot_color, kind_label) = match entry.kind {
        SyncChangeKind::AddedFromRemote => (palette::green(), "Added"),
        SyncChangeKind::UpdatedFromRemote => (palette::blue(), "Updated"),
        SyncChangeKind::ResolvedKeptRemote => (palette::orange(), "Resolved → remote"),
        SyncChangeKind::GroupResolved => (palette::orange(), "Group resolved"),
        SyncChangeKind::SettingsResolved => (palette::orange(), "Settings resolved"),
        SyncChangeKind::ResolvedKeptLocal => (palette::text_faint(), "Resolved → local"),
    };
    let title: SharedString = if entry.entry_title.trim().is_empty() {
        "(Untitled)".into()
    } else {
        line(&entry.entry_title).into()
    };
    let elapsed: SharedString = relative_time_label(entry.at, now).into();
    // GPUI tracks hover state only on *stateful* (id'd) interactive
    // elements - without the id the row repaints only when something
    // else nudges the tree (e.g. a click), which surfaces as
    // "hover only shows up after I click and is laggy".
    let id: SharedString = format!("sync-history-row-{idx}").into();
    let remove_id: SharedString = format!("sync-history-remove-{idx}").into();
    let entry_to_remove = entry.clone();

    h_flex()
        .id(id)
        .gap_2p5()
        .items_center()
        .h(px(28.))
        .px_2()
        .rounded(px(5.))
        .hover(|s| s.bg(palette::sidebar()))
        .child(
            div()
                .flex_shrink_0()
                .size(px(6.))
                .rounded_full()
                .bg(dot_color),
        )
        .child(
            div()
                .flex_shrink_0()
                .w(px(120.))
                .text_xs()
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(palette::text_muted())
                .child(kind_label),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .truncate()
                .text_xs()
                .text_color(palette::text())
                .font_family("JetBrains Mono")
                .child(title),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_xs()
                .text_color(palette::text_faint())
                .child(elapsed),
        )
        .child(
            div()
                .id(remove_id)
                .flex_shrink_0()
                .h(px(22.))
                .px_2()
                .rounded(px(4.))
                .text_xs()
                .text_color(palette::text_faint())
                .flex()
                .items_center()
                .justify_center()
                .hover(|button| button.bg(palette::orange_soft()).text_color(palette::red()))
                .pressable()
                .child("Remove")
                .on_click(
                    cx.listener(move |shell: &mut AppShell, _: &ClickEvent, _, cx| {
                        shell.state().clone().update(cx, |state, cx| {
                            state.remove_sync_history_entry(&entry_to_remove, cx);
                        });
                    }),
                ),
        )
        .into_any_element()
}

fn file_card(binding: &BindingSnapshot) -> AnyElement {
    h_flex()
        .gap_3()
        .items_center()
        .p_3()
        .rounded(px(7.))
        .bg(palette::panel())
        .border_1()
        .border_color(palette::blue_border())
        .child(
            div()
                .size(px(32.))
                .rounded(px(6.))
                .bg(palette::orange_soft())
                .flex()
                .items_center()
                .justify_center()
                .child(
                    gpui_component::Icon::from(AppIcon::Key)
                        .with_size(gpui_component::Size::Size(px(15.)))
                        .text_color(palette::orange()),
                ),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w(px(0.))
                .gap_0p5()
                .child(
                    div()
                        .text_xs()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .font_family("JetBrains Mono")
                        .truncate()
                        .child(binding.local_path_display.clone()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(palette::text_muted())
                        .truncate()
                        .child(binding.remote_url.clone()),
                ),
        )
        .into_any_element()
}

fn render_disconnected(cx: &mut Context<AppShell>) -> AnyElement {
    v_flex()
        .gap_4()
        .child(
            div()
                .p_4()
                .rounded(px(10.))
                .bg(palette::sidebar())
                .border_1()
                .border_color(palette::border())
                .child(
                    div()
                        .text_sm()
                        .text_color(palette::text())
                        .child("This vault is local-only - no cloud sync configured."),
                ),
        )
        .child(
            div()
                .id("connect-button")
                .h(px(32.))
                .px(px(14.))
                .rounded(px(6.))
                .bg(palette::blue())
                .text_sm()
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(palette::panel())
                .flex()
                .items_center()
                .justify_center()
                .gap_2()
                .child(
                    gpui_component::Icon::from(AppIcon::Cloud)
                        .with_size(gpui_component::Size::Size(px(13.)))
                        .text_color(palette::panel()),
                )
                .child("Connect a cloud provider")
                .hover_press(palette::blue_hover())
                .on_click(cx.listener(|_: &mut AppShell, _: &ClickEvent, window, cx| {
                    window.dispatch_action(Box::new(OpenConnect), cx);
                })),
        )
        .into_any_element()
}

fn render_restore(status: &SyncStatusView, cx: &mut Context<AppShell>) -> AnyElement {
    let failed = status.kind == SyncStatusKind::Failed;
    let (title, detail, tone) = match status.detail.as_deref() {
        Some(message) if failed => (
            "Cloud sync could not be restored",
            message,
            ChipTone::Orange,
        ),
        _ => (
            "Restoring cloud sync…",
            "Loading the saved provider connection and validating access.",
            ChipTone::Blue,
        ),
    };

    // A failed restore has no binding, so "Sync now" never appears and
    // nothing retries on its own - without this button the only way out
    // of a transient network blip at unlock is relocking the vault.
    let retry_button = failed.then(|| {
        div()
            .id("sync-restore-retry")
            .h(px(28.))
            .px(px(12.))
            .rounded(px(5.))
            .bg(palette::panel())
            .border_1()
            .border_color(palette::border_strong())
            .text_xs()
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(palette::text())
            .flex()
            .items_center()
            .justify_center()
            .gap_1p5()
            .child(
                gpui_component::Icon::from(AppIcon::Sync)
                    .with_size(gpui_component::Size::Size(px(11.)))
                    .text_color(palette::text()),
            )
            .child("Retry")
            .hover_press(palette::border())
            .on_click(cx.listener(|shell: &mut AppShell, _: &ClickEvent, _, cx| {
                shell
                    .state()
                    .clone()
                    .update(cx, |state, cx| state.retry_sync_restore(cx));
            }))
    });

    v_flex()
        .gap_3()
        .p_4()
        .rounded(px(10.))
        .bg(palette::sidebar())
        .border_1()
        .border_color(palette::border())
        .child(
            h_flex()
                .items_center()
                .gap_2()
                .child(div().text_sm().text_color(palette::text()).child(title))
                .child(chip(if failed { "Failed" } else { "Connecting" }, tone)),
        )
        .child(
            div()
                .text_xs()
                .text_color(palette::text_muted())
                .child(detail.to_string()),
        )
        .when_some(retry_button, |this, button| {
            this.child(h_flex().child(button))
        })
        .into_any_element()
}

fn render_reconnect(detail: Option<&str>, cx: &mut Context<AppShell>) -> AnyElement {
    v_flex()
        .gap_4()
        .child(
            v_flex()
                .gap_1p5()
                .p_4()
                .rounded(px(10.))
                .bg(palette::orange_soft())
                .border_1()
                .border_color(palette::orange_border())
                .child(
                    div()
                        .text_sm()
                        .text_color(palette::text())
                        .child("Your Microsoft sign-in has expired - reconnect to keep syncing."),
                )
                // Surface the exact Azure reason (e.g. the `AADSTS700082`
                // inactivity line) when we have it - it's the only reliable
                // signal of *why* the grant died, and lets the user (or us)
                // tell a short inactivity window apart from a tenant policy.
                .when_some(detail, |this, detail| {
                    this.child(
                        div()
                            .text_xs()
                            .text_color(palette::text_muted())
                            .child(detail.to_string()),
                    )
                }),
        )
        .child(
            div()
                .id("reconnect-button")
                .h(px(32.))
                .px(px(14.))
                .rounded(px(6.))
                .bg(palette::blue())
                .text_sm()
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(palette::panel())
                .flex()
                .items_center()
                .justify_center()
                .child("Reconnect")
                .hover_press(palette::blue_hover())
                .on_click(cx.listener(|_: &mut AppShell, _: &ClickEvent, window, cx| {
                    // OpenReconnect (not OpenConnect): re-auth the EXISTING
                    // vault binding instead of running the file-picker flow,
                    // which would download a duplicate local copy.
                    window.dispatch_action(Box::new(OpenReconnect), cx);
                })),
        )
        .into_any_element()
}

// --------------- buttons ---------------

fn sync_now_button(cx: &mut Context<AppShell>) -> AnyElement {
    div()
        .id("sync-now")
        .h(px(28.))
        .px(px(12.))
        .rounded(px(5.))
        .bg(palette::panel())
        .border_1()
        .border_color(palette::border_strong())
        .text_xs()
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(palette::text())
        .flex()
        .items_center()
        .justify_center()
        .gap_1p5()
        .child(
            gpui_component::Icon::from(AppIcon::Sync)
                .with_size(gpui_component::Size::Size(px(11.)))
                .text_color(palette::text()),
        )
        .child("Sync now")
        .hover_press(palette::border())
        .on_click(cx.listener(|shell: &mut AppShell, _: &ClickEvent, _, cx| {
            shell
                .state()
                .clone()
                .update(cx, |state, cx| state.sync_now(cx));
        }))
        .into_any_element()
}

fn disconnect_button(cx: &mut Context<AppShell>) -> AnyElement {
    div()
        .id("disconnect-button")
        .h(px(28.))
        .px(px(10.))
        .rounded(px(6.))
        .bg(palette::panel())
        .border_1()
        .border_color(palette::border_strong())
        .text_xs()
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(palette::text())
        .flex()
        .items_center()
        .justify_center()
        .child("Disconnect")
        .hover_press(palette::border())
        .on_click(cx.listener(|shell: &mut AppShell, _: &ClickEvent, _, cx| {
            shell.arm_disconnect(cx);
        }))
        .into_any_element()
}

/// Armed confirmation for Disconnect. It deletes the OAuth grant and the
/// on-disk binding and clears the activity log, which was previously less
/// friction than deleting a single password.
fn disconnect_confirmation(
    binding: &BindingSnapshot,
    provider_name: &str,
    cx: &mut Context<AppShell>,
) -> impl gpui::IntoElement {
    v_flex()
        .gap_2()
        .p_3()
        .rounded(px(8.))
        .bg(palette::orange_soft())
        .border_1()
        .border_color(palette::orange_border())
        .child(div().text_sm().text_color(palette::text()).child(format!(
            "Disconnect \"{}\" from {provider_name} ({})?",
            file_name_of(&binding.local_path_display),
            binding.account_email
        )))
        .child(
            div()
                .text_xs()
                .text_color(palette::text_muted())
                .child("The local vault file stays. The sign-in and the activity log go."),
        )
        .child(
            h_flex()
                .gap_2()
                .child(
                    div()
                        .id("disconnect-confirm")
                        .h(px(28.))
                        .px_3()
                        .rounded(px(5.))
                        .bg(palette::red())
                        .text_xs()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(palette::panel())
                        .flex()
                        .items_center()
                        .justify_center()
                        .pressable_dim()
                        .child("Disconnect")
                        .on_click(cx.listener(
                            |shell: &mut AppShell, _: &ClickEvent, window, cx| {
                                shell.confirm_disconnect(window, cx);
                            },
                        )),
                )
                .child(
                    div()
                        .id("disconnect-cancel")
                        .h(px(28.))
                        .px_3()
                        .rounded(px(5.))
                        .border_1()
                        .border_color(palette::border_strong())
                        .text_xs()
                        .text_color(palette::text())
                        .flex()
                        .items_center()
                        .justify_center()
                        .hover_press(palette::border())
                        .child("Keep connected")
                        .on_click(cx.listener(|shell: &mut AppShell, _: &ClickEvent, _, cx| {
                            shell.cancel_disconnect(cx);
                        })),
                ),
        )
}

/// Asked when the remote copy's Argon2 settings went above the default
/// unlock budget. A background sync never answers this on its own: a raised
/// cost is what a tampered remote would look like, so the user decides, with
/// the numbers in front of them.
fn remote_kdf_confirmation(cost: &KdfCost, cx: &mut Context<AppShell>) -> impl gpui::IntoElement {
    let duration = crate::ui::screens::unlock::unlock_duration(cost);
    v_flex()
        .gap_2()
        .p_3()
        .rounded(px(8.))
        .bg(palette::orange_soft())
        .border_1()
        .border_color(palette::orange_border())
        .child(
            div()
                .text_sm()
                .text_color(palette::text())
                .child(format!("The synced copy now takes {duration} to unlock.")),
        )
        .child(
            div()
                .text_xs()
                .text_color(palette::text_muted())
                .child(format!(
                    "Its key settings were raised to {}. If you or your team \
                     changed them, allow it. If not, leave sync paused and \
                     check the file.",
                    crate::ui::screens::unlock::kdf_settings(cost)
                )),
        )
        .child(
            h_flex()
                .gap_2()
                .child(
                    div()
                        .id("remote-kdf-confirm")
                        .h(px(28.))
                        .px_3()
                        .rounded(px(5.))
                        .bg(palette::blue())
                        .text_xs()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(palette::panel())
                        .flex()
                        .items_center()
                        .justify_center()
                        .pressable_dim()
                        .child("Allow and sync")
                        .on_click(cx.listener(|shell: &mut AppShell, _: &ClickEvent, _, cx| {
                            shell.confirm_remote_kdf_cost(cx);
                        })),
                )
                .child(
                    div()
                        .id("remote-kdf-dismiss")
                        .h(px(28.))
                        .px_3()
                        .rounded(px(5.))
                        .border_1()
                        .border_color(palette::border_strong())
                        .text_xs()
                        .text_color(palette::text())
                        .flex()
                        .items_center()
                        .justify_center()
                        .hover_press(palette::border())
                        .child("Not now")
                        .on_click(cx.listener(|shell: &mut AppShell, _: &ClickEvent, _, cx| {
                            shell.dismiss_remote_kdf_cost(cx);
                        })),
                ),
        )
}

// --------------- helpers ---------------

/// Last path component, for a confirmation that has to name the file
/// without wrapping the whole path.
fn file_name_of(path_display: &str) -> &str {
    path_display
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or(path_display)
}

/// Plain-old-data snapshot of SyncBinding for renderers - `AppState::sync`
/// is held as `Option<SyncBinding>` and `SyncBinding` isn't `Clone` (it
/// owns an `AccessToken` which we deliberately keep non-Clone). This
/// snapshot only carries the bits the UI displays.
struct BindingSnapshot {
    provider: crate::sync::config::SyncProvider,
    account_email: String,
    local_path_display: String,
    remote_url: String,
    authenticated_at: Option<u64>,
}

trait BindingForRender {
    fn cloned_for_render(self) -> Option<BindingSnapshot>;
}
impl BindingForRender for Option<&SyncBinding> {
    fn cloned_for_render(self) -> Option<BindingSnapshot> {
        self.map(|b| BindingSnapshot {
            provider: b.config.provider,
            account_email: b.config.account_email.clone(),
            local_path_display: b.config.local_path.display().to_string(),
            remote_url: b.config.remote_url.clone(),
            authenticated_at: b.config.authenticated_at,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bindingless_restore_is_not_rendered_as_disconnected() {
        assert_eq!(
            sync_tab_mode(false, &SyncStatusView::of(&SyncStatus::Restoring)),
            SyncTabMode::Restoring
        );
    }

    #[test]
    fn bindingless_restore_failure_keeps_restore_context() {
        assert_eq!(
            sync_tab_mode(
                false,
                &SyncStatusView::of(&SyncStatus::Failed("keychain unavailable".into()))
            ),
            SyncTabMode::Restoring
        );
    }

    #[test]
    fn genuinely_disconnected_vault_stays_disconnected() {
        assert_eq!(
            sync_tab_mode(false, &SyncStatusView::of(&SyncStatus::Disconnected)),
            SyncTabMode::Disconnected
        );
    }

    /// A sync that waits until the vault is saved is no failure, and says what
    /// it waits for.
    #[test]
    fn a_sync_that_waits_does_not_look_failed() {
        let view = SyncStatusView::of(&SyncStatus::Waiting);
        assert_eq!(view.summary, tr!("save.sync_waits"));
        assert_eq!(view.detail, None, "nothing went wrong");
        assert_eq!(view.chip().0, tr!("save.sync_waiting"));
        assert!(matches!(view.chip().1, ChipTone::Gray));
        assert_eq!(sync_tab_mode(true, &view), SyncTabMode::Connected);
    }

    #[test]
    fn live_binding_takes_precedence_over_failed_status() {
        assert_eq!(
            sync_tab_mode(
                true,
                &SyncStatusView::of(&SyncStatus::Failed("upload failed".into()))
            ),
            SyncTabMode::Connected
        );
    }
}
