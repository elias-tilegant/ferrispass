//! A menu that has other commands by now than when it was opened goes, and a press
//! never runs what stands in the place of the row it was for.

use super::menu::{MenuKind, Runs};
use super::signed_out::{OUT, belongs_to, both_signed_out, shown};
use super::*;
use crate::app::registry::CommandId;
use crate::app::{SaveStatus, SyncStatus};
use crate::keepass::SaveTrouble;
use crate::sync::config;
use crate::sync::http::fake::{self, Serving};
use crate::ui::windows::panel::tests::run_in_own_home;
use crate::ui::windows::settings::{self, Place};

impl App {
    fn menu_of_home(&self, cx: &mut TestAppContext) {
        self.with(cx, |view, window, cx| {
            let home = Subject::Vault(path("Home"));
            view.open_row_menu(home, point(px(40.), px(300.)), None, window, cx);
        });
        assert!(self.row_menu_is_open(cx));
    }

    /// Whoever signs in again on another page has signed in for this vault too.
    fn has_signed_in(&self, cx: &mut TestAppContext) {
        self.state.update(cx, |state, cx| {
            state.set_status_for_test(SaveStatus::Idle, SyncStatus::Idle);
            cx.notify();
        });
        cx.run_until_parked();
    }

    fn row(&self, cx: &mut TestAppContext, at: usize) -> Option<Runs> {
        self.view.read_with(cx, |view, _| {
            let rows = view.menu_rows(MenuKind::Row);
            rows.into_iter().nth(at).map(|row| row.runs)
        })
    }
}

/// "Sign in…" goes, and what was below it comes to where it was.
#[gpui::test]
fn a_press_for_sign_in_does_nothing_else(cx: &mut TestAppContext) {
    let app = both_signed_out(cx);
    app.menu_of_home(cx);
    let sign_in = Runs::Command(CommandId::VAULT_SIGN_IN);
    assert_eq!(app.row(cx, 0).as_ref(), Some(&sign_in));
    app.keys(cx, "home");
    app.has_signed_in(cx);
    assert!(!app.menu_is_open(cx) && !app.menu_is_painted(cx));
    // The key that was on its way to it.
    app.keys(cx, "enter");
    assert!(app.is_open(cx) && shown(cx).is_none());

    assert!(!settings::tests::is_open(cx));

    // The press was there before anything was drawn again.
    for by_number in [true, false] {
        app.state.update(cx, |state, cx| {
            let out = SyncStatus::Reconnect;
            state.set_status_for_test(SaveStatus::Idle, out);
            cx.notify();
        });
        app.wait(cx, Duration::from_millis(400));
        app.menu_of_home(cx);
        app.with(cx, |view, window, cx| {
            let now = cx.background_executor().now();
            view.state.update(cx, |state, cx| {
                state.set_status_for_test(SaveStatus::Idle, SyncStatus::Idle);
                cx.notify();
            });
            match by_number {
                true => view.run_menu_row(MenuKind::Row, 0, now, window, cx),
                false => view.run_in_menu(MenuKind::Row, sign_in.clone(), now, window, cx),
            }
        });
        assert!(app.is_open(cx) && shown(cx).is_none(), "{by_number}");
        assert!(!app.menu_is_open(cx));
        assert!(!settings::tests::is_open(cx), "{by_number}");
    }
}

/// Every vault has its page in the settings, also one that is locked. The menu
/// of the only one says more than how to lock it that way.
#[gpui::test]
fn the_menu_of_a_vault_leads_to_its_settings(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.state.update(cx, |state, cx| {
        state.remember_for_test("/tmp/Archive.kdbx");
        cx.notify();
    });
    cx.run_until_parked();
    let shown = (app.state).read_with(cx, |state, _| state.current_vault_path());
    for vault in [shown.expect("a vault"), "/tmp/Archive.kdbx".into()] {
        app.with(cx, |view, window, cx| {
            let about = Subject::Vault(vault.clone());
            view.open_row_menu(about, point(px(40.), px(300.)), None, window, cx);
        });
        app.choose(cx, CommandId::VAULT_SETTINGS);
        assert_eq!(settings::tests::place(cx), Place::Vault(vault));
        assert!(app.is_open(cx), "nothing else changes");
    }
}

