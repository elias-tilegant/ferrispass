//! The keys and menu items of the window. A command means the entry that is
//! shown, wherever the focus is.

use super::*;
use crate::app::actions::{
    CopyUrl, CopyUsernameFormerKey, DuplicateEntry, EditEntry, MainPrimary, MoveEntryToGroup,
    NewEntry, OpenWhatsNew, PerformAutoTypeForSelected,
};
use crate::autotype::typer::fake::take_typed;
use crate::tp;
use crate::ui::vm::hud::Said;
use crate::ui::windows::hud;

/// Where the focus can be while a vault shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum On {
    /// The window itself, as after a click on nothing.
    Shell,
    Sidebar,
    Search,
    List,
    /// A line of the entry.
    Entry,
}

const EVERYWHERE: [On; 5] = [On::Shell, On::Sidebar, On::Search, On::List, On::Entry];

fn put_focus(app: &App, cx: &mut TestAppContext, on: On) {
    app.with(cx, |view, window, cx| {
        let focus = match on {
            On::Shell => view.host.focus.clone(),
            On::Sidebar => view.zone_focus[0].clone(),
            On::Search => view.search.read(cx).focus_handle(cx),
            On::List => view.list_focus.clone(),
            On::Entry => view
                .page_pane
                .read(cx)
                .line_focus(&FieldId::User)
                .expect("the line of the user")
                .clone(),
        };
        window.focus(&focus, cx);
    });
}

/// Something a command does, and whether it did it to this entry.
struct Case {
    name: &'static str,
    run: fn(&App, &mut TestAppContext),
    meant: fn(&App, &mut TestAppContext, &EntryKey) -> bool,
    /// Puts back what it changed.
    back: fn(&App, &mut TestAppContext, &EntryKey),
}

fn nothing(_: &App, _: &mut TestAppContext, _: &EntryKey) {}

fn close(app: &App, cx: &mut TestAppContext, _: &EntryKey) {
    app.state.update(cx, |state, cx| {
        state.close_overlay(cx);
    });
    cx.run_until_parked();
    if app.is_editing(cx) {
        app.leave_the_editor(cx);
    }
}

fn is_edited(app: &App, cx: &mut TestAppContext, key: &EntryKey) -> bool {
    let edited = app.view.read_with(cx, |view, _| view.edited());
    edited.as_ref() == Some(key) && app.overlay(cx) == Overlay::None
}

fn starred(app: &App, cx: &mut TestAppContext, key: &EntryKey) -> bool {
    app.state.read_with(cx, |state, _| {
        let vault = state.open_vault().expect("an open vault");
        let entry = vault.snapshot().find_entry(key.as_str());
        entry.is_some_and(|entry| entry.starred)
    })
}

fn copies_of_the_test_system(app: &App, cx: &mut TestAppContext) -> usize {
    app.state.read_with(cx, |state, _| {
        let vault = state.open_vault().expect("an open vault");
        let live = vault.snapshot().live_entries();
        live.iter()
            .filter(|entry| entry.username == "NWEISS_TEST")
            .count()
    })
}

const TRASH: &str = "the trash";

/// What changes an entry. In the sidebar the same keys are about a folder, or
/// about nothing.
const CHANGES: [&str; 5] = [
    "the star",
    "the editor",
    "another folder",
    "a second one like it",
    TRASH,
];

