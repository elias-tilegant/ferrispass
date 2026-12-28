//! Closing the main window. It locks, unless somebody has switched that off:
//! then the window goes and everything else stays as it is.

use std::time::{Duration, SystemTime};

use super::after::{failed, on_its_way};
use super::*;
use crate::app::actions::{self, OpenVaultSwitcher, stored_geometry};
use crate::app::services::activity;
use crate::app::services::lock::IDLE_CHECK_SECS;
use crate::app::services::settings::change_in_memory;
use crate::app::show_main_window;
use crate::platform::{activation, system_idle};
use crate::ui::windows::panel::{self, tests::keys as panel_keys};

const PASSWORD: EntryField = EntryField::Password;

fn locks_on_close(cx: &mut TestAppContext, on: bool) {
    cx.update(|cx| change_in_memory(cx, |settings| settings.lock_on_close = on));
    activation::fake::hid();
    stored_geometry::take();
}

impl App {
    /// Whether the window went, by the key or by the red button.
    fn closes(&self, cx: &mut TestAppContext, by_the_key: bool) -> bool {
        if by_the_key {
            self.keys(cx, "cmd-w");
        } else {
            let may_close = self.window.update(cx, |_, window, cx| {
                actions::request_window_close(window, cx)
            });
            assert!(!may_close.expect("the window"), "it is hidden, not closed");
            cx.run_until_parked();
        }
        let hid = activation::fake::hid() == 1;
        assert_eq!(stored_geometry::take().contains(&self.window), hid);
        if hid {
            // macOS does this to the windows of a hidden app.
            self.see(cx).deactivate_window();
            cx.run_until_parked();
        }
        hid
    }

    /// A click in the Dock.
    fn comes_back(&self, cx: &mut TestAppContext) {
        cx.update(show_main_window);
        cx.run_until_parked();
        assert_eq!(cx.update(|cx| cx.windows()), [self.window]);
        assert_eq!(cx.update(|cx| cx.active_window()), Some(self.window));
    }
}

fn locks(cx: &mut TestAppContext, by_the_key: bool) {
    let app = open(cx, family());
    locks_on_close(cx, true);
    assert!(app.closes(cx, by_the_key));
    assert!(!app.is_open(cx));
    app.comes_back(cx);
    assert!(!app.is_open(cx));
}

#[gpui::test]
fn closing_the_window_by_a_key_locks(cx: &mut TestAppContext) {
    locks(cx, true);
}

#[gpui::test]
fn closing_the_window_by_its_button_locks(cx: &mut TestAppContext) {
    locks(cx, false);
}

/// Nobody is asked, because nothing goes: the entry stands there with what was
/// typed. What was secret on the screen is covered.
fn everything_is_there_again(cx: &mut TestAppContext, by_the_key: bool) {
    let app = open(cx, family());
    locks_on_close(cx, false);
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.eye(cx, PASSWORD);
    assert!(app.form(cx, |form| form.shown.is_some()));

    assert!(app.closes(cx, by_the_key));
    assert!(app.is_open(cx) && app.is_editing(cx) && !app.asks_to_save(cx));
    assert!(app.form(cx, |form| form.shown.is_none()));
    app.comes_back(cx);
    assert_eq!(app.value(cx, EntryField::Title), "MailboxX");
    assert!(app.form(cx, |form| form.shown.is_none()));
}

#[gpui::test]
fn without_the_lock_a_key_leaves_everything(cx: &mut TestAppContext) {
    everything_is_there_again(cx, true);
}

#[gpui::test]
fn without_the_lock_the_button_leaves_everything(cx: &mut TestAppContext) {
    everything_is_there_again(cx, false);
}

/// A master password that was typed and not sent goes: nobody sees any more
/// that it stands there.
#[gpui::test]
fn without_the_lock_a_typed_master_password_goes(cx: &mut TestAppContext) {
    let app = open_locked(cx);
    locks_on_close(cx, false);
    let waits = PathBuf::from("/nonexistent/ferrispass-closing-tests/Work.kdbx");
    app.state
        .update(cx, |state, cx| state.request_password(waits, cx));
    cx.run_until_parked();
    let field = cx
        .update(|cx| crate::app::with_shared_shell(cx, |shell, _| shell.password_input().clone()))
        .expect("the lock screen");
    app.window
        .update(cx, |_, window, cx| {
            field.update(cx, |field, cx| field.set_value("half of it", window, cx));
        })
        .expect("the window");
    assert!(app.closes(cx, false));
    assert!(field.read_with(cx, |field, _| field.value().is_empty()));
}

