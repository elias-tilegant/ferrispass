//! The window itself: when there is one, how large it is, and how it makes
//! room for the main window.
//!
//! While it is the only window, everything that asks for the main window gets
//! this one: the Dock, the item in the menu bar, Quick Access. A file from the
//! Finder that is not for the first start any more opens the main window
//! beside it, and the pages stay until somebody has read them.
//!
//! For one more vault it opens in front of the main window, which stays what
//! it is for everything else. A second request brings the same window to the
//! front.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui::{
    AnyWindowHandle, App, AppContext as _, AsyncApp, Bounds, Context, Entity, Global, Pixels,
    SharedString, Size, Styled as _, TitlebarOptions, Window, WindowBounds, WindowOptions, point,
    px, size,
};
use gpui_component::Root;

use super::super::in_turn::in_turn;
use super::StartView;
use crate::app::services::first_start::{self, FirstStartService, LastPage};
use crate::app::services::lock::{self, LockReason};
use crate::app::start::purpose::{Purpose, Way};
use crate::app::{AppState, VaultStatus, actions, with_shared_shell, with_shared_state};
use crate::platform::on_display;
use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::components::start::WINDOW;
use crate::ui::ds::tokens::TEXT_SIZE_STANDARD;

/// What the window is called. While it is the only one it stands for the app,
/// like the main window. The one for another vault opens beside that, and the
/// Dock, the menu "Window" and VoiceOver have only the name to tell them apart.
pub(super) fn title(purpose: Purpose) -> SharedString {
    match purpose {
        Purpose::First => "FerrisPass".into(),
        Purpose::Another(_) => tr!("main.sidebar.add_vault"),
    }
}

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
    true
}

/// Most tests open the main window first and a vault after that. This window
/// would take its place. A test that is about it puts this there.
#[cfg(test)]
pub(crate) struct ComesWithTheApp;

#[cfg(test)]
impl Global for ComesWithTheApp {}

#[cfg(test)]
fn comes_with_the_app(cx: &App) -> bool {
    cx.has_global::<ComesWithTheApp>()
}

pub(crate) fn handle(cx: &App) -> Option<AnyWindowHandle> {
    cx.try_global::<StartWindow>().map(|window| window.0)
}

fn over_the_main_window(size: Size<Pixels>, cx: &mut App) -> Option<Bounds<Pixels>> {
    over(actions::main_window(cx)?, size, cx)
}

/// In the middle of `window`, and wholly on the display that is on. Not from
/// inside an update of it.
fn over(window: AnyWindowHandle, size: Size<Pixels>, cx: &mut App) -> Option<Bounds<Pixels>> {
    let middle = window
        .update(cx, |_, window, _| window.bounds().center())
        .ok()?;
    let displays = cx.displays();
    let room = (displays.iter().map(|display| display.visible_bounds()))
        .find(|room| room.contains(&middle))?;
    Some(within(room, Bounds::centered_at(middle, size)))
}

/// `window`, moved into `room` as far as it sticks out.
pub(super) fn within(room: Bounds<Pixels>, mut window: Bounds<Pixels>) -> Bounds<Pixels> {
    let most = room.bottom_right() - point(window.size.width, window.size.height);
    window.origin.x = window.origin.x.min(most.x).max(room.origin.x);
    window.origin.y = window.origin.y.min(most.y).max(room.origin.y);
    window
}

/// No title bar, and the buttons in the first line of the ground. The window
/// "About FerrisPass" has them in the same place.
pub(crate) fn titlebar(title: impl Into<SharedString>, text_size: f32) -> TitlebarOptions {
    let middle = (BUTTONS_MIDDLE * text_size / TEXT_SIZE_STANDARD).round();
    TitlebarOptions {
        title: Some(title.into()),
        appears_transparent: true,
        traffic_light_position: Some(point(
            px(BUTTONS_LEFT),
            px((middle - BUTTON_HEIGHT / 2.).round()),
        )),
    }
}

fn options(title: SharedString, over: Option<Bounds<Pixels>>, cx: &App) -> WindowOptions {
    // Never higher than the room on the display.
    let bounds = match over {
        Some(bounds) => WindowBounds::Windowed(bounds),
        None => WindowBounds::centered(None, points_of_the_window(cx), cx),
    };
    WindowOptions {
        window_bounds: Some(bounds),
        titlebar: Some(titlebar(title, cx.ds().text_size)),
        is_resizable: false,
        ..WindowOptions::default()
    }
}

