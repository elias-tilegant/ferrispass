//! The keys about an entry, while none is shown.

use super::*;
use crate::app::actions::{
    CopyUrl, DuplicateEntry, EditEntry, MoveEntryToGroup, NewEntry, PerformAutoTypeForSelected,
};
use crate::autotype::typer::fake::take_typed;
use crate::tr;
use crate::ui::vm::main::{Apart, Place, SidebarItem};

type Does = fn(&App, &mut TestAppContext);

const KEYS: [(&str, Does); 11] = [
    ("copy the user", |app, cx| app.keys(cx, "cmd-c")),
    ("copy the password", |app, cx| app.keys(cx, "cmd-shift-c")),
    ("copy the code", |app, cx| app.keys(cx, "alt-cmd-c")),
    ("copy the address", |app, cx| app.dispatch(cx, &CopyUrl)),
    ("show the password", |app, cx| app.keys(cx, "cmd-y")),
    ("star", |app, cx| app.keys(cx, "cmd-d")),
    ("edit", |app, cx| app.keys(cx, "cmd-e")),
    ("edit from the menu", |app, cx| app.dispatch(cx, &EditEntry)),
    ("move", |app, cx| app.dispatch(cx, &MoveEntryToGroup)),
    ("duplicate", |app, cx| app.dispatch(cx, &DuplicateEntry)),
    ("type", |app, cx| {
        app.dispatch(cx, &PerformAutoTypeForSelected);
    }),
];

/// Two entries, none of them a favorite, and a folder with nothing in it.
fn household() -> VaultDocument {
    vault(|root| {
        new("Garden").login("nora", "pw-garden").add(root);
        new("Library card").login("nora.b", "pw-library").add(root);
        folder(root, "Recipes", |_| {});
    })
}

fn go_to(app: &App, cx: &mut TestAppContext, place: Place) {
    app.with(cx, |view, window, cx| view.go_to(place, window, cx));
    app.wait(cx, QUESTION_RESTS);
}

fn go_to_the_empty_folder(app: &App, cx: &mut TestAppContext) {
    let folder = app.view.read_with(cx, |view, _| {
        let rows = &view.vm.sidebar().expect("the sidebar").rows;
        let folder = rows.iter().find_map(|row| match &row.item {
            SidebarItem::Place(place @ Place::Group(_)) => Some(place.clone()),
            _ => None,
        });
        folder.expect("a folder")
    });
    go_to(app, cx, folder);
}

/// What the window says about it, wherever that is.
fn said(app: &App, cx: &mut TestAppContext) -> Option<SharedString> {
    let on_the_slip = app.at(cx, "fp-slip").is_some();
    assert!(!on_the_slip, "a slip");
    app.view.read_with(cx, |view, _| view.news.clone())
}

/// Silence would look like a key that is broken.
#[gpui::test]
fn a_key_says_that_it_wants_an_entry(cx: &mut TestAppContext) {
    let app = open(cx, household());
    let pages: [(&str, Does); 5] = [
        ("nothing is selected", |app, cx| {
            app.wait(cx, QUESTION_RESTS);
        }),
        ("no favorites", |app, cx| go_to(app, cx, Place::Favorites)),
        ("an empty folder", go_to_the_empty_folder),
        ("Security", |app, cx| {
            app.with(cx, |view, window, cx| view.open_security(window, cx));
            app.wait(cx, QUESTION_RESTS);
        }),
        ("nothing is found", |app, cx| {
            go_to(app, cx, Place::AllItems);
            app.keys(cx, "cmd-f z z q");
            app.wait(cx, QUESTION_RESTS);
        }),
    ];
    let why = tr!("main.action.select_first");
    for (page, go) in pages {
        go(&app, cx);
        assert_eq!(app.shown(cx), None, "{page}");
        for (key, press) in KEYS {
            app.view.update(cx, |view, _| view.news = None);
            press(&app, cx);
            assert_eq!(said(&app, cx).as_ref(), Some(&why), "{page}: {key}");
            assert!(app.at(cx, "fp-list-voice").is_some(), "{page}: {key}");
        }
        assert_eq!(app.overlay(cx), Overlay::None, "{page}");
        assert!(!app.is_editing(cx) && app.copied().is_none(), "{page}");
    }
    app.wait(cx, Duration::from_secs(4));
    assert_eq!(take_typed(), "", "no countdown ran");

    app.pick(cx, "Garden");
    assert_eq!(said(&app, cx), None, "it goes with the next thing");
}

/// Once there is a day, that page has entries to select like any other.
#[gpui::test]
fn a_key_wants_an_entry_when_someone_leaves(cx: &mut TestAppContext) {
    AppState::share_for_test(&path("Club"));
    let app = open(cx, vault(|_| {}));
    app.unlock(cx, "Club", household());
    app.lock_screen_is_gone(cx);
    let vault = app.vault_id(cx);
    app.state.update(cx, |state, cx| {
        let today = chrono::Local::now().date_naive();
        state.set_last_day(vault, Some(today), cx).expect("kept");
    });
    app.open_leaving(cx);
    app.wait(cx, QUESTION_RESTS);
    assert_eq!(app.shown(cx), None);
    let why = tr!("main.action.select_first");
    for (key, press) in KEYS {
        app.view.update(cx, |view, _| view.news = None);
        press(&app, cx);
        assert_eq!(said(&app, cx).as_ref(), Some(&why), "{key}");
        assert!(app.at(cx, "fp-list-voice").is_some(), "{key}");
    }
}

