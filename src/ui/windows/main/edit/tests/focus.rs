//! Where the keyboard is after something went, came back or closed, and what a
//! press means when the lines have moved under it.

use super::super::lists::OwnVerb;
use super::*;
use crate::app::kinds::{KEY_ROLE, KEY_SID};
use crate::keepass::EntryFile;
use std::cell::Cell;
use std::rc::Rc;

impl App {
    fn own_field(&self, cx: &mut TestAppContext, name: &str) -> usize {
        self.form(cx, |form| {
            let own = form.own.iter().find(|own| own.name == name);
            own.expect("the field").number
        })
    }

    /// Whether the keyboard is in a field that is on the page.
    pub(super) fn is_in_a_field(&self, cx: &mut TestAppContext) -> bool {
        self.window
            .update(cx, |_, window, cx| {
                let editor = self.view.read(cx).editor.as_ref().expect("open");
                let mut boxes = editor.boxes.iter();
                boxes.any(|field| field.focus_handle(cx).is_focused(window))
            })
            .expect("the window")
    }

    /// Takes the keyboard out of the fields, to a word in the head.
    pub(super) fn is_beside_the_fields(&self, cx: &mut TestAppContext) {
        self.with(cx, |view, window, cx| {
            let editor = view.editor.as_ref().expect("open");
            window.focus(&editor.focus.place, cx);
        });
        assert!(!self.is_in_a_field(cx));
    }

    fn take_back(&self, cx: &mut TestAppContext, field: impl Into<FormField>) {
        let field = field.into();
        self.with(cx, |view, window, cx| {
            view.take_change_back(&field, window, cx)
        });
    }
}

fn named(name: &str) -> EntryField {
    EntryField::Extra(name.into())
}

#[gpui::test]
fn the_keyboard_stays_in_the_form(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");

    // A name that comes back: the arrow stood beside it.
    let pin = app.own_field(cx, "Phone PIN");
    app.go(cx, Key::OwnName(pin));
    app.typed(cx, "2");
    app.go(cx, EntryField::Title);
    app.take_back(cx, named("Phone PIN2"));
    assert_eq!(app.own_field(cx, "Phone PIN"), pin);
    assert!(app.cursor_is_in(cx, Key::OwnName(pin)));

    // The last field goes, and then a file, which has no input, comes back.
    let last = app.form(cx, |form| form.boxes.last().expect("fields").key.clone());
    let last = match last {
        Key::OwnValue(number) => Key::OwnValue(number),
        _ => Key::OwnValue(pin),
    };
    // Its cross has the keyboard, and goes with it.
    app.is_beside_the_fields(cx);
    app.with(cx, |view, window, cx| view.remove_field(&last, window, cx));
    assert!(app.is_in_a_field(cx));
    app.wait(cx, QUESTION_RESTS);
    app.with(cx, |view, window, cx| {
        let editor = view.editor.as_mut().expect("open");
        let file = EntryFile::new("plan.pdf", vec![1, 2, 3].into()).expect("a file");
        editor.session.add_file(file);
        view.form_changed(window, cx);
    });
    let slot = app.form(cx, |form| {
        let mut slots = form.lines.iter().flatten();
        let file = slots.find(|shown| matches!(shown.slot.field, FormField::File(_)));
        file.expect("the file").slot.clone()
    });
    app.is_beside_the_fields(cx);
    app.with(cx, |view, window, cx| view.remove_file(&slot, window, cx));
    assert!(app.is_in_a_field(cx));
}

/// The menu of an own field gives the keyboard back to what opened it, and
/// does not go into the value.
#[gpui::test]
fn the_menu_of_a_field_goes_back_to_its_word(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    let key = Key::OwnValue(app.own_field(cx, "Branch"));
    let word = |cx: &mut TestAppContext| {
        app.is_focused(cx, |view| {
            let editor = view.editor.as_ref().expect("open");
            editor.at(&key).expect("the field").ends.list.clone()
        })
    };
    app.with(cx, |view, window, cx| {
        view.open_picks(&key, Some(0), window, cx);
    });
    app.keys(cx, "escape");
    assert!(word(cx));
    let branch = app.own_field(cx, "Branch");
    app.with(cx, |view, window, cx| {
        view.open_picks(&key, Some(1), window, cx);
        view.run_own(branch, OwnVerb::Hide, window, cx);
    });
    assert!(word(cx), "the field is another one now");
}