/// What the window opens with. The one for one more vault stays off the screen
/// until it is clear that no lock was faster.
pub(super) fn options_for(purpose: Purpose, keyboard: bool, cx: &mut App) -> WindowOptions {
    let over = over_the_main_window(points_of_the_window(cx), cx);
    let at_once = purpose == Purpose::First;
    WindowOptions {
        focus: at_once && keyboard,
        show: at_once,
        ..options(title(purpose), over, cx)
    }
}

/// The same for a window called `title` that looks like this one and opens
/// over the one in front. It stays off the screen until somebody activates it.
pub(crate) fn options_over_the_window_in_front(title: SharedString, cx: &mut App) -> WindowOptions {
    let size = points_of_the_window(cx);
    let front = cx.active_window().or_else(|| actions::main_window(cx));
    let bounds = front.and_then(|front| over(front, size, cx));
    WindowOptions {
        focus: false,
        show: false,
        ..options(title, bounds, cx)
    }
}

fn points_of_the_window(cx: &App) -> Size<Pixels> {
    let scale = cx.ds().text_size / TEXT_SIZE_STANDARD;
    size(
        px((WINDOW.0 * scale).round()),
        px((WINDOW.1 * scale).round()),
    )
}

/// Gives the window called `name` the size of another text size, which the
/// settings can change beside it. It stays on its display.
pub(super) fn fit(name: &SharedString, window: &mut Window, cx: &mut App) {
    // It is found by its name. The main window can have the same one, and
    // stays where somebody has put it.
    if *name != title(Purpose::First) || is_the_only_one(cx) {
        fit_with_title(window, name.clone(), cx);
    } else {
        size_to_the_text(window, cx);
    }
}

/// The same for a window from [`options_over_the_window_in_front`].
pub(crate) fn fit_with_title(window: &mut Window, title: SharedString, cx: &mut App) {
    size_to_the_text(window, cx);
    keep_on_display(title, cx);
}

/// GPUI hands the size to macOS a moment later, in the order in which such
/// things were asked for.
fn keep_on_display(title: SharedString, cx: &App) {
    cx.spawn(async move |_| on_display::keep_on_display(&title))
        .detach();
}

fn size_to_the_text(window: &mut Window, cx: &App) {
    // The name stays.
    let options = options(SharedString::default(), None, cx);
    if let Some(bounds) = options.window_bounds {
        window.resize(bounds.get_bounds().size);
    }
    let buttons = options.titlebar.and_then(|bar| bar.traffic_light_position);
    if let Some(at) = buttons {
        window.set_traffic_light_position(at);
    }
}

/// Opens the window, or goes on where an earlier one was closed.
pub(crate) fn open(state: Entity<AppState>, cx: &mut App) {
    open_with(
        state,
        Purpose::First,
        super::last_page::from_the_settings(),
        cx,
    );
}

/// Opens it in front of the main window, for one more vault.
pub(crate) fn open_another(state: Entity<AppState>, way: Way, cx: &mut App) {
    open_with(
        state,
        Purpose::Another(way),
        super::last_page::from_the_settings(),
        cx,
    );
}

/// Opens it in front of the main window, for `file`, which has to come from
/// iCloud Drive first. Whoever is in the middle of another vault there finds
/// that one.
pub(crate) fn open_file(state: Entity<AppState>, file: PathBuf, cx: &mut App) {
    let purpose = Purpose::Another(Way::File);
    let last_page = super::last_page::from_the_settings();
    open_for(state, purpose, Some(file), last_page, cx);
}

pub(super) fn open_with(
    state: Entity<AppState>,
    purpose: Purpose,
    last_page: Rc<dyn LastPage>,
    cx: &mut App,
) {
    open_for(state, purpose, None, last_page, cx);
}

fn open_for(
    state: Entity<AppState>,
    purpose: Purpose,
    file: Option<PathBuf>,
    last_page: Rc<dyn LastPage>,
    cx: &mut App,
) {
    let locks = lock::locks(cx);
    in_turn(cx, async move |cx| {
        // A lock closes the window for one more vault, also one that was not
        // there yet. The first start is for whoever has no vault, or has just
        // opened one in it.
        let watched = state.clone();
        let is_too_late = move |cx: &mut App| match purpose {
            Purpose::First => {
                let there = watched.read(cx);
                !first_start::is_due(there) && !is_about_the_vault(there, cx)
            }
            Purpose::Another(_) => {
                let status = watched.read(cx).vault_status();
                matches!(status, VaultStatus::LockedPendingSave) || lock::locks(cx) != locks
            }
        };
        if cx.update(&is_too_late) {
            if purpose == Purpose::First {
                cx.update(crate::app::show_main_window);
            }
            return;
        }
        let is_new = come(state, purpose, file, last_page, true, cx).await;
        cx.update(|cx| {
            let Some(there) = handle(cx) else { return };
            let is_too_late = is_too_late(cx);
            if is_too_late && purpose == Purpose::First {
                // Closed by itself it would lock, and the vault would be gone.
                first_start::end(cx);
                open_the_main_window(cx);
                goes(there, cx);
                return;
            }
            let _ = there.update(cx, |_, window, cx| {
                if is_too_late {
                    closed(window, cx);
                } else if is_new && purpose.is_another() {
                    window.activate_window();
                }
            });
        });
    });
}

