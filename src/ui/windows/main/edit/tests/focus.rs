//! Where the keyboard is after something went, came back or closed, and what a
//! press means when the lines have moved under it.

use super::super::lists::OwnVerb;
use super::*;
use crate::app::kinds::{KEY_ROLE, KEY_SID};
use crate::keepass::EntryFile;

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

    fn take_back(&self, cx: &mut TestAppContext, field: impl Into<FormField>) {
        let field = field.into();
        self.with(cx, |view, window, cx| view.take_back(&field, window, cx));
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
            editor.at(&key).expect("the field").tool.clone()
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
        state.create_group(&top, "Attic", cx).expect("a folder");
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