/// What each command does to NHQ 100, the entry that is shown.
const CASES: [Case; 12] = [
    Case {
        name: "copy the user",
        run: |app, cx| app.keys(cx, "cmd-c"),
        meant: |app, _, _| app.copied().as_deref() == Some("NWEISS_TEST"),
        back: nothing,
    },
    Case {
        name: "copy the user, by its former key",
        run: |app, cx| app.dispatch(cx, &CopyUsernameFormerKey),
        meant: |app, _, _| app.copied().as_deref() == Some("NWEISS_TEST"),
        back: nothing,
    },
    Case {
        name: "copy the password",
        run: |app, cx| app.keys(cx, "cmd-shift-c"),
        meant: |app, _, _| app.copied().as_deref() == Some("pw-nhq"),
        back: nothing,
    },
    Case {
        name: "copy the address",
        run: |app, cx| app.dispatch(cx, &CopyUrl),
        meant: |app, _, _| app.copied().as_deref() == Some("https://nhq.nordhafen.example/start"),
        back: nothing,
    },
    Case {
        name: "copy the code",
        run: |app, cx| {
            app.keys(cx, "alt-cmd-c");
            // It may have to wait for the next one.
            app.wait(cx, Duration::from_secs(6));
        },
        meant: |app, _, _| {
            app.copied()
                .is_some_and(|code| code.len() == 6 && code.chars().all(|c| c.is_ascii_digit()))
        },
        back: nothing,
    },
    Case {
        name: "show the password",
        run: |app, cx| app.keys(cx, "cmd-y"),
        meant: |app, cx, key| {
            app.view.read_with(cx, |view, cx| {
                let value = view.revealed_value(key, &FieldId::Password, cx);
                value.is_some_and(|value| *value == "pw-nhq")
            })
        },
        back: |app, cx, _| app.with(cx, |view, _, cx| view.hide_secrets(cx)),
    },
    Case {
        name: "the star",
        run: |app, cx| app.keys(cx, "cmd-d"),
        meant: starred,
        back: |app, cx, key| {
            let key = key.clone();
            app.with(cx, move |view, window, cx| {
                view.toggle_star(&key, window, cx)
            });
        },
    },
    Case {
        name: "the editor",
        run: |app, cx| app.keys(cx, "cmd-e"),
        meant: is_edited,
        back: close,
    },
    Case {
        name: "another folder",
        run: |app, cx| app.dispatch(cx, &MoveEntryToGroup),
        meant: is_edited,
        back: close,
    },
    Case {
        name: "typing into another window",
        run: |app, cx| {
            app.dispatch(cx, &PerformAutoTypeForSelected);
            assert_eq!(take_typed(), "", "first the countdown");
            // No key is pressed: a test build only writes down which.
            app.wait(cx, Duration::from_secs(4));
        },
        meant: |_, _, _| take_typed() == "NWEISS_TEST\tpw-nhq\n",
        back: nothing,
    },
    Case {
        name: "a second one like it",
        run: |app, cx| app.dispatch(cx, &DuplicateEntry),
        meant: |app, cx, _| copies_of_the_test_system(app, cx) == 2,
        back: |app, cx, key| {
            let copy = app.shown(cx).expect("the copy is shown");
            assert_ne!(copy, *key, "the copy is another entry");
            app.state.update(cx, |state, cx| {
                state
                    .delete_entry_permanent(copy.as_str(), cx)
                    .expect("remove the copy");
            });
            cx.run_until_parked();
        },
    },
    Case {
        name: TRASH,
        run: |app, cx| app.keys(cx, "cmd-backspace"),
        meant: |app, cx, key| app.in_trash(cx, key) == Some(true),
        back: |app, cx, key| {
            app.state.update(cx, |state, cx| {
                state.restore_entry(key.as_str(), cx).expect("take it back");
            });
            cx.run_until_parked();
        },
    },
];

/// Whoever takes the user or the password is about to sign in. An address that
/// is passed on is no use of the entry, and neither is a code.
#[gpui::test]
fn only_what_signs_in_counts_as_a_use(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHQ 100");
    app.dispatch(cx, &CopyUrl);
    let address = app.copied().expect("the address is copied");
    assert!(app.used(cx).is_empty(), "after the address");
    app.keys(cx, "alt-cmd-c");
    app.wait(cx, Duration::from_secs(6));
    assert_ne!(app.copied(), Some(address), "the code is copied");
    assert!(app.used(cx).is_empty(), "after the code");
    app.keys(cx, "cmd-c");
    assert_eq!(app.used(cx), ["NHQ 100"]);
    app.pick(cx, "Mailbox");
    app.keys(cx, "cmd-shift-c");
    let mut used = app.used(cx);
    used.sort();
    assert_eq!(used, ["Mailbox", "NHQ 100"]);
}