/// Whether the first start is about the vault that is asked for: it takes a
/// file from the Finder as soon as it is there.
fn is_about_the_vault(state: &AppState, cx: &App) -> bool {
    first_start::running(cx).is_some_and(|start| {
        let vault = start.read(cx).opened();
        vault.is_some() && vault == state.current_vault_path().as_deref()
    })
}

/// Comes in the place of `main`, which has no vault to show any more, or goes
/// on there if it is open already. `main` goes after that, so that FerrisPass
/// never has no window at all. The keyboard comes only from `main`: whoever
/// has removed the last vault did that in the settings.
pub(crate) fn takes_the_place_of(main: AnyWindowHandle, state: &Entity<AppState>, cx: &mut App) {
    if !is_wanted(state, cx) {
        return;
    }
    let state = state.clone();
    in_turn(cx, async move |cx| {
        // It is asked for with every change of the state, and by now there can
        // be a vault.
        if !cx.update(|cx| cx.windows().contains(&main) && is_wanted(&state, cx)) {
            return;
        }
        let keyboard = main.update(cx, |_, window, _| window.is_window_active());
        let last_page = super::last_page::from_the_settings();
        let keyboard = keyboard.unwrap_or(false);
        come(state.clone(), Purpose::First, None, last_page, keyboard, cx).await;
        cx.update(|cx| one_of_them_goes(main, &state, cx));
    });
}

/// The end of `main`, or of the first start that was to take its place: a vault
/// may have come while it was opening. If it did not open at all, `main` stays.
fn one_of_them_goes(main: AnyWindowHandle, state: &Entity<AppState>, cx: &mut App) {
    let windows = cx.windows();
    let start = handle(cx).filter(|start| windows.contains(start));
    let main_is_there = windows.contains(&main);
    if main_is_there
        && is_wanted(state, cx)
        && let Some(start) = start
    {
        cx.set_global(actions::MainWindow(start));
        let _ = main.update(cx, |_, window, _| window.remove_window());
        return;
    }
    if main_is_there {
        cx.set_global(actions::MainWindow(main));
    }
    if let Some(start) = start {
        let _ = start.update(cx, |_, window, cx| closed(window, cx));
    }
}

/// The pages are busy with something else, and stay where they are. Somebody
/// has asked for `file` in the main window, which is in front and says why
/// nothing came.
fn file_did_not_come(file: &Path, cx: &mut App) {
    with_shared_shell(cx, |shell, cx| shell.file_did_not_come(file, cx));
}

/// Opens the window or brings it to the front, with the keyboard or without.
/// True if it is a new one.
async fn come(
    state: Entity<AppState>,
    purpose: Purpose,
    file: Option<PathBuf>,
    last_page: Rc<dyn LastPage>,
    keyboard: bool,
    cx: &mut AsyncApp,
) -> bool {
    if cx.update(|cx| is_there(&state, purpose, file, &last_page, keyboard, cx)) {
        return false;
    }
    let options = cx.update(|cx| options_for(purpose, keyboard, cx));
    let opened = cx.open_window(options, move |window, cx| {
        window.on_window_should_close(cx, actions::request_window_close);
        cx.set_global(StartWindow(window.window_handle()));
        if purpose == Purpose::First {
            cx.set_global(actions::MainWindow(window.window_handle()));
        }
        let view = cx.new(|cx| StartView::new(state, purpose, last_page, window, cx));
        let ground = cx.ds().colors.ground_bg.hsla;
        cx.new(|cx| Root::new(view, window, cx).bg(ground))
    });
    let opened = opened.await;
    if let Err(error) = &opened {
        crate::app::did_not_open(error);
    }
    opened.is_ok()
}

