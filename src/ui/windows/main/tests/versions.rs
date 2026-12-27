//! The earlier versions of an entry: the way there and back, that nothing
//! there is taken for the entry of today, and that a version comes back only
//! when somebody has read which one it is.

use std::collections::{BTreeSet, HashSet};

use gpui::{ElementId, MouseClickEvent, MouseDownEvent};

use super::super::versions::line_id;
use super::edit::tests::Saved;
use super::unseen::Dice;
use super::*;
use crate::app::actions::{DuplicateEntry, EditEntry, MainPrimary, MoveEntryToGroup, OpenWhatsNew};
use crate::app::services::settings::change_in_memory;
use crate::keepass::{BroughtBack, append_version};
use crate::ui::ds::components::main_window::heard;
use crate::ui::vm::main::{Place, Shows, WayBack};

/// The passwords the entry has had, the first one first.
const PASSWORDS: [&str; 4] = ["pw-first", "pw-second", "pw-third", "pw-today"];

const A_MOMENT: Duration = Duration::from_millis(500);

/// An entry that has had four passwords. It has no other secret.
pub(super) fn with_versions() -> VaultDocument {
    let mut document = vault(|root| {
        folder(root, "Shops", |shops| {
            new("Bookshop")
                .login("nora", PASSWORDS[0])
                .url("https://shop.example")
                .add(shops);
        });
        new("Alone").login("somebody", "pw-alone").add(root);
    });
    document.synced_for_test(|database| {
        change_entry(database, "Bookshop", |mut entry| {
            for password in &PASSWORDS[1..] {
                append_version(&mut entry);
                entry.set_protected(fields::PASSWORD, *password);
            }
        });
    });
    document
}

fn keeps_no_versions(database: &mut Database) {
    database.meta.history_max_items = Some(0);
}

fn keeps_many_versions(database: &mut Database) {
    change_entry(database, "Bookshop", |mut entry| {
        let mut history = ::keepass::db::History::default();
        let mut was = (*entry).clone();
        was.history = None;
        for at in 0..5_000 {
            was.set_protected(fields::PASSWORD, format!("pw-{at}"));
            history.add_entry(was.clone());
        }
        entry.history = Some(history);
    });
}

fn by_key() -> ClickEvent {
    ClickEvent::Keyboard(gpui::KeyboardClickEvent::default())
}

/// The button of the mouse goes down now, the `count`th time in a row, and
/// this is the click it makes.
fn by_mouse(view: &mut MainView, count: usize, cx: &gpui::App) -> ClickEvent {
    let down = MouseDownEvent {
        click_count: count,
        ..MouseDownEvent::default()
    };
    let now = cx.background_executor().now();
    view.presses.mouse_down(&down, now, None);
    ClickEvent::Mouse(MouseClickEvent::default())
}

fn new_password(database: &mut Database) {
    change_entry(database, "Bookshop", |mut entry| {
        append_version(&mut entry);
        entry.set_protected(fields::PASSWORD, "pw-of-another-mac");
    });
}

impl App {
    /// `None` on the page of the entry, `Some(None)` on the list.
    fn on_versions(&self, cx: &mut TestAppContext) -> Option<Option<usize>> {
        let shown = self.view.read_with(cx, |view, _| view.vm.shown_versions());
        shown.map(|(open, _)| open)
    }

    fn list_len(&self, cx: &mut TestAppContext) -> usize {
        self.view
            .read_with(cx, |view, _| match &view.vm.versions()?.shows {
                Shows::List(list) => Some(list.rows.len()),
                Shows::One(_) => None,
            })
            .expect("the list")
    }

    fn password_of_today(&self, cx: &mut TestAppContext, key: &EntryKey) -> Option<String> {
        self.state.read_with(cx, |state, _| {
            let password = state.password_for_entry(key.as_str())?;
            Some(password.to_string())
        })
    }

    /// The entry with its list open, by the mouse.
    fn open_the_list(&self, cx: &mut TestAppContext) -> EntryKey {
        let key = self.pick(cx, "Bookshop");
        self.wait(cx, A_MOMENT);
        self.click_on(cx, "fp-quiet-verb");
        assert_eq!(self.on_versions(cx), Some(None), "the list");
        self.wait(cx, A_MOMENT);
        key
    }

    /// And the version in the row `at`.
    pub(super) fn open_a_version(&self, cx: &mut TestAppContext, at: usize) -> EntryKey {
        let key = self.open_the_list(cx);
        let row = ["fp-version-0", "fp-version-1", "fp-version-2"][at];
        self.click_on(cx, row);
        assert_eq!(self.on_versions(cx), Some(Some(at)));
        self.wait(cx, A_MOMENT);
        key
    }

    fn old_password_on_screen(&self, cx: &mut TestAppContext) -> Option<String> {
        self.view.read_with(cx, |view, cx| {
            let value = view.revealed_in_version(&FieldId::Password, cx)?;
            Some(value.to_string())
        })
    }

    fn old_eye(&self, cx: &mut TestAppContext) {
        self.with(cx, |view, window, cx| {
            view.toggle_in_version(&ClickEvent::default(), FieldId::Password, window, cx);
        });
    }
}

// ------------------------------------------------- the way there and back --

#[gpui::test]
fn the_mouse_goes_to_a_version_and_back(cx: &mut TestAppContext) {
    let app = open(cx, with_versions());
    let key = app.open_the_list(cx);
    assert_eq!(app.list_len(cx), 3);
    app.click_on(cx, "fp-version-1");
    assert_eq!(app.on_versions(cx), Some(Some(1)));
    assert!(app.list_has_the_keyboard(cx), "as after every click");
    app.keys(cx, "escape");
    assert_eq!(app.on_versions(cx), Some(None), "one step back");
    app.keys(cx, "escape");
    assert_eq!(app.on_versions(cx), None, "and the entry");
    assert_eq!(app.shown(cx), Some(key));
}