/// Where the page is about something else the sentence would be wrong, or in
/// the way.
#[gpui::test]
fn a_key_is_silent_where_something_else_is_shown(cx: &mut TestAppContext) {
    let pages: [(&str, VaultDocument, Does); 6] = [
        ("a vault without an entry", vault(|_| {}), |_, _| {}),
        ("a day to choose", household(), |app, cx| {
            AppState::share_for_test(&path("Club"));
            app.unlock(cx, "Club", household());
            app.lock_screen_is_gone(cx);
            app.open_leaving(cx);
            let apart = app.view.read_with(cx, |view, _| view.vm.apart());
            assert!(matches!(apart, Some(Apart::Leaving(_))));
        }),
        (
            "the earlier versions",
            super::versions::with_versions(),
            |app, cx| {
                app.open_a_version(cx, 1);
            },
        ),
        ("the page about a version", household(), |app, cx| {
            app.state.update(cx, |state, cx| {
                state.ask_for_news(crate::news::About::Running, cx);
            });
            cx.run_until_parked();
            assert!(app.news_pane(cx).is_some());
        }),
        ("a form", household(), |app, cx| {
            app.dispatch(cx, &NewEntry);
            assert!(app.is_editing(cx));
        }),
        ("a dialog", household(), |app, cx| app.open_dialog(cx)),
    ];
    let why = tr!("main.action.select_first");
    for (page, document, go) in pages {
        let mut cx = cx.new_app();
        let cx = &mut cx;
        let app = open(cx, document);
        go(&app, cx);
        app.wait(cx, QUESTION_RESTS);
        for (key, press) in KEYS {
            press(&app, cx);
            let said = said(&app, cx);
            assert_ne!(said.as_ref(), Some(&why), "{page}: {key}");
        }
    }
}

/// The entry has just gone, or the page about a version, and the key was for
/// that. Or a dialog has just opened, and no frame shows it yet.
#[gpui::test]
fn a_key_that_was_on_its_way_says_nothing(cx: &mut TestAppContext) {
    let app = open(cx, household());
    app.keys(cx, "cmd-f g a r d e n");
    assert!(app.shown(cx).is_some());
    app.the_sync_does(cx, |database| {
        change_entry(database, "Garden", |entry| entry.remove());
    });
    assert_eq!(app.shown(cx), None);
    let is_silent_for_a_moment = |cx: &mut TestAppContext| {
        app.wait(cx, QUESTION_RESTS - Duration::from_millis(1));
        app.keys(cx, "cmd-c");
        assert_eq!(said(&app, cx), None);
        app.wait(cx, Duration::from_millis(1));
        app.keys(cx, "cmd-c");
        assert!(said(&app, cx).is_some());
    };
    is_silent_for_a_moment(cx);

    app.state.update(cx, |state, cx| {
        state.ask_for_news(crate::news::About::Running, cx);
    });
    cx.run_until_parked();
    assert!(app.news_pane(cx).is_some());
    app.with(cx, |view, window, cx| {
        view.close_news(window, cx);
        view.news = None;
    });
    is_silent_for_a_moment(cx);

    // A menu has just gone by itself.
    app.with(cx, |view, window, cx| {
        view.news = None;
        view.menu_goes(false, window, cx);
    });
    is_silent_for_a_moment(cx);

    app.lock(cx);
    app.unlock(cx, "Home", household());
    is_silent_for_a_moment(cx);

    app.with(cx, |view, window, cx| {
        view.news = None;
        view.state.update(cx, |state, cx| {
            state.open_overlay(Overlay::VaultSwitcher, cx);
        });
        assert!(view.live_or_say(window, cx).is_none());
        assert_eq!(view.news, None);
    });
}

/// A sync has just taken the folder on the page away, and another one has come
/// up. No key is for that one yet, and there is no entry to ask for either.
#[gpui::test]
fn a_folder_that_has_just_come_up_is_silent(cx: &mut TestAppContext) {
    let app = open(cx, super::folders::with_folders());
    for name in ["Private", "Work"] {
        app.keys_to_folder(cx, name);
        app.keys(cx, "cmd-backspace");
    }
    app.with(cx, |view, window, cx| {
        view.go_to(Place::Trash, window, cx);
        view.take_focus(window, cx);
    });
    app.keys(cx, "home");
    app.wait(cx, QUESTION_RESTS);
    let before = app.shown(cx).expect("a folder");
    app.the_sync_does(cx, |database| {
        change_folder(database, "Private", |folder| folder.remove());
    });
    assert_ne!(app.shown(cx).expect("the other one"), before);
    app.view.update(cx, |view, _| {
        assert!(view.vm.page().and_then(Page::folder).is_some());
        view.news = None;
    });
    for (key, press) in KEYS {
        press(&app, cx);
        assert_eq!(said(&app, cx), None, "{key}");
    }
    app.wait(cx, QUESTION_RESTS);
    app.keys(cx, "cmd-e");
    assert_eq!(said(&app, cx), Some(tr!("main.folder.restore_first")));
}

/// ⌘⌫ is pressed again and again. After the last one the head of the list
/// offers the way back, which is worth more than the sentence.
#[gpui::test]
fn deleting_past_the_last_one_leaves_the_way_back(cx: &mut TestAppContext) {
    let app = open(cx, household());
    go_to(&app, cx, Place::AllItems);
    app.pick(cx, "Garden");
    app.keys(cx, "cmd-backspace");
    app.with(cx, |view, window, cx| {
        view.go_to(Place::Favorites, window, cx)
    });
    app.wait(cx, QUESTION_RESTS);
    app.keys(cx, "cmd-backspace");
    let offers = app.view.read_with(cx, |view, cx| {
        matches!(view.says(cx), Some(list::Says::TakesBack(_)))
    });
    assert!(offers);
}