/// The second half of a double click on the cross of a field is over the next
/// one, which has moved up.
#[gpui::test]
fn a_double_click_removes_one_field(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    let removes = |cx: &mut TestAppContext| {
        let first = app.form(cx, |form| form.own.first().map(|own| own.number));
        let key = Key::OwnValue(first.expect("a field"));
        app.with(cx, |view, window, cx| view.remove_field(&key, window, cx));
        app.form(cx, |form| form.own.len())
    };
    assert_eq!(removes(cx), 1);
    assert_eq!(removes(cx), 1, "nobody meant this one");
    app.wait(cx, QUESTION_RESTS);
    assert_eq!(removes(cx), 0);

    // The same for the lines of what is gone.
    app.wait(cx, QUESTION_RESTS);
    app.take_back(cx, named("Branch"));
    app.take_back(cx, named("Phone PIN"));
    assert_eq!(app.form(cx, |form| form.own.len()), 1);
}

/// A sync puts another folder into the list. The mark stays on the one it was
/// on, and a press that was on its way takes none.
#[gpui::test]
fn a_new_folder_does_not_move_the_mark(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    let folder = |cx: &mut TestAppContext| {
        let id = app.form(cx, |form| form.session.folder().to_string());
        app.view.read_with(cx, |view, cx| view.folder_name(&id, cx))
    };
    let was = folder(cx);
    app.with(cx, |view, window, cx| view.open_places(window, cx));
    let row = |cx: &mut TestAppContext, name: &str| {
        app.view.read_with(cx, |view, cx| {
            let mut rows = view.places(cx).into_iter();
            rows.position(|id| view.folder_name(&id, cx).is_some_and(|it| it == name))
        })
    };
    let home = row(cx, "Home").expect("the folder");
    app.with(cx, |view, window, cx| view.move_in_places(home, window, cx));
    let top = app.view.read_with(cx, |view, cx| view.top_folder(cx));
    app.state.update(cx, |state, cx| {
        state.add_folder(&top, "Attic", cx).expect("a folder");
    });
    cx.run_until_parked();
    assert_eq!(row(cx, "Home"), Some(home + 1), "it has moved down");
    assert!(app.form(cx, |form| {
        matches!(form.open, Some(Open::Places { at, .. }) if at == home + 1)
    }));
    let picks = |cx: &mut TestAppContext| {
        app.with(cx, |view, window, cx| {
            let pick = crate::ui::ds::components::main_window::PlacePick::Place(home + 1);
            view.pick_place(pick, window, cx);
        });
    };
    picks(cx);
    assert_eq!(folder(cx), was, "the list had just moved");
    app.wait(cx, QUESTION_RESTS);
    picks(cx);
    assert_eq!(folder(cx).as_deref(), Some("Home"));
}

/// An SID gets its capitals, and the cursor stays where somebody types.
#[gpui::test]
fn capitals_leave_the_cursor_there(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.edit_entry(cx, "NHQ 100");
    let sid = EntryField::Extra(KEY_SID.into());
    let at = |cx: &mut TestAppContext| {
        app.view.read_with(cx, |view, cx| {
            let editor = view.editor.as_ref().expect("open");
            let field = editor.at(&sid.clone().into()).expect("the field");
            field.line().expect("a line").read(cx).cursor()
        })
    };
    app.go(cx, sid.clone());
    app.typed(cx, "nhq");
    assert_eq!((app.input(cx, sid.clone()).as_str(), at(cx)), ("NHQ", 3));
    app.keys(cx, "home right");
    app.typed(cx, "x");
    assert_eq!((app.input(cx, sid.clone()).as_str(), at(cx)), ("NXHQ", 2));
}

/// A field with choices has no cursor, and the page goes to it all the same.
#[gpui::test]
fn tab_brings_a_choice_into_view(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.edit_entry(cx, "NHQ 100");
    let role = Key::from(EntryField::Extra(KEY_ROLE.into()));
    app.with(cx, |view, window, cx| {
        let editor = view.editor.as_ref().expect("open");
        let end = -editor.scroll.max_offset().y;
        editor.scroll.set_offset(gpui::point(gpui::px(0.), end));
        view.go_to_field(&role, window, cx);
    });
    app.see(cx);
    let (seen, page) = app.form(cx, |form| {
        let field = form.at(&role).expect("the field");
        (field.seen.get().expect("it is drawn"), form.scroll.bounds())
    });
    assert!(seen.top() >= page.top() && seen.bottom() <= page.bottom());
    assert!(app.form(cx, |form| form.last.as_ref() == Some(&role)));
}

