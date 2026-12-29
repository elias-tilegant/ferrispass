//! The fields of the form, and those that come and go.

use std::rc::Rc;

use gpui::Task;

use super::*;
use crate::app::editor::{Addition, Remark};
use crate::ui::ds::components::main_window::heard;
use crate::ui::windows::main::edit::lists::OwnVerb;
use crate::ui::windows::main::tests::path;
use crate::ui::windows::panel::tests::run_in_own_home;

impl App {
    pub(super) fn add(&self, cx: &mut TestAppContext, addition: Addition) {
        self.with(cx, |view, window, cx| view.add_field(addition, window, cx));
    }

    /// The own fields as the form has them: name, value, hidden.
    fn own(&self, cx: &mut TestAppContext) -> Vec<(String, String, bool)> {
        self.form(cx, |form| {
            let extras = form.session.fields().custom_fields.iter();
            extras
                .map(|extra| (extra.key.clone(), extra.value.clone(), extra.protected))
                .collect()
        })
    }

    fn number_of(&self, cx: &mut TestAppContext, name: &str) -> usize {
        self.form(cx, |form| {
            let own = form.own.iter().find(|own| own.name == name);
            own.expect("the field").number
        })
    }

    fn run_own(&self, cx: &mut TestAppContext, name: &str, verb: OwnVerb) {
        let number = self.number_of(cx, name);
        self.with(cx, |view, window, cx| {
            view.run_own(number, verb, window, cx);
        });
    }
}

/// Return goes on to the next field and never saves. A text that is marked
/// stays.
#[gpui::test]
fn return_goes_on_and_does_not_save(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.keys(cx, "cmd-a");
    let order = [
        EntryField::Url,
        EntryField::Username,
        EntryField::Password,
        EntryField::Notes,
    ];
    for field in order {
        app.keys(cx, "enter");
        let at = app.form(cx, |form| match &form.cursor {
            Some(Key::Field(FormField::Entry(at))) => format!("{at:?}"),
            Some(_) => "an own field".into(),
            None => "nowhere".into(),
        });
        assert_eq!(at, format!("{field:?}"));
    }
    app.keys(cx, "enter");
    assert!(app.value(cx, EntryField::Notes).contains('\n'));
    assert!(app.is_editing(cx));
    assert_eq!(app.value(cx, EntryField::Title), "MailboxX");
}

/// One that is held goes on by one field, or nobody could say where it ends.
#[gpui::test]
fn a_held_return_goes_on_by_one(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.hold(cx, "enter", 5);
    assert!(app.cursor_is_in(cx, EntryField::Url));
}

/// The input shows what the model makes of a text: capitals in the name of a
/// system.
#[gpui::test]
fn the_input_shows_what_is_kept_of_a_text(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.edit_entry(cx, "NHQ 100");
    let sid = EntryField::Extra(crate::app::kinds::KEY_SID.into());
    app.go(cx, sid.clone());
    app.keys(cx, "cmd-a");
    app.typed(cx, "nh");
    assert_eq!(app.input(cx, sid.clone()), "NH");
    app.typed(cx, "x");
    assert_eq!(
        app.input(cx, sid.clone()),
        "NHX",
        "the cursor is at the end"
    );
    assert_eq!(app.value(cx, sid), "NHX");
}

/// Who leaves a field sees its text from the start. Another app in front does
/// not count: they come back to where they were.
#[gpui::test]
fn a_long_text_shows_its_start_again(cx: &mut TestAppContext) {
    let app = open(cx, family());
    let to_the_front = |cx: &mut TestAppContext| {
        app.with(cx, |_, window, _| window.activate_window());
        cx.run_until_parked();
    };
    let at = |cx: &mut TestAppContext| {
        app.view.read_with(cx, |view, cx| {
            let editor = view.editor.as_ref().expect("the editor is open");
            let field = editor.at(&Editor::name()).expect("the name");
            field.line().expect("a line").read(cx).cursor()
        })
    };
    to_the_front(cx);
    app.edit_entry(cx, "Savings");
    app.typed(cx, "X");
    assert_eq!(at(cx), "SavingsX".len());
    app.see(cx).deactivate_window();
    assert_eq!(at(cx), "SavingsX".len());
    to_the_front(cx);
    app.keys(cx, "tab");
    assert_eq!(at(cx), 0);
}

