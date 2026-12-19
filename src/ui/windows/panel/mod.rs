//! The quick access panel: the window ⌃⌥⌘P opens over any app to search the
//! open vault and act on an entry without going to the main window.
//!
//! The rules it keeps, which its tests hold:
//!
//! 1. The panel never activates the app. It is a `PopUp` window, which macOS
//!    makes a non-activating panel: it takes the keyboard (`focus: true`)
//!    while the app the user works in stays in front, and closing it removes
//!    the window and activates nothing, so the keys go back to that app. The
//!    one way out of the panel that brings FerrisPass forward is
//!    `show_in_app` in `view.rs` (⌘O and the commands that need the main
//!    window, such as ⌘N or Settings), on the user's word.
//! 2. Every copy goes through `ClipboardService::write_secret`, with the
//!    clear timer from the settings. The panel knows no other way to the
//!    pasteboard. A copy keeps the panel open; an action that hands over to
//!    another app, signing in or opening a website, closes it.
//! 3. Every action acts on the entry the panel selected, by its id, never on
//!    the main window's selection.
//! 4. Every key and click in the panel counts as activity for the auto-lock
//!    (`activity::touch(Panel)`); the shortcut that opens it counts in
//!    `services::hotkeys`.
//! 5. Cmd+W and Escape close the panel and nothing else: no vault is locked,
//!    a visible app is not hidden, and the main window stays as it was; over
//!    a hidden app, rule 11 applies. Cmd+M
//!    minimizes nothing while the panel is in front.
//! 6. It closes when it loses the keyboard, as after a click elsewhere, and
//!    when the vault is locked. Locking also forgets the search.
//! 7. The window is built anew every time it opens; the search and the
//!    selection live in the model (`ui::vm::panel`) for two minutes.
//! 8. No notification, no live region, and no title, user name or host in a
//!    log line, an accessibility id or an error text. Ids are
//!    `fp.panel.<component>.<index>`.
//! 9. Auto-Type never types into the panel: it has the keyboard while the
//!    app behind it stays in front, so the user name and the password would
//!    land in its search field. Opening the panel stops a run that is
//!    counting down or typing, before the panel takes the keyboard; while
//!    the panel is open, the Auto-Type shortcut runs nothing
//!    (`services::hotkeys`), and a run that starts anyway types nothing and
//!    says so in the main window (`perform_auto_type` in the shell).
//! 10. While no vault is open, the panel is the locked panel of `locked.rs`:
//!     what is typed waits under secure event input for Touch ID, and
//!     nothing from a vault is shown. When no vault waits on the unlock
//!     screen, opening the panel puts the most recent one there, so that
//!     its header is read and Touch ID can unlock it.
//! 11. Over a hidden app, after Cmd+H or after Cmd+W hid it, the panel
//!     unhides the app without activating it and keeps the main window off
//!     the screen (`platform::activation`). Once the panel's window is gone,
//!     the main window goes back and the app is hidden again, so that the
//!     app comes back with its main window the next time it is unhidden.
//!     Only when the app was hidden as the panel opened: a visible,
//!     minimized or windowless app opens and closes the panel without any
//!     of it. When the panel closes for the main window, the app is not
//!     hidden again; the main window comes back instead.

use gpui::{
    AnyWindowHandle, App, AppContext as _, Bounds, Entity, Global, Pixels, Subscription, Task,
    WeakEntity, Window, WindowBounds, WindowKind, WindowOptions, point, px, size,
};
use gpui_component::Root;

use crate::app::{AppState, VaultStatus};
use crate::launch::{LaunchContext, LaunchError, LaunchHandle, LaunchTarget};
use crate::platform::activation::{self, KeptOut};
use crate::ui::vm::panel::{Hint, PanelVm};

pub mod locked;
pub mod view;

use view::PanelView;

/// The panel's width, in points.
pub const WIDTH: f32 = 680.0;

/// The panel's height, in points: the most it may take.
pub const HEIGHT: f32 = 460.0;

/// The panel's window while it is open, and what outlives it.
struct PanelWindow {
    handle: Option<AnyWindowHandle>,
    /// The open window's view, which holds what was typed while locked.
    view: Option<WeakEntity<PanelView>>,
    vm: Entity<PanelVm>,
    state: Entity<AppState>,
    /// Launch files handed to SAP GUI, each removed after the cleanup time
    /// from the settings, or when the vault is locked. Drop = remove.
    launches: Vec<Task<()>>,
    /// The app was hidden when the open window opened: the windows the
    /// unhide brought back and the panel ordered out again. If the panel
    /// closed during menu tracking, keep them here until the choice or
    /// dismissal decides whether to bring them back or hide the app.
    kept_out: Option<KeptOut>,
    closed_from_inside: Option<std::time::Instant>,
    _state_changes: Subscription,
}

