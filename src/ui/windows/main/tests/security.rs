//! "Security" and "When someone leaves" in the window: what the keys and the
//! buttons do there, and which vault is shown.

use ::keepass::DatabaseKey;
use ::keepass::config::{DatabaseConfig, KdfConfig};
use gpui::{KeyboardClickEvent, Role, size};

use super::list::{Says, row_id};
use super::menu::MenuKind;
use super::sign_in::Button;
use super::*;
use crate::app::registry::CommandId;
use crate::keepass::KeePassRepository;
use crate::ui::ds::components::main_window::heard;
use crate::ui::vm::after_leave::StepAction as LeavingAction;
use crate::ui::vm::main::{Apart, ListItem, SidebarItem};

/// Long and not a word.
const STRONG: [&str; 2] = ["kGx7#pQ!v2Lm9Rt", "Wz4%tB8&nH1@yCe"];

pub(super) fn two_weak_ones() -> VaultDocument {
    vault(|root| {
        new("Garden").login("nora", "monkey12").add(root);
        new("Mail")
            .login("nora@example.org", "monkey13")
            .url("https://mail.example.org")
            .add(root);
        new("Bank").login("nora", STRONG[0]).add(root);
    })
}

pub(super) fn click() -> ClickEvent {
    ClickEvent::default()
}

impl App {
    /// Goes to the page as a press on its row in the sidebar does.
    pub(in crate::ui::windows::main) fn go_to_security(&self, cx: &mut TestAppContext) {
        self.with(cx, |view, window, cx| {
            view.open_row(&SidebarItem::Security, &click(), window, cx);
        });
        assert_eq!(self.apart(cx), Some(Apart::Security));
    }

    pub(in crate::ui::windows::main) fn apart(&self, cx: &mut TestAppContext) -> Option<Apart> {
        self.view.read_with(cx, |view, _| view.vm.apart())
    }

    /// The list: heads in brackets, a check mark as a plus.
    pub(super) fn lines(&self, cx: &mut TestAppContext) -> Vec<String> {
        self.view.read_with(cx, |view, _| {
            let list = view.vm.list().expect("a list");
            let line = |item: &ListItem| match item {
                ListItem::Head(name) => format!("[{name}]"),
                ListItem::Entry(row) => {
                    let done = row.apart.as_ref().is_some_and(|apart| apart.done);
                    format!("{}{}", row.title, if done { " +" } else { "" })
                }
                ListItem::Folder(row) => format!("{}/", row.name),
                ListItem::Difference(row) => format!("{}: {}", row.line.name, row.line.what),
                ListItem::End(end) => format!("> {}", end.words),
            };
            list.items.iter().map(line).collect()
        })
    }

    pub(super) fn title(&self, cx: &mut TestAppContext) -> Option<String> {
        self.view.read_with(cx, |view, _| {
            let page = view.vm.page()?.entry()?;
            Some(page.title.to_string())
        })
    }

    pub(in crate::ui::windows::main) fn headline(&self, cx: &mut TestAppContext) -> Option<String> {
        self.view
            .read_with(cx, |view, _| Some(view.vm.advice()?.headline.to_string()))
    }

    /// Another vault is unlocked and shown. The first one stays open.
    pub(super) fn unlock_as_well(
        &self,
        cx: &mut TestAppContext,
        name: &str,
        document: VaultDocument,
    ) {
        self.state
            .update(cx, |state, cx| state.request_password(path(name), cx));
        cx.run_until_parked();
        self.unlock(cx, name, document);
        self.lock_screen_is_gone(cx);
    }

    pub(super) fn vault_name(&self, cx: &mut TestAppContext) -> String {
        self.view
            .read_with(cx, |view, _| view.vault_name().to_string())
    }
}

#[gpui::test]
fn the_overview_begins_and_return_goes_through_the_list(cx: &mut TestAppContext) {
    let app = open(cx, two_weak_ones());
    app.pick(cx, "Bank");
    app.go_to_security(cx);
    assert_eq!(app.lines(cx), ["[Easy to guess]", "Garden", "Mail"]);
    assert_eq!(
        app.shown(cx),
        None,
        "the overview, and not the entry before"
    );
    assert!(app.at(cx, "fp-page-head").is_some());
    assert!(app.at(cx, "fp-side-note").is_some(), "to its end");

    app.keys(cx, "enter");
    assert_eq!(app.title(cx).as_deref(), Some("Garden"));
    assert!(app.at(cx, "fp-advice").is_some(), "with its notice");
    assert_eq!(app.headline(cx).as_deref(), Some("Easy to guess"));
    app.wait(cx, Duration::from_secs(2));
    app.keys(cx, "enter");
    assert_eq!(app.edited(cx), app.shown(cx));
    assert!(app.edited(cx).is_some());
}