/// The keyboard goes along: to the row, to "Back", to the same row, and to
/// the word it came from, with the page where it was.
#[gpui::test]
fn the_keyboard_goes_along(cx: &mut TestAppContext) {
    let app = open(cx, with_versions());
    app.pick(cx, "Bookshop");
    app.keys(cx, "tab");
    let focus = |view: &MainView, cx: &gpui::App| view.page_pane.read(cx).versions.way_in.clone();
    app.with(cx, |view, window, cx| {
        let way_in = focus(view, cx);
        window.focus(&way_in, cx);
    });
    app.tap(cx, "enter");
    assert_eq!(app.on_versions(cx), Some(None));
    app.keys(cx, "down");
    app.keys(cx, "down");
    app.tap(cx, "enter");
    assert_eq!(app.on_versions(cx), Some(Some(2)), "two rows further down");
    app.tap(cx, "enter");
    assert_eq!(app.on_versions(cx), Some(None), "\"Back\" has the keyboard");
    app.keys(cx, "up");
    app.tap(cx, "enter");
    assert_eq!(app.on_versions(cx), Some(Some(1)), "from the row it was in");
    app.keys(cx, "escape");
    app.keys(cx, "escape");
    assert_eq!(app.on_versions(cx), None);
    let is_back = app.with(cx, |view, window, cx| focus(view, cx).is_focused(window));
    assert!(is_back, "the word that leads there has it");
    app.tap(cx, "enter");
    assert_eq!(app.on_versions(cx), Some(None), "and works again");
}

/// The way back leads to where the page of the entry was.
#[gpui::test]
fn the_page_of_the_entry_is_where_it_was(cx: &mut TestAppContext) {
    let app = open(cx, with_versions());
    app.the_sync_does(cx, |database| {
        change_entry(database, "Bookshop", |mut entry| {
            entry.set_unprotected(fields::NOTES, "One more line.\n".repeat(120));
        });
    });
    app.pick(cx, "Bookshop");
    app.scroll_page(cx, 5_000.);
    app.wait(cx, A_MOMENT);
    let at = |cx: &mut TestAppContext| {
        app.view.read_with(cx, |view, cx| {
            view.page_pane.read(cx).scroll_handle().offset().y
        })
    };
    let before = at(cx);
    assert!(before < px(-500.), "it is scrolled down");
    app.click_on(cx, "fp-quiet-verb");
    assert_eq!((app.on_versions(cx), at(cx)), (Some(None), px(0.)));
    app.keys(cx, "escape");
    assert_eq!((app.on_versions(cx), at(cx)), (None, before));
}

/// The arrows go through a list that is longer than the page, and the page
/// comes along.
#[gpui::test]
fn the_list_goes_where_the_keyboard_goes(cx: &mut TestAppContext) {
    let app = open(cx, with_versions());
    app.the_sync_does(cx, keeps_many_versions);
    app.open_the_list(cx);
    app.with(cx, |view, window, cx| {
        view.more_versions(&by_key(), window, cx);
    });
    let rows = app.list_len(cx);
    assert!(rows > 20, "{rows} rows");
    let down = std::iter::repeat_n("down", rows - 1);
    let up = std::iter::repeat_n("up", rows - 1);
    for (step, key) in down.chain(up).chain(["end", "home"]).enumerate() {
        app.goes_on_with(cx, key);
        app.assert_the_ring_shows(cx, None, &format!("step {step}, {key}"));
    }
}

/// Escape takes back one thing at a time: a search that is being typed goes
/// before the page.
#[gpui::test]
fn escape_belongs_to_the_search_while_somebody_types(cx: &mut TestAppContext) {
    let app = open(cx, with_versions());
    app.open_the_list(cx);
    app.keys(cx, "cmd-f");
    app.keys(cx, "escape");
    assert_eq!(app.on_versions(cx), Some(None), "the page stays");
}

/// What comes up under the mouse is not what a double click means.
#[gpui::test]
fn a_double_click_goes_one_step(cx: &mut TestAppContext) {
    let app = open(cx, with_versions());
    app.open_the_list(cx);
    let at = app.at(cx, "fp-version-0").expect("the row").center();
    app.click(cx, at);
    app.with(cx, |view, window, cx| {
        view.bring_back(&ClickEvent::default(), window, cx);
    });
    assert_eq!(app.on_versions(cx), Some(Some(0)), "nothing came back");
    app.wait(cx, A_MOMENT);
    app.with(cx, |view, window, cx| {
        view.bring_back(&ClickEvent::default(), window, cx);
    });
    assert_eq!(app.on_versions(cx), None, "a moment later it does");
}

/// Another entry, another folder and a lock close it. Nobody finds an old
/// version there later.
#[gpui::test]
fn it_does_not_wait_behind_another_entry(cx: &mut TestAppContext) {
    let app = open(cx, with_versions());
    app.open_a_version(cx, 1);
    app.pick(cx, "Alone");
    assert_eq!(app.on_versions(cx), None);
    app.pick(cx, "Bookshop");
    assert_eq!(app.on_versions(cx), None);

    app.open_a_version(cx, 1);
    app.pick(cx, "Bookshop");
    assert_eq!(app.on_versions(cx), None, "its own row leads to the entry");

    app.open_a_version(cx, 1);
    app.keys(cx, "cmd-f");
    app.see(cx).simulate_input("Alone");
    assert!(app.shown(cx).is_some_and(|key| key == app.id(cx, "Alone")));
    app.keys(cx, "escape");
    app.keys(cx, "escape");
    app.pick(cx, "Bookshop");
    assert_eq!(app.on_versions(cx), None, "nor behind a search");

    app.open_a_version(cx, 1);
    app.lock(cx);
    app.unlock(cx, "Work", with_versions());
    assert_eq!(app.on_versions(cx), None);
}

// ----------------------------------------------------- not the entry --

