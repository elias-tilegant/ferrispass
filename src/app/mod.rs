pub mod actions;
pub mod assets;
pub mod confirmed;
pub mod connect;
pub mod editor;
pub mod health;
pub mod import;
pub mod kinds;
mod recents;
pub mod registry;
pub(crate) mod search;
pub mod services;
pub mod settings;
pub mod shortcuts;
pub mod start;
mod state;
pub(crate) mod time;
pub mod unlock;

pub use recents::{RecentEntry, RecentsError};
pub use settings::AppSettings;
pub use state::differences;
pub use state::read;
pub use state::{
    About, AnotherConnects, AppState, BiometricAttempt, BiometricLaunch, ConnectFlow,
    EditorDiscard, EditorSave, EditorState, EntryInVault, FaviconDownloadStatus, FileState,
    HealthStamp, HideError, InTheWay, LibrarySelection, NotSynced, NotWritten, Notice, OpenVaultId,
    Overlay, PasswordChange, PasswordRefused, PreviousCopy, PutTogether, RemovalRefused,
    SaveStatus, SavedCopy, SignInAfterwards, StoredForVault, SyncActivity, SyncBinding,
    SyncFailure, SyncNeeds, SyncOverview, SyncQuestion, SyncStage, SyncStatus, SyncTrouble,
    TouchIdAfterwards, TouchIdRefused, UnlockPrompt, UnlockedVault, VaultHealth, VaultIcons,
    VaultPasswords, VaultStatus, VaultSync, VaultToCheck, Version,
};
pub(crate) use state::{CopyOf, FileAt, Held, NeedsAKey};

use crate::ui::AppShell;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::windows::in_turn::in_turn;
use crate::ui::windows::{main, start as start_window};
use gpui::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, QuitMode, Styled as _, TitlebarOptions,
    WeakEntity, WindowBounds, WindowOptions, px, size,
};
use gpui_component::{ActiveTheme as _, Root};
use services::settings::SettingsStore;

/// The one `AppState`, reachable from app-level handlers that have no window.
/// Closing the window locks the vault but keeps the process alive, so the
/// Dock, the Window menu and the Auto-Type hotkey all need a way back to it.
struct SharedAppState(Entity<AppState>);

impl gpui::Global for SharedAppState {}

/// The one `AppShell`. Cmd+W and Cmd+Q are app-level actions with no view in
/// hand. The first has to seal an unsaved entry and the second to ask about it,
/// and it lives in the shell's inputs rather than in `AppState`.
///
/// Weak, so the shell goes with its window, and what was typed into it too.
struct SharedAppShell(WeakEntity<AppShell>);

impl gpui::Global for SharedAppShell {}

/// Makes `state` the app's and starts what follows it without a window.
fn share_state(state: &Entity<AppState>, cx: &mut App) {
    cx.set_global(SharedAppState(state.clone()));
    services::lock::install(state, cx);
    services::save_retry::install(state, cx);
    services::restore_retry::install(state, cx);
    services::launches::install(cx);
    actions::menus_follow_the_lock(state, cx);
}

/// Called by the shell when it is built.
pub(crate) fn share_shell(shell: WeakEntity<AppShell>, cx: &mut App) {
    cx.set_global(SharedAppShell(shell));
}

/// Run `f` against the one `AppState`, if the app has finished booting.
pub(crate) fn with_shared_state<R>(
    cx: &mut App,
    f: impl FnOnce(&mut AppState, &mut Context<AppState>) -> R,
) -> Option<R> {
    let state = cx.try_global::<SharedAppState>()?.0.clone();
    Some(state.update(cx, f))
}

/// Run `f` against the one `AppShell`, if there is a main window.
pub(crate) fn with_shared_shell<R>(
    cx: &mut App,
    f: impl FnOnce(&mut AppShell, &mut Context<AppShell>) -> R,
) -> Option<R> {
    let shell = cx.try_global::<SharedAppShell>()?.0.upgrade()?;
    Some(shell.update(cx, f))
}

/// The same for whoever only wants to know something.
pub(crate) fn read_shared_shell<R>(cx: &App, f: impl FnOnce(&AppShell) -> R) -> Option<R> {
    let shell = cx.try_global::<SharedAppShell>()?.0.upgrade()?;
    Some(f(shell.read(cx)))
}

/// Bring the window back after Cmd+W hid it. Also what a Dock click does, and
/// what shows it for the first time after a login opened FerrisPass.
/// The window survives the hide, so this only has to re-open one if something
/// unexpected destroyed it. An open quick access panel does not count as one.
pub fn show_main_window(cx: &mut App) {
    if open_window(cx).is_none()
        && let Some(state) = cx
            .try_global::<SharedAppState>()
            .map(|shared| shared.0.clone())
    {
        let saved = SettingsStore::handle(cx).read(cx).get().window;
        open_main_window(cx, state, saved, true);
    }
    cx.activate(true);
    // Activating the app neither picks a window nor restores a minimized one.
    if let Some(main) = actions::main_window(cx) {
        let _ = main.update(cx, |_, window, _| window.activate_window());
    }
}

