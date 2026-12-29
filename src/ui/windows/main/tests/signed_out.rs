//! A vault whose sign-in has run out: the foot of the sidebar, the sign at the
//! vault, its menu and ⌘R all lead to the window that signs in again.

use super::menu::MenuKind;
use super::*;
use crate::app::registry::CommandId;
use crate::app::{SaveStatus, SyncStatus};
use crate::sync::config::{self, AccountId, SyncConfig};
use crate::sync::http::fake;
use crate::ui::ds::components::main_window::heard;
use crate::ui::vm::main::{EndSign, SidebarItem};
use crate::ui::windows::connect::{About, shown_for_test};
use crate::ui::windows::panel::tests::run_in_own_home;

pub(super) const OUT: SyncStatus = SyncStatus::Reconnect;

/// "Work" is shown and "Home" lies behind it. Both are signed out.
pub(super) fn both_signed_out(cx: &mut TestAppContext) -> App {
    let app = open(cx, consultant());
    app.state.update(cx, |state, _| {
        state.set_status_for_test(SaveStatus::Idle, OUT);
        state.park_for_test();
    });
    app.unlock(cx, "Home", consultant());
    app.state.update(cx, |state, cx| {
        state.set_status_for_test(SaveStatus::Idle, OUT);
        cx.notify();
    });
    app.wait(cx, Duration::from_millis(400));
    app
}

pub(super) fn shown(cx: &mut TestAppContext) -> Option<(About, PathBuf)> {
    cx.update(|cx| shown_for_test(cx))
}

/// Writes the settings of a vault that syncs with the account `account`.
/// `None`: nobody has noted its id yet.
pub(super) fn belongs_to(name: &str, account: Option<&str>) {
    let none = String::new();
    let mut settings = SyncConfig::new_icloud(path(name), "/there.kdbx".into(), none.clone(), none);
    settings.provider = config::SyncProvider::SharePoint;
    settings.account_id = account.and_then(AccountId::new);
    settings.account_email = format!("{}@example.invalid", account.unwrap_or("nobody"));
    config::save(&settings).expect("they are written");
}

fn signs(name: &str) -> Option<(About, PathBuf)> {
    Some((About::SignInAgain, path(name)))
}

fn closes(cx: &mut TestAppContext) {
    cx.update(crate::app::actions::close_main_window);
    cx.run_until_parked();
    assert_eq!(shown(cx), None);
}

/// The foot is about the vault that is shown, and so is ⌘R.
#[gpui::test]
fn the_foot_and_the_key_lead_to_the_window(cx: &mut TestAppContext) {
    let app = both_signed_out(cx);
    app.click_on(cx, "fp-sync-line");
    assert_eq!(shown(cx), signs("Home"));
    assert!(!app.menu_is_open(cx), "nobody has to choose");
    closes(cx);
    app.keys(cx, "cmd-r");
    assert_eq!(shown(cx), signs("Home"));
    assert!(app.is_open(cx), "nothing is locked for it");
}

/// Of several vaults the shown one leads to the others, and VoiceOver says both
/// that it is shown and where it leads. What needs somebody stands before that.
#[gpui::test]
fn the_shown_vault_says_what_it_needs_before_the_way_to_the_others(cx: &mut TestAppContext) {
    let app = both_signed_out(cx);
    let vaults = |cx: &mut TestAppContext| -> Vec<String> {
        let said = heard::again(&mut app.see(cx));
        let rows = said.iter().filter(|node| node.role == gpui::Role::TreeItem);
        let names = rows.map(|node| node.name.to_string());
        let is_vault = |name: &String| name.starts_with("Home") || name.starts_with("Work");
        names.filter(is_vault).collect()
    };
    let leads = "shows the list of vaults";
    let out = [
        format!("Home, shown, Sign-in needed, {leads}"),
        "Work, Sign-in needed".into(),
    ];
    assert_eq!(vaults(cx), out);
    let chevron = app.at(cx, "fp-place-chooses").expect("the way");
    app.state.update(cx, |state, cx| {
        state.set_status_for_test(SaveStatus::Idle, SyncStatus::Idle);
        cx.notify();
    });
    app.wait(cx, Duration::from_millis(500));
    let fine = format!("Home, shown, {leads}");
    assert_eq!(vaults(cx), [fine, "Work, Sign-in needed".into()]);
    assert_eq!(app.at(cx, "fp-place-chooses"), Some(chevron), "it stays");
}