/// No key means a version, also not the ones of the menu bar.
#[gpui::test]
fn no_key_does_anything_to_the_entry_or_the_version(cx: &mut TestAppContext) {
    let app = open(cx, with_versions());
    for number in [None, Some(1)] {
        let key = match number {
            None => app.open_the_list(cx),
            Some(at) => app.open_a_version(cx, at),
        };
        for press in [
            "enter",
            "cmd-c",
            "cmd-shift-c",
            "cmd-y",
            "cmd-d",
            "cmd-e",
            "cmd-backspace",
            "cmd-z",
        ] {
            app.keys(cx, press);
            assert_eq!(app.on_versions(cx), Some(number), "{press}");
        }
        let actions: [&dyn gpui::Action; 4] =
            [&MainPrimary, &EditEntry, &DuplicateEntry, &MoveEntryToGroup];
        for action in actions {
            app.dispatch(cx, action);
            assert_eq!(app.on_versions(cx), Some(number), "{}", action.name());
        }
        assert_eq!(app.copied(), None);
        assert_eq!(app.overlay(cx), Overlay::None);
        assert_eq!(app.in_trash(cx, &key), Some(false));
        assert!(app.old_password_on_screen(cx).is_none());
        assert!(app.password_of_today(cx, &key).as_deref() == Some(PASSWORDS[3]));
        app.pick(cx, "Alone");
    }
}

/// A press on the dots or the text of a version copies nothing.
#[gpui::test]
fn only_the_button_of_a_value_copies_it(cx: &mut TestAppContext) {
    let app = open(cx, with_versions());
    cx.update(|cx| {
        change_in_memory(cx, |settings| settings.clipboard_clear_secs = Some(12));
    });
    let key = app.open_a_version(cx, 1);
    for value in ["fp-field-dots", "fp-field-value"] {
        app.click_on(cx, value);
        assert_eq!(app.copied(), None, "{value}");
    }
    let used = |cx: &mut TestAppContext| {
        app.state.read_with(cx, |state, _| {
            let vault = state.open_vault().expect("a vault");
            vault.last_used(key.as_str()).is_some()
        })
    };
    app.with(cx, |view, window, cx| {
        let click = ClickEvent::default();
        view.copy_from_version(&click, FieldId::Password, "Password".into(), window, cx);
    });
    assert!(app.copied().as_deref() == Some(PASSWORDS[1]));
    assert!(!used(cx), "the entry was not used");

    // It is said at its line, then in the head of the list, and never at the
    // password of today.
    let said = |cx: &mut TestAppContext| {
        app.view.read_with(cx, |view, cx| {
            let of = |from| view.copy_at(&key, &FieldId::Password, from).0 != Face::Nothing;
            let head = matches!(view.says(cx), Some(list::Says::Copied(..)));
            (of(view.version_shown()), of(None), head)
        })
    };
    assert_eq!(said(cx), (true, false, false));
    app.keys(cx, "escape");
    assert_eq!(said(cx), (false, false, true), "on the list");
    app.keys(cx, "escape");
    assert_eq!(said(cx), (false, false, true), "on the entry");
    app.wait(cx, Duration::from_secs(13));
    assert_eq!(app.copied(), None, "cleared like any copy");
}

#[gpui::test]
fn an_old_password_covers_itself_again(cx: &mut TestAppContext) {
    let app = open(cx, with_versions());
    app.open_a_version(cx, 2);
    let shows = |cx: &mut TestAppContext| app.old_password_on_screen(cx);
    let drawn = |cx: &mut TestAppContext| app.at(cx, "fp-field-secret").is_some();
    assert!(shows(cx).is_none() && !drawn(cx), "covered at first");
    app.old_eye(cx);
    assert!(shows(cx).as_deref() == Some(PASSWORDS[0]) && drawn(cx));
    app.view.update(cx, |view, cx| {
        view.covered = true;
        let value = view.revealed_in_version(&FieldId::Password, cx);
        assert!(value.is_none(), "for no frame under the lock screen");
        view.covered = false;
    });
    app.wait(cx, Duration::from_secs(59));
    assert!(shows(cx).is_some(), "as long as the one of today");
    app.wait(cx, Duration::from_secs(2));
    assert!(shows(cx).is_none() && !drawn(cx), "after a minute");

    app.old_eye(cx);
    app.see(cx).deactivate_window();
    cx.run_until_parked();
    assert!(shows(cx).is_none(), "another app is in front");
    app.window
        .update(cx, |_, window, _| window.activate_window())
        .expect("the window");
    cx.run_until_parked();
    assert!(shows(cx).is_none(), "and it does not come back");

    app.old_eye(cx);
    app.keys(cx, "escape");
    app.wait(cx, A_MOMENT);
    app.click_on(cx, "fp-version-2");
    assert!(shows(cx).is_none(), "nor on the way there again");

    app.wait(cx, A_MOMENT);
    app.old_eye(cx);
    app.lock(cx);
    assert!(shows(cx).is_none(), "nor after a lock");
}

/// The eye of a version says nothing about the entry, and the other way
/// round.
#[gpui::test]
fn the_password_of_today_stays_covered_beside_an_old_one(cx: &mut TestAppContext) {
    let app = open(cx, with_versions());
    let key = app.open_a_version(cx, 0);
    app.old_eye(cx);
    assert!(app.old_password_on_screen(cx).is_some());
    app.view.read_with(cx, |view, cx| {
        let today = view.revealed_value(&key, &FieldId::Password, cx);
        assert!(today.is_none());
    });
}

/// The button of the page that comes up is under the mouse, and the second
/// half of a double click does not mean it.
#[gpui::test]
fn the_eye_of_a_version_waits_until_it_was_seen(cx: &mut TestAppContext) {
    let app = open(cx, with_versions());
    app.open_the_list(cx);
    app.click_on(cx, "fp-version-1");
    app.old_eye(cx);
    assert!(app.old_password_on_screen(cx).is_none());
    app.wait(cx, A_MOMENT);
    app.old_eye(cx);
    assert!(app.old_password_on_screen(cx).is_some());
}