/// Quick access works on the open vault, and the lock after a time comes as it
/// does with a window.
#[gpui::test]
fn without_the_lock_the_vault_is_there_until_it_locks_by_itself(cx: &mut TestAppContext) {
    let app = open(cx, family());
    locks_on_close(cx, false);
    cx.update(|cx| {
        change_in_memory(cx, |settings| {
            settings.auto_lock_secs = Some(240);
            settings.mac_idle_lock_secs = None;
        })
    });
    assert!(app.closes(cx, true));
    cx.update(panel::open);
    cx.run_until_parked();
    let (window, finds) = cx.update(|cx| panel::for_test(cx));
    panel_keys(cx, window.expect("the panel"), "m a i l b o x");
    let finds = finds.expect("its model");
    assert!(finds.read_with(cx, |vm, _| vm.selected().is_some()));
    cx.update(panel::close);
    cx.run_until_parked();

    let next_look = Duration::from_secs(IDLE_CHECK_SECS);
    activity::reset(SystemTime::now() - Duration::from_secs(230));
    app.wait(cx, next_look);
    assert!(app.is_open(cx));
    activity::reset(SystemTime::now() - Duration::from_secs(241));
    app.wait(cx, next_look);
    assert!(!app.is_open(cx));
}

/// The lock that comes by itself later finds an entry that is not saved, in a
/// window nobody can see. It keeps that like any other. Somebody unlocks in quick
/// access, and the entry waits until they are in the window again.
#[gpui::test]
fn without_the_lock_a_later_one_keeps_the_entry(cx: &mut TestAppContext) {
    let app = open(cx, family());
    locks_on_close(cx, false);
    cx.update(|cx| {
        change_in_memory(cx, |settings| {
            settings.auto_lock_secs = Some(240);
            settings.mac_idle_lock_secs = None;
        });
        system_idle::fake::install_idle(cx, Duration::from_secs(241));
    });
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    assert!(app.closes(cx, true));
    assert!(app.is_editing(cx) && !app.a_draft_waits(cx));
    let database = app.vault_on_the_disk(cx);

    activity::reset(SystemTime::now() - Duration::from_secs(241));
    app.wait(cx, Duration::from_secs(IDLE_CHECK_SECS));
    assert!(!app.is_open(cx) && !app.is_editing(cx));
    assert!(app.a_draft_waits(cx));

    app.unlock_again(cx, database);
    assert!(app.is_open(cx) && !app.is_editing(cx) && app.a_draft_waits(cx));
    app.comes_back(cx);
    assert_eq!(app.value(cx, EntryField::Title), "MailboxX");
    assert!(!app.a_draft_waits(cx));
}

/// A save that failed is tried again without a window as well. With the lock it
/// holds the window back.
#[gpui::test]
fn without_the_lock_a_failed_save_holds_nothing_back(cx: &mut TestAppContext) {
    let app = failed(cx);
    locks_on_close(cx, true);
    assert!(!app.closes(cx, true));
    locks_on_close(cx, false);
    assert!(app.closes(cx, true));
    assert!(app.is_open(cx));
    assert_eq!(app.unsaved(cx), 1);
}

/// One that is on its way gets there.
#[gpui::test]
fn without_the_lock_a_save_goes_on(cx: &mut TestAppContext) {
    let saved = on_its_way(cx);
    locks_on_close(cx, false);
    cx.update(actions::close_main_window);
    assert_eq!(activation::fake::hid(), 1);
    cx.run_until_parked();
    assert!(saved.app.is_open(cx));
    assert_eq!(saved.titles(), ["Alarm", "MailboxX", "Savings"]);
}

/// What lies over the window still does when it is back, a question among it.
#[gpui::test]
fn without_the_lock_a_dialog_stays_open(cx: &mut TestAppContext) {
    let app = open(cx, family());
    locks_on_close(cx, false);
    app.open_dialog(cx);
    let dialog = app.overlay(cx);
    assert!(app.closes(cx, false));
    app.comes_back(cx);
    assert_eq!(app.overlay(cx), dialog);
    app.close_dialog(cx);

    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.dispatch(cx, &OpenVaultSwitcher);
    assert!(app.asks_to_save(cx));
    assert!(app.closes(cx, false));
    app.comes_back(cx);
    assert!(app.is_open(cx) && app.asks_to_save(cx));
}