/// The main window, if it is there, on the screen or not.
fn open_window(cx: &App) -> Option<AnyWindowHandle> {
    actions::main_window(cx).filter(|main| cx.windows().contains(main))
}

const APP_NAME: &str = "FerrisPass";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn run() {
    let application = gpui_platform::application()
        .with_quit_mode(QuitMode::Explicit)
        .with_assets(assets::AppAssets::new());

    // Cmd+W closes the window without ending the process, so clicking the Dock
    // icon has to bring it back. With the icon in the menu bar switched off it
    // is the way back that is always there.
    application.on_reopen(show_main_window);
    let incoming = services::incoming::listen(&application);

    application.run(|cx| {
        // Asked first: macOS says it only while it hands out the launch.
        let on_screen = starts_on_screen();
        let fonts = assets::font_bytes();
        if !fonts.is_empty()
            && let Err(error) = cx.text_system().add_fonts(fonts)
        {
            // The app still starts: `ui::ds::init` below checks whether the
            // mono font is there and falls back to Menlo if it is not.
            eprintln!("ferrispass: could not load the bundled fonts: {error:#}");
        }

        gpui_component::init(cx);
        crate::i18n::init();
        // Read before anything is on screen: the first paint has to be in
        // the right appearance and the right place.
        let startup_settings = SettingsStore::handle(cx).read(cx).get().clone();
        crate::keepass::limits::set_confirmed_kdf_costs(&startup_settings.confirmed_kdf_costs);
        crate::ui::ds::init(startup_settings.theme, startup_settings.text_size, cx);

        let app_state = cx.new(|cx| {
            let mut state = AppState::with_resume();
            if startup_settings.auto_update_check_enabled {
                state.start_update_check(cx);
            }
            state
        });

        actions::init(cx);
        // A secret an earlier run left on the clipboard (a crash, a forced
        // quit) goes before the first window opens.
        services::clipboard::clear_own_copy_on_start(cx);
        services::clipboard::install_quit_hook(cx);
        // Secure event input is released at quit and on a panic, whichever
        // window held it.
        crate::platform::secure_input::install_hooks(cx);
        // Held globally so a window closed with Cmd+W can be reopened from
        // the Dock against the same state, rather than restarting the app.
        share_state(&app_state, cx);
        services::menubar::install(app_state.clone(), cx);
        services::dock::install(&app_state, cx);
        open_main_window(cx, app_state, startup_settings.window, on_screen);
        services::incoming::install(incoming, cx);
    });
}

/// Whether somebody opened FerrisPass and not the login.
fn starts_on_screen() -> bool {
    !crate::platform::login_item::opened_at_login()
}

/// Opens the main window. Without `on_screen` it is made and not shown, as
/// after Cmd+W: at login nobody asked for a window, but the shortcuts, sync and
/// Auto-Type need the one shell that lives in it. Nothing asks for Touch ID
/// before the window is in front (`schedule_automatic_biometric_unlock`).
///
/// While there is no vault to show, the window of the first start comes
/// instead. Nobody asked for that one at login either, so it waits for the
/// Dock.
fn open_main_window(
    cx: &mut App,
    app_state: Entity<AppState>,
    saved: Option<crate::app::settings::WindowBoundsSetting>,
    on_screen: bool,
) {
    if start_window::is_wanted(&app_state, cx) {
        // The shell of the main window does this otherwise. Quick Access says
        // then that nothing is set up yet, and leads here.
        services::hotkeys::follow_the_settings(cx);
        if on_screen {
            start_window::open(app_state, cx);
        }
        return;
    }
    // A saved size and position, when it still makes sense. Anything smaller
    // than the window minimum, or with a non-finite coordinate from a
    // hand-edited file, falls back to a centred default rather than opening
    // something unusable.
    let displays: Vec<settings::WindowBoundsSetting> = cx
        .displays()
        .iter()
        .map(|display| {
            let bounds = display.bounds();
            settings::WindowBoundsSetting {
                x: f32::from(bounds.origin.x),
                y: f32::from(bounds.origin.y),
                width: f32::from(bounds.size.width),
                height: f32::from(bounds.size.height),
            }
        })
        .collect();
    let least = main::LEAST_SIZE;
    let titlebar = main::titlebar(APP_NAME, cx.ds().text_size);
    let window_bounds = saved
        .and_then(|bounds| bounds.reopens_at(least, &displays))
        .map(|bounds| {
            WindowBounds::Windowed(gpui::Bounds {
                origin: gpui::point(px(bounds.x), px(bounds.y)),
                size: size(px(bounds.width), px(bounds.height)),
            })
        })
        .unwrap_or_else(|| WindowBounds::centered(None, size(px(1180.), px(760.)), cx));

    in_turn(cx, async move |cx| {
        // Somebody may ask twice before the window is there. A second one would
        // have a second lock screen, and nothing would lead to the first.
        if let Some(there) = cx.update(|cx| open_window(cx)) {
            if on_screen {
                let _ = there.update(cx, |_, window, _| window.activate_window());
            }
            return;
        }
        let options = main_window_options(window_bounds, least, titlebar, on_screen);
        let opened = cx.open_window(options, move |window, cx| {
            window.on_window_should_close(cx, actions::request_window_close);
            // The app-level handlers act on this window, not on whichever
            // window is key, which can be the quick access panel.
            cx.set_global(actions::MainWindow(window.window_handle()));

            let shell = cx.new(|cx| AppShell::new(app_state, window, cx));
            cx.new(|cx: &mut Context<Root>| Root::new(shell, window, cx).bg(cx.theme().background))
        });
        if let Err(error) = opened.await {
            did_not_open(&error);
        }
    });
}