/// Return in the list of "Security" is for the button of the advice, and
/// that is not there beside a version.
#[gpui::test]
fn no_advice_is_followed_from_a_version(cx: &mut TestAppContext) {
    let app = open(cx, with_versions());
    app.go_to_security(cx);
    let key = app.pick(cx, "Bookshop");
    app.wait(cx, Duration::from_secs(2));
    app.with(cx, |view, window, cx| {
        view.open_versions(&ClickEvent::default(), &key, window, cx);
    });
    app.wait(cx, Duration::from_secs(2));
    assert_eq!(app.on_versions(cx), Some(None));
    app.with(cx, |view, window, cx| view.press_return_apart(window, cx));
    assert!(!app.is_editing(cx));
    assert_eq!(app.on_versions(cx), Some(None));
    app.keys(cx, "escape");
    app.wait(cx, Duration::from_secs(2));
    app.with(cx, |view, window, cx| view.press_return_apart(window, cx));
    assert!(app.is_editing(cx), "and there it is again");
}

// ------------------------------------------------------------- the editor --

/// The form stands in the place of the page that has the verb. No key and no
/// command goes past it, and a press that comes too late is about nothing.
#[gpui::test]
fn nothing_leads_from_the_form_to_the_versions(cx: &mut TestAppContext) {
    let app = open(cx, with_versions());
    let key = app.pick(cx, "Bookshop");
    app.wait(cx, A_MOMENT);
    let says_it = |cx: &mut TestAppContext| {
        let heard = heard::again(&mut app.see(cx));
        let mut names = heard.iter().map(|it| it.name.as_str());
        names.any(|name| name == "3 earlier versions")
    };
    assert!(says_it(cx), "on the page");
    app.keys(cx, "cmd-e");
    assert!(app.is_editing(cx) && !says_it(cx), "in the form");
    app.wait(cx, A_MOMENT);
    app.with(cx, |view, window, cx| {
        view.open_versions(&by_key(), &key, window, cx);
        let click = by_mouse(view, 1, cx);
        view.open_versions(&click, &key, window, cx);
    });
    for keys in [
        "cmd-c",
        "cmd-y",
        "cmd-d",
        "cmd-e",
        "cmd-z",
        "shift-tab",
        "tab",
    ] {
        app.keys(cx, keys);
        assert_eq!(app.on_versions(cx), None, "{keys}");
    }
    assert!(app.is_editing(cx));
    assert!(
        !app.view
            .read_with(cx, |view, _| view.vm.is_among_versions())
    );
}

/// "+" makes a new entry from the page of a version as well. Whoever gives it
/// up is back at that version, and whoever saves it sees the new entry.
#[gpui::test]
fn a_new_entry_begins_over_a_version(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, with_versions());
    let app = &saved.app;
    let key = app.open_a_version(cx, 1);
    app.keys(cx, "cmd-n");
    assert!(app.is_editing(cx));
    app.wait(cx, A_MOMENT);
    // The buttons of the version are not there, and no press means them.
    app.with(cx, |view, window, cx| {
        view.bring_back(&by_key(), window, cx)
    });
    app.old_eye(cx);
    assert!(app.old_password_on_screen(cx).is_none());
    assert!(app.password_of_today(cx, &key).as_deref() == Some(PASSWORDS[3]));
    app.keys(cx, "escape");
    assert!(!app.is_editing(cx));
    assert_eq!(app.on_versions(cx), Some(Some(1)), "one thing at a time");

    app.wait(cx, A_MOMENT);
    app.keys(cx, "cmd-n");
    app.with(cx, |view, window, cx| {
        view.type_the_name("Library", window, cx)
    });
    app.keys(cx, "cmd-s");
    let new = app.id(cx, "Library");
    assert_eq!(app.shown(cx), Some(new));
    assert_eq!(app.on_versions(cx), None);
    assert!(
        !app.view
            .read_with(cx, |view, _| view.vm.is_among_versions())
    );
}

/// Neither the form nor what it stands in for can say how long a copy has
/// left, so the head of the list does.
#[gpui::test]
fn the_form_leaves_a_copy_to_the_head_of_the_list(cx: &mut TestAppContext) {
    let app = open(cx, with_versions());
    let in_the_head = |cx: &mut TestAppContext| {
        app.view
            .read_with(cx, |view, cx| view.copy_elsewhere(cx).is_some())
    };
    app.pick(cx, "Bookshop");
    app.wait(cx, A_MOMENT);
    app.keys(cx, "cmd-shift-c");
    assert!(app.copied().as_deref() == Some(PASSWORDS[3]) && !in_the_head(cx));
    app.keys(cx, "cmd-e");
    assert!(app.is_editing(cx) && in_the_head(cx));
    app.keys(cx, "escape");
    assert!(!in_the_head(cx), "its line is there again");

    app.open_a_version(cx, 1);
    app.with(cx, |view, window, cx| {
        let label = SharedString::from("Password");
        view.copy_from_version(&by_key(), FieldId::Password, label, window, cx);
    });
    assert!(app.copied().as_deref() == Some(PASSWORDS[1]) && !in_the_head(cx));
    app.keys(cx, "cmd-n");
    assert!(app.is_editing(cx) && in_the_head(cx));
}

// ------------------------------------------------------- a sync meanwhile --

#[gpui::test]
fn a_sync_shows_the_list_anew(cx: &mut TestAppContext) {
    let app = open(cx, with_versions());
    app.open_a_version(cx, 1);
    app.old_eye(cx);
    app.the_sync_does(cx, new_password);
    assert_eq!(app.on_versions(cx), Some(None), "back to the list");
    assert_eq!(app.list_len(cx), 4);
    assert!(app.at(cx, "fp-notice").is_some(), "and it says why");
    assert!(app.old_password_on_screen(cx).is_none());
    app.click_on(cx, "fp-version-0");
    app.keys(cx, "escape");
    assert!(app.at(cx, "fp-notice").is_none(), "once");
}

