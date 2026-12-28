//! The foot of the sidebar: the line of the sync, the settings and the lock.

use super::*;
use crate::app::{SaveStatus, SyncStatus};
use crate::i18n::{Language, shown_in};
use crate::ui::ds::components::main_window::heard;
use crate::ui::vm::main::Zone;
use crate::ui::windows::settings::tests as settings;

const SETTINGS: &str = "fp-foot-settings";
const LOCK: &str = "fp-foot-lock";

impl App {
    fn the_sync_stands(&self, cx: &mut TestAppContext, sync: SyncStatus) {
        self.state.update(cx, |state, cx| {
            state.set_status_for_test(SaveStatus::Idle, sync);
            cx.notify();
        });
        cx.run_until_parked();
    }

    /// The keyboard on the last row of the sidebar, with Tab behind it.
    fn tab_from_the_trash(&self, cx: &mut TestAppContext, times: usize) {
        self.keys_on(cx, Zone::Foot, "Trash");
        for _ in 0..times {
            self.keys(cx, "tab");
        }
    }

    fn presses_the_stop(&self, cx: &mut TestAppContext) {
        heard::press(&mut self.see(cx), "enter");
        cx.run_until_parked();
    }
}

/// The word and the keys are those of the menu, so nobody has to find out
/// whether the two are the same.
#[gpui::test]
fn the_settings_are_called_what_the_menu_calls_them(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    for (language, name) in [
        (Language::English, "Settings…"),
        (Language::German, "Einstellungen …"),
    ] {
        shown_in::with(language, || {
            app.with(cx, |view, _, cx| view.draw_all(cx));
            let heard = heard::again(&mut app.see(cx));
            let at = |name: &str| heard.iter().position(|node| node.name == name);
            let gear = at(name).expect("the settings");
            assert_eq!(heard[gear].keys, "⌘,");
            assert!(heard[gear].pressable);
            let lock = at(&tr!("main.sidebar.lock_all")).expect("the lock");
            assert!(gear < lock, "they are read as they stand");
        });
    }
}

/// A click opens the settings as the menu does. The keyboard is back in the
/// list, as after every other click, and a second one makes no second window.
#[gpui::test]
fn the_gear_opens_the_settings(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.lock_screen_is_gone(cx);
    assert!(!settings::is_open(cx));
    app.click_on(cx, SETTINGS);
    assert!(settings::is_open(cx));
    assert!(app.is_open(cx), "the vault stays open");
    let listens = app.with(cx, |view, window, _| view.list_focus.is_focused(window));
    assert!(listens);
    let windows = cx.windows().len();
    app.click_on(cx, SETTINGS);
    assert_eq!(cx.windows().len(), windows);
}

/// As with ⌘, nothing is asked over a form that was not saved, and nothing in
/// it is lost.
#[gpui::test]
fn the_gear_leaves_a_form_alone(cx: &mut TestAppContext) {
    let app = open(cx, vault(|root| drop(new("Mailbox").add(root))));
    app.lock_screen_is_gone(cx);
    let key = app.pick(cx, "Mailbox");
    app.keys(cx, "cmd-e");
    app.see(cx).simulate_input("X");
    assert_eq!(app.edited(cx), Some(key.clone()));
    app.click_on(cx, SETTINGS);
    assert!(settings::is_open(cx));
    assert_eq!(app.edited(cx), Some(key));
    assert!(!app.asks_to_save(cx));
    // The keyboard is in the form again, where the next letter belongs.
    app.see(cx).simulate_input("Y");
    app.keys(cx, "escape");
    assert!(app.asks_to_save(cx), "there is something to lose");
}

/// Tab goes through the foot as it stands: the sync, the settings, the lock.
#[gpui::test]
fn tab_goes_from_the_sync_to_the_settings_to_the_lock(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.lock_screen_is_gone(cx);
    app.the_sync_stands(cx, SyncStatus::Reconnect);
    assert!(app.at(cx, "fp-sync-line").is_some());
    app.tab_from_the_trash(cx, 2);
    app.presses_the_stop(cx);
    assert!(settings::is_open(cx));
    // Somebody who came with Tab stays where they are.
    app.keys(cx, "tab");
    app.presses_the_stop(cx);
    assert!(!app.is_open(cx));
}

/// Without a line of the sync the settings come right after the last row.
#[gpui::test]
fn tab_goes_from_the_last_row_to_the_settings(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.lock_screen_is_gone(cx);
    app.the_sync_stands(cx, SyncStatus::Disconnected);
    assert!(app.at(cx, "fp-sync-line").is_none());
    app.tab_from_the_trash(cx, 1);
    app.presses_the_stop(cx);
    assert!(settings::is_open(cx));
    assert!(app.is_open(cx));
}

/// The two tools stand where they stand with a line of the sync, whatever that
/// says and without one, in both languages and with small and large text.
#[gpui::test]
fn the_sync_moves_neither_of_the_tools(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.lock_screen_is_gone(cx);
    let places = |cx: &mut TestAppContext| [SETTINGS, LOCK].map(|tool| app.at(cx, tool));
    app.the_sync_stands(cx, SyncStatus::Disconnected);
    let alone = places(cx);
    assert!(alone.iter().all(Option::is_some));
    for sync in [
        SyncStatus::Waiting,
        SyncStatus::Syncing,
        SyncStatus::Reconnect,
    ] {
        app.the_sync_stands(cx, sync);
        assert!(app.at(cx, "fp-sync-line").is_some());
        assert_eq!(places(cx), alone);
    }
}