/// GPUI has no window for whoever asks while FerrisPass is quitting. If that is
/// not why, the next click in the Dock asks again.
pub(crate) fn did_not_open(why: &anyhow::Error) {
    eprintln!("ferrispass: a window did not open: {why:#}");
}

fn main_window_options(
    bounds: WindowBounds,
    least: (f32, f32),
    titlebar: TitlebarOptions,
    on_screen: bool,
) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(bounds),
        window_min_size: Some(size(px(least.0), px(least.1))),
        titlebar: Some(titlebar),
        focus: on_screen,
        show: on_screen,
        ..WindowOptions::default()
    }
}

/// What `run` does to bring up the main window, for tests: share `state` the
/// way `run` does and open the main window on it.
#[cfg(test)]
pub(crate) fn open_main_window_for_test(cx: &mut App, state: Entity<AppState>) {
    share_state(&state, cx);
    open_main_window(cx, state, None, true);
}

/// The same after a login that opened FerrisPass.
#[cfg(test)]
pub(crate) fn open_main_window_at_login_for_test(cx: &mut App, state: Entity<AppState>) {
    share_state(&state, cx);
    open_main_window(cx, state, None, false);
}

/// The same without the window.
#[cfg(test)]
pub(crate) fn share_state_for_test(cx: &mut App, state: Entity<AppState>) {
    share_state(&state, cx);
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;
    use crate::app::services::settings::keep_in_memory;
    use crate::platform::login_item::fake as login_item;
    use crate::ui::windows::panel;

    /// Opened at login: the window is made and stays off the screen, and the
    /// shell in it does its work.
    #[gpui::test]
    fn a_login_leaves_the_main_window_off_the_screen(cx: &mut TestAppContext) {
        login_item::reset();
        assert!(starts_on_screen());
        login_item::open_at_login();
        assert!(!starts_on_screen());

        let bounds = WindowBounds::Windowed(gpui::Bounds::default());
        let options = |on_screen| {
            let titlebar = TitlebarOptions::default();
            main_window_options(bounds, main::LEAST_SIZE, titlebar, on_screen)
        };
        let shown = options(true);
        assert!(shown.show && shown.focus);
        let hidden = options(false);
        assert!(!hidden.show && !hidden.focus);

        cx.update(keep_in_memory);
        let (state, _) =
            panel::tests::open_app_without_a_window(cx, &[panel::tests::entry("Salesforce")]);
        cx.update(|cx| open_main_window(cx, state, None, false));
        cx.run_until_parked();
        assert!(cx.update(|cx| with_shared_shell(cx, |_, _| ())).is_some());
        assert_eq!(cx.update(|cx| cx.windows().len()), 1);

        cx.update(show_main_window);
        cx.run_until_parked();
        let main = cx.update(|cx| actions::main_window(cx)).expect("a window");
        assert_eq!(cx.update(|cx| cx.windows()), [main], "a second one opened");
        assert_eq!(cx.update(|cx| cx.active_window()), Some(main));
    }

    /// Two clicks in the Dock before the window is there, or one while a login
    /// still makes it off the screen.
    #[gpui::test]
    fn two_requests_open_one_window(cx: &mut TestAppContext) {
        cx.update(keep_in_memory);
        let (state, _) =
            panel::tests::open_app_without_a_window(cx, &[panel::tests::entry("Salesforce")]);
        for at_login in [true, false] {
            cx.update(|cx| {
                match at_login {
                    true => open_main_window(cx, state.clone(), None, false),
                    false => show_main_window(cx),
                }
                show_main_window(cx);
            });
            cx.run_until_parked();
            let main = cx.update(|cx| actions::main_window(cx)).expect("a window");
            assert_eq!(cx.update(|cx| cx.windows()), [main]);
            assert_eq!(cx.update(|cx| cx.active_window()), Some(main));
            main.update(cx, |_, window, _| window.remove_window())
                .expect("the window");
            cx.run_until_parked();
        }
    }

    /// The quick access panel is a window too, and used to pass for the main
    /// window when that was gone.
    #[gpui::test]
    fn an_open_panel_does_not_stand_for_the_main_window(cx: &mut TestAppContext) {
        cx.update(keep_in_memory);
        panel::tests::open_app_without_a_window(cx, &[panel::tests::entry("Salesforce")]);
        cx.update(panel::open);
        cx.run_until_parked();
        assert_eq!(cx.update(|cx| cx.windows().len()), 1);
        cx.update(show_main_window);
        cx.run_until_parked();
        assert!(cx.update(|cx| actions::main_window(cx)).is_some());
    }
}