/// A vault that is not shown has the sign as well, and VoiceOver reads it. The way
/// to sign in is the first thing in the menu that is about the sync.
#[gpui::test]
fn the_menu_of_a_signed_out_vault_has_the_way_to_sign_in(cx: &mut TestAppContext) {
    let app = both_signed_out(cx);
    let sign = |name: &str, cx: &mut TestAppContext| {
        app.with(cx, |view, _, _| {
            let rows = view.vm.sidebar().expect("places").rows.iter();
            let mut rows = rows.filter(|row| {
                matches!(&row.item, SidebarItem::Vault { path: own, .. } if *own == path(name))
            });
            let row = rows.next().expect("the vault");
            (row.end, row.accessible_name().to_string())
        })
    };
    // Only "Home" is on the screen.
    for (name, says, before) in [
        ("Home", "Home, shown, Sign-in needed", &[][..]),
        ("Work", "Work, Sign-in needed", &["Show"][..]),
    ] {
        assert_eq!(sign(name, cx), (Some(EndSign::SignIn), says.to_string()));
        let labels = app.with(cx, |view, _, _| {
            let commands = view.vm.commands_of(&Subject::Vault(path(name)));
            let labels = commands.iter().map(|command| command.label.to_string());
            labels.collect::<Vec<_>>()
        });
        let begins: Vec<&str> = labels.iter().map(|label| &**label).collect();
        assert!(begins.starts_with(before), "{name}");
        assert_eq!(begins[before.len()], "Sign in…", "{name}");
    }
    app.with(cx, |view, window, cx| {
        let at = point(px(40.), px(300.));
        view.open_row_menu(Subject::Vault(path("Work")), at, None, window, cx);
    });
    app.choose(cx, CommandId::VAULT_SIGN_IN);
    assert_eq!(
        shown(cx),
        signs("Work"),
        "also behind the one that is shown"
    );
    assert!(app.is_open(cx));

    // Whoever is signed in has no such row.
    app.state.update(cx, |state, cx| {
        state.set_status_for_test(SaveStatus::Idle, SyncStatus::Idle);
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(sign("Home", cx).0, None);
    app.with(cx, |view, _, _| {
        let commands = view.vm.commands_of(&Subject::Vault(path("Home")));
        let mut ids = commands.iter().map(|command| command.id);
        assert!(ids.all(|id| id != CommandId::VAULT_SIGN_IN));
    });
}

/// With vaults of two accounts the foot asks which one is meant.
#[gpui::test]
fn the_foot_asks_which_account_is_meant(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "the_foot_asks_which_account_is_meant") {
        return;
    }
    // Nobody answers there.
    let _microsoft = fake::serve(|_| (0, String::new()));
    let app = both_signed_out(cx);
    let of = |name: &str, account: &str| belongs_to(name, Some(account));
    // One sign-in is enough for both.
    of("Home", "nora");
    of("Work", "nora");
    app.click_on(cx, "fp-sync-line");
    assert_eq!(shown(cx), signs("Home"));
    closes(cx);

    of("Work", "office");
    app.click_on(cx, "fp-sync-line");
    assert_eq!(shown(cx), None);
    let rows = app.with(cx, |view, _, _| {
        let rows = view.menu_rows(MenuKind::Row).into_iter();
        rows.map(|row| row.label.to_string()).collect::<Vec<_>>()
    });
    assert_eq!(rows, ["nora@example.invalid", "office@example.invalid"]);
    // Over the foot, and wholly in the window.
    let menu = app.at(cx, "fp-main-menu").expect("the list");
    let foot = app.at(cx, "fp-sync-line").expect("the foot");
    assert_eq!(
        (menu.left(), menu.bottom()),
        (foot.left(), foot.top() - px(4.))
    );
    app.keys(cx, "escape");
    assert!(!app.menu_is_open(cx));
    app.click_on(cx, "fp-sync-line");
    app.keys(cx, "down down enter");
    assert_eq!(shown(cx), signs("Work"));
}