/// SAP GUI cannot be handed a password with `=`. It starts all the same, with
/// the password on the clipboard, and both the page and the display over SAP
/// GUI say what is left to do. A lock takes all of it away.
#[gpui::test]
fn a_password_sap_gui_cannot_be_handed_is_copied(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            new("NHQ 100")
                .login("N.WEISS", "sp=pw-7Qx")
                .system("nhq.nordhafen.example", "100")
                .add(root);
            new("NHD 100")
                .login("N.WEISS", "sp-pw-7Qx")
                .system("nhd.nordhafen.example", "100")
                .add(root);
        }),
    );
    app.lock_screen_is_gone(cx);
    let key = app.pick(cx, "NHQ 100");
    let before = launches().len();
    app.keys(cx, "enter");
    assert_eq!(launches().len(), before + 1);
    assert_eq!(launches()[before], (key.as_str().to_string(), false));
    assert!(app.copied().as_deref() == Some("sp=pw-7Qx"), "not copied");
    assert_eq!(app.used(cx), ["NHQ 100"]);
    let words = tr!("main.action.asks_there");
    assert_eq!(app.hears(cx, &words).0, 1, "on the page");
    assert!(!words.contains('='), "it names the sign");
    let said = |cx: &mut TestAppContext| cx.update(|cx| hud::said_for_test(cx));
    assert_eq!(said(cx), Some(Said::PasswordToPaste));

    // ⌘V pastes the user after this.
    app.keys(cx, "cmd-c");
    assert!(app.copied().as_deref() == Some("N.WEISS"), "not the user");
    app.wait(cx, Duration::from_secs(1));
    assert_eq!(said(cx), None);
    assert_eq!(app.hears(cx, &words).0, 0, "still on the page");

    // Nor is it for the next system.
    app.keys(cx, "enter");
    assert_eq!(said(cx), Some(Said::PasswordToPaste));
    app.pick(cx, "NHD 100");
    app.keys(cx, "enter");
    assert_eq!(launches().last().map(|it| it.1), Some(true));
    assert_eq!(said(cx), None);

    app.pick(cx, "NHQ 100");
    app.keys(cx, "enter");
    assert_eq!(app.hears(cx, &words).0, 1, "again");
    app.lock(cx);
    assert_eq!(app.copied(), None);
    assert_eq!(said(cx), None);
}

/// Signs in as ever, and copies nothing for it.
#[gpui::test]
fn a_password_that_is_handed_over_is_not_copied(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.lock_screen_is_gone(cx);
    let key = app.pick(cx, "NHQ 100");
    let before = launches().len();
    app.keys(cx, "enter");
    assert_eq!(launches()[before..], [(key.as_str().to_string(), true)]);
    assert_eq!(app.copied(), None);
    assert_eq!(cx.update(|cx| hud::said_for_test(cx)), None);
}

/// ⇧⌘T that types nothing says why, and then nothing is typed: also not the
/// entry whose countdown was still running, wherever the press is turned away.
#[gpui::test]
fn a_press_that_types_nothing_ends_the_countdown_before_it(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    take_typed();
    type GetThere = fn(&App, &mut TestAppContext);
    let turned_away: [(&str, GetThere); 5] = [
        ("a dialog lies over it", |app, cx| app.open_dialog(cx)),
        ("no entry is shown", |app, cx| {
            app.with(cx, |view, window, cx| view.go_to(Place::Trash, window, cx));
            assert_eq!(app.shown(cx), None);
        }),
        ("the entry is edited", |app, cx| {
            app.dispatch(cx, &EditEntry);
            assert!(app.is_editing(cx));
        }),
        ("it is behind the page about a version", |app, cx| {
            app.dispatch(cx, &OpenWhatsNew);
            assert!(app.at(cx, "fp-news").is_some());
        }),
        ("the vault is locked", |app, cx| app.lock(cx)),
    ];
    for (name, get_there) in turned_away {
        for again in [false, true] {
            if app.is_editing(cx) {
                app.leave_the_editor(cx);
            }
            app.close_dialog(cx);
            app.with(cx, |view, window, cx| {
                view.go_to(Place::AllItems, window, cx)
            });
            app.pick(cx, "NHQ 100");
            app.dispatch(cx, &PerformAutoTypeForSelected);
            app.wait(cx, Duration::from_secs(1));
            get_there(&app, cx);
            if again {
                app.dispatch(cx, &PerformAutoTypeForSelected);
            }
            let types = !again && app.is_open(cx);
            app.wait(cx, Duration::from_secs(4));
            let typed = if types { "NWEISS_TEST\tpw-nhq\n" } else { "" };
            assert_eq!(take_typed(), typed, "{name}, pressed again: {again}");
            if !app.is_open(cx) {
                return;
            }
        }
    }
}