impl Global for PanelWindow {}

/// The panel's model and the app's state, made the first time the panel is
/// asked for. `None` before the app has its state.
fn panel(cx: &mut App) -> Option<(Entity<PanelVm>, Entity<AppState>)> {
    if let Some(panel) = cx.try_global::<PanelWindow>() {
        return Some((panel.vm.clone(), panel.state.clone()));
    }
    let state = crate::app::with_shared_state(cx, |_, cx| cx.entity())?;
    let vm = cx.new(|_| PanelVm::default());
    let watched = vm.clone();
    let subscription = cx.observe(&state, move |state, cx| state_changed(&watched, &state, cx));
    cx.set_global(PanelWindow {
        handle: None,
        view: None,
        vm: vm.clone(),
        state: state.clone(),
        launches: Vec::new(),
        kept_out: None,
        closed_from_inside: None,
        _state_changes: subscription,
    });
    Some((vm, state))
}

/// Locking closes the panel and forgets its search; any other change shows
/// in the open panel at once.
fn state_changed(vm: &Entity<PanelVm>, state: &Entity<AppState>, cx: &mut App) {
    let open = matches!(state.read(cx).vault_status(), VaultStatus::Open { .. });
    let was_open = vm.read(cx).vault_name().is_some();
    if was_open && !open {
        close(cx);
        forget_search_and_launches(vm, cx);
        return;
    }
    if is_open(cx) {
        vm.update(cx, |vm, cx| {
            vm.refresh(state.read(cx));
            cx.notify();
        });
    }
}

fn forget_search_and_launches(vm: &Entity<PanelVm>, cx: &mut App) {
    cx.global_mut::<PanelWindow>().launches.clear();
    vm.update(cx, |vm, cx| {
        vm.forget();
        cx.notify();
    });
}

/// A command can reopen Quick Access before the state observer runs.
/// Wipe the previous search first. Leave the hidden windows for the
/// command or dismissal to restore, just as on focus loss during tracking.
pub(crate) fn locked_during_menu(cx: &mut App) {
    let Some(vm) = cx.try_global::<PanelWindow>().map(|p| p.vm.clone()) else {
        return;
    };
    if let Some(kept_out) = remove_panel(cx) {
        cx.global_mut::<PanelWindow>().kept_out = Some(kept_out);
    }
    forget_search_and_launches(&vm, cx);
}

/// The footer's menu button: opens the footer's menu, or closes it.
fn toggle_menu(cx: &mut App) {
    let Some(vm) = cx.try_global::<PanelWindow>().map(|panel| panel.vm.clone()) else {
        return;
    };
    vm.update(cx, |vm, cx| {
        vm.set_menu_open(!vm.menu_open());
        cx.notify();
    });
}

/// Whether the panel is open.
pub fn is_open(cx: &App) -> bool {
    cx.try_global::<PanelWindow>()
        .is_some_and(|panel| panel.handle.is_some())
}

/// A click on the menu bar item can cost the panel the keyboard before
/// the click reaches the app. Do not reopen it in that case.
pub fn closed_itself_just_now(cx: &App) -> bool {
    cx.try_global::<PanelWindow>()
        .and_then(|panel| panel.closed_from_inside)
        .is_some_and(|at| {
            cx.background_executor().now().saturating_duration_since(at)
                < std::time::Duration::from_millis(300)
        })
}

/// Opens the panel when it is closed and closes it when it is open: what
/// the global shortcut does.
pub fn toggle(cx: &mut App) {
    if is_open(cx) {
        close(cx);
    } else {
        open(cx);
    }
}

/// Opens the panel over whatever app is in front, without activating
/// FerrisPass. A search from less than two minutes ago is still there. Over
/// a hidden FerrisPass the app is unhidden without activation first, and the
/// windows that brings back are ordered out again.
pub fn open(cx: &mut App) {
    open_with_hint(None, cx);
}

pub(crate) fn open_with_hint(hint: Option<Hint>, cx: &mut App) {
    if is_open(cx) {
        return;
    }
    let Some((vm, state)) = panel(cx) else {
        return;
    };
    // A run that counts down or types stops here, before the panel takes
    // the keyboard. `cancel` returns once no key of the run can still go
    // out; the typer looks at it before every character.
    state.update(cx, |state, _| {
        state.rotate_auto_type_context();
        state.require_biometric_confirmation();
    });
    put_recent_vault_on_the_unlock_screen(&state, cx);
    let now = cx.background_executor().now();
    vm.update(cx, |vm, cx| {
        vm.forget_if_stale(now);
        vm.hint = hint;
        vm.refresh(state.read(cx));
    });
    let kept_out = cx.global_mut::<PanelWindow>().kept_out.take().or_else(|| {
        activation::app_is_hidden().then(|| {
            activation::unhide_without_activation();
            activation::order_out_app_windows()
        })
    });
    let opened = cx.open_window(window_options(cx), |window, cx| {
        let view = cx.new(|cx| PanelView::new(vm, state, window, cx));
        cx.global_mut::<PanelWindow>().view = Some(view.downgrade());
        cx.new(|cx| Root::new(view, window, cx))
    });
    match opened {
        Ok(handle) => {
            let panel = cx.global_mut::<PanelWindow>();
            panel.handle = Some(handle.into());
            panel.closed_from_inside = None;
            panel.kept_out = kept_out;
        }
        // No panel to show: the app goes back to how it was.
        Err(_) => {
            let vm = cx.global::<PanelWindow>().vm.clone();
            vm.update(cx, |vm, _| vm.hint = None);
            if let Some(kept_out) = kept_out {
                hide_again(kept_out, cx);
            }
        }
    }
}

