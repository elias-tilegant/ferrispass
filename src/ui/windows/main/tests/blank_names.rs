//! Other programs write a vault too, and a name in it can be empty or have
//! nothing in it that shows. A part of the window that is read out by its name
//! panics without one, so the words for "no name" have to get there first.

use super::*;

#[gpui::test]
fn a_field_without_a_name_does_not_end_the_app(cx: &mut TestAppContext) {
    let vault = vault(|root| {
        for (title, name) in [("Empty", ""), ("Unseen", "\u{202e}")] {
            new(title).login("nora", "pw").field(name, "417").add(root);
        }
    });
    let app = open(cx, vault);
    app.lock_screen_is_gone(cx);
    app.with(cx, |view, window, cx| view.focus_list(window, cx));
    app.keys(cx, "home down end");
    assert!(app.at(cx, "fp-sheet-entry").is_some());
}