/// The form and the page about a version have the place of the entry. What
/// nobody sees is not typed, whoever asks for it. The command is not on offer there
/// either, as the others for an entry are not.
#[gpui::test]
fn only_an_entry_on_the_screen_can_be_typed(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.lock_screen_is_gone(cx);
    app.pick(cx, "NHQ 100");
    take_typed();
    let types = |cx: &mut TestAppContext| {
        let entry = app.view.read_with(cx, |view, _| view.entry_to_type());
        let is_offered = app.with(cx, |_, window, cx| {
            window.is_action_available(&PerformAutoTypeForSelected, cx)
        });
        app.keys(cx, "cmd-shift-t");
        app.wait(cx, Duration::from_secs(4));
        [entry.is_some(), is_offered, !take_typed().is_empty()]
    };
    assert_eq!(types(cx), [true; 3]);
    app.dispatch(cx, &EditEntry);
    assert!(app.is_editing(cx));
    assert_eq!(types(cx), [false; 3], "while it is edited");
    app.leave_the_editor(cx);
    assert_eq!(types(cx), [true; 3]);
    app.dispatch(cx, &OpenWhatsNew);
    assert_eq!(types(cx), [false; 3], "behind the page about a version");
}

/// "FerrisPass starts typing in 3 seconds" stands where every answer does, and
/// an answer stays until the next thing is done. This one is not true for that
/// long. That it typed needs no word, and that it did not stands there again.
#[gpui::test]
fn the_words_about_a_countdown_go_with_it(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHQ 100");
    let says = |cx: &mut TestAppContext| app.view.read_with(cx, |view, _| view.news.clone());
    let press = |cx: &mut TestAppContext| app.dispatch(cx, &PerformAutoTypeForSelected);
    let two = Duration::from_secs(2);
    let starts = Some(tp!("typing.starts", 3));
    press(cx);
    assert_eq!(says(cx), starts);
    app.wait(cx, two);
    assert_eq!(says(cx), starts);
    app.wait(cx, two);
    assert_eq!(says(cx), None);
    // The same words about the next countdown outlive the first one's end.
    press(cx);
    app.wait(cx, two);
    press(cx);
    app.wait(cx, two);
    assert_eq!(says(cx), starts);
    app.wait(cx, two);
    assert_eq!(says(cx), None);
    // Something newer in their place stays.
    press(cx);
    let newer = SharedString::from("Zq newer");
    app.view.update(cx, |view, cx| view.say(newer.clone(), cx));
    app.wait(cx, two * 2);
    assert_eq!(says(cx), Some(newer));

    // The entry has no password any more by the end.
    press(cx);
    app.the_sync_brings(cx, |database| {
        change_entry(database, "NHQ 100", |mut entry| {
            entry.set_protected(fields::PASSWORD, "");
        });
    });
    take_typed();
    app.wait(cx, two * 2);
    assert_eq!(says(cx), Some(tr!("typing.no_password")));
    assert_eq!(take_typed(), "");
}

/// Wherever the keyboard is, a command means the entry that is shown and no
/// other one. Only in the sidebar what changes an entry does not mean it.
#[gpui::test]
fn every_command_means_the_entry_that_is_shown(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let other = app.id(cx, "Mailbox");
    let mut wrong = Vec::new();
    for on in EVERYWHERE {
        for case in &CASES {
            // In a text field this key deletes what was typed, as everywhere
            // on a Mac, and somebody who holds it down deletes no entry.
            if case.name == TRASH && on == On::Search {
                continue;
            }
            // The view follows this, so the entry is picked afterwards.
            app.state.update(cx, |state, cx| {
                state.show_entry(other.as_str(), cx);
            });
            cx.update(crate::app::services::clipboard::clear_owned);
            cx.run_until_parked();
            let key = app.pick(cx, "NHQ 100");
            put_focus(&app, cx, on);
            assert!(!(case.meant)(&app, cx, &key), "{} at the start", case.name);
            (case.run)(&app, cx);
            let meant = (case.meant)(&app, cx, &key);
            if meant == (on == On::Sidebar && CHANGES.contains(&case.name)) {
                wrong.push(format!("{} with the focus on {on:?}", case.name));
            }
            if meant {
                (case.back)(&app, cx, &key);
            } else {
                close(&app, cx, &key);
            }
        }
    }
    assert!(wrong.is_empty(), "meant something else: {wrong:#?}");
}