/// The three fields of a server show what is saved, whichever of them it was
/// typed into.
#[gpui::test]
fn an_address_and_its_port_stay_together(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            let server = new("Attic").login("root", "pw-attic");
            server.url("ssh://attic.example").add(root);
        }),
    );
    app.edit_entry(cx, "Attic");
    app.go(cx, Key::Field(FormField::Address));
    app.typed(cx, ":2222");
    assert_eq!(
        app.input(cx, Key::Field(FormField::Address)),
        "attic.example:2222"
    );
    assert_eq!(
        app.input(cx, Key::Field(FormField::Port)),
        "2222",
        "at once"
    );

    app.go(cx, Key::Field(FormField::Port));
    app.typed(cx, "299");
    assert_eq!(
        app.input(cx, Key::Field(FormField::Port)),
        "22222",
        "no port is longer"
    );
    assert_eq!(
        app.input(cx, Key::Field(FormField::Address)),
        "attic.example"
    );
    assert_eq!(app.value(cx, EntryField::Url), "ssh://attic.example:22222");

    // A letter is none of it, and the next digit goes where that was typed.
    app.keys(cx, "cmd-a");
    app.typed(cx, "22");
    app.keys(cx, "home right");
    app.typed(cx, "a5");
    assert_eq!(app.input(cx, Key::Field(FormField::Port)), "252");
}

/// What SAP GUI cannot be started with is said once somebody is done with it.
#[gpui::test]
fn a_value_sap_gui_cannot_take_has_a_hint(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.edit_entry(cx, "NHD 200");
    let notes = |cx: &mut TestAppContext| app.at(cx, "fp-edit-note").is_some();
    assert!(!notes(cx));
    app.go(cx, EntryField::Username);
    app.typed(cx, "&");
    assert!(!notes(cx), "not while it is typed");
    app.go(cx, EntryField::Notes);
    assert!(notes(cx));
}

/// Tab goes through everything there is and comes back, and never gets stuck
/// in a field.
#[gpui::test]
fn tab_reaches_every_field(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    let mut wanted: Vec<usize> = app.form(cx, |form| form.boxes.iter().map(|it| it.id).collect());
    for _ in 0..60 {
        app.keys(cx, "tab");
        let now = app.window.update(cx, |_, window, cx| {
            let editor = app.view.read(cx).editor.as_ref().expect("open");
            let boxes = editor.boxes.iter();
            let mut at = boxes.filter(|field| field.focus_handle(cx).is_focused(window));
            at.next().map(|field| field.id)
        });
        let now = now.expect("the window");
        wanted.retain(|id| Some(*id) != now);
    }
    assert_eq!(wanted, Vec::<usize>::new());
}

/// Everything one can do with a field of one's own.
#[gpui::test]
fn an_own_field_is_named_hidden_and_removed(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    let number = app.number_of(cx, "Phone PIN");
    app.run_own(cx, "Phone PIN", OwnVerb::Rename);
    assert!(app.cursor_is_in(cx, Key::OwnName(number)));
    app.typed(cx, " 2");
    assert_eq!(app.form(cx, |form| form.changes().len()), 1);
    let branch = app.number_of(cx, "Branch");
    assert_eq!(app.input(cx, Key::OwnValue(branch)), "Harbor");
    app.run_own(cx, "Branch", OwnVerb::Hide);
    assert!(app.is_masked(cx, Key::OwnValue(branch)));
    assert_eq!(
        app.own(cx),
        [
            ("Branch".into(), "Harbor".into(), true),
            ("Phone PIN 2".into(), "0000".into(), true),
        ]
    );
    // The one above it goes, and it keeps its input and its value.
    app.run_own(cx, "Branch", OwnVerb::Remove);
    assert_eq!(app.own(cx), [("Phone PIN 2".into(), "0000".into(), true)]);
    assert_eq!(app.number_of(cx, "Phone PIN 2"), number);
    app.wait(cx, QUESTION_RESTS);
    let gone = FormField::from(EntryField::Extra("Branch".into()));
    app.with(cx, |view, window, cx| {
        view.take_change_back(&gone, window, cx)
    });
    assert_eq!(app.own(cx).len(), 2);
}

/// A field that was added goes to its name first, and one without a name is
/// not saved.
#[gpui::test]
fn a_new_field_needs_a_name(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.add(cx, Addition::OwnField);
    // A mark without a width, which nobody can see.
    app.typed(cx, "\u{200b}");
    app.keys(cx, "enter");
    app.typed(cx, "blue");
    app.keys(cx, "cmd-s");
    assert!(app.is_editing(cx));
    assert_eq!(app.form(cx, |form| form.judged.len()), 1, "it is marked");
    app.keys(cx, "cmd-a");
    app.typed(cx, "Color");
    app.keys(cx, "cmd-s");
    assert_eq!(app.own(cx), [("Color".into(), "blue".into(), false)]);
    assert!(app.form(cx, |form| form.judged.is_empty()));
}