#[gpui::test]
fn a_sync_of_another_entry_leaves_the_version_open(cx: &mut TestAppContext) {
    let app = open(cx, with_versions());
    app.open_a_version(cx, 1);
    app.old_eye(cx);
    app.the_sync_does(cx, |database| {
        change_entry(database, "Alone", |mut entry| {
            entry.set_protected(fields::PASSWORD, "pw-other");
        });
    });
    assert_eq!(app.on_versions(cx), Some(Some(1)));
    assert!(app.old_password_on_screen(cx).as_deref() == Some(PASSWORDS[1]));
}

#[gpui::test]
fn versions_that_are_gone_lead_back_to_the_entry(cx: &mut TestAppContext) {
    let app = open(cx, with_versions());
    let key = app.open_a_version(cx, 1);
    app.the_sync_does(cx, |database| {
        change_entry(database, "Bookshop", |mut entry| entry.history = None);
    });
    assert_eq!(app.on_versions(cx), None);
    assert_eq!(app.shown(cx), Some(key));
    assert!(app.list_has_the_keyboard(cx));
}

/// The keyboard was in the version, whose page is gone now.
#[gpui::test]
fn the_keyboard_stays_on_the_page_when_a_sync_changes_it(cx: &mut TestAppContext) {
    let app = open(cx, with_versions());
    app.open_a_version(cx, 1);
    app.keys(cx, "tab");
    app.with(cx, |view, window, cx| {
        let line = view.page_pane.read(cx).line_focus(&FieldId::Password);
        window.focus(&line.expect("the line").clone(), cx);
    });
    app.the_sync_does(cx, new_password);
    app.tap(cx, "enter");
    assert_eq!(app.on_versions(cx), Some(None), "nobody has seen it yet");
    app.wait(cx, A_MOMENT);
    app.tap(cx, "enter");
    assert_eq!(
        app.on_versions(cx),
        Some(Some(0)),
        "the first row has the keyboard"
    );
    app.the_sync_does(cx, |database| {
        change_entry(database, "Bookshop", |mut entry| entry.history = None);
    });
    assert!(app.list_has_the_keyboard(cx), "nothing is left there");
}

/// The same while the list is open. The row the keyboard was on is another
/// version now or none, so it begins at the top, where the reason stands.
#[gpui::test]
fn a_list_that_changes_begins_again(cx: &mut TestAppContext) {
    let app = open(cx, with_versions());
    app.the_sync_does(cx, keeps_many_versions);
    app.open_the_list(cx);
    app.keys(cx, "tab");
    app.with(cx, |view, window, cx| {
        view.more_versions(&by_key(), window, cx);
    });
    let scrolled = |cx: &mut TestAppContext, to: Option<f32>| {
        app.view.read_with(cx, |view, cx| {
            let scroll = view.page_pane.read(cx).scroll_handle().clone();
            if let Some(to) = to {
                scroll.set_offset(gpui::point(px(0.), px(-to)));
            }
            scroll.offset().y
        })
    };
    assert_eq!(scrolled(cx, Some(400.)), px(-400.));
    app.the_sync_does(cx, |database| {
        change_entry(database, "Bookshop", |mut entry| entry.history = None);
        new_password(database);
    });
    assert_eq!(app.list_len(cx), 1);
    assert_eq!(scrolled(cx, None), px(0.));
    app.tap(cx, "enter");
    assert_eq!(app.on_versions(cx), Some(None), "nobody has seen it yet");
    app.wait(cx, A_MOMENT);
    app.tap(cx, "enter");
    assert_eq!(app.on_versions(cx), Some(Some(0)));
}

/// The versions went before the press on the way to them arrived. There is
/// nothing to open, and the keyboard is not left on what is gone.
#[gpui::test]
fn no_list_opens_when_there_is_none_any_more(cx: &mut TestAppContext) {
    let app = open(cx, with_versions());
    let key = app.pick(cx, "Bookshop");
    app.wait(cx, A_MOMENT);
    app.with(cx, |view, window, cx| {
        let way_in = view.page_pane.read(cx).versions.way_in.clone();
        window.focus(&way_in, cx);
    });
    app.the_sync_brings(cx, |database| {
        change_entry(database, "Bookshop", |mut entry| entry.history = None);
    });
    app.with(cx, |view, window, cx| {
        view.open_versions(&by_key(), &key, window, cx);
    });
    assert_eq!(app.on_versions(cx), None);
    assert!(app.list_has_the_keyboard(cx));
}

/// The menu of a folder lies over the page, and a sync takes it away. The
/// click that was for a row of it brings nothing back.
#[gpui::test]
fn a_click_for_a_menu_that_went_brings_nothing_back(cx: &mut TestAppContext) {
    let app = open(cx, with_versions());
    app.the_sync_does(cx, |database| {
        database.root_mut().add_group().name = "Old things".into();
    });
    app.lock_screen_is_gone(cx);
    let row = app.place_of(cx, "Old things");
    app.open_a_version(cx, 1);
    app.right_click(cx, row);
    assert!(app.menu_is_open(cx));
    app.the_sync_takes(cx, "Old things");
    assert!(!app.menu_is_open(cx));
    app.click_on(cx, "fp-main-action");
    assert_eq!(app.on_versions(cx), Some(Some(1)), "nothing came back");
    app.wait(cx, A_MOMENT);
    app.click_on(cx, "fp-main-action");
    assert_eq!(app.on_versions(cx), None, "a moment later it does");
}