/// The key for the trash belongs to the text in the search field.
#[gpui::test]
fn deleting_what_was_typed_deletes_no_entry(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let key = app.pick(cx, "NHQ 100");
    app.keys(cx, "cmd-f n h q");
    assert_eq!(app.shown(cx).as_ref(), Some(&key));
    app.keys(cx, "cmd-backspace cmd-backspace cmd-backspace");
    let typed = app
        .view
        .read_with(cx, |view, cx| view.search.read(cx).value().to_string());
    assert_eq!(typed, "");
    assert_eq!(app.in_trash(cx, &key), Some(false));
}

/// Return signs in from the list, from the search and from the window, but a
/// button that has the focus takes it as a press.
#[gpui::test]
fn return_signs_in_and_never_past_a_focused_button(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let test = app.pick(cx, "NHQ 100");
    let mut count = 0;
    for on in [On::Shell, On::List, On::Search] {
        put_focus(&app, cx, on);
        app.keys(cx, "enter");
        count += 1;
        assert_eq!(launches().len(), count, "from {on:?}");
        assert_eq!(
            launches().last().map(|(id, _)| id.as_str()),
            Some(test.as_str())
        );
    }

    // A production system asks first.
    app.pick(cx, "NHP 100");
    put_focus(&app, cx, On::List);
    app.keys(cx, "enter");
    assert!(app.view.read_with(cx, |view, _| view.vm.asks()), "it asks");
    assert_eq!(launches().len(), count, "and does not sign in yet");
    app.wait(cx, Duration::from_secs(1));
    // Cancel is the last stop before the fields of the entry.
    put_focus(&app, cx, On::Entry);
    app.keys(cx, "shift-tab");
    press_key(&app, cx, "enter");
    assert_eq!(launches().len(), count, "Return on Cancel signs in nowhere");
    assert!(
        !app.view.read_with(cx, |view, _| view.vm.asks()),
        "the question is answered"
    );
}

/// A key that goes down and up again. A focused button is pressed when the
/// key comes up.
fn press_key(app: &App, cx: &mut TestAppContext, key: &str) {
    app.keys(cx, key);
    let keystroke = gpui::Keystroke::parse_with_os(key, gpui::OperatingSystem::Mac).expect("a key");
    app.see(cx).simulate_event(gpui::KeyUpEvent { keystroke });
    cx.run_until_parked();
}

#[gpui::test]
fn escape_takes_back_one_thing_at_a_time(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.keys(cx, "cmd-f n h");
    app.pick(cx, "NHP 100");
    app.dispatch(cx, &MainPrimary);
    assert!(app.view.read_with(cx, |view, _| view.vm.asks()));
    app.with(cx, |view, window, cx| {
        view.toggle_menu(menu::MenuKind::Entry, &ClickEvent::default(), window, cx);
    });
    let there = |cx: &mut TestAppContext| {
        app.view.read_with(cx, |view, _| {
            (view.menu.is_some(), view.vm.asks(), view.vm.is_searching())
        })
    };
    assert_eq!(there(cx), (true, true, true));
    app.keys(cx, "escape");
    assert_eq!(there(cx), (false, true, true), "the menu first");
    app.keys(cx, "escape");
    assert_eq!(there(cx), (false, false, true), "then the question");
    app.keys(cx, "escape");
    assert_eq!(there(cx), (false, false, false), "then the search");
    let list = app.with(cx, |view, window, _| view.list_focus.is_focused(window));
    assert!(list, "the list has the keyboard after it");
}

