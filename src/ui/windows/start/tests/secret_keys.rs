//! Other programs don't see the keys while somebody types a secret, and they
//! get them back on every way out.

use super::*;
use crate::platform::secure_input::OsStatus;
use crate::platform::secure_input::fake::Fake;
use crate::ui::ds::components::main_window::heard::{self, Heard};

const OWN: &str = "regen tuba blechdach sieben";

/// The pages that make a password for a new vault.
#[derive(Clone, Copy, Debug)]
enum Typing {
    Words,
    Own,
    Repeat,
}

const ALL: [Typing; 3] = [Typing::Words, Typing::Own, Typing::Repeat];

impl Typing {
    /// To the page, with the caret in its field and something typed.
    fn begin(self, app: &Start, cx: &mut TestAppContext, name: &str) {
        match self {
            Self::Words => {
                app.up_to_the_words(cx, name);
            }
            Self::Own => {
                app.up_to_the_words(cx, name);
                app.keys(cx, "escape");
                app.with(cx, |view, _, cx| view.act(cx, FirstStart::make_up_own));
                app.on(cx, Step::Own);
            }
            Self::Repeat => app.up_to_the_own_one(cx, name, OWN),
        }
        app.type_text(cx, "rege");
    }
}

fn keys(cx: &mut TestAppContext) -> Fake {
    cx.update(|cx| secure_input::fake::install(cx, FakeApi::new()))
}

fn refusal(app: &Start, cx: &mut TestAppContext) -> bool {
    let said = heard::again(&mut app.see(cx));
    let mut texts = said.iter().flat_map(Heard::texts);
    texts.any(|text| text.contains(&*tr!("lock.secure_input_refused")))
}

/// From the first word to the last, and not on the pages around it, where
/// nothing is typed that is worth it.
#[gpui::test]
fn the_keys_for_a_new_password_are_for_nobody_else(cx: &mut TestAppContext) {
    let app = start(cx);
    assert!(!holds(cx));
    let words = app.up_to_the_words(cx, "Nur für uns");
    assert!(holds(cx), "the first word");
    app.keys(cx, "escape");
    app.on(cx, Step::Words);
    assert!(!holds(cx), "the words are only read here");
    app.keys(cx, "enter");
    for word in words.split(' ') {
        app.type_text(cx, word);
        assert!(holds(cx), "in a word");
        app.type_text(cx, " ");
    }
    cx.run_until_parked();
    app.on(cx, Step::Sheet);
    assert!(!holds(cx), "there is a vault");
}

#[gpui::test]
fn every_way_out_gives_the_keys_back(cx: &mut TestAppContext) {
    for (n, typing) in ALL.into_iter().enumerate() {
        let app = start(cx);
        typing.begin(&app, cx, &format!("Hinaus {n}"));
        assert!(holds(cx), "{typing:?}");

        app.see(cx).deactivate_window();
        cx.run_until_parked();
        assert!(!holds(cx), "{typing:?}: another app is in front");
        app.with(cx, |_, window, _| window.activate_window());
        assert!(holds(cx), "{typing:?}: and this one again");

        app.with(cx, |view, window, cx| window.focus(&view.focus, cx));
        assert!(!holds(cx), "{typing:?}: the caret is somewhere else");
        app.with(cx, |view, window, cx| match typing {
            Typing::Words => window.focus(&view.slots.focus[2], cx),
            Typing::Own => view.focus_field(&view.own.clone(), window, cx),
            Typing::Repeat => view.focus_field(&view.again.clone(), window, cx),
        });
        assert!(holds(cx), "{typing:?}: it is back");

        cx.update(|cx| lock_all(LockReason::Idle, cx));
        cx.run_until_parked();
        app.on(cx, Step::Place);
        assert!(!holds(cx), "{typing:?}: locked");

        // The guard from before the lock is worth nothing on the same page.
        app.keys(cx, "enter");
        if let Typing::Own | Typing::Repeat = typing {
            app.with(cx, |view, _, cx| view.act(cx, FirstStart::make_up_own));
        } else {
            app.keys(cx, "enter");
        }
        assert!(holds(cx), "{typing:?}: after the lock");
        app.close(cx);
        assert!(!app.is_there(cx));
        assert!(!holds(cx), "{typing:?}: the window is gone");
    }
}

/// A page can begin anew with the caret where it was, as the lock screen does
/// after a lock. GPUI has nothing to say about that then, and the first letter
/// must not wait for it.
#[gpui::test]
fn the_keys_are_protected_with_the_caret(cx: &mut TestAppContext) {
    let begins_anew = |app: &Start, cx: &mut TestAppContext, page: &str| {
        app.at_once(cx, |view, window, cx| {
            secure_input::release_all(cx);
            view.round += 1;
            view.follow(window, cx);
            assert!(view.types_a_secret(window, cx), "{page}");
            assert!(secure_input::held(cx), "{page}: before the next picture");
        });
    };
    for (n, typing) in ALL.into_iter().enumerate() {
        let app = start(cx);
        typing.begin(&app, cx, &format!("Von vorn {n}"));
        begins_anew(&app, cx, &format!("{typing:?}"));
        app.close(cx);
    }
    let app = start(cx);
    let file = home().join("Noch einmal.kdbx");
    fs::write(&file, b"some vault").unwrap();
    cx.update(|cx| incoming::open(file, cx));
    cx.run_until_parked();
    app.type_text(cx, "half");
    begins_anew(&app, cx, "the lock screen");
}

/// Where macOS refuses, the page says so, and no longer than that.
#[gpui::test]
fn a_refusal_is_on_the_page_while_it_lasts(cx: &mut TestAppContext) {
    for (n, typing) in ALL.into_iter().enumerate() {
        let app = start(cx);
        let keys = keys(cx);
        keys.api.refuse_enables(OsStatus(-1));
        typing.begin(&app, cx, &format!("Verweigert {n}"));
        assert!(refusal(&app, cx), "{typing:?}");
        keys.api.allow_enables();
        app.see(cx).deactivate_window();
        app.with(cx, |_, window, _| window.activate_window());
        assert!(holds(cx) && !refusal(&app, cx), "{typing:?}");
        app.close(cx);
    }
}