/// Another number beside a kind is the same command.
#[gpui::test]
fn a_menu_with_another_number_stays(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.lock_screen_is_gone(cx);
    let mailbox = app.id(cx, "Mailbox");
    let numbers = |cx: &mut TestAppContext| {
        app.view.read_with(cx, |view, _| {
            let rows = view.menu_rows(MenuKind::Kinds).into_iter();
            rows.map(|row| (row.runs, row.count)).collect::<Vec<_>>()
        })
    };
    app.open_menu(cx, MenuKind::Kinds);
    let before = numbers(cx);
    app.state.update(cx, |state, cx| {
        state.delete_entry(mailbox.as_str(), cx).expect("a sync");
    });
    cx.run_until_parked();
    let after = numbers(cx);
    let commands = |rows: &[(Runs, Option<usize>)]| -> Vec<Runs> {
        rows.iter().map(|(runs, _)| runs.clone()).collect()
    };
    assert_eq!(commands(&before), commands(&after));
    assert_ne!(before, after);
    assert!(app.menu_is_open(cx) && app.menu_is_painted(cx));
}

/// Words of the sync that have no room at the foot of the sidebar are not cut
/// off there. It says the same in fewer words.
#[gpui::test]
fn the_foot_says_less_without_room(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.lock_screen_is_gone(cx);
    let up_to_date = SyncStatus::Synced {
        at: chrono::Local::now(),
        auto_merged: 0,
    };
    for (sync, says_less) in [(up_to_date, false), (SyncStatus::Waiting, true)] {
        app.state.update(cx, |state, cx| {
            state.set_status_for_test(SaveStatus::Idle, sync);
            cx.notify();
        });
        cx.run_until_parked();
        let foot = app.at(cx, "fp-sync-line").expect("the foot");
        let less = (app.at(cx, "fp-wording-last")).is_some_and(|it| foot.contains(&it.center()));
        assert_eq!(less, says_less);
    }
}

// The accounts over the foot of the sidebar.

/// "Home" is shown. It and "Work" have an account of their own.
fn two_accounts(test: &str, cx: &mut TestAppContext) -> Option<(App, Serving)> {
    if !run_in_own_home(module_path!(), test) {
        return None;
    }
    // Nobody answers there.
    let microsoft = fake::serve(|_| (0, String::new()));
    let app = both_signed_out(cx);
    belongs_to("Home", Some("nora"));
    belongs_to("Work", Some("office"));
    app.click_on(cx, "fp-sync-line");
    assert!(app.row_menu_is_open(cx));
    Some((app, microsoft))
}

/// Nobody has noted whose they are, and both have the same address.
#[gpui::test]
fn two_addresses_that_are_alike_are_two_accounts(cx: &mut TestAppContext) {
    let name = "two_addresses_that_are_alike_are_two_accounts";
    let Some((app, _microsoft)) = two_accounts(name, cx) else {
        return;
    };
    belongs_to("Home", None);
    belongs_to("Work", None);
    let accounts = (app.state).read_with(cx, |state, _| crate::ui::vm::main::signed_out(state));
    assert_eq!(accounts.len(), 2);
    assert_eq!(accounts[0].name, accounts[1].name);
}