/// A name that nobody can see is none, also before there is a value. The file
/// would get a field that no list shows.
#[gpui::test]
fn a_name_that_nobody_can_see_is_none(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.add(cx, Addition::OwnField);
    let number = app.form(cx, |form| form.own.last().expect("the field").number);
    let name = Key::OwnName(number);
    app.typed(cx, "\u{200b}");
    app.go(cx, EntryField::Title);
    assert!(app.form(cx, |form| form.judged.contains(&name)));
    app.keys(cx, "cmd-s");
    assert!(app.is_editing(cx) && app.cursor_is_in(cx, name));
}

/// A field that the file has without a name is marked like one from here, once
/// the cursor was in its value. That is no reason not to save something else.
#[gpui::test]
fn a_field_from_the_file_needs_a_name_as_well(cx: &mut TestAppContext) {
    let odd = vault(|root| {
        new("Alarm").add(root);
        new("Odd").field("", "4711").add(root);
    });
    let app = open(cx, odd);
    app.pick(cx, "Alarm");
    let odd = app.id(cx, "Odd");
    app.with(cx, |view, window, cx| {
        let session = view.state.read(cx).open_editor(odd.as_str());
        view.begin(session.expect("the entry"), window, cx);
    });
    let says = |cx: &mut TestAppContext| {
        let said = heard::again(&mut app.see(cx));
        said.iter()
            .any(|it| it.texts().contains(&"This field needs a name."))
    };
    assert!(!says(cx), "nobody was there yet");
    let number = app.form(cx, |form| form.own[0].number);
    app.go(cx, Key::OwnValue(number));
    assert!(!says(cx));
    app.go(cx, EntryField::Title);
    assert!(says(cx));
    app.typed(cx, "X");
    assert!(app.form(cx, |form| form.calm().is_none()));
    app.keys(cx, "cmd-s");
    assert_eq!(app.titles(cx), ["Alarm", "OddX"]);
}

/// A date is written as the language does it.
#[gpui::test]
fn a_date_is_read_and_removed(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.add(cx, Addition::ValidUntil);
    assert!(app.cursor_is_in(cx, EntryField::Expires));
    let written = written_date(
        chrono::NaiveDate::from_ymd_opt(2031, 3, 9).expect("a day"),
        current_language(),
    );
    app.typed(cx, &written);
    let day = app.form(cx, |form| form.session.valid_until());
    assert_eq!(day, chrono::NaiveDate::from_ymd_opt(2031, 3, 9));
    app.with(cx, |view, window, cx| {
        view.remove_field(&EntryField::Expires.into(), window, cx);
    });
    assert!(app.form(cx, |form| form.changes().is_empty()));

    // One that nobody can read is not in the form of the model, and still
    // something that would be lost.
    app.add(cx, Addition::ValidUntil);
    app.typed(cx, "soon");
    let changes = app.form(cx, |form| form.changes());
    assert!(changes == [EntryField::Expires.into()]);
    app.keys(cx, "escape");
    assert!(app.asks_to_save(cx));
}