/// With the app locked on the welcome screen, the most recent vault goes on
/// the unlock screen, so the shell reads its header and the locked panel can
/// offer Touch ID for it. Nothing changes while a vault is open, waits on
/// the unlock screen, or is being opened or saved.
fn put_recent_vault_on_the_unlock_screen(state: &Entity<AppState>, cx: &mut App) {
    let recent = {
        let state = state.read(cx);
        if !matches!(state.vault_status(), VaultStatus::Empty) {
            return;
        }
        state.recents().first().map(|recent| recent.path.clone())
    };
    if let Some(path) = recent {
        state.update(cx, |state, cx| {
            state.request_password(path, cx);
            // Set the policy before the main window reads the new request.
            state.require_biometric_confirmation();
        });
    }
}

/// Closes the panel from outside its window: the shortcut, a lock. What was
/// typed while locked is wiped. Removes the window and activates nothing.
pub fn close(cx: &mut App) {
    close_for_command(cx, |_| false);
}

/// Close first, then let the command decide whether it needs the main
/// window. Restore windows only after the outcome is known, so a hidden
/// app never hides again just before it has to show a warning.
pub(crate) fn close_for_command(cx: &mut App, command: impl FnOnce(&mut App) -> bool) -> bool {
    let kept_out = remove_panel(cx).or_else(|| take_parked_windows(cx));
    let needs_main = command(cx);
    if let Some(kept_out) = kept_out {
        if needs_main {
            activation::order_front(&kept_out);
        } else {
            hide_again(kept_out, cx);
        }
    }
    needs_main
}

fn remove_panel(cx: &mut App) -> Option<KeptOut> {
    let view = cx
        .try_global::<PanelWindow>()
        .and_then(|panel| panel.view.as_ref())
        .and_then(WeakEntity::upgrade);
    if let Some(view) = view {
        view.update(cx, |view, _| view.locked.wipe());
    }
    let (handle, kept_out) = forget_window(cx)?;
    let _ = handle.update(cx, |_, window, _| window.remove_window());
    kept_out
}

/// Closes the panel from inside its window, whose handle cannot be updated
/// from there: Escape, Cmd+W, an action that hands over to another app, and
/// the panel losing the keyboard. `PanelView::close` wipes what was typed
/// while locked first. An app that was hidden when the panel opened is
/// hidden again once GPUI has removed the panel's window, which happens
/// when the window's update ends.
fn close_from(window: &mut Window, cx: &mut App) {
    cx.global_mut::<PanelWindow>().closed_from_inside = Some(cx.background_executor().now());
    let kept_out = forget_window(cx).and_then(|(_, kept_out)| kept_out);
    window.remove_window();
    if let Some(kept_out) = kept_out {
        cx.defer(move |cx| hide_again(kept_out, cx));
    }
}

/// Closes the panel from inside its window for the main window, which the
/// caller shows next. An app that was hidden when the panel opened stays
/// unhidden, and the windows the panel ordered out come back.
fn close_for_main_window(window: &mut Window, cx: &mut App) {
    let kept_out = forget_window(cx).and_then(|(_, kept_out)| kept_out);
    window.remove_window();
    if let Some(kept_out) = kept_out {
        activation::order_front(&kept_out);
    }
}

fn take_parked_windows(cx: &mut App) -> Option<KeptOut> {
    if !cx.has_global::<PanelWindow>() || is_open(cx) {
        return None;
    }
    cx.global_mut::<PanelWindow>().kept_out.take()
}

/// A cancelled menu has no command to take over the hidden windows.
pub(crate) fn menu_dismissed(cx: &mut App) {
    if let Some(kept_out) = take_parked_windows(cx) {
        hide_again(kept_out, cx);
    }
}

