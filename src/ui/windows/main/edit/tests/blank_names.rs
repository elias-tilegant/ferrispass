//! Names from other programs that are empty or have nothing in them that
//! shows. The form opens on them and stays open, whatever somebody does to
//! what has no name.

use super::*;
use crate::app::editor::Addition;
use crate::ui::vm::main::Place;
use crate::ui::vm::panel::display_untrusted;
use crate::ui::windows::main::tests::blank_names::{BLANK, nameless};

/// Whether there is something to read without the marks nobody sees.
fn can_be_read(name: &str) -> bool {
    !display_untrusted(name).trim().is_empty()
}

impl App {
    /// Whatever the form shows or says is gone has a name.
    fn has_words_for_all(&self, cx: &mut TestAppContext, blank: &str) {
        let folders = self.view.read_with(cx, |view, cx| {
            let editor = view.editor.as_ref().expect("the editor is open");
            let shown = editor.lines.iter().flatten().map(|it| &it.slot.field);
            let gone = editor.changes();
            for field in shown.chain(&gone) {
                assert!(can_be_read(&editor.label(field)), "{blank:?}");
            }
            // One that came in elsewhere and was never in this form.
            let unknown = EntryField::Extra(blank.into()).into();
            assert!(can_be_read(&editor.label(&unknown)), "{blank:?}");
            let folders = view.folders(cx).expect("an open vault").folders;
            let names = folders.iter().filter_map(|it| view.folder_name(&it.id, cx));
            names.collect::<Vec<_>>()
        });
        assert!(!folders.is_empty());
        assert!(folders.iter().all(|name| can_be_read(name)), "{blank:?}");
    }

    /// Goes through everything in the form that names something.
    fn sees_all_of_the_form(&self, cx: &mut TestAppContext, blank: &str) {
        let same = self.form(cx, |form| form.changes().is_empty());
        assert!(same, "{blank:?}: nobody has changed anything");
        self.has_words_for_all(cx, blank);
        // The list of the folders, also while one is searched for or made.
        self.with(cx, |view, window, cx| view.open_places(window, cx));
        self.keys(cx, "down down up cmd-shift-n");
        while self.form(cx, |form| form.open.is_some()) {
            self.keys(cx, "escape");
        }
        self.with(cx, |view, window, cx| {
            view.add_field(Addition::OwnField, window, cx);
        });

        // Everything that can go is taken away, and stands there as removed.
        let removable = |cx: &mut TestAppContext| {
            self.form(cx, |form| {
                let lines = form.lines.iter().flatten();
                let mut removable = lines.filter(|shown| shown.slot.removable);
                removable.next().map(|shown| shown.slot.clone())
            })
        };
        for _ in 0..12 {
            let Some(slot) = removable(cx) else {
                break;
            };
            // A press right after a line went does nothing.
            self.wait(cx, QUESTION_RESTS);
            self.with(cx, |view, window, cx| match &slot.field {
                FormField::File(_) => view.remove_file(&slot, window, cx),
                field => {
                    let key = view.editor.as_ref().and_then(|form| form.key_of(field));
                    view.remove_field(&key.expect("a field"), window, cx);
                }
            });
        }
        assert!(removable(cx).is_none(), "{blank:?}");
        self.has_words_for_all(cx, blank);
        self.keys(cx, "escape");
        self.answers(cx, "cmd-backspace");
    }
}

#[gpui::test]
fn no_blank_name_ends_the_form(cx: &mut TestAppContext) {
    let app = open_locked(cx);
    for blank in BLANK {
        app.unlock(cx, "Work", nameless(blank));
        app.lock_screen_is_gone(cx);
        app.with(cx, |view, window, cx| {
            view.go_to(Place::AllItems, window, cx)
        });
        let entries = app.state.read_with(cx, |state, _| {
            let vault = state.open_vault().expect("an open vault");
            let live = vault.snapshot().live_entries();
            live.iter()
                .map(|entry| entry.id.clone())
                .collect::<Vec<_>>()
        });
        for id in entries {
            app.wait(cx, QUESTION_RESTS);
            app.with(cx, |view, window, cx| {
                let vault = view.session.expect("a vault").session();
                view.pick(&EntryKey::new(vault, &id), window, cx);
                view.focus_list(window, cx);
            });
            app.keys(cx, "cmd-e");
            assert!(app.is_editing(cx), "{blank:?}");
            app.sees_all_of_the_form(cx, blank);
            assert!(!app.is_editing(cx), "{blank:?}");
        }
        app.lock(cx);
    }
}