/// The entry stays with a check mark, and the next one is a key away.
/// Ferris is on the page while there is nothing to do, and has no part in
/// anything it lists.
#[gpui::test]
fn ferris_is_there_when_there_is_nothing_to_do(cx: &mut TestAppContext) {
    let well = vault(|root| {
        new("Bank").login("nora", STRONG[0]).add(root);
    });
    let app = open(cx, well);
    app.go_to_security(cx);
    assert_eq!(app.lines(cx).len(), 0);
    let him = app.at(cx, "fp-ferris").expect("he");
    let head = app.at(cx, "fp-page-head").expect("the head");
    assert!(him.right() < head.left(), "beside the words");
    assert!(
        (him.bottom() - head.bottom()).abs() <= px(1.),
        "on the line"
    );

    app.state.update(cx, |state, cx| {
        state.remember_for_test("/tmp/Archive.kdbx");
        cx.notify();
    });
    cx.run_until_parked();
    let locked = app.at(cx, "fp-line-verbs").is_some();
    assert!(locked && app.at(cx, "fp-ferris").is_none(), "not all of it");
}

#[gpui::test]
fn after_a_new_password_it_goes_on(cx: &mut TestAppContext) {
    let app = open(cx, two_weak_ones());
    app.go_to_security(cx);
    let garden = app.pick(cx, "Garden");
    app.view
        .update(cx, |view, cx| view.password_saved(garden.as_str(), cx));
    app.edit(cx, &garden, |draft| {
        draft.password = zeroize::Zeroizing::new(STRONG[1].into());
    });
    // These vaults have no file, so the first save fails.
    assert_eq!(app.lines(cx), ["[Easy to guess]", "Garden", "Mail"]);
    app.wait(cx, Duration::from_secs(2));
    app.keys(cx, "enter");
    assert_eq!(
        app.shown(cx),
        Some(garden.clone()),
        "there is no way on yet"
    );
    app.state.update(cx, |state, cx| {
        let vault = garden.in_vault().expect("open").vault;
        state.save_for_test(vault);
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(app.lines(cx), ["[Easy to guess]", "Garden +", "Mail"]);
    assert_eq!(app.shown(cx), Some(garden));
    app.wait(cx, Duration::from_secs(2));
    app.keys(cx, "enter");
    assert_eq!(app.title(cx).as_deref(), Some("Mail"));
    assert_eq!(app.overlay(cx), Overlay::None);
}

/// Return means the large button of the page, which is never "Sign in" here.
/// The button of the step signs in, and asks before a production system.
#[gpui::test]
fn return_signs_in_to_nothing_and_the_button_of_the_step_does(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let one_is_copper = |cx: &mut TestAppContext| {
        app.see(cx).update(|window, cx| {
            let copper = cx.ds().colors.button_primary_bg.hsla;
            let quads = window.painted_quads();
            quads.iter().any(|quad| quad.background == copper.into())
        })
    };
    app.go_to_security(cx);
    for title in ["NHQ 100", "NHP 100", "Ticket portal"] {
        app.pick(cx, title);
        app.wait(cx, Duration::from_secs(2));
        app.keys(cx, "enter");
        assert!(launches().is_empty(), "{title}");
        assert_eq!(app.edited(cx), app.shown(cx), "{title}");
        app.keys(cx, "escape");
        assert_eq!(app.edited(cx), None, "{title}");
    }

    app.pick(cx, "NHQ 100");
    app.wait(cx, Duration::from_secs(2));
    app.click_on(cx, "fp-quiet-verb");
    assert_eq!(launches().len(), 1);

    app.pick(cx, "NHP 100");
    app.wait(cx, Duration::from_secs(2));
    assert!(one_is_copper(cx), "the button Return means");
    app.click_on(cx, "fp-quiet-verb");
    assert!(app.asks(cx), "it is a production system");
    assert!(!one_is_copper(cx), "Return means none of them now");
    app.wait(cx, Duration::from_secs(2));
    app.keys(cx, "enter");
    assert_eq!(launches().len(), 1, "Return is no answer here");
    assert!(app.asks(cx), "and takes no question away");
    assert_eq!(app.overlay(cx), Overlay::None);
    app.keys(cx, "escape");
    assert!(!app.asks(cx));
    assert_eq!(app.title(cx).as_deref(), Some("NHP 100"));

    // A key on the large button is a press on it, and not Return in the list.
    let quality = app.pick(cx, "NHQ 100");
    app.wait(cx, Duration::from_secs(2));
    let pressed = ClickEvent::Keyboard(KeyboardClickEvent {
        bounds: Bounds::new(point(px(0.), px(0.)), size(px(80.), px(30.))),
        ..KeyboardClickEvent::default()
    });
    app.with(cx, |view, window, cx| {
        assert!(view.began(&pressed, cx).by_key);
        view.pressed_with(&pressed, &quality, Button::Main, window, cx);
    });
    assert_eq!(launches().len(), 2);
}

/// The vault changed and nothing is drawn yet: the button on the screen is
/// about an entry that is gone.
#[gpui::test]
fn return_means_what_was_on_the_screen(cx: &mut TestAppContext) {
    let app = open(cx, two_weak_ones());
    app.go_to_security(cx);
    let garden = app.pick(cx, "Garden");
    app.wait(cx, Duration::from_secs(2));
    app.with(cx, |view, window, cx| {
        view.state.update(cx, |state, _| {
            let deleted = state.document_for_test().delete_entry(garden.as_str());
            deleted.expect("deleted");
        });
        view.press_return_apart(window, cx);
    });
    assert_eq!(app.shown(cx), None, "the overview, and no neighbor");
    assert_eq!(app.lines(cx), ["[Easy to guess]", "Mail"]);
}

/// The button of the next page comes up under the mouse. The second half of a
/// double click does not mean that one.
#[gpui::test]
fn a_double_click_goes_one_step(cx: &mut TestAppContext) {
    let app = open(cx, two_weak_ones());
    app.go_to_security(cx);
    app.wait(cx, Duration::from_secs(2));
    app.click_on(cx, "fp-main-action");
    assert_eq!(app.title(cx).as_deref(), Some("Garden"));
    app.wait(cx, Duration::from_millis(150));
    app.click_on(cx, "fp-main-action");
    assert_eq!(app.edited(cx), None);
    app.wait(cx, Duration::from_secs(2));
    app.click_on(cx, "fp-main-action");
    assert!(app.edited(cx).is_some());
}

#[gpui::test]
fn escape_takes_one_step_back_at_a_time(cx: &mut TestAppContext) {
    let app = open(cx, two_weak_ones());
    app.go_to_security(cx);
    app.pick(cx, "Mail");
    app.keys(cx, "escape");
    assert_eq!(
        (app.shown(cx), app.apart(cx)),
        (None, Some(Apart::Security))
    );
    app.keys(cx, "escape");
    assert_eq!(app.apart(cx), None, "to the place it was opened from");

    app.go_to_security(cx);
    app.pick(cx, "Mail");
    app.keys(cx, "cmd-f b a n k");
    assert_eq!(app.apart(cx), None, "a search goes through the vault");
    assert_eq!(app.lines(cx), ["Bank"]);
    app.keys(cx, "escape");
    assert_eq!(app.apart(cx), Some(Apart::Security));
    assert_eq!(app.title(cx).as_deref(), Some("Mail"), "as it was before");
}

/// The menu of the entry hides its notice, and the end of the list shows it
/// again.
#[gpui::test]
fn a_notice_is_hidden_from_the_menu(cx: &mut TestAppContext) {
    let app = open(cx, two_weak_ones());
    app.pick(cx, "Garden");
    // Whether each of the two menus has the command, and a check mark at it.
    let offers = |cx: &mut TestAppContext| {
        [MenuKind::Entry, MenuKind::Row].map(|kind| {
            app.open_menu(cx, kind);
            let hides = menu::Runs::Command(CommandId::ENTRY_HIDE_NOTICE);
            let rows = app.with(cx, |view, _, _| view.menu_rows(kind));
            app.keys(cx, "escape");
            rows.iter()
                .find(|row| row.runs == hides)
                .map(|row| row.chosen)
        })
    };
    assert_eq!(offers(cx), [None; 2], "it is about this page");
    app.go_to_security(cx);
    app.pick(cx, "Garden");
    assert_eq!(offers(cx), [Some(Some(false)); 2]);
    app.open_menu(cx, MenuKind::Entry);
    let wide = app.at(cx, "fp-main-menu").expect("the menu").size.width;
    app.choose(cx, CommandId::ENTRY_HIDE_NOTICE);
    assert_eq!(app.lines(cx), ["[Easy to guess]", "Mail", "> 1 hidden"]);
    assert_eq!(app.shown(cx), None, "it goes back to the overview");
    app.click_on(cx, "fp-list-end");
    assert!(app.lines(cx).contains(&"Garden".to_string()));

    app.pick(cx, "Garden");
    assert_eq!(offers(cx), [Some(Some(true)); 2]);
    app.open_menu(cx, MenuKind::Row);
    let marked = app.at(cx, "fp-main-menu").expect("the menu").size.width;
    assert_eq!(marked, wide + px(menu::MARKED), "the words keep their room");
    app.choose(cx, CommandId::ENTRY_HIDE_NOTICE);
    assert_eq!(app.lines(cx), ["[Easy to guess]", "Garden", "Mail"]);
}

/// A sync took the check mark away at "Hide notice". The press that was to
/// bring the notice back does not hide it.
#[gpui::test]
fn a_mark_that_went_is_not_pressed(cx: &mut TestAppContext) {
    let app = open(cx, two_weak_ones());
    app.go_to_security(cx);
    let garden = app.pick(cx, "Garden").in_vault().expect("open");
    app.open_menu(cx, MenuKind::Entry);
    app.choose(cx, CommandId::ENTRY_HIDE_NOTICE);
    app.click_on(cx, "fp-list-end");
    app.pick(cx, "Garden");
    app.open_menu(cx, MenuKind::Row);
    app.wait(cx, Duration::from_secs(1));
    app.state.update(cx, |state, cx| {
        state.hide_notice(&garden, false, cx).expect("a sync");
    });
    cx.run_until_parked();
    assert!(app.menu_is_open(cx));
    app.with(cx, |view, window, cx| {
        let hides = menu::Runs::Command(CommandId::ENTRY_HIDE_NOTICE);
        let rows = view.menu_rows(MenuKind::Row);
        let at = rows.iter().position(|row| row.runs == hides);
        let now = cx.background_executor().now();
        view.run_menu_row(MenuKind::Row, at.expect("its row"), now, window, cx);
    });
    assert_eq!(app.lines(cx), ["[Easy to guess]", "Garden", "Mail"]);
}

/// Return changes the password here, so the menu names no key for "Sign in".
/// The command itself works, and asks before a production system.
#[gpui::test]
fn the_menu_names_no_key_that_does_something_else(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let key_of_sign_in = |cx: &mut TestAppContext| {
        app.view.read_with(cx, |view, _| {
            let rows = view.vm.commands_of(&Subject::Shown).into_iter();
            rows.filter(|row| row.id == CommandId::ENTRY_PRIMARY)
                .map(|row| row.keys)
                .collect::<Vec<_>>()
        })
    };
    app.pick(cx, "NHP 100");
    assert_eq!(key_of_sign_in(cx), [Some("enter")]);
    app.go_to_security(cx);
    app.pick(cx, "NHP 100");
    assert_eq!(key_of_sign_in(cx), [None]);
    app.wait(cx, Duration::from_secs(2));
    app.open_menu(cx, MenuKind::Row);
    app.choose(cx, CommandId::ENTRY_PRIMARY);
    assert!(app.asks(cx) && launches().is_empty());
}

/// A menu is about the entry on the page. That of another vault is not there
/// when the button goes down on its row, so it is shown and no menu opens.
#[gpui::test]
fn a_right_click_opens_no_menu_of_another_entry(cx: &mut TestAppContext) {
    let app = open(cx, two_weak_ones());
    let mail = app.id(cx, "Mail");
    app.unlock_as_well(
        cx,
        "Second",
        vault(|root| {
            new("Radio").login("nora", "monkey14").add(root);
        }),
    );
    app.go_to_security(cx);
    let radio = app.pick(cx, "Radio");
    let row = app.row_of(cx, &mail);
    let opens = app.with(cx, |view, window, cx| {
        view.menu_of_entry(&mail, point(px(20.), px(20.)), window, cx);
        view.row_menu.is_some()
    });
    assert!(!opens, "not for a moment, about the wrong one");
    app.with(cx, |view, window, cx| view.pick(&radio, window, cx));
    app.right_click(cx, row);
    assert_eq!(app.shown(cx).as_ref(), Some(&mail));
    assert_eq!(app.vault_name(cx), "Work");
    assert!(!app.row_menu_is_open(cx));
    app.right_click(cx, row);
    assert!(app.row_menu_is_open(cx), "now it is about this one");
}

/// A copy of a vault has the same ids. Its rows are others all the same.
#[gpui::test]
fn an_entry_and_its_twin_are_two_rows(cx: &mut TestAppContext) {
    let document = two_weak_ones();
    let copy = {
        let database = document.database().clone();
        let snapshot = snapshot_from_database(&database);
        VaultDocument::new(database, snapshot, "pw".to_string(), None)
    };
    let app = open(cx, document);
    app.unlock_as_well(cx, "Copy", copy);
    app.go_to_security(cx);
    let twins = app.view.read_with(cx, |view, _| {
        let rows = view.vm.list().expect("a list").rows();
        let rows = rows.filter(|row| row.title == "Garden");
        rows.map(|row| row.key.clone()).collect::<Vec<_>>()
    });
    let [one, other] = &twins[..] else {
        panic!("two rows");
    };
    assert_eq!(one.as_str(), other.as_str());
    assert_ne!(row_id("main-row", one), row_id("main-row", other));
    for twin in &twins {
        let row = app.row_of(cx, twin);
        app.click(cx, row);
        assert_eq!(app.shown(cx).as_ref(), Some(twin));
        // The folders in the sidebar are those of the vault that is shown.
        let carried = app
            .view
            .read_with(cx, |view, _| [one, other].map(|key| view.can_carry(key)));
        assert_eq!(carried, [one, other].map(|key| key == twin));
    }
}

/// The overview has a row for a save that failed, with the way to the sheet.
/// Neither the head of the list nor the foot of the sidebar says it again. On
/// the page of an entry the line every page has says it, also when what is
/// missing in the file is its new password.
#[gpui::test]
fn a_failed_save_is_said_once(cx: &mut TestAppContext) {
    let app = open(cx, two_weak_ones());
    app.go_to_security(cx);
    let bank = app.id(cx, "Bank");
    // The folder of the vault does not exist.
    app.edit(cx, &bank, |draft| draft.username = "nora2".into());
    let elsewhere = |cx: &mut TestAppContext| {
        let head = app.with(cx, |view, _, cx| {
            matches!(view.says(cx), Some(Says::NotSaved(_)))
        });
        head || app.at(cx, "fp-sync-line").is_some()
    };
    assert_eq!(app.shown(cx), None);
    assert!(!elsewhere(cx));
    app.click_on(cx, "fp-line-verbs");
    assert_eq!(app.overlay(cx), Overlay::NotSaved);
    app.close_dialog(cx);

    let garden = app.pick(cx, "Garden");
    assert!(app.at(cx, "fp-notice").is_some());
    assert!(
        app.at(cx, "fp-advice").is_some(),
        "the password is still bad"
    );
    app.view
        .update(cx, |view, cx| view.password_saved(garden.as_str(), cx));
    app.edit(cx, &garden, |draft| {
        draft.password = zeroize::Zeroizing::new(STRONG[1].into());
    });
    assert!(app.at(cx, "fp-notice").is_some());
    assert!(app.at(cx, "fp-advice").is_none(), "it would say the same");
    assert!(
        app.at(cx, "fp-main-action").is_none(),
        "and nothing signs in"
    );
    assert!(!elsewhere(cx));
}

/// The list goes through all open vaults and the window shows one. To see an
/// entry of another one is to see that vault.
#[gpui::test]
fn an_entry_of_another_vault_brings_that_vault(cx: &mut TestAppContext) {
    let app = open(cx, two_weak_ones());
    let mail = app.id(cx, "Mail");
    app.unlock_as_well(
        cx,
        "Second",
        vault(|root| {
            new("Radio").login("nora", "monkey14").add(root);
        }),
    );
    app.go_to_security(cx);
    let lines = app.lines(cx);
    assert_eq!(lines, ["[Easy to guess]", "Garden", "Mail", "Radio"]);
    app.with(cx, |view, window, cx| view.pick(&mail, window, cx));
    assert_eq!(app.vault_name(cx), "Work");
    assert_eq!(app.apart(cx), Some(Apart::Security));
    assert_eq!(app.shown(cx), Some(mail));
    assert_eq!(app.lines(cx), lines);
    // The arrow keys go on in the same list, into the other vault.
    app.keys(cx, "down");
    assert_eq!(app.vault_name(cx), "Second");
    assert_eq!(app.title(cx).as_deref(), Some("Radio"));
    app.keys(cx, "up up");
    assert_eq!(app.title(cx).as_deref(), Some("Garden"));
    // Somebody chose it, so there is nothing to wait for.
    app.keys(cx, "down down enter");
    assert_eq!(app.vault_name(cx), "Second");
    let radio = app.edited(cx).expect("the form");
    assert_eq!(app.shown(cx), Some(radio));
    app.keys(cx, "escape");
    app.keys(cx, "up up");
    assert_eq!(app.vault_name(cx), "Work");

    // Another vault for its own sake is not a visit to this page, also when
    // somebody was about to unlock a third one from it.
    app.with(cx, |view, window, cx| {
        view.vm.unlocks_a_vault();
        let rows = view.vm.sidebar().expect("a sidebar").rows.clone();
        let other = rows.iter().find(|row| {
            matches!(&row.item, SidebarItem::Vault { path, .. } if path.ends_with("Second.kdbx"))
        });
        let other = other.expect("the other vault").item.clone();
        view.open_row(&other, &click(), window, cx);
    });
    assert_eq!(app.vault_name(cx), "Second");
    assert_eq!(app.apart(cx), None);

    // The menu of a vault is the same as a press on its row.
    app.go_to_security(cx);
    app.with(cx, |view, window, cx| {
        view.vm.unlocks_a_vault();
        let work = Subject::Vault(path("Work"));
        view.open_row_menu(work, point(px(20.), px(20.)), None, window, cx);
    });
    app.choose(cx, CommandId::VAULT_SHOW);
    assert_eq!(app.vault_name(cx), "Work");
    assert_eq!(app.apart(cx), None);
}

/// Its row stays under the pointer: the list is the same one.
#[gpui::test]
fn an_entry_of_another_vault_leaves_the_list_where_it_is(cx: &mut TestAppContext) {
    let weak = |first: usize| {
        vault(|root| {
            for at in (first..80).step_by(2) {
                let password = format!("monkey{at}");
                new(&format!("Entry {at:02}"))
                    .login("nora", &password)
                    .add(root);
            }
        })
    };
    let app = open(cx, weak(0));
    let entry = app.id(cx, "Entry 40");
    app.unlock_as_well(cx, "Second", weak(1));
    app.go_to_security(cx);
    let list = app.at(cx, "fp-entry-list").expect("the list");
    let away = app.row_of(cx, &entry).y - list.center().y;
    app.see(cx).simulate_event(ScrollEvent {
        position: list.center(),
        delta: ScrollDelta::Pixels(point(px(0.), -away)),
        ..ScrollEvent::default()
    });
    cx.run_until_parked();
    let row = app.row_of(cx, &entry);
    assert!((row.y - list.center().y).abs() < px(1.), "{row:?}");
    app.click(cx, row);
    assert_eq!(app.shown(cx).as_ref(), Some(&entry));
    assert_eq!(app.vault_name(cx), "Work");
    assert_eq!(app.row_of(cx, &entry), row);
}

/// The way from "Security" to a place where the entry is as well ends the
/// question about it, as the way between two places does.
#[gpui::test]
fn a_question_does_not_follow_to_another_list(cx: &mut TestAppContext) {
    let mut database = two_weak_ones().database().clone();
    database.meta.recyclebin_enabled = Some(false);
    let snapshot = snapshot_from_database(&database);
    let app = open(
        cx,
        VaultDocument::new(database, snapshot, "pw".to_string(), None),
    );
    app.go_to_security(cx);
    let garden = app.pick(cx, "Garden");
    app.wait(cx, Duration::from_secs(2));
    app.keys(cx, "cmd-backspace");
    assert!(
        app.view
            .read_with(cx, |view, _| view.asks_to_delete(&garden))
    );
    app.with(cx, |view, window, cx| {
        view.go_to(Place::AllItems, window, cx);
    });
    assert_eq!(app.shown(cx).as_ref(), Some(&garden), "it is in there too");
    assert!(app.view.read_with(cx, |view, _| view.deleting.is_none()));
}

/// The settings can remove the vault that is looked through here, and leave
/// another one unlocked.
#[gpui::test]
fn a_removed_vault_takes_its_page_along(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            new("Harbor").add(root);
        }),
    );
    app.unlock_as_well(cx, "Second", two_weak_ones());
    app.go_to_security(cx);
    let says = |cx: &mut TestAppContext, words: &str| {
        let said = heard::again(&mut app.see(cx));
        let mut texts = said.iter().flat_map(heard::Heard::texts);
        texts.any(|text| text.contains(words))
    };
    assert!(says(cx, "Garden"));
    app.state.update(cx, |state, cx| {
        state.remove_vault(&path("Second"), cx).expect("it goes");
    });
    cx.run_until_parked();
    assert_eq!(app.apart(cx), None);
    assert!(!says(cx, "Garden") && !says(cx, "Second"));
}