#[gpui::test]
fn the_arrows_mean_the_list_or_the_zone_with_the_focus(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let titles = ["Mailbox", "NHD 200", "NHP 100", "NHQ 100", "Ticket portal"];
    let keys = titles.map(|title| app.id(cx, title));
    let order: Vec<EntryKey> = app.view.read_with(cx, |view, _| {
        let list = view.vm.list().expect("a list");
        list.rows().map(|row| row.key.clone()).collect()
    });
    assert_eq!(order.len(), keys.len());
    for on in [On::Shell, On::List, On::Search] {
        put_focus(&app, cx, on);
        app.keys(cx, "home");
        assert_eq!(app.shown(cx).as_ref(), order.first(), "Home from {on:?}");
        app.keys(cx, "down down");
        assert_eq!(app.shown(cx).as_ref(), order.get(2), "Down from {on:?}");
        app.keys(cx, "up");
        assert_eq!(app.shown(cx).as_ref(), order.get(1), "Up from {on:?}");
        app.keys(cx, "end down");
        assert_eq!(app.shown(cx).as_ref(), order.last(), "End from {on:?}");
    }
    put_focus(&app, cx, On::Sidebar);
    app.keys(cx, "down");
    assert_eq!(app.shown(cx).as_ref(), order.last(), "the list stays");
    let cursor = app.view.read_with(cx, |view, _| view.cursors[0]);
    assert_eq!(cursor, Some(1), "the row in the sidebar moves");
}

#[gpui::test]
fn a_letter_starts_a_search_from_the_list_and_from_the_window(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    for on in [On::Shell, On::List] {
        put_focus(&app, cx, on);
        app.keys(cx, "t i c");
        let query = app
            .view
            .read_with(cx, |view, _| view.vm.query().to_string());
        assert_eq!(query, "tic", "typed on {on:?}");
        let searching = app.with(cx, |view, window, cx| view.search_has_focus(window, cx));
        assert!(searching, "the field goes on");
        app.keys(cx, "escape");
    }
    for on in [On::Sidebar, On::Entry] {
        app.pick(cx, "NHQ 100");
        put_focus(&app, cx, on);
        app.keys(cx, "t");
        let searching = app.view.read_with(cx, |view, _| view.vm.is_searching());
        assert!(!searching, "a letter on {on:?} is no search");
    }
}

/// Nothing is done to an entry in the trash but what its page offers.
#[gpui::test]
fn the_keys_leave_an_entry_in_the_trash_alone(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let key = app.pick(cx, "NHQ 100");
    app.keys(cx, "cmd-backspace");
    assert_eq!(app.in_trash(cx, &key), Some(true));
    app.with(cx, |view, window, cx| {
        view.go_to(Place::Trash, window, cx);
        view.pick(&key, window, cx);
    });
    assert_eq!(app.shown(cx).as_ref(), Some(&key));
    app.keys(cx, "cmd-backspace");
    assert_eq!(
        app.in_trash(cx, &key),
        Some(true),
        "it is not deleted for good"
    );
    app.keys(cx, "cmd-e");
    assert_eq!(app.overlay(cx), Overlay::None, "it is not edited");
    app.dispatch(cx, &MoveEntryToGroup);
    assert_eq!(app.overlay(cx), Overlay::None, "or moved");
    let before = copies_of_the_test_system(&app, cx);
    app.dispatch(cx, &DuplicateEntry);
    assert_eq!(copies_of_the_test_system(&app, cx), before, "or doubled");
    app.keys(cx, "cmd-d");
    assert!(!starred(&app, cx, &key), "or starred");
}

/// The entry next to one that was deleted is shown, and the keys mean it at
/// once.
#[gpui::test]
fn the_keys_mean_the_neighbor_of_a_deleted_entry(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let key = app.pick(cx, "NHQ 100");
    app.keys(cx, "cmd-backspace");
    let neighbor = app.id(cx, "NHP 100");
    assert_eq!(app.shown(cx).as_ref(), Some(&neighbor));
    app.keys(cx, "cmd-shift-c");
    assert_eq!(app.copied().as_deref(), Some("pw-nhp"));
    // This vault has no file, and the notice about that has moved the button.
    app.wait(cx, QUESTION_RESTS);
    app.keys(cx, "enter");
    assert!(app.asks(cx), "it asks before production, as always");
    app.keys(cx, "cmd-z");
    assert_eq!(app.in_trash(cx, &key), Some(false), "taken back");
    assert_eq!(app.shown(cx).as_ref(), Some(&key), "and shown again");
}

