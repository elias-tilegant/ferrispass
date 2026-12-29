//! The smallest window with large text and long names: what hangs in the entry
//! shows as a whole, and the bar keeps its verbs.

use gpui::{Bounds, Pixels, px, size};

use super::*;
use crate::app::kinds::KEY_ROLE;
use crate::app::settings::{TextSize, ThemeChoice};
use crate::i18n::{Language, shown_in};
use crate::keepass::SaveTrouble;
use crate::ui::ds;

const LONG: &str = "Verwaltung der Eigentümergemeinschaft Hafenstraße 12 bis 18";

/// A vault with more folders than fit, some of them deep, and names that are
/// as long as people make them.
fn long_names() -> VaultDocument {
    fn deeper(group: &mut ::keepass::db::GroupMut<'_>, levels: usize) {
        if levels > 0 {
            folder(group, &format!("{LONG}, {levels}"), |inside| {
                deeper(inside, levels - 1)
            });
        }
    }
    vault(|root| {
        new(LONG)
            .login("nora.weiss-von-der-heide@hausverwaltung.example", "pw")
            .url("https://portal.hausverwaltung.example/anmelden")
            .secret(LONG, "0000")
            .field("Zählernummer", "4711")
            .add(root);
        new("System")
            .login("NWEISS", "pw")
            .system("nhq-ci.nordhafen.example", "100")
            .add(root);
        deeper(root, 12);
        for at in 0..40 {
            folder(root, &format!("{at} {LONG}"), |_| {});
        }
    })
}

fn small(cx: &mut TestAppContext) -> App {
    let app = open(cx, long_names());
    cx.update(|cx| ds::apply_choice(ThemeChoice::Light, TextSize::Large, None, cx));
    app.see(cx).simulate_resize(size(px(900.), px(600.)));
    app.wait(cx, QUESTION_RESTS);
    app
}

fn is_within(inner: Bounds<Pixels>, outer: Bounds<Pixels>) -> bool {
    let half = px(0.5);
    inner.left() >= outer.left() - half
        && inner.right() <= outer.right() + half
        && inner.top() >= outer.top() - half
        && inner.bottom() <= outer.bottom() + half
}

#[gpui::test]
fn every_list_shows_as_a_whole(cx: &mut TestAppContext) {
    let app = small(cx);
    type Opens = fn(&mut MainView, &mut Window, &mut Context<MainView>);
    let lists: [(&str, &str, Opens); 5] = [
        ("kinds", LONG, |view, window, cx| {
            view.open_kinds(Some(0), window, cx)
        }),
        ("folders", LONG, |view, window, cx| {
            view.open_places(window, cx)
        }),
        ("rule", LONG, |view, window, cx| {
            view.open_rule(Some(0), window, cx)
        }),
        ("menu", LONG, |view, window, cx| {
            let own = &view.editor.as_ref().expect("open").own;
            let key = Key::OwnValue(own.first().expect("an own field").number);
            view.open_picks(&key, Some(0), window, cx)
        }),
        ("roles", "System", |view, window, cx| {
            let key = EntryField::Extra(KEY_ROLE.into()).into();
            view.open_picks(&key, Some(0), window, cx)
        }),
    ];
    for (name, title, opens) in lists {
        app.edit_entry(cx, title);
        app.with(cx, opens);
        for _ in 0..3 {
            app.wait(cx, QUESTION_RESTS);
        }
        let list = app.at(cx, "fp-drop-list").expect(name);
        let entry = app.at(cx, "fp-entry-column").expect("the entry");
        let bar = app.at(cx, "fp-edit-bar").expect("the bar");
        assert!(is_within(list, entry), "{name}: {list:?} in {entry:?}");
        assert!(list.top() >= bar.bottom(), "{name}: {list:?} over {bar:?}");
        app.keys(cx, "escape");
        app.leave_the_editor(cx);
    }
}

/// Each state of the bar has all of its verbs inside the entry.
#[gpui::test]
fn the_bar_keeps_its_verbs(cx: &mut TestAppContext) {
    let app = small(cx);
    let whole = |cx: &mut TestAppContext, state: &str| {
        app.wait(cx, QUESTION_RESTS);
        let bar = app.at(cx, "fp-entry-zone").expect("the zone");
        for part in ["fp-edit-verbs", "fp-save-button", "fp-quiet-verb"] {
            let part = app.at(cx, part).expect(part);
            assert!(is_within(part, bar), "{state}: {part:?} in {bar:?}");
        }
    };
    app.edit_entry(cx, LONG);
    whole(cx, "open");
    app.typed(cx, "X");
    whole(cx, "changed");
    app.keys(cx, "escape");
    whole(cx, "asks");
    app.keys(cx, "escape cmd-s");
    whole(cx, "failed");
    // The longest word the last button has, and it is not cut to "Save".
    for language in [Language::English, Language::German] {
        shown_in::with(language, || {
            app.state.update(cx, |state, cx| {
                state.pretend_the_reason_is(SaveTrouble::BothChanged, cx);
            });
            whole(cx, "to choose");
            let height = |cx: &mut TestAppContext, part| app.at(cx, part).expect(part).size.height;
            let (verbs, save) = (height(cx, "fp-edit-verbs"), height(cx, "fp-save-button"));
            assert!(verbs < save * 2., "{language:?}: two rows, {verbs:?}");
            app.state.update(cx, |state, cx| {
                state.pretend_the_reason_is(SaveTrouble::NoRoom, cx);
            });
        });
    }
}
