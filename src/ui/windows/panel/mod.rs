//! The quick access panel: the window ⌃⌥⌘P opens over any app to search the
//! open vault and act on an entry without going to the main window.
//!
//! The rules it keeps, which its tests hold:
//!
//! 1. The panel never activates the app. It is a `PopUp` window, which macOS
//!    makes a non-activating panel: it takes the keyboard (`focus: true`)
//!    while the app the user works in stays in front, and closing it removes
//!    the window and activates nothing, so the keys go back to that app. Two
//!    ways out of the panel bring FerrisPass forward, on the user's word:
//!    a lock that an unsaved entry or a running save holds back
//!    (`menubar::lock_all`), and `show_in_app` in `view.rs` (⌘O and the commands that need the main
//!    window, such as ⌘N or Settings, and Return on an entry with nothing
//!    to open or copy).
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
//!    the app is neither hidden nor unhidden, and the main window stays as
//!    it was. Cmd+M minimizes nothing while the panel is in front.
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
//!     its header is read and Touch ID can unlock it. It is the same window:
//!     the search line, the body and the bar are where they are in the open
//!     panel, and nothing moves when the vault opens.
//! 11. Over an app hidden from the Dock or with Cmd+W, the app stays hidden
//!     and the main window stays off the screen, while the panel is open and
//!     after it closes (`platform::activation`). Only a command that needs
//!     the main window brings the app back.
//! 12. The panel is 720 by 468 points at the standard text size, from the
//!     design tokens, and larger by as much as the text with large text. It
//!     keeps that size from the moment it opens until it closes.
//! 13. macOS draws its shape. The window is opaque and filled to its edges
//!     ([`window_options`]); corners, hairline and shadow are AppKit's, in
//!     the appearance `ui::ds` sets for the app's windows. The panel rounds
//!     nothing and draws no rim.

use gpui::{
    AnyWindowHandle, App, AppContext as _, Bounds, Entity, Global, Pixels, Size, Subscription,
    Task, WeakEntity, Window, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions,
    point, px, size,
};
use gpui_component::Root;

use crate::app::{AppState, VaultStatus};
use crate::launch::{LaunchContext, LaunchError, LaunchHandle, LaunchTarget};
use crate::platform::activation;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::{TEXT_SIZE_STANDARD, dimension};
use crate::ui::vm::panel::{Hint, PanelVm};

pub mod locked;
mod parts;
pub mod view;

use view::PanelView;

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
/// Wipe the previous search first.
pub(crate) fn locked_during_menu(cx: &mut App) {
    let Some(vm) = cx.try_global::<PanelWindow>().map(|p| p.vm.clone()) else {
        return;
    };
    close(cx);
    forget_search_and_launches(&vm, cx);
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
/// FerrisPass. A search from less than two minutes ago is still there. A
/// hidden FerrisPass stays hidden.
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
            let _ = handle.update(cx, |_, window, _| activation::show_panel(window));
        }
        Err(_) => {
            let vm = cx.global::<PanelWindow>().vm.clone();
            vm.update(cx, |vm, _| vm.hint = None);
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
    let view = cx
        .try_global::<PanelWindow>()
        .and_then(|panel| panel.view.as_ref())
        .and_then(WeakEntity::upgrade);
    if let Some(view) = view {
        view.update(cx, |view, _| view.locked.wipe());
    }
    if let Some(handle) = forget_window(cx) {
        let _ = handle.update(cx, |_, window, _| window.remove_window());
    }
}

/// Closes the panel from inside its window, whose handle cannot be updated
/// from there: Escape, Cmd+W, an action that hands over to another app, and
/// the panel losing the keyboard. `PanelView::close` wipes what was typed
/// while locked first.
fn close_from(window: &mut Window, cx: &mut App) {
    if is_current(window, cx) {
        let now = cx.background_executor().now();
        cx.global_mut::<PanelWindow>().closed_from_inside = Some(now);
    }
    remove_from_inside(window, cx);
}

/// Removes the panel's window from inside its update. A window that a newer
/// panel has replaced meanwhile leaves the newer one alone.
fn remove_from_inside(window: &mut Window, cx: &mut App) {
    if is_current(window, cx) {
        forget_window(cx);
    }
    window.remove_window();
}

fn is_current(window: &Window, cx: &App) -> bool {
    cx.try_global::<PanelWindow>()
        .is_some_and(|panel| panel.handle == Some(window.window_handle()))
}

/// Takes the open window's handle and notes when the panel closed, so its
/// search is kept for two minutes.
fn forget_window(cx: &mut App) -> Option<AnyWindowHandle> {
    if !cx.has_global::<PanelWindow>() {
        return None;
    }
    let panel = cx.global_mut::<PanelWindow>();
    panel.view = None;
    let handle = panel.handle.take()?;
    let vm = panel.vm.clone();
    let now = cx.background_executor().now();
    vm.update(cx, |vm, _| vm.remember(now));
    Some(handle)
}

/// The panel's size at `text_size` points of text: the size of the tokens,
/// grown by as much as the text, on whole points. Everything in the panel is
/// laid out in the same proportion, so large text shows as much of it.
pub fn panel_size(text_size: f32) -> Size<Pixels> {
    let scale = text_size / TEXT_SIZE_STANDARD;
    size(
        px((dimension::WIDTH_PANEL * scale).round()),
        px((dimension::HEIGHT_PANEL * scale).round()),
    )
}

/// A non-activating panel that takes the keyboard, in the upper part of the
/// main display, not movable and not resizable. It is made off the screen;
/// [`activation::show_panel`] shows it.
///
/// macOS gives the window its shape. `titlebar: None` makes no borderless
/// window: GPUI asks AppKit for a titled one whose content goes up to the
/// edges (`open` in gpui-pre-macos 0.3.8, `src/window.rs`, line 1009), and
/// AppKit rounds the corners of such a window and draws its hairline and its
/// shadow. That holds as long as the window is opaque. Look at that line
/// again with every update of GPUI: a different style mask there is a panel
/// with square corners here.
pub fn window_options(cx: &App) -> WindowOptions {
    let display = cx.primary_display();
    let panel = panel_size(cx.ds().text_size);
    let bounds = display
        .as_ref()
        .map(|display| panel_bounds(display.bounds(), panel))
        .unwrap_or_else(|| Bounds::centered(None, panel, cx));
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        window_background: WindowBackgroundAppearance::Opaque,
        focus: true,
        show: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        display_id: display.map(|display| display.id()),
        ..WindowOptions::default()
    }
}

/// Where a panel of the size `panel` goes on a display with these bounds:
/// centred, its top a sixth of the way down, and never larger than the
/// display. Its origin is on whole points: AppKit widens a window that is not
/// to the next whole point, and the panel would be a point too high.
pub fn panel_bounds(display: Bounds<Pixels>, panel: Size<Pixels>) -> Bounds<Pixels> {
    let size = size(
        panel.width.min(display.size.width),
        panel.height.min(display.size.height),
    );
    let x = display.origin.x + (display.size.width - size.width) / 2.0;
    let y = display.origin.y + (display.size.height / 6.0).min(display.size.height - size.height);
    Bounds {
        origin: point(x.floor(), y.floor()),
        size,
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
    let user = &context.entry.username;
    crate::launch::sap::render_sapc_body("host", "3200", user, "", "", password, true)?;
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