/// What stands at the end of a field is another element once the cursor has
/// left it, and Tab has to get past it all the same.
#[gpui::test]
fn tab_goes_on_from_a_secret_somebody_typed(cx: &mut TestAppContext) {
    let app = open(cx, family());
    for shows in [false, true] {
        app.edit_entry(cx, "Savings");
        app.go(cx, EntryField::Password);
        if shows {
            app.eye(cx, EntryField::Password);
        }
        app.typed(cx, "7");
        // The arrow, the eye, the copy button, the die and its rule.
        for tool in 0..5 {
            app.keys(cx, "tab");
            assert!(!app.is_in_a_field(cx), "{shows} {tool}");
        }
        app.keys(cx, "tab");
        assert!(app.cursor_is_in(cx, EntryField::OneTimeCode), "{shows}");
        app.leave_the_editor(cx);
    }

    // A key that is right gets its dots when the cursor leaves it, and the
    // cross behind it keeps the keyboard.
    let code = Key::from(EntryField::OneTimeCode);
    app.edit_entry(cx, "Mailbox");
    app.with(cx, |view, window, cx| {
        view.add_field(crate::app::editor::Addition::OneTimeCode, window, cx);
    });
    app.typed(cx, "JBSWY3DPEHPK3PXP");
    app.keys(cx, "tab");
    assert!(app.form(cx, |form| form.at(&code).is_some_and(|it| it.secret)));
    app.wait(cx, QUESTION_RESTS);
    app.hold(cx, "space", 0);
    assert!(app.form(cx, |form| !form.has(&code)), "the cross");
}

/// Whoever opens an eye with the keyboard can close it again.
#[gpui::test]
fn the_keyboard_stays_on_the_eye(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    app.go(cx, EntryField::Password);
    app.keys(cx, "tab");
    for shows in [true, false, true] {
        app.hold(cx, "space", 0);
        assert_eq!(app.form(cx, |form| form.shown.is_some()), shows);
        assert!(!app.is_in_a_field(cx));
    }
    assert!(app.form(cx, |form| form.changes().is_empty()));
}

/// The arrow goes when the value is as it was, whoever put it back. Whoever was
/// on it is in the field they were in before.
#[gpui::test]
fn a_keyboard_that_is_lost_comes_back(cx: &mut TestAppContext) {
    let password = EntryField::Password;
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    app.go(cx, password.clone());
    app.eye(cx, password.clone());
    app.typed(cx, "2");
    app.keys(cx, "tab");
    assert!(!app.is_in_a_field(cx), "the arrow");
    app.with(cx, |view, window, cx| {
        let editor = view.editor.as_mut().expect("open");
        editor.session.set_text(password.clone(), "pw-bank");
        view.lay_out_form(window, cx);
    });
    assert!(app.cursor_is_in(cx, password.clone()));
    let password = Key::from(password);
    assert!(
        app.form(cx, |form| form.cursor == Some(password)),
        "it knows"
    );
}

/// A field with choices has no caret that blinks, and with that nothing that
/// asks for another frame. The page goes to it all the same.
#[gpui::test]
fn a_choice_has_the_keyboard_back(cx: &mut TestAppContext) {
    let field = EntryField::Extra(KEY_ROLE.into());
    let role = Key::from(field.clone());
    let app = open(cx, consultant());
    app.edit_entry(cx, "NHQ 100");
    let was = app.form(cx, |form| form.session.text(field.clone()).to_string());
    let put = |cx: &mut TestAppContext, text: &str| {
        app.with(cx, |view, window, cx| {
            let editor = view.editor.as_mut().expect("open");
            editor.session.set_text(field.clone(), text);
            view.lay_out_form(window, cx);
        });
    };
    put(cx, if was == "DEV" { "QAS" } else { "DEV" });
    app.with(cx, |view, window, cx| view.go_to_field(&role, window, cx));
    app.keys(cx, "tab");
    assert!(!app.cursor_is_in(cx, field.clone()), "the arrow");
    let told = Rc::new(Cell::new(false));
    let _tells = app.with(cx, |view, window, cx| {
        let editor = view.editor.as_ref().expect("open");
        let focus = editor.at(&role).expect("the field").focus_handle(cx);
        let told = told.clone();
        window.on_focus_in(&focus, cx, move |_, _| told.set(true))
    });
    put(cx, &was);
    assert!(app.cursor_is_in(cx, field.clone()));
    assert!(told.get(), "and the page knows");
}
