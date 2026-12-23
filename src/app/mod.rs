pub mod actions;
pub mod assets;
pub mod confirmed;
pub mod editor;
pub mod kinds;
mod recents;
pub mod registry;
mod search;
pub mod services;
pub mod settings;
pub mod start;
mod state;
pub mod sync_history;
pub(crate) mod time;
pub mod unlock;

pub use recents::{RecentEntry, RecentsError};
pub(crate) use search::match_groups;
pub use settings::AppSettings;
pub use state::read;
pub use state::{
    AppState, BiometricAttempt, BiometricLaunch, ConflictState, ConnectFlow, CopyValueKind,
    EditorSave, EditorState, FaviconDownloadStatus, LibrarySelection, Overlay, PreviousCopy,
    SaveStatus, SyncActivity, SyncBinding, SyncNeeds, SyncOverview, SyncStatus, SyncTone,
    SyncTrouble, UnlockPrompt, VaultBrowserModel, VaultStatus, VaultSummary,
};
pub use sync_history::{SyncChangeKind, SyncHistoryEntry};

use crate::ui::AppShell;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::windows::main;
use gpui::{
    App, AppContext as _, Context, Entity, QuitMode, SharedString, Styled as _, TitlebarOptions,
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
/// hand, and both throw away an unsaved entry draft, which lives in the
/// shell's inputs rather than in `AppState`.
///
/// Weak, so the shell goes with its window, and what was typed into it too.
struct SharedAppShell(WeakEntity<AppShell>);

impl gpui::Global for SharedAppShell {}

/// Makes `state` the app's and starts what follows it without a window.
fn share_state(state: &Entity<AppState>, cx: &mut App) {
    cx.set_global(SharedAppState(state.clone()));
    services::lock::install(state, cx);
    services::save_retry::install(state, cx);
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

/// Bring the window back after Cmd+W hid it. Also what a Dock click does.
/// The window survives the hide, so this only has to re-open one if something
/// unexpected destroyed it.
pub fn show_main_window(cx: &mut App) {
    if cx.windows().is_empty()
        && let Some(state) = cx
            .try_global::<SharedAppState>()
            .map(|shared| shared.0.clone())
    {
        let saved = SettingsStore::handle(cx).read(cx).get().window;
        open_main_window(cx, state, saved);
    }
    cx.activate(true);
    // Activating the app neither picks a window nor restores a minimized one.
    if let Some(main) = actions::main_window(cx) {
        let _ = main.update(cx, |_, window, _| window.activate_window());
    }
}

const APP_NAME: &str = "FerrisPass";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn run() {
    let application = gpui_platform::application()
        .with_quit_mode(QuitMode::Explicit)
        .with_assets(assets::AppAssets::new());

    // Cmd+W locks the vault and closes the window without ending the process,
    // so clicking the Dock icon has to bring it back.
    application.on_reopen(show_main_window);
    let incoming = services::incoming::listen(&application);

    application.run(|cx| {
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
        open_main_window(cx, app_state, startup_settings.window);
        services::incoming::install(incoming, cx);
    });
}

fn open_main_window(
    cx: &mut App,
    app_state: Entity<AppState>,
    saved: Option<crate::app::settings::WindowBoundsSetting>,
) {
    let new_shape = main::new_main_window();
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
    let (least, titlebar) = if new_shape {
        let text_size = cx.ds().text_size;
        (main::LEAST_SIZE, main::titlebar(APP_NAME, text_size))
    } else {
        let titlebar = TitlebarOptions {
            title: Some(SharedString::from(APP_NAME)),
            ..TitlebarOptions::default()
        };
        ((860., 560.), titlebar)
    };
    let window_bounds = saved
        .and_then(|bounds| bounds.reopens_at(least, &displays))
        .map(|bounds| {
            WindowBounds::Windowed(gpui::Bounds {
                origin: gpui::point(px(bounds.x), px(bounds.y)),
                size: size(px(bounds.width), px(bounds.height)),
            })
        })
        .unwrap_or_else(|| {
            let width = if new_shape { 1180. } else { 1120. };
            WindowBounds::centered(size(px(width), px(760.)), cx)
        });

    cx.spawn(async move |cx| {
        let window_options = WindowOptions {
            window_bounds: Some(window_bounds),
            window_min_size: Some(size(px(least.0), px(least.1))),
            titlebar: Some(titlebar),
            ..WindowOptions::default()
        };

        cx.open_window(window_options, |window, cx| {
            window.on_window_should_close(cx, actions::request_window_close);
            // The app-level handlers act on this window, not on whichever
            // window is key, which can be the quick access panel.
            cx.set_global(actions::MainWindow(window.window_handle()));

            let shell = cx.new(|cx| AppShell::new(app_state, window, cx));
            cx.new(|cx: &mut Context<Root>| Root::new(shell, window, cx).bg(cx.theme().background))
        })
        .expect("failed to open FerrisPass window");
    })
    .detach();
}

/// What `run` does to bring up the main window, for tests: share `state` the
/// way `run` does and open the main window on it.
#[cfg(test)]
pub(crate) fn open_main_window_for_test(cx: &mut App, state: Entity<AppState>) {
    share_state(&state, cx);
    open_main_window(cx, state, None);
}

/// The same without the window.
#[cfg(test)]
pub(crate) fn share_state_for_test(cx: &mut App, state: Entity<AppState>) {
    share_state(&state, cx);
}