#[gpui::test]
fn the_list_of_accounts_goes_with_the_accounts(cx: &mut TestAppContext) {
    let Some((app, _microsoft)) = two_accounts("the_list_of_accounts_goes_with_the_accounts", cx)
    else {
        return;
    };
    let tells = |cx: &mut TestAppContext| {
        app.state.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
    };
    tells(cx);
    assert!(app.row_menu_is_open(cx), "nothing is different");
    // Somebody has disconnected "Work", and the foot is about "Home".
    config::delete(&path("Work")).unwrap();
    tells(cx);
    assert!(!app.menu_is_open(cx) && !app.menu_is_painted(cx));
    // It belongs to somebody else by now.
    belongs_to("Work", Some("office"));
    tells(cx);
    app.wait(cx, Duration::from_millis(400));
    app.click_on(cx, "fp-sync-line");
    assert!(app.row_menu_is_open(cx));
    belongs_to("Work", Some("somebody"));
    tells(cx);
    assert!(!app.menu_is_open(cx));
    // The foot no longer asks for a sign-in.
    app.wait(cx, Duration::from_millis(400));
    app.click_on(cx, "fp-sync-line");
    assert!(app.row_menu_is_open(cx));
    app.has_signed_in(cx);
    assert!(!app.menu_is_open(cx));
    assert!(shown(cx).is_none());
    // A failed save comes first there, and the accounts are still the same.
    for (save, is_open) in [
        (SaveStatus::Idle, true),
        (SaveStatus::Failed(SaveTrouble::Other.into()), false),
    ] {
        (app.state).update(cx, |state, _| state.set_status_for_test(save, OUT));
        tells(cx);
        if is_open {
            app.wait(cx, Duration::from_millis(400));
            app.click_on(cx, "fp-sync-line");
        }
        assert_eq!(app.menu_is_open(cx), is_open);
    }
}

/// A press on the foot opens the list, and another one closes it. VoiceOver
/// presses without a mouse.
#[gpui::test]
fn the_foot_closes_the_list_it_has_opened(cx: &mut TestAppContext) {
    let Some((app, _microsoft)) = two_accounts("the_foot_closes_the_list_it_has_opened", cx) else {
        return;
    };
    app.wait(cx, Duration::from_secs(1));
    app.click_on(cx, "fp-sync-line");
    assert!(!app.menu_is_open(cx));
    let voiceover = |cx: &mut TestAppContext| {
        app.with(cx, |view, window, cx| {
            view.sign_in_at_the_foot(&ClickEvent::default(), window, cx);
        });
    };
    for is_open in [true, false] {
        app.wait(cx, Duration::from_secs(1));
        voiceover(cx);
        assert_eq!(app.row_menu_is_open(cx), is_open);
    }
    // Under a dialog it does nothing, with one account as with two.
    app.state.update(cx, |state, cx| {
        state.open_overlay(Overlay::VaultSwitcher, cx)
    });
    cx.run_until_parked();
    for (number, account) in ["office", "nora"].into_iter().enumerate() {
        belongs_to("Work", Some(account));
        voiceover(cx);
        assert!(!app.menu_is_open(cx) && shown(cx).is_none(), "{number}");
    }
}

/// Without the id of an account nobody knows whose vaults the others are, and
/// somebody signs in for each of them.
#[gpui::test]
fn once_is_enough_only_if_every_account_is_known(cx: &mut TestAppContext) {
    let name = "once_is_enough_only_if_every_account_is_known";
    let Some((app, _microsoft)) = two_accounts(name, cx) else {
        return;
    };
    assert!(app.at(cx, "fp-accounts-foot").is_some());
    app.keys(cx, "escape");
    belongs_to("Work", None);
    app.wait(cx, Duration::from_secs(1));
    app.click_on(cx, "fp-sync-line");
    assert!(app.at(cx, "fp-accounts-head").is_some());
    assert!(app.at(cx, "fp-accounts-foot").is_none());
}