#[gpui::test]
fn nothing_of_the_page_stays_after_a_lock(cx: &mut TestAppContext) {
    let app = open(cx, two_weak_ones());
    app.go_to_security(cx);
    app.pick(cx, "Garden");
    app.lock(cx);
    app.view.read_with(cx, |view, _| {
        assert!(view.vm.security().is_none());
        assert!(view.vm.advice().is_none());
        assert_eq!(view.vm.apart(), None);
    });
    app.unlock(cx, "Work", two_weak_ones());
    assert_eq!(app.apart(cx), None, "it begins like every time");
}

/// The page goes only to a vault other people read, and the day is chosen
/// with the keyboard alone.
#[gpui::test]
fn the_last_day_comes_from_the_calendar(cx: &mut TestAppContext) {
    AppState::share_for_test(&path("Shared"));
    let app = open_locked(cx);
    app.unlock(cx, "Shared", two_weak_ones());
    app.go_to_security(cx);
    let lines = app.lines(cx);
    assert_eq!(
        lines.last().map(String::as_str),
        Some("> When someone leaves")
    );
    app.click_on(cx, "fp-list-end");
    assert!(matches!(app.apart(cx), Some(Apart::Leaving(_))));
    assert_eq!(app.shown(cx), None);
    let day = |cx: &mut TestAppContext| {
        app.view.read_with(cx, |view, _| {
            view.vm.leaving().expect("the page").day.chosen
        })
    };
    assert_eq!(day(cx), None);

    app.click_on(cx, "fp-day-field");
    assert!(app.at(cx, "fp-calendar").is_some());
    app.keys(cx, "left enter");
    let yesterday = chrono::Local::now().date_naive().pred_opt();
    assert_eq!(day(cx), yesterday, "the arrows were the calendar's");
    assert!(app.at(cx, "fp-calendar").is_none());

    // It closes with the page and does not come up with the next visit.
    app.click_on(cx, "fp-day-field");
    app.with(cx, |view, window, cx| view.go_back(window, cx));
    assert_eq!(app.apart(cx), Some(Apart::Security));
    app.click_on(cx, "fp-list-end");
    assert!(app.at(cx, "fp-calendar").is_none());
    app.keys(cx, "escape");
    assert_eq!(app.apart(cx), Some(Apart::Security));
    app.keys(cx, "down");
    assert!(app.shown(cx).is_some(), "the list has the keyboard");

    // Nor is it open behind the lock screen.
    app.keys(cx, "escape");
    app.click_on(cx, "fp-list-end");
    app.click_on(cx, "fp-day-field");
    assert!(app.at(cx, "fp-calendar").is_some());
    app.lock(cx);
    let is_open = |view: &MainView, cx: &gpui::App| view.security.day.read(cx).is_open();
    assert!(!app.view.read_with(cx, is_open));
}