/// ⌘N on a search without a match starts an entry with that name, in the
/// folder that was shown.
#[gpui::test]
fn a_new_entry_begins_with_what_was_searched_for(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let folder = app.state.read_with(cx, |state, _| {
        let vault = state.open_vault().expect("an open vault");
        let root = &vault.snapshot().root;
        root.groups[0].id.clone()
    });
    app.with(cx, |view, window, cx| {
        view.go_to(Place::Group(folder.clone()), window, cx);
        assert_eq!(
            view.of_a_new_entry(window, cx),
            Some((SharedString::default(), Some(folder.clone())))
        );
    });
    app.keys(cx, "cmd-f z z q");
    let begins = app.with(cx, |view, window, cx| view.of_a_new_entry(window, cx));
    assert_eq!(begins.expect("an entry").0.as_ref(), "zzq");
    app.dispatch(cx, &NewEntry);
    assert!(app.is_editing(cx));
    assert_eq!(app.overlay(cx), Overlay::None);
}

/// While a dialog lies over the window, or no vault is open, the commands of
/// the view are not there.
#[gpui::test]
fn the_commands_go_with_the_view(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHQ 100");
    app.state.update(cx, |state, cx| {
        state.open_overlay(Overlay::VaultSwitcher, cx)
    });
    cx.run_until_parked();
    app.keys(cx, "cmd-y down enter cmd-backspace");
    assert_eq!(launches().len(), 0);
    let key = app.id(cx, "NHQ 100");
    assert_eq!(app.shown(cx).as_ref(), Some(&key), "the list stays");
    assert!(
        app.view
            .read_with(cx, |view, cx| view.revealed_value(
                &key,
                &FieldId::Password,
                cx
            ))
            .is_none(),
        "no password under the dialog"
    );
}

/// Folders in a folder, so that there is something to fold.
fn with_folders() -> VaultDocument {
    vault(|root| {
        new("Mailbox").login("nora", "pw").add(root);
        new("Router").login("nora", "pw2").add(root);
        folder(root, "Private", |group| {
            new("Bank").login("nora", "pw4").add(group);
            folder(group, "Family", |group| {
                new("Portal").login("nora", "pw3").add(group);
            });
        });
    })
}

/// A click on the triangle of a folder. The keys mean the list after it, as
/// after any other click in the sidebar.
#[gpui::test]
fn the_list_has_the_keys_after_a_folder_was_folded(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    app.pick(cx, "Router");
    app.click_on(cx, "fp-place-fold");
    assert!(app.with(cx, |view, window, _| view.list_focus.is_focused(window)));
    app.keys(cx, "home");
    let first = app.view.read_with(cx, |view, _| {
        let list = view.vm.list().expect("a list");
        list.rows().next().map(|row| row.key.clone())
    });
    assert_eq!(app.shown(cx), first, "Home goes to the first row");
}

/// The keys are on a row of the sidebar that a sync takes away. They go on
/// from the last one that is left.
#[gpui::test]
fn the_keys_in_the_sidebar_stay_on_a_row(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    let middle = crate::ui::vm::main::Zone::Middle as usize;
    app.with(cx, |view, window, cx| {
        window.focus(&view.zone_focus[middle].clone(), cx);
        view.cursors[middle] = Some(40);
        view.draw_all(cx);
    });
    app.keys(cx, "up");
    let at = app.view.read_with(cx, |view, _| view.cursors[middle]);
    let rows = app.view.read_with(cx, |view, _| {
        let sidebar = view.vm.sidebar().expect("the places");
        let rows = sidebar.rows.iter();
        rows.filter(|row| row.zone == crate::ui::vm::main::Zone::Middle)
            .filter(|row| !matches!(row.item, crate::ui::vm::main::SidebarItem::Head(_)))
            .count()
    });
    assert_eq!(at, Some(rows - 2), "of {rows} rows");
}
