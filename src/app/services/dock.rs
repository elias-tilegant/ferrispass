//! The menu of the FerrisPass icon in the Dock. macOS adds lines of its own to
//! it, such as the windows and Quit.
//!
//! It is there while another app is in front, so its commands cannot count on a
//! window of ours: they take the way of the menu bar item's menu.

use gpui::{Action, App, Entity, Global, MenuItem, actions};

use super::menubar;
use crate::app::registry::CommandId;
use crate::app::{AppState, VaultStatus, with_shared_state};
use crate::i18n::{Language, current_language};
use crate::tr;

actions!(
    dock,
    [
        DockQuickAccess,
        /// The main window with a new entry.
        DockNewEntry,
        DockLockAll,
    ]
);

/// What the menu was last built from. macOS keeps it until it gets another.
#[derive(Clone, Copy, PartialEq)]
struct Shown {
    /// The vault in front can take a new entry.
    is_open: bool,
    /// That vault or one behind it can be locked.
    can_lock: bool,
    language: Language,
}

#[derive(Default)]
struct Dock(Option<Shown>);

impl Global for Dock {}

/// From now on the icon has the menu, and it follows every lock.
pub fn install(state: &Entity<AppState>, cx: &mut App) {
    cx.set_global(Dock::default());
    runs::<DockQuickAccess>(CommandId::APP_QUICK_ACCESS, cx);
    runs::<DockNewEntry>(CommandId::APP_NEW_ENTRY, cx);
    runs::<DockLockAll>(CommandId::APP_LOCK_ALL, cx);
    cx.observe(state, |_, cx| put_up(cx)).detach();
    put_up(cx);
}

fn runs<A: Action>(command: CommandId, cx: &mut App) {
    // Deferred, since the window in front is busy while it hands a command on.
    cx.on_action(move |_: &A, cx: &mut App| {
        cx.defer(move |cx| menubar::run_from_the_dock(command, cx));
    });
}

/// Builds the menu again if it would be another one.
pub(crate) fn put_up(cx: &mut App) {
    let Some(before) = cx.try_global::<Dock>().map(|dock| dock.0) else {
        return;
    };
    let now = with_shared_state(cx, |state, _| Shown {
        is_open: matches!(state.vault_status(), VaultStatus::Open { .. }),
        can_lock: state.has_any_unlocked(),
        language: current_language(),
    });
    if let Some(now) = now
        && before != Some(now)
    {
        cx.set_global(Dock(Some(now)));
        cx.set_dock_menu(items(now));
    }
}

/// What cannot be done is not on it. It names no vault, for it is open to
/// everybody who walks by.
fn items(shown: Shown) -> Vec<MenuItem> {
    let quick_access = MenuItem::action(tr!("menu.window.quick_access"), DockQuickAccess);
    let new_entry =
        (shown.is_open).then(|| MenuItem::action(tr!("menu.edit.new_entry"), DockNewEntry));
    let lock = (shown.can_lock).then(|| MenuItem::action(tr!("menu.app.lock_all"), DockLockAll));
    [Some(quick_access), new_entry, lock]
        .into_iter()
        .flatten()
        .collect()
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use gpui::TestAppContext;

    use super::*;
    use crate::app::actions;
    use crate::app::services::activity;
    use crate::i18n::shown_in;
    use crate::ui::windows::main::tests::{App as Opened, consultant, open};
    use crate::ui::windows::panel;

    fn with_the_menu(cx: &mut TestAppContext) -> Opened {
        let app = open(cx, consultant());
        cx.update(|cx| install(&app.state, cx));
        cx.run_until_parked();
        app
    }

    /// The words of the menu that is up.
    fn menu(cx: &mut TestAppContext) -> Vec<String> {
        let shown = cx.update(|cx| cx.global::<Dock>().0).expect("a menu");
        assert_eq!(shown.language, current_language(), "it was built again");
        let items = items(shown).into_iter();
        items
            .map(|item| match item {
                MenuItem::Action { name, .. } => name.to_string(),
                _ => panic!("an item with a command"),
            })
            .collect()
    }

    #[gpui::test]
    fn the_menu_has_only_what_can_be_done(cx: &mut TestAppContext) {
        let app = with_the_menu(cx);
        assert_eq!(menu(cx), ["Quick Access", "New Entry", "Lock Everything"]);
        cx.dispatch_action(app.window, actions::LockVault);
        cx.run_until_parked();
        assert_eq!(menu(cx), ["Quick Access"]);
        app.unlock(cx, "Work", consultant());
        assert_eq!(menu(cx).len(), 3);
    }

    #[gpui::test]
    fn the_menu_follows_the_language(cx: &mut TestAppContext) {
        let _app = with_the_menu(cx);
        shown_in::with(Language::German, || {
            cx.update(actions::menus_follow_the_language);
            cx.run_until_parked();
            assert_eq!(
                menu(cx),
                ["Schnellzugriff", "Neuer Eintrag", "Alles sperren"]
            );
        });
    }

    fn choose(cx: &mut TestAppContext, command: &dyn Action) {
        cx.update(|cx| cx.dispatch_action(command));
        cx.run_until_parked();
    }

    /// Quick Access makes room for the form.
    #[gpui::test]
    fn a_new_entry_opens_in_the_main_window(cx: &mut TestAppContext) {
        let app = with_the_menu(cx);
        choose(cx, &DockQuickAccess);
        assert!(cx.update(|cx| panel::is_open(cx)));
        choose(cx, &DockNewEntry);
        assert!(app.is_editing(cx));
        assert!(!cx.update(|cx| panel::is_open(cx)));
    }

    #[gpui::test]
    fn everything_can_be_locked_from_the_dock(cx: &mut TestAppContext) {
        let app = with_the_menu(cx);
        choose(cx, &DockLockAll);
        assert!(!app.state.read_with(cx, |state, _| state.has_any_unlocked()));
        assert_eq!(menu(cx), ["Quick Access"]);
    }

    /// Somebody may have left the menu open for longer than the vault stays so.
    #[gpui::test]
    fn a_lock_that_is_overdue_comes_first(cx: &mut TestAppContext) {
        let commands: [&dyn Action; 2] = [&DockQuickAccess, &DockNewEntry];
        for command in commands {
            let cx = &mut cx.new_app();
            let app = with_the_menu(cx);
            activity::reset(SystemTime::now() - Duration::from_secs(600));
            choose(cx, command);
            assert!(!app.state.read_with(cx, |state, _| state.has_any_unlocked()));
        }
    }
}