/// The question whether to delete the entry for good is not there beside its
/// versions. It ends, so Escape goes back and answers nothing.
#[gpui::test]
fn the_question_about_deleting_ends_with_the_page(cx: &mut TestAppContext) {
    let app = open(cx, with_versions());
    let key = app.pick(cx, "Bookshop");
    app.with(cx, |view, window, cx| view.delete_shown(window, cx));
    app.with(cx, |view, window, cx| {
        view.go_to(Place::Trash, window, cx);
        view.pick(&key, window, cx);
        view.run(&key, crate::ui::vm::main::Does::DeleteForever, window, cx);
    });
    app.wait(cx, A_MOMENT);
    let asks =
        |cx: &mut TestAppContext| app.view.read_with(cx, |view, _| view.asks_to_delete(&key));
    assert!(asks(cx));
    app.with(cx, |view, window, cx| {
        view.open_versions(&ClickEvent::default(), &key, window, cx);
    });
    assert_eq!(app.on_versions(cx), Some(None));
    assert!(!asks(cx));
    app.keys(cx, "escape");
    assert_eq!(app.on_versions(cx), None, "one step back");
    assert!(!asks(cx), "and it is not asked again");
}

// ------------------------------------------------------- bringing back --

#[gpui::test]
fn a_version_comes_back_and_goes_again(cx: &mut TestAppContext) {
    let app = open(cx, with_versions());
    let key = app.open_a_version(cx, 2);
    app.click_on(cx, "fp-main-action");
    assert_eq!(app.on_versions(cx), None, "the entry is there again");
    assert!(app.password_of_today(cx, &key).as_deref() == Some(PASSWORDS[0]));
    assert!(
        app.at(cx, "fp-state-line").is_some(),
        "and says what happened"
    );
    assert!(app.list_has_the_keyboard(cx));

    // What it was is on top of the list, and the same way leads to it.
    app.open_a_version(cx, 0);
    app.old_eye(cx);
    assert!(app.old_password_on_screen(cx).as_deref() == Some(PASSWORDS[3]));
    app.click_on(cx, "fp-main-action");
    assert!(app.password_of_today(cx, &key).as_deref() == Some(PASSWORDS[3]));
}

/// A press that was on its way when the sync came means the version that was
/// on the screen, and no other one is brought back for it.
#[gpui::test]
fn a_late_press_brings_nothing_back(cx: &mut TestAppContext) {
    let app = open(cx, with_versions());
    let key = app.open_a_version(cx, 1);
    app.the_sync_brings(cx, new_password);
    app.with(cx, |view, window, cx| {
        view.bring_back(&ClickEvent::default(), window, cx);
    });
    assert_eq!(app.on_versions(cx), Some(None), "the list, anew");
    assert!(app.password_of_today(cx, &key).as_deref() == Some("pw-of-another-mac"));
}

/// The page about a version of FerrisPass lies over one of the entry. What it
/// showed is covered, a press that was on its way does nothing, and Escape
/// leads back to where somebody was.
#[gpui::test]
fn the_page_about_the_app_leads_back_to_the_version(cx: &mut TestAppContext) {
    let app = open(cx, with_versions());
    app.the_sync_does(cx, keeps_no_versions);
    let key = app.open_a_version(cx, 1);
    app.old_eye(cx);
    assert!(app.old_password_on_screen(cx).is_some());
    let press = |cx: &mut TestAppContext| {
        app.with(cx, |view, window, cx| {
            view.bring_back(&ClickEvent::default(), window, cx);
        });
    };
    press(cx);
    assert!(app.asks(cx), "a question first");

    app.dispatch(cx, &OpenWhatsNew);
    assert!(app.at(cx, "fp-news").is_some());
    assert!(!app.asks(cx), "it is gone");
    app.wait(cx, A_MOMENT);
    press(cx);
    assert!(!app.asks(cx), "nobody sees what it means");
    app.with(cx, |view, _, _| assert!(view.the_versions().is_none()));

    app.keys(cx, "escape");
    assert!(app.at(cx, "fp-news").is_none());
    assert_eq!(app.on_versions(cx), Some(Some(1)), "the same version");
    assert!(app.old_password_on_screen(cx).is_none(), "covered");

    // It is on the screen again with the next frame, and not before.
    let means = |cx: &mut TestAppContext, closes: bool| {
        app.wait(cx, A_MOMENT);
        app.with(cx, |view, window, cx| {
            if closes {
                view.close_news(window, cx);
            }
            let now = cx.background_executor().now();
            view.means_the_versions(now, window, cx)
        })
    };
    assert!(means(cx, false));
    app.dispatch(cx, &OpenWhatsNew);
    assert!(!means(cx, true));
    assert!(means(cx, false));
    app.keys(cx, "escape");
    assert_eq!(app.on_versions(cx), Some(None), "and the list before it");
    assert!(app.password_of_today(cx, &key).as_deref() == Some(PASSWORDS[3]));
}

/// The vault refuses, because the entry is another one than the page knows.
/// The list comes anew. The keyboard goes there with it, and no press counts
/// before somebody has seen it.
#[gpui::test]
fn what_is_refused_leads_to_the_list(cx: &mut TestAppContext) {
    let app = open(cx, with_versions());
    let key = app.open_a_version(cx, 1);
    app.keys(cx, "tab");
    app.with(cx, |view, window, cx| {
        let line = view.page_pane.read(cx).line_focus(&FieldId::Password);
        window.focus(&line.expect("the line").clone(), cx);
    });
    app.state.update(cx, |state, _| {
        let document = state.document_for_test();
        document.changed_unheard_for_test(new_password);
    });
    app.with(cx, |view, window, cx| {
        view.bring_back(&by_key(), window, cx);
    });
    assert_eq!(app.on_versions(cx), Some(None));
    assert!(app.password_of_today(cx, &key).as_deref() != Some(PASSWORDS[1]));
    app.tap(cx, "enter");
    assert_eq!(app.on_versions(cx), Some(None), "nobody has seen it yet");
    app.wait(cx, A_MOMENT);
    app.tap(cx, "enter");
    assert_eq!(app.on_versions(cx), Some(Some(0)), "the first row has it");
}