/// Files are read once they are chosen, and what is chosen for one form does
/// not get into the next.
#[gpui::test]
fn files_are_added_and_removed(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    let there = saved.folder.path().join("contract.txt");
    std::fs::write(&there, b"signed").expect("a file");
    let choose = |app: &App, cx: &mut TestAppContext, late: bool| {
        let there = there.clone();
        app.view.update(cx, |view, _| {
            view.host.choose_files = Rc::new(move |_, cx| {
                let there = there.clone();
                let timer = cx
                    .background_executor()
                    .timer(std::time::Duration::from_secs(9));
                if late {
                    cx.background_spawn(async move {
                        timer.await;
                        vec![there]
                    })
                } else {
                    Task::ready(vec![there])
                }
            });
        });
    };
    choose(app, cx, true);
    app.edit_entry(cx, "Mailbox");
    app.add(cx, Addition::File);
    app.keys(cx, "escape");
    app.edit_entry(cx, "Alarm");
    app.wait(cx, std::time::Duration::from_secs(10));
    assert!(app.form(cx, |form| form.session.files().is_empty()));
    app.keys(cx, "escape");

    choose(app, cx, false);
    app.edit_entry(cx, "Mailbox");
    app.add(cx, Addition::File);
    assert_eq!(app.form(cx, |form| form.session.files().len()), 1);
    let just_moved = |cx: &mut TestAppContext| {
        app.with(cx, |view, _, cx| {
            view.lines_moved_since(cx.background_executor().now())
        })
    };
    assert!(just_moved(cx), "it can stand over another one");
    app.wait(cx, QUESTION_RESTS);
    assert!(!just_moved(cx));
    app.keys(cx, "cmd-s");
    assert!(!app.is_editing(cx));
    app.wait(cx, QUESTION_RESTS);

    app.edit_entry(cx, "Mailbox");
    let slot = app.form(cx, |form| {
        let mut slots = form.lines.iter().flatten();
        let file = slots.find(|shown| matches!(shown.slot.field, FormField::File(_)));
        file.expect("the file").slot.clone()
    });
    app.with(cx, |view, window, cx| view.remove_file(&slot, window, cx));
    assert!(app.form(cx, |form| form.session.files().is_empty()));
    assert!(app.at(cx, "fp-edit-removed").is_some(), "with a way back");
    app.wait(cx, QUESTION_RESTS);
    app.is_beside_the_fields(cx);
    app.with(cx, |view, window, cx| {
        view.take_change_back(&slot.field, window, cx);
    });
    assert_eq!(app.form(cx, |form| form.session.files().len()), 1);
    assert!(app.is_in_a_field(cx), "its arrow is gone");
}

/// A change in a shared vault is one for everybody who gets to it. The form says
/// so before anybody saves, and says nothing of the kind about one's own vault.
#[gpui::test]
fn the_form_says_whom_a_change_reaches(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "the_form_says_whom_a_change_reaches") {
        return;
    }
    let app = open(cx, family());
    let shown = path("Work");
    for (shared, title) in [(false, "Mailbox"), (true, "Savings"), (false, "Alarm")] {
        match shared {
            true => AppState::share_for_test(&shown),
            false => AppState::share_no_more_for_test(&shown),
        }
        app.edit_entry(cx, title);
        let words = tr!("main.edit.applies_to", vault = "Work");
        let heard = heard::again(&mut app.see(cx));
        let says = heard.iter().any(|node| node.value == words.as_ref());
        assert_eq!(says, shared, "{title}");
        let line = app.at(cx, "fp-edit-reaches");
        assert_eq!(line.is_some(), shared, "{title}");
        app.keys(cx, "escape");
        assert!(!app.is_editing(cx));
    }
}

/// What goes into the field for one-time codes is said below it while the
/// entry has none: not the six digits, but the long key. The sentence stays
/// while somebody types, so nothing moves, and then what became of the key
/// takes its place. A key the entry has already needs no such help. It is no
/// warning and has no sign of one.
#[gpui::test]
fn the_field_for_a_key_says_what_goes_in(cx: &mut TestAppContext) {
    let app = open(cx, family());
    let where_it_is = tr!("main.edit.key_where");
    let recognized = Remark::KeyRecognized.text();
    let says = |cx: &mut TestAppContext, words: &str| {
        let heard = heard::again(&mut app.see(cx));
        heard.iter().filter(|node| node.value == words).count()
    };
    app.edit_entry(cx, "Mailbox");
    assert_eq!(says(cx, &where_it_is), 0, "the entry has no such field");
    app.add(cx, Addition::OneTimeCode);
    app.go(cx, EntryField::OneTimeCode);
    assert_eq!(says(cx, &where_it_is), 1);
    assert!(app.at(cx, "fp-edit-sign").is_none(), "nothing is wrong yet");
    app.typed(cx, "JBSWY3DPEHPK3PXP");
    assert_eq!(says(cx, &where_it_is), 1, "it stays under the hands");
    app.go(cx, EntryField::Username);
    assert_eq!(says(cx, &where_it_is), 0);
    assert_eq!(says(cx, recognized.as_ref()), 1);
    app.go(cx, EntryField::OneTimeCode);
    app.keys(cx, "cmd-a backspace");
    app.typed(cx, "418203");
    app.go(cx, EntryField::Username);
    assert_eq!(says(cx, &where_it_is), 0, "what is wrong with it is said");
    assert!(app.at(cx, "fp-edit-sign").is_some());
}