/// Hides the app again after the panel showed over it while it was hidden.
/// The windows the panel ordered out go back first, so that the hide takes
/// them along: an unhide, a click in the Dock or Cmd+Tab, brings back only
/// the windows that were on the screen when the app was hidden.
fn hide_again(kept_out: KeptOut, cx: &mut App) {
    // Hiding during tracking can cancel the selection. The panel and its
    // input are already gone. Keep only the windows to restore.
    if crate::platform::status_item::menu_is_open() {
        cx.global_mut::<PanelWindow>().kept_out = Some(kept_out);
        return;
    }
    activation::order_front(&kept_out);
    activation::hide_app(cx);
}

/// Takes the open window's handle, and what the panel ordered out over a
/// hidden app, and notes when the panel closed, so its search is kept for
/// two minutes.
fn forget_window(cx: &mut App) -> Option<(AnyWindowHandle, Option<KeptOut>)> {
    if !cx.has_global::<PanelWindow>() {
        return None;
    }
    let panel = cx.global_mut::<PanelWindow>();
    panel.view = None;
    let handle = panel.handle.take()?;
    let kept_out = panel.kept_out.take();
    let vm = panel.vm.clone();
    let now = cx.background_executor().now();
    vm.update(cx, |vm, _| vm.remember(now));
    Some((handle, kept_out))
}

/// A non-activating panel that takes the keyboard, 680 by 460 points, in the
/// upper part of the main display, not movable and not resizable.
pub fn window_options(cx: &App) -> WindowOptions {
    let display = cx.primary_display();
    let bounds = display
        .as_ref()
        .map(|display| panel_bounds(display.bounds()))
        .unwrap_or_else(|| Bounds::centered(None, size(px(WIDTH), px(HEIGHT)), cx));
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        focus: true,
        show: true,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        display_id: display.map(|display| display.id()),
        ..WindowOptions::default()
    }
}

/// Where the panel goes on a display with these bounds: centred, its top a
/// sixth of the way down, and never larger than the display.
pub fn panel_bounds(display: Bounds<Pixels>) -> Bounds<Pixels> {
    let display_width = f32::from(display.size.width);
    let display_height = f32::from(display.size.height);
    let width = WIDTH.min(display_width);
    let height = HEIGHT.min(display_height);
    let x = f32::from(display.origin.x) + (display_width - width) / 2.0;
    let y = f32::from(display.origin.y) + (display_height / 6.0).min(display_height - height);
    Bounds {
        origin: point(px(x), px(y)),
        size: size(px(width), px(height)),
    }
}

/// Hands the entry to SAP GUI and keeps the launch file until the cleanup
/// time from the settings has passed or the vault is locked.
fn sign_in(
    target: LaunchTarget,
    context: LaunchContext<'_>,
    cx: &mut App,
) -> Result<(), LaunchError> {
    let handle = start(target, context)?;
    let cleanup = crate::app::with_shared_shell(cx, |shell, _| {
        shell.settings().launch_cleanup_secs_clamped()
    })
    .unwrap_or(crate::app::settings::DEFAULT_LAUNCH_CLEANUP_SECS);
    let wait = cx
        .background_executor()
        .timer(std::time::Duration::from_secs(u64::from(cleanup)));
    let task = cx.spawn(async move |_| {
        wait.await;
        drop(handle);
    });
    if cx.has_global::<PanelWindow>() {
        cx.global_mut::<PanelWindow>().launches.push(task);
    }
    Ok(())
}

#[cfg(not(test))]
fn start(target: LaunchTarget, context: LaunchContext<'_>) -> Result<LaunchHandle, LaunchError> {
    crate::launch::launch(target, context)
}

/// Unit tests never start SAP GUI: the launch is noted instead. What the
/// launch would refuse is refused here too, through the same renderer of
/// the launch file, which starts nothing.
#[cfg(test)]
fn start(target: LaunchTarget, context: LaunchContext<'_>) -> Result<LaunchHandle, LaunchError> {
    let password = context.password.ok_or(LaunchError::NoPassword)?;
    crate::launch::sap::render_sapc_body("host", "3200", "", "", "", password, true)?;
    tests::note_launch(context.entry.id.clone(), context.password.is_some());
    Ok(LaunchHandle {
        temp_file: None,
        launcher_id: target.id(),
    })
}

/// The open panel's window and the panel's model, for the tests.
#[cfg(test)]
pub(crate) fn for_test(cx: &App) -> (Option<AnyWindowHandle>, Option<Entity<PanelVm>>) {
    cx.try_global::<PanelWindow>()
        .map_or((None, None), |panel| (panel.handle, Some(panel.vm.clone())))
}

/// The open panel's view, for the tests.
#[cfg(test)]
pub(crate) fn view_for_test(cx: &App) -> Option<Entity<PanelView>> {
    cx.try_global::<PanelWindow>()
        .and_then(|panel| panel.view.as_ref())
        .and_then(WeakEntity::upgrade)
}

#[cfg(test)]
pub(crate) mod tests;
