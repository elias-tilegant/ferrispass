//! The window itself: when there is one, how large it is, and how it makes
//! room for the main window.
//!
//! While it is the only window, everything that asks for the main window gets
//! this one: the Dock, the item in the menu bar, Quick Access. A file from the
//! Finder that is not for the first start any more opens the main window
//! beside it, and the pages stay until somebody has read them.

use std::rc::Rc;

use gpui::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, Global, Styled as _, TitlebarOptions,
    Window, WindowBounds, WindowOptions, point, px, size,
};
use gpui_component::Root;

use super::StartView;
use crate::app::services::first_start::{self, LastPage};
use crate::app::services::lock::{self, LockReason};
use crate::app::{AppState, actions};
use crate::platform::on_display;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::components::start::WINDOW;
use crate::ui::ds::tokens::TEXT_SIZE_STANDARD;
use crate::ui::windows::main;

const TITLE: &str = "FerrisPass";

/// Where the buttons of the window begin, and the middle of the low stage they
/// are in. macOS draws them 14 pixels high whatever the text size is.
const BUTTONS_LEFT: f32 = 19.;
const BUTTONS_MIDDLE: f32 = 22.;
const BUTTON_HEIGHT: f32 = 14.;

/// The window of the first start, while there is one.
struct StartWindow(AnyWindowHandle);

impl Global for StartWindow {}

/// Whether FerrisPass begins with this window and not with the main one.
pub(crate) fn is_wanted(state: &Entity<AppState>, cx: &App) -> bool {
    comes_with_the_app(cx) && first_start::is_due(state.read(cx))
}

#[cfg(not(test))]
fn comes_with_the_app(_: &App) -> bool {
    main::new_main_window()
}

/// A test puts this there by hand, like the new main window.
#[cfg(test)]
pub(super) struct ComesWithTheApp;

#[cfg(test)]
impl Global for ComesWithTheApp {}

#[cfg(test)]
fn comes_with_the_app(cx: &App) -> bool {
    main::new_main_window() || cx.has_global::<ComesWithTheApp>()
}

pub(crate) fn handle(cx: &App) -> Option<AnyWindowHandle> {
    cx.try_global::<StartWindow>().map(|window| window.0)
}

fn options(cx: &App) -> WindowOptions {
    let scale = cx.ds().text_size / TEXT_SIZE_STANDARD;
    let points = |points: f32| px((points * scale).round());
    let middle = f32::from(points(BUTTONS_MIDDLE));
    WindowOptions {
        // Never higher than the room on the display.
        window_bounds: Some(WindowBounds::centered(
            size(points(WINDOW.0), points(WINDOW.1)),
            cx,
        )),
        titlebar: Some(TitlebarOptions {
            title: Some(TITLE.into()),
            appears_transparent: true,
            traffic_light_position: Some(point(
                px(BUTTONS_LEFT),
                px((middle - BUTTON_HEIGHT / 2.).round()),
            )),
        }),
        is_resizable: false,
        ..WindowOptions::default()
    }
}

/// Gives the window the size of another text size, which the settings can
/// change beside it. It stays on its display.
pub(super) fn fit(window: &mut Window, cx: &mut App) {
    let options = options(cx);
    if let Some(bounds) = options.window_bounds {
        window.resize(bounds.get_bounds().size);
    }
    let buttons = options.titlebar.and_then(|bar| bar.traffic_light_position);
    if let Some(at) = buttons {
        window.set_traffic_light_position(at);
    }
    // It is found by its title, which the main window has as well. That one
    // stays where somebody has put it.
    if is_the_only_one(cx) {
        // GPUI hands the size to macOS a moment later, in the order in which
        // such things were asked for.
        cx.spawn(async |_| on_display::keep_on_display(TITLE))
            .detach();
    }
}

/// Opens the window, or goes on where an earlier one was closed.
pub(crate) fn open(state: Entity<AppState>, cx: &mut App) {
    open_with(state, super::last_page::from_the_settings(), cx);
}