/// The same with changes, versions and presses in any order: what comes back
/// is what the page showed, or nothing does, and no password is lost.
#[gpui::test]
fn what_comes_back_is_what_was_on_the_page(cx: &mut TestAppContext) {
    let app = open(cx, with_versions());
    let key = app.open_the_list(cx);
    let mut dice = Dice(20_261_224);
    let all = |cx: &mut TestAppContext| {
        app.state.update(cx, |state, _| {
            let document = state.document_for_test();
            let earlier = document.versions(key.as_str(), usize::MAX).expect("it");
            let earlier = earlier.list.iter().map(|version| {
                let part = crate::keepass::VersionPart::Password;
                let value = document.version_secret(key.as_str(), version.number, part);
                value.expect("a password").to_string()
            });
            earlier.collect::<BTreeSet<String>>()
        })
    };
    let (mut came_back, mut refused) = (0, 0);
    for round in 0..150 {
        if app.on_versions(cx).is_none() {
            app.open_the_list(cx);
        }
        let number = dice.below(app.list_len(cx).min(6));
        app.with(cx, |view, window, cx| {
            view.open_version(&ClickEvent::default(), number, window, cx);
        });
        app.wait(cx, A_MOMENT);
        app.old_eye(cx);
        let read = app.old_password_on_screen(cx).expect("the password");
        let today = app.password_of_today(cx, &key).expect("a password");
        match dice.below(3) {
            0 => {}
            1 => app.the_sync_brings(cx, |database| {
                change_entry(database, "Bookshop", |mut entry| {
                    append_version(&mut entry);
                    entry.set_protected(fields::PASSWORD, format!("pw-{round}"));
                });
            }),
            _ => app.the_sync_brings(cx, |database| {
                change_entry(database, "Alone", |mut entry| {
                    entry.set_protected(fields::PASSWORD, format!("pw-{round}"));
                });
            }),
        }
        let before = app.password_of_today(cx, &key).expect("a password");
        app.with(cx, |view, window, cx| {
            view.bring_back(&ClickEvent::default(), window, cx);
        });
        let after = app.password_of_today(cx, &key).expect("a password");
        if after == before && read != before {
            refused += 1;
            assert!(before != today, "round {round}: refused without a reason");
        } else {
            came_back += 1;
            assert!(after == read, "round {round}: another version came back");
        }
        let mut kept = all(cx);
        kept.insert(after.clone());
        assert!(
            after == before || kept.contains(&before),
            "round {round}: what the entry had is lost"
        );
        assert!(kept.contains(&read), "round {round}: the version is lost");
        app.wait(cx, A_MOMENT);
        if app.on_versions(cx).is_some_and(|open| open.is_some()) {
            app.keys(cx, "escape");
        }
    }
    assert!(came_back > 40 && refused > 20, "{came_back} and {refused}");
}

/// In a vault without earlier versions the button asks first, and the yes is
/// another press, not the rest of this one.
#[gpui::test]
fn it_asks_before_the_entry_as_it_is_gets_lost(cx: &mut TestAppContext) {
    let app = open(cx, with_versions());
    app.the_sync_does(cx, keeps_no_versions);
    let key = app.open_a_version(cx, 1);
    let press = |cx: &mut TestAppContext| {
        app.with(cx, |view, window, cx| {
            view.bring_back(&ClickEvent::default(), window, cx);
        });
    };
    let is = |cx: &mut TestAppContext, password: &str| {
        app.password_of_today(cx, &key).as_deref() == Some(password)
    };
    assert_eq!(app.at(cx, "fp-action-edge"), None);
    press(cx);
    assert!(app.asks(cx) && is(cx, PASSWORDS[3]), "a question first");
    assert!(app.at(cx, "fp-action-edge").is_some(), "it is an answer");
    press(cx);
    assert!(app.asks(cx) && is(cx, PASSWORDS[3]), "no answer yet");
    app.keys(cx, "enter");
    assert!(is(cx, PASSWORDS[3]), "Return is none either");
    app.keys(cx, "escape");
    assert!(!app.asks(cx), "Escape says no");
    assert_eq!(app.on_versions(cx), Some(Some(1)), "and only that");
    app.wait(cx, A_MOMENT);
    press(cx);
    app.wait(cx, A_MOMENT);
    press(cx);
    assert!(is(cx, PASSWORDS[1]), "a yes that was read");
    assert_eq!(app.on_versions(cx), None);
}

/// A yes is for what was read. After a sync there is a new list, and the
/// question is gone.
#[gpui::test]
fn a_yes_does_not_outlive_a_sync(cx: &mut TestAppContext) {
    let app = open(cx, with_versions());
    app.the_sync_does(cx, keeps_no_versions);
    let key = app.open_a_version(cx, 1);
    app.click_on(cx, "fp-main-action");
    app.wait(cx, A_MOMENT);
    assert!(app.asks(cx));
    app.the_sync_brings(cx, new_password);
    app.with(cx, |view, window, cx| {
        view.bring_back(&ClickEvent::default(), window, cx);
    });
    assert!(!app.asks(cx));
    assert!(app.password_of_today(cx, &key).as_deref() == Some("pw-of-another-mac"));
}