/// Nobody can read whose vault "Work" is. Signing in does not help it, and its page
/// in the settings says what does.
#[gpui::test]
fn a_vault_with_unreadable_settings_is_on_the_list(cx: &mut TestAppContext) {
    let name = "a_vault_with_unreadable_settings_is_on_the_list";
    let Some((app, _microsoft)) = two_accounts(name, cx) else {
        return;
    };
    let cannot_be_read = |name: &str| {
        let settings = config::config_path_for(&path(name)).unwrap();
        std::fs::write(settings, "{").unwrap();
    };
    app.keys(cx, "escape");
    cannot_be_read("Work");
    let accounts = (app.state).read_with(cx, |state, _| crate::ui::vm::main::signed_out(state));
    let says: Vec<_> = accounts.iter().map(|it| (&*it.name, &*it.about)).collect();
    let work = ("Work", "Sync settings cannot be read");
    assert_eq!(says, [("nora@example.invalid", "Home"), work]);
    app.wait(cx, Duration::from_secs(1));
    app.click_on(cx, "fp-sync-line");
    assert!(app.at(cx, "fp-accounts-head").is_some());
    assert!(app.at(cx, "fp-accounts-foot").is_none());
    app.keys(cx, "down down enter");
    assert!(shown(cx).is_none());
    assert_eq!(settings::tests::place(cx), Place::Vault(path("Work")));

    // With nobody to sign in for nothing is about accounts any more.
    let name = |app: &App, cx: &mut TestAppContext| {
        let state = app.state.clone();
        let rows = state.read_with(cx, |state, _| crate::ui::vm::main::signed_out(state));
        crate::ui::vm::main::name_of_the_list(&rows)
    };
    assert_eq!(name(&app, cx), "With which account?");
    cannot_be_read("Home");
    assert_eq!(name(&app, cx), "Which vault?");
    app.wait(cx, Duration::from_secs(1));
    app.click_on(cx, "fp-sync-line");
    assert!(app.menu_is_open(cx));
    assert!(app.at(cx, "fp-accounts-head").is_none());
    assert!(app.at(cx, "fp-accounts-foot").is_none());
    app.keys(cx, "escape");

    // And with one of them there is nothing to choose.
    config::delete(&path("Work")).unwrap();
    app.wait(cx, Duration::from_secs(1));
    app.click_on(cx, "fp-sync-line");
    assert!(!app.menu_is_open(cx) && shown(cx).is_none());
    assert_eq!(settings::tests::place(cx), Place::Vault(path("Home")));
}

/// The question and the sentence stay where they are. What has no room between
/// them scrolls, and the row the keys are on is always there.
#[gpui::test]
fn a_long_list_of_accounts_keeps_its_question(cx: &mut TestAppContext) {
    let Some((app, _microsoft)) = two_accounts("a_long_list_of_accounts_keeps_its_question", cx)
    else {
        return;
    };
    app.keys(cx, "escape");
    const MORE: usize = 14;
    for number in 0..MORE {
        let name = format!("Kunde {number}");
        app.state.update(cx, |state, _| state.park_for_test());
        app.unlock(cx, &name, consultant());
        belongs_to(&name, Some(&format!("person-{number}")));
        app.state.update(cx, |state, cx| {
            let out = SyncStatus::Reconnect;
            state.set_status_for_test(SaveStatus::Idle, out);
            cx.notify();
        });
        cx.run_until_parked();
    }
    app.wait(cx, Duration::from_secs(1));
    app.click_on(cx, "fp-sync-line");
    let bounds = |cx: &mut TestAppContext, part: &'static str| {
        app.at(cx, part).unwrap_or_else(|| panic!("{part}"))
    };
    let head = bounds(cx, "fp-accounts-head");
    for (key, row) in [
        ("home", "fp-main-menu-row-0"),
        ("end", "fp-main-menu-row-15"),
        ("up", "fp-main-menu-row-14"),
        ("home", "fp-main-menu-row-0"),
    ] {
        app.keys(cx, key);
        let menu = bounds(cx, "fp-main-menu");
        let list = bounds(cx, "fp-main-menu-accounts");
        let foot = bounds(cx, "fp-accounts-foot");
        let row = bounds(cx, row);
        assert_eq!(bounds(cx, "fp-accounts-head"), head, "{key}");
        assert!(head.bottom() <= list.top() && list.bottom() <= foot.top());
        assert!(foot.bottom() <= menu.bottom() && menu.top() >= px(0.));
        assert!(row.top() >= list.top() - px(0.5), "{key}: {row:?} {list:?}");
        assert!(
            row.bottom() <= list.bottom() + px(0.5),
            "{key}: {row:?} {list:?}"
        );
    }
    app.keys(cx, "end enter");
    assert!(shown(cx).is_some_and(|(_, vault)| vault != path("Home")));
}