pub(super) fn open_with(state: Entity<AppState>, last_page: Rc<dyn LastPage>, cx: &mut App) {
    let options = options(cx);
    cx.spawn(async move |cx| {
        // Somebody may ask twice before the window is there.
        let there = cx.update(|cx| handle(cx).filter(|window| cx.windows().contains(window)));
        if let Some(there) = there {
            let _ = there.update(cx, |_, window, cx| {
                // Whoever wanted the main window gets this one, and may have
                // taken the way to it.
                if actions::main_window(cx).is_none() {
                    cx.set_global(actions::MainWindow(there));
                }
                window.activate_window();
            });
            return;
        }
        cx.open_window(options, |window, cx| {
            window.on_window_should_close(cx, actions::request_window_close);
            cx.set_global(StartWindow(window.window_handle()));
            cx.set_global(actions::MainWindow(window.window_handle()));
            let view = cx.new(|cx| StartView::new(state, last_page, window, cx));
            let ground = cx.ds().colors.ground_bg.hsla;
            cx.new(|cx| Root::new(view, window, cx).bg(ground))
        })
        .expect("failed to open the window of the first start");
    })
    .detach();
}

/// The red button, Cmd+W, and Close in the menu. The window goes, and with it
/// what somebody has typed; the first start begins anew the next time, unless
/// there is a vault by then. True if `window` was this one.
pub(crate) fn closed(window: &mut Window, cx: &mut App) -> bool {
    if handle(cx) != Some(window.window_handle()) {
        return false;
    }
    let is_alone = is_the_only_one(cx);
    first_start::end(cx);
    forget(cx);
    if is_alone {
        // A window that is not on screen must not leave a decrypted vault and
        // a live clipboard behind it.
        lock::lock_all(LockReason::WindowClosed, cx);
    }
    window.remove_window();
    true
}

/// ⌘M: covers the secrets on the page, for the picture the Dock keeps of the
/// window. True if `window` was this one.
pub(crate) fn cover(window: &mut Window, cx: &mut App) -> bool {
    if handle(cx) != Some(window.window_handle()) {
        return false;
    }
    let view = window
        .root::<Root>()
        .flatten()
        .and_then(|root| root.read(cx).view().clone().downcast::<StartView>().ok());
    if let Some(view) = view {
        view.update(cx, |view, cx| view.cover(window, cx));
    }
    true
}

/// Whether the main window is not open.
fn is_the_only_one(cx: &App) -> bool {
    let main = actions::main_window(cx).filter(|main| cx.windows().contains(main));
    main.is_none() || main == handle(cx)
}

/// Nothing leads to this window any more.
fn forget(cx: &mut App) {
    if is_the_only_one(cx) && cx.has_global::<actions::MainWindow>() {
        cx.remove_global::<actions::MainWindow>();
    }
    cx.remove_global::<StartWindow>();
}

/// The first start is over: the main window comes, and this one goes once it
/// is there, so that FerrisPass never has no window at all.
pub(super) fn hand_over(window: &Window, cx: &mut Context<StartView>) {
    let start = window.window_handle();
    cx.defer(move |cx| {
        if handle(cx) != Some(start) {
            return;
        }
        first_start::end(cx);
        open_the_main_window(cx);
        cx.remove_global::<StartWindow>();
        cx.spawn(async move |cx| {
            let _ = start.update(cx, |_, window, _| window.remove_window());
        })
        .detach();
    });
}

/// The main window, beside this one if it is still open.
pub(crate) fn open_the_main_window(cx: &mut App) {
    if handle(cx).is_some() && is_the_only_one(cx) && cx.has_global::<actions::MainWindow>() {
        cx.remove_global::<actions::MainWindow>();
    }
    crate::app::show_main_window(cx);
}

/// The same, and `then` once it is there and in front: it may still be opening,
/// and that is over by the next turn.
pub(crate) fn with_the_main_window(cx: &mut App, then: impl FnOnce(&mut App) + 'static) {
    open_the_main_window(cx);
    cx.spawn(async move |cx| {
        cx.update(|cx| {
            if let Some(main) = actions::main_window(cx) {
                let _ = main.update(cx, |_, window, _| window.activate_window());
            }
            then(cx);
        });
    })
    .detach();
}