/// Whether nothing has to open: the window is there, or `file` did not come.
fn is_there(
    state: &Entity<AppState>,
    purpose: Purpose,
    file: Option<PathBuf>,
    last_page: &Rc<dyn LastPage>,
    keyboard: bool,
    cx: &mut App,
) -> bool {
    // Somebody may ask twice before the window is there.
    let there = handle(cx).filter(|window| cx.windows().contains(window));
    if there.is_some()
        && let Some(running) = first_start::running(cx)
    {
        running.update(cx, |running, cx| match purpose {
            Purpose::First => running.becomes_the_first(cx),
            Purpose::Another(way) => running.ask_for(way, cx),
        });
    }
    if let Some(file) = file {
        // The first picture of the window has the right page already.
        let pages = first_start::begin(state, purpose, last_page.clone(), cx);
        if !pages.update(cx, |pages, cx| pages.fetch(file.clone(), cx)) {
            file_did_not_come(&file, cx);
            return true;
        }
    }
    if let Some(there) = there {
        let _ = there.update(cx, |_, window, cx| {
            // Whoever wanted the main window gets this one, and may have
            // taken the way to it.
            if purpose == Purpose::First && actions::main_window(cx).is_none() {
                cx.set_global(actions::MainWindow(there));
            }
            if keyboard {
                window.activate_window();
            }
        });
        return true;
    }
    false
}

/// The red button, Cmd+W, and Close in the menu. The window goes, and with it
/// what somebody has typed; the first start begins anew the next time, unless
/// there is a vault by then. The main window is the next one if it is there,
/// also for the keyboard. True if `window` was this one.
pub(crate) fn closed(window: &mut Window, cx: &mut App) -> bool {
    if handle(cx) != Some(window.window_handle()) {
        return false;
    }
    let is_alone = is_the_only_one(cx);
    let had_the_keyboard = window.is_window_active();
    let to_show = first_start::end(cx);
    forget(cx);
    if !is_alone {
        cx.defer(move |cx| go_on_in_the_main_window(to_show, had_the_keyboard, cx));
    }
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

/// Whether `window` is this one, with the main window behind it.
pub(crate) fn is_in_front_of_the_main_one(window: &Window, cx: &App) -> bool {
    handle(cx) == Some(window.window_handle()) && !is_the_only_one(cx)
}

/// `to_show` is the vault that was just made or joined. The main window gets
/// the keyboard only from this one: a lock that comes by itself does not bring
/// FerrisPass in front of another app.
fn go_on_in_the_main_window(to_show: Option<PathBuf>, keyboard: bool, cx: &mut App) {
    let Some(main) = actions::main_window(cx) else {
        return;
    };
    let _ = main.update(cx, |_, window, cx| {
        if keyboard {
            window.activate_window();
        }
        if let Some(vault) = to_show {
            with_shared_shell(cx, |shell, cx| shell.show_added_vault(vault, window, cx));
        }
    });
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

/// The pages are over: the main window comes or is there already, and this one
/// goes after that, so that FerrisPass never has no window at all.
///
/// After one more vault nothing comes forward, and nothing opens, that would
/// be in front of another app or that somebody has just closed.
pub(super) fn hand_over(window: &Window, cx: &mut Context<StartView>) {
    let start = window.window_handle();
    let had_the_keyboard = window.is_window_active();
    cx.defer(move |cx| {
        if handle(cx) != Some(start) {
            return;
        }
        let running = first_start::running(cx);
        let running = running.as_ref().map(|running| running.read(cx));
        let was_another = running.is_some_and(|pages| pages.flow().purpose().is_another());
        let comes_forward = had_the_keyboard && !running.is_some_and(FirstStartService::hides);
        let to_show = first_start::end(cx);
        if !was_another {
            open_the_main_window(cx);
        } else if !is_the_only_one(cx) {
            go_on_in_the_main_window(to_show, comes_forward, cx);
        } else {
            if let Some(vault) = to_show {
                with_shared_state(cx, |state, cx| state.request_password(vault, cx));
            }
            if comes_forward {
                open_the_main_window(cx);
            }
        }
        goes(start, cx);
    });
}

/// The end of the window, after whatever has been asked for before.
fn goes(start: AnyWindowHandle, cx: &mut App) {
    cx.remove_global::<StartWindow>();
    in_turn(cx, async move |cx| {
        let _ = start.update(cx, |_, window, _| window.remove_window());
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
    in_turn(cx, async move |cx| {
        cx.update(|cx| {
            if let Some(main) = actions::main_window(cx) {
                let _ = main.update(cx, |_, window, _| window.activate_window());
            }
            then(cx);
        });
    });
}
