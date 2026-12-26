//! The window itself: that there is only one, where it opens, and what closes
//! it.

use std::path::{Path, PathBuf};

use gpui::{
    AnyWindowHandle, App, AppContext as _, Global, SharedString, Styled as _, WeakEntity, Window,
};
use gpui_component::Root;

use super::{About, ConnectView};
use crate::app::services::lock;
use crate::app::{AppState, VaultStatus, with_shared_state};
use crate::platform::minimized;
use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::windows::in_turn::in_turn;
use crate::ui::windows::start;

/// The window while it is open.
struct ConnectWindow {
    handle: AnyWindowHandle,
    view: WeakEntity<ConnectView>,
}

impl Global for ConnectWindow {}

#[cfg(test)]
pub(super) fn handle(cx: &App) -> Option<AnyWindowHandle> {
    let open = cx.try_global::<ConnectWindow>();
    open.map(|open| open.handle)
}

#[cfg(test)]
pub(super) fn view(cx: &App) -> Option<(AnyWindowHandle, gpui::Entity<ConnectView>)> {
    let open = cx.try_global::<ConnectWindow>()?;
    Some((open.handle, open.view.upgrade()?))
}

/// What the window is about, for the tests of what leads to it.
#[cfg(test)]
pub(crate) fn shown_for_test(cx: &App) -> Option<(About, PathBuf)> {
    let (_, view) = view(cx)?;
    let view = view.read(cx);
    Some((view.about(), view.vault.clone()))
}

/// What the window is called.
pub(super) fn title(about: About, vault: &Path, state: &AppState) -> SharedString {
    let vault = state.name_in_the_list(vault);
    match about {
        About::Copy => tr!("connect.window.sync", vault = vault),
        About::SignInAgain => tr!("connect.window.sign_in", vault = vault),
        About::Elsewhere => tr!("connect.window.elsewhere", vault = vault),
    }
}

/// Opens the window for `vault`, a moment later: this is asked for from inside
/// a window. One that is there already comes to the front.
pub(crate) fn open(about: About, vault: PathBuf, cx: &mut App) {
    let locks = lock::locks(cx);
    in_turn(cx, async move |cx| {
        // Only signing in again goes on without the vault being open.
        let is_too_late = move |cx: &mut App| {
            about != About::SignInAgain && (lock::locks(cx) != locks || is_locking(cx))
        };
        if cx.update(is_too_late) || cx.update(|cx| comes_to_the_front(about, &vault, cx)) {
            return;
        }
        let Some(state) = cx.update(|cx| with_shared_state(cx, |_, cx| cx.entity())) else {
            return;
        };
        let options = cx.update(|cx| {
            let title = title(about, &vault, state.read(cx));
            start::options_over_the_window_in_front(title, cx)
        });
        let opened = cx.open_window(options, move |window, cx| {
            // The red button. ⌘W comes through `close_in_front`.
            window.on_window_should_close(cx, |window, cx| {
                let_go(window, cx);
                true
            });
            let view = cx.new(|cx| ConnectView::new(state, about, vault, window, cx));
            cx.set_global(ConnectWindow {
                handle: window.window_handle(),
                view: view.downgrade(),
            });
            let ground = cx.ds().colors.ground_bg.hsla;
            cx.new(|cx| Root::new(view, window, cx).bg(ground))
        });
        // Nothing remembers a window that is on its way, so whoever asks again
        // gets one.
        let opened = match opened.await {
            Ok(opened) => opened,
            Err(error) => return crate::app::did_not_open(&error),
        };
        cx.update(|cx| {
            let too_late = is_too_late(cx);
            let came = opened.update(cx, |_, window, cx| {
                if too_late {
                    let_go(window, cx);
                    window.remove_window();
                } else {
                    window.activate_window();
                }
            });
            if came.is_ok() && !too_late {
                cx.activate(true);
            }
        });
    });
}

fn comes_to_the_front(about: About, vault: &Path, cx: &mut App) -> bool {
    if let Some(open) = cx.try_global::<ConnectWindow>() {
        let (handle, view) = (open.handle, open.view.clone());
        let came = handle.update(cx, |_, window, cx| {
            let _ = view.update(cx, |view, cx| view.is_asked_for(about, vault, window, cx));
            window.activate_window();
        });
        if came.is_ok() {
            cx.activate(true);
            return true;
        }
    }
    false
}

/// Whether a vault is about to be locked and waits for its save.
fn is_locking(cx: &mut App) -> bool {
    let waits = with_shared_state(cx, |state, _| {
        matches!(state.vault_status(), VaultStatus::LockedPendingSave)
    });
    waits == Some(true)
}

/// The settings say whether this window is there.
fn tell_the_others(cx: &mut App) {
    with_shared_state(cx, |_, cx| cx.notify());
}

/// Whether the window is there for `vault` and a copy of it. A row somewhere
/// else can lead back to it.
pub(crate) fn is_about(vault: &Path, cx: &App) -> bool {
    let open = cx.try_global::<ConnectWindow>();
    let view = open.and_then(|open| open.view.upgrade());
    view.is_some_and(|view| {
        let view = view.read(cx);
        view.about() == About::Copy && view.vault == vault
    })
}

/// ⌘W: closes the window if it is the one in front, and returns whether it was.
pub(crate) fn close_in_front(cx: &mut App) -> bool {
    in_front(cx, |window, cx| {
        let_go(window, cx);
        window.remove_window();
    })
}

/// ⌘M. The window goes to the Dock with a picture without the password. A code can
/// stay: it is good for minutes, and only together with an account.
pub(crate) fn minimize_in_front(cx: &mut App) -> bool {
    let view = cx.try_global::<ConnectWindow>();
    let view = view.map(|open| open.view.clone());
    in_front(cx, |window, cx| {
        if let Some(view) = view {
            let _ = view.update(cx, |view, cx| view.goes_to_the_dock(window, cx));
        }
        minimized::minimize_after_the_next_picture(window);
    })
}

/// Runs `f` with the window if it is the one in front. Not from inside it.
fn in_front(cx: &mut App, f: impl FnOnce(&mut Window, &mut App)) -> bool {
    let Some(handle) = cx.try_global::<ConnectWindow>().map(|open| open.handle) else {
        return false;
    };
    let was = handle.update(cx, |_, window, cx| {
        let is_in_front = window.is_window_active();
        if is_in_front {
            f(window, cx);
        }
        is_in_front
    });
    was.unwrap_or(false)
}

/// Closes the window from inside, a moment later: its view is not free now.
/// `begun` is the number of what it is there for. If it is there for something
/// else by then, it stays.
pub(super) fn close(begun: u64, window: &Window, cx: &mut App) {
    let handle = window.window_handle();
    cx.defer(move |cx| {
        let open = cx.try_global::<ConnectWindow>();
        let open = open.filter(|open| open.handle == handle);
        let view = open.and_then(|open| open.view.upgrade());
        if view.is_none_or(|view| view.read(cx).begun != begun) {
            return;
        }
        let _ = handle.update(cx, |_, window, cx| {
            let_go(window, cx);
            window.remove_window();
        });
    });
}

/// The window is about to go, and what is on its way in it is cancelled.
fn let_go(window: &mut Window, cx: &mut App) {
    if !cx.has_global::<ConnectWindow>() {
        return;
    }
    let open = cx.remove_global::<ConnectWindow>();
    let _ = open.view.update(cx, |view, cx| view.leaves(window, cx));
    tell_the_others(cx);
}

/// Gives the window the size of another text size.
pub(super) fn fit(window: &mut Window, title: SharedString, cx: &mut App) {
    start::fit_with_title(window, title, cx);
}