/// The save of the last change did not get through. Until it does, the page of
/// a version says so in the place of its button, and nothing comes back.
#[gpui::test]
fn nothing_comes_back_before_the_last_change_is_saved(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, with_versions());
    let app = &saved.app;
    let why = tr!("versions.edit_waits");
    let says_why = |cx: &mut TestAppContext| {
        let heard = heard::again(&mut app.see(cx));
        heard.iter().any(|it| it.name == *why || it.value == *why)
    };
    let key = app.pick(cx, "Bookshop");
    app.keys(cx, "cmd-e");
    app.with(cx, |view, window, cx| {
        view.type_the_name("Bookshop at the market", window, cx);
    });
    saved.disk_works(false);
    app.keys(cx, "cmd-s");
    app.wait(cx, A_MOMENT);
    app.keys(cx, "escape");
    assert!(!app.is_editing(cx), "the vault has the change");
    app.wait(cx, A_MOMENT);
    app.click_on(cx, "fp-quiet-verb");
    app.wait(cx, A_MOMENT);
    app.click_on(cx, "fp-version-2");
    app.wait(cx, A_MOMENT);
    assert_eq!(app.on_versions(cx), Some(Some(2)));
    assert!(says_why(cx) && app.at(cx, "fp-main-action").is_none());
    let generation = |cx: &mut TestAppContext| {
        app.state
            .update(cx, |state, _| state.document_for_test().generation())
    };
    let before = generation(cx);
    app.with(cx, |view, window, cx| {
        view.bring_back(&by_key(), window, cx)
    });
    app.state.update(cx, |state, cx| {
        let seen = state.open_vault().expect("open").versions(key.as_str(), 0);
        let seen = seen.expect("the entry").seen;
        let came = state.bring_back_version(key.as_str(), 2, seen, true, cx);
        assert_eq!(came.expect("the entry"), BroughtBack::EditWaits);
    });
    assert_eq!(generation(cx), before);
    assert_eq!(app.on_versions(cx), Some(Some(2)), "it stays where it is");

    saved.disk_works(true);
    app.state.update(cx, |state, cx| state.save_on_request(cx));
    cx.run_until_parked();
    assert!(!says_why(cx));
    app.wait(cx, A_MOMENT);
    app.click_on(cx, "fp-main-action");
    assert!(app.password_of_today(cx, &key).as_deref() == Some(PASSWORDS[1]));
}

/// An entry in the trash can be read, and no way back is offered.
#[gpui::test]
fn nothing_comes_back_in_the_trash(cx: &mut TestAppContext) {
    let app = open(cx, with_versions());
    let key = app.pick(cx, "Bookshop");
    app.with(cx, |view, window, cx| view.delete_shown(window, cx));
    app.with(cx, |view, window, cx| {
        view.go_to(Place::Trash, window, cx);
        view.pick(&key, window, cx);
    });
    app.wait(cx, A_MOMENT);
    app.click_on(cx, "fp-quiet-verb");
    app.wait(cx, A_MOMENT);
    app.click_on(cx, "fp-version-1");
    app.wait(cx, A_MOMENT);
    assert!(app.at(cx, "fp-main-action").is_none());
    app.view.read_with(cx, |view, _| {
        let page = view.vm.versions().expect("the version");
        let Shows::One(one) = &page.shows else {
            panic!("one version");
        };
        assert!(matches!(one.back, WayBack::None(_)));
    });
    app.old_eye(cx);
    assert!(app.old_password_on_screen(cx).is_some());
    app.with(cx, |view, window, cx| {
        view.bring_back(&ClickEvent::default(), window, cx);
    });
    assert!(app.password_of_today(cx, &key).as_deref() == Some(PASSWORDS[3]));
}

// ------------------------------------------------------ its many fields --

/// Two lines with one id would share what a press on them does.
#[test]
fn each_line_of_a_version_has_an_id_of_its_own() {
    let own = ["main-old-user", "user", "Room", ""];
    let own = own.map(|name| FieldId::Custom(name.into()));
    let usual = [FieldId::User, FieldId::Password, FieldId::Address];
    let ids: HashSet<ElementId> = own.iter().chain(&usual).map(line_id).collect();
    assert_eq!(ids.len(), own.len() + usual.len());
}

/// The first thousand fields, and a line that says that there are more.
#[gpui::test]
fn a_version_says_that_it_shows_not_all(cx: &mut TestAppContext) {
    let app = open(cx, with_versions());
    app.the_sync_does(cx, |database| {
        change_entry(database, "Bookshop", |mut entry| {
            for at in 0..1_001 {
                entry.set_unprotected(format!("Port {at:04}"), "taken");
            }
            append_version(&mut entry);
            entry.fields.retain(|key, _| !key.starts_with("Port"));
        });
    });
    app.open_a_version(cx, 0);
    assert!(app.at(cx, "fp-fact").is_some());
}

// ---------------------------------------------------------- a long list --

/// Thousands of versions: a hundred at a time, and the keyboard goes on with
/// the first new one.
#[gpui::test]
fn a_long_list_comes_in_parts(cx: &mut TestAppContext) {
    let app = open(cx, with_versions());
    app.the_sync_does(cx, keeps_many_versions);
    app.open_the_list(cx);
    assert_eq!(app.list_len(cx), 100);
    app.keys(cx, "tab");
    app.with(cx, |view, window, cx| {
        view.more_versions(&by_key(), window, cx);
    });
    assert_eq!(app.list_len(cx), 200);
    app.tap(cx, "enter");
    assert_eq!(app.on_versions(cx), Some(Some(100)));
}

/// The first new row comes up where the verb was. The second half of a double
/// click does not open it, however slow it is.
#[gpui::test]
fn a_double_click_on_more_opens_no_version(cx: &mut TestAppContext) {
    let app = open(cx, with_versions());
    app.the_sync_does(cx, keeps_many_versions);
    app.open_the_list(cx);
    app.with(cx, |view, window, cx| {
        let click = by_mouse(view, 1, cx);
        view.more_versions(&click, window, cx);
    });
    assert_eq!(app.list_len(cx), 200);
    for (click, open) in [(2, None), (2, None), (1, Some(100))] {
        app.with(cx, |view, window, cx| {
            let click = by_mouse(view, click, cx);
            view.open_version(&click, 100, window, cx);
        });
        assert_eq!(app.on_versions(cx), Some(open), "click {click}");
        app.wait(cx, A_MOMENT);
    }
}