/// The step about the password of the vault leads to where it is changed: the
/// settings, on the page of this vault. Once the file has the new one, the
/// step is done, and there is nothing left to press.
#[gpui::test]
fn the_team_password_is_changed_in_the_settings(cx: &mut TestAppContext) {
    const NEW: &str = "harbour quilt seven lantern";
    let folder = tempfile::tempdir().expect("a folder");
    let file = folder.path().join("Harbor.kdbx");
    let mut database = Database::with_config(DatabaseConfig {
        kdf_config: KdfConfig::Aes { rounds: 1_000 },
        ..Default::default()
    });
    new("Garden")
        .login("nora", STRONG[0])
        .add(&mut database.root_mut());
    let mut bytes = Vec::new();
    let key = DatabaseKey::new().with_password("pw");
    database.save(&mut bytes, key).expect("the bytes");
    std::fs::write(&file, bytes).expect("the file");
    AppState::share_for_test(&file);
    let app = open_locked(cx);
    let document = KeePassRepository::open_with_password(&file, "pw").expect("it opens");
    app.state.update(cx, |state, cx| {
        state.open_for_test(file.clone(), document);
        cx.notify();
    });
    cx.run_until_parked();
    app.go_to_security(cx);
    app.click_on(cx, "fp-list-end");
    let vault = match app.apart(cx) {
        Some(Apart::Leaving(vault)) => vault,
        other => panic!("another page: {other:?}"),
    };
    let yesterday = chrono::Local::now().date_naive().pred_opt();
    app.state.update(cx, |state, cx| {
        let kept = state.set_last_day(vault, yesterday, cx);
        kept.expect("kept");
    });
    cx.run_until_parked();
    let step = |cx: &mut TestAppContext| {
        let step = |view: &MainView, _: &gpui::App| {
            let step = &view.vm.leaving().expect("the page").steps[1];
            (step.done, step.verb.is_some())
        };
        app.view.read_with(cx, step)
    };
    assert_eq!(step(cx), (false, true));

    app.click_on(cx, "fp-quiet-verb");
    let mut windows = cx.windows();
    windows.retain(|window| *window != app.window);
    assert_eq!(windows.len(), 1, "the settings");
    let said = heard::again(&mut VisualTestContext::from_window(windows[0], cx));
    let title = said.iter().find(|node| node.role == Role::Heading);
    assert_eq!(title.expect("a title").name, "Harbor");

    app.state.update(cx, |state, cx| {
        let judge = |_: &str, _: &[&str]| Ok::<(), ()>(());
        let begun =
            state.change_master_password(&file, "pw", NEW.to_string().into(), &[], judge, cx);
        assert_eq!(begun, Ok(()));
    });
    cx.run_until_parked();
    assert!(KeePassRepository::open_with_password(&file, NEW).is_ok());
    assert_eq!(step(cx), (true, false));
    let said = heard::again(&mut app.see(cx));
    let change = tr!("after_leave.step.team_password.change");
    assert!(said.iter().all(|node| node.name != change), "{said:?}");

    // Nothing opens for a vault that was locked under the pointer.
    windows[0]
        .update(cx, |_, window, _| window.remove_window())
        .expect("the settings");
    app.lock(cx);
    app.with(cx, |view, _, cx| {
        view.run_leaving_step(vault, LeavingAction::ChangeTeamPassword, cx);
    });
    assert_eq!(cx.windows(), [app.window]);
}

/// The page has no folder, also when one was open before it.
#[gpui::test]
fn a_new_entry_from_the_page_goes_to_no_folder(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.with(cx, |view, window, cx| {
        let folder = view.vm.sidebar().and_then(|sidebar| {
            let mut rows = sidebar.rows.iter();
            rows.find_map(|row| match &row.item {
                SidebarItem::Place(place @ Place::Group(_)) => Some(place.clone()),
                _ => None,
            })
        });
        view.go_to(folder.expect("a folder"), window, cx);
        let (_, folder) = view.of_a_new_entry(window, cx).expect("one begins");
        assert!(folder.is_some());
    });
    app.go_to_security(cx);
    let begins = app.with(cx, |view, window, cx| view.of_a_new_entry(window, cx));
    assert_eq!(begins.expect("one begins").1, None);
}
