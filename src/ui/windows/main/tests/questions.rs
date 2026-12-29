//! What a question is about is the entry that is shown, or the question goes.

use gpui::size;

use super::folders::{folders_without_a_trash, with_folders};
use super::sign_in::Button;
use super::*;
use crate::app::actions::MainPrimary;
use crate::app::services::one_time_code::test_clock;
use crate::app::settings::{TextSize, ThemeChoice};
use crate::platform::key_repeat;
use crate::ui::ds::{self, A11yPrefs, Appearance};

impl App {
    fn asks_to_delete(&self, cx: &mut TestAppContext) -> bool {
        self.view.read_with(cx, |view, _| view.deleting.is_some())
    }

    /// Shows `title` in the trash and presses "Delete for good".
    fn ask_to_delete(&self, cx: &mut TestAppContext, key: &EntryKey) {
        self.with(cx, |view, window, cx| {
            view.go_to(Place::Trash, window, cx);
            view.pick(key, window, cx);
            view.run(key, crate::ui::vm::main::Does::DeleteForever, window, cx);
        });
        assert!(self.asks_to_delete(cx), "it asks first");
    }

    fn to_the_trash(&self, cx: &mut TestAppContext, title: &str) -> EntryKey {
        let key = self.pick(cx, title);
        self.keys(cx, "cmd-backspace");
        assert_eq!(self.in_trash(cx, &key), Some(true));
        key
    }

    /// "Show in FerrisPass" in the quick access panel.
    fn request(&self, cx: &mut TestAppContext, key: &EntryKey) {
        self.state
            .update(cx, |state, cx| state.show_entry(key.as_str(), cx));
        cx.run_until_parked();
    }
}

/// The question was about one entry and another took its place. The button
/// under the pointer is where "Delete for good" was, and it deletes nothing.
#[gpui::test]
fn another_entry_ends_the_question_whether_to_delete_one(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let first = app.to_the_trash(cx, "NHD 200");
    let second = app.to_the_trash(cx, "Ticket portal");

    app.ask_to_delete(cx, &first);
    let button = app.at(cx, "fp-for-good").expect("the button").center();
    app.request(cx, &second);
    assert_eq!(app.shown(cx).as_ref(), Some(&second));
    assert!(!app.asks_to_delete(cx), "the question went with its entry");
    app.click(cx, button);
    assert_eq!(app.in_trash(cx, &first), Some(true), "the first is there");
    assert!(app.in_trash(cx, &second).is_some(), "the second as well");
}

/// The same with a click that was made on the page of the first entry and
/// arrives when the second is shown.
#[gpui::test]
fn a_late_answer_deletes_nothing(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let first = app.to_the_trash(cx, "NHD 200");
    let second = app.to_the_trash(cx, "Ticket portal");
    app.ask_to_delete(cx, &first);
    app.with(cx, |view, window, cx| {
        // The model has moved on and no frame was drawn since.
        view.vm.pick(&second);
        view.pressed_with(
            &ClickEvent::default(),
            &first,
            Button::DeleteForever,
            window,
            cx,
        );
    });
    assert_eq!(app.in_trash(cx, &first), Some(true));
    assert_eq!(app.in_trash(cx, &second), Some(true));
}

/// The question before a production system takes an answer once it has been
/// on the screen for a moment, and a second Return that was on its way
/// already is none.
#[gpui::test]
fn a_production_system_waits_until_the_question_was_seen(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHP 100");
    let asks = |cx: &mut TestAppContext| app.view.read_with(cx, |view, _| view.vm.asks());
    app.keys(cx, "enter enter");
    assert!(asks(cx) && launches().is_empty(), "it asks");
    app.wait(cx, Duration::from_millis(200));
    app.keys(cx, "enter");
    assert!(asks(cx) && launches().is_empty(), "too soon for an answer");
    app.wait(cx, Duration::from_millis(1_200));
    app.keys(cx, "enter");
    assert!(!asks(cx));
    assert_eq!(launches().len(), 1, "that was the answer");
    app.keys(cx, "enter");
    assert_eq!(launches().len(), 2, "once until the lock");
}

/// The first match of a search takes Return like any other entry: it asks,
/// and the next Return signs in. The focus stays in the search field, so
/// typing on goes into the text and takes the question back.
#[gpui::test]
fn return_after_a_search_asks_and_typing_on_takes_it_back(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let asks = |cx: &mut TestAppContext| app.view.read_with(cx, |view, _| view.vm.asks());
    app.keys(cx, "cmd-f n h p enter");
    assert!(asks(cx) && launches().is_empty(), "one Return only asks");
    app.wait(cx, Duration::from_millis(400));
    app.keys(cx, "space");
    assert!(!asks(cx), "typing on is no answer");
    app.keys(cx, "enter");
    assert!(asks(cx) && launches().is_empty(), "it asks again");
    app.wait(cx, Duration::from_millis(400));
    app.keys(cx, "enter");
    assert_eq!(launches().len(), 1);
}

/// A Return that is held down repeats for longer than the question rests. It
/// is one press however long it takes, so it asks and answers nothing; and
/// where nothing is asked it signs in once.
#[gpui::test]
fn a_return_that_is_held_down_is_one_press(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let hold = |cx: &mut TestAppContext| {
        app.keys(cx, "enter");
        key_repeat::fake::set_held(true);
        for _ in 0..20 {
            app.wait(cx, Duration::from_millis(100));
            app.keys(cx, "enter");
        }
        key_repeat::fake::set_held(false);
    };
    app.keys(cx, "cmd-f n h p");
    hold(cx);
    let asks = app.view.read_with(cx, |view, _| view.vm.asks());
    assert!(asks && launches().is_empty(), "it asks and waits");
    app.keys(cx, "enter");
    assert_eq!(launches().len(), 1, "a press of its own is the answer");

    app.pick(cx, "NHQ 100");
    hold(cx);
    assert_eq!(launches().len(), 2, "one press, one sign-in");
}

/// The large button signs in to the system it was drawn for or to none.
#[gpui::test]
fn a_late_click_signs_in_nowhere(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let first = app.pick(cx, "NHD 200");
    let second = app.id(cx, "NHQ 100");
    app.with(cx, |view, window, cx| {
        // The page of the second is ready, and the first is on the screen.
        view.vm.pick(&second);
        view.settle(window, cx);
        assert_eq!(view.shown(), Some(&second));
        view.pressed_with(&ClickEvent::default(), &first, Button::Main, window, cx);
    });
    assert_eq!(launches().len(), 0);
}

/// ⌘Z shows the entry it takes back, so it ends a question about another.
#[gpui::test]
fn taking_an_entry_back_ends_the_question_about_another(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let first = app.to_the_trash(cx, "NHD 200");
    let second = app.to_the_trash(cx, "Ticket portal");
    app.ask_to_delete(cx, &first);
    app.keys(cx, "cmd-z");
    assert_eq!(app.shown(cx).as_ref(), Some(&second), "it is back");
    assert!(!app.asks_to_delete(cx));
    app.with(cx, |view, window, cx| {
        let now = cx.background_executor().now();
        view.press(crate::ui::vm::main::PressedBy::Click, now, window, cx);
    });
    assert_eq!(app.in_trash(cx, &first), Some(true), "the first is there");
}

/// Whoever presses "Delete for good" again and again in the same place is
/// asked and gets out of it, however long they wait in between. The same goes
/// for Space, and for every room the page can have.
#[gpui::test]
fn the_same_press_again_deletes_nothing(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let key = app.to_the_trash(cx, "NHD 200");
    let least = (LEAST_SIZE.0, LEAST_SIZE.1);
    for (window, text) in [
        ((1180., 760.), TextSize::Standard),
        (least, TextSize::Standard),
        (least, TextSize::Large),
    ] {
        app.see(cx)
            .simulate_resize(size(px(window.0), px(window.1)));
        let look = Appearance {
            choice: ThemeChoice::Light,
            prefs: A11yPrefs::default(),
            text_size: ds::text_size_points(text),
        };
        cx.update(|cx| ds::apply(cx, look));
        for by_key in [false, true] {
            let says = format!("{window:?}, {text:?}, by key: {by_key}");
            app.with(cx, |view, window, cx| {
                view.go_to(Place::Trash, window, cx);
                view.pick(&key, window, cx);
            });
            app.wait(cx, Duration::from_secs(1));
            for at in [0.1, 0.5, 0.9] {
                // A page without room for the question has moved for it.
                let verb = app.at(cx, "fp-second-verb").expect("the verb");
                let place = verb.origin + point(verb.size.width * at, verb.size.height * at);
                let mut asked = 0;
                for press in 0..4 {
                    match (by_key, press) {
                        (true, 1..) => app.tap(cx, "space"),
                        _ => app.click(cx, place),
                    }
                    asked += usize::from(app.asks_to_delete(cx));
                    app.wait(cx, Duration::from_secs(1));
                    assert_eq!(app.in_trash(cx, &key), Some(true), "{says}, {press}");
                }
                assert!(asked > 0, "{says}: it asks at {place:?}, {verb:?}");
                app.keys(cx, "escape");
                assert!(!app.asks_to_delete(cx), "{says}");
            }
        }
    }
}

/// The answer deletes the entry it was about, once somebody clicks it.
/// Return is not that answer.
#[gpui::test]
fn only_a_click_deletes_for_good(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let key = app.to_the_trash(cx, "NHD 200");
    app.ask_to_delete(cx, &key);
    app.dispatch(cx, &MainPrimary);
    assert_eq!(app.in_trash(cx, &key), Some(true), "Return deletes nothing");
    assert!(app.asks_to_delete(cx));
    app.wait(cx, Duration::from_millis(400));
    app.with(cx, |view, window, cx| {
        view.pressed_with(
            &ClickEvent::default(),
            &key,
            Button::DeleteForever,
            window,
            cx,
        );
    });
    assert_eq!(app.in_trash(cx, &key), None, "it is gone");
}

/// A copy that waits for the next code is about the entry it was asked for.
#[gpui::test]
fn another_entry_ends_the_wait_for_a_code(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    // In the last seconds of a code a copy waits for the next one.
    cx.update(|cx| test_clock::start_with(Duration::from_secs(4), cx));
    app.pick(cx, "NHQ 100");
    app.keys(cx, "alt-cmd-c");
    assert!(app.view.read_with(cx, |view, _| view.waits_for_code()));
    let writes = app.pasteboard.ledger().writes;
    let other = app.id(cx, "Ticket portal");
    app.request(cx, &other);
    assert!(!app.view.read_with(cx, |view, _| view.waits_for_code()));
    app.wait(cx, Duration::from_secs(10));
    assert_eq!(app.pasteboard.ledger().writes, writes, "nothing came later");
}

/// The question about a production system is about that one only.
#[gpui::test]
fn another_entry_ends_the_question_about_production(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHP 100");
    app.dispatch(cx, &MainPrimary);
    assert!(app.view.read_with(cx, |view, _| view.vm.asks()));
    let test = app.id(cx, "NHQ 100");
    app.request(cx, &test);
    assert!(!app.view.read_with(cx, |view, _| view.vm.asks()));
    app.pick(cx, "NHP 100");
    assert!(
        !app.view.read_with(cx, |view, _| view.vm.asks()),
        "it does not come back with its entry"
    );
    assert_eq!(launches().len(), 0);
}

/// What a dialog covers is not answered: the menu closes and secrets hide.
#[gpui::test]
fn a_dialog_closes_the_menu_and_hides_the_password(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let key = app.pick(cx, "NHQ 100");
    app.keys(cx, "cmd-y");
    app.with(cx, |view, window, cx| {
        view.toggle_menu(menu::MenuKind::Entry, &ClickEvent::default(), window, cx);
    });
    app.state.update(cx, |state, cx| {
        state.open_overlay(Overlay::VaultSwitcher, cx)
    });
    cx.run_until_parked();
    let (menu, secret) = app.view.read_with(cx, |view, cx| {
        let now = cx.background_executor().now();
        (view.menu.is_some(), view.vm.revealed(now).is_some())
    });
    assert!(!menu && !secret);
    app.state.update(cx, |state, cx| {
        state.close_overlay(cx);
    });
    cx.run_until_parked();
    let shown = app.view.read_with(cx, |view, cx| {
        view.revealed_value(&key, &FieldId::Password, cx)
    });
    assert!(shown.is_none(), "it does not come back");
}

/// The question whether a folder goes for good is about what was in it then.
/// When a sync puts something else into it, gives it another name or another
/// place, the answer that was on its way is none, and it is asked anew.
#[gpui::test]
fn a_question_is_about_what_was_in_the_folder(cx: &mut TestAppContext) {
    type Sync = fn(&mut Database);
    let syncs: [(&str, Sync); 4] = [
        ("another entry, and one less", |database| {
            change_entry(database, "Wiki", |entry| entry.remove());
            change_folder(database, "Work", |mut group| {
                new("Payroll").login("nora", "pw").add(&mut group);
            });
        }),
        ("another name", |database| {
            change_folder(database, "Work", |mut group| group.name = "Office".into());
        }),
        ("another folder around it", |database| {
            let family = database
                .iter_all_groups()
                .find(|group| group.name == "Family")
                .map(|group| group.id());
            change_folder(database, "Work", |mut group| {
                group.move_to(family.expect("a folder")).expect("moved");
            });
        }),
        ("one more in a folder in it", |database| {
            change_folder(database, "Work", |mut group| {
                folder(&mut group, "Deep", |_| {});
            });
        }),
    ];
    let app = open_locked(cx);
    for (name, sync) in syncs {
        app.unlock(cx, "Work", folders_without_a_trash());
        app.lock_screen_is_gone(cx);
        let work = app.folder_id(cx, "Work");
        let is_there = |cx: &mut TestAppContext| {
            app.state.read_with(cx, |state, _| {
                let vault = state.open_vault().expect("a vault");
                vault.snapshot().find_group(&work).is_some()
            })
        };
        app.keys_to_folder(cx, "Work");
        app.keys(cx, "cmd-backspace");
        app.wait(cx, Duration::from_millis(400));
        app.the_sync_does(cx, sync);
        app.click_on(cx, "fp-for-good");
        assert!(is_there(cx), "{name}: nobody has read that");
        assert!(app.asks_to_delete(cx), "{name}: it is asked anew");
        app.wait(cx, Duration::from_millis(400));
        app.click_on(cx, "fp-for-good");
        assert!(!is_there(cx), "{name}");
        app.lock(cx);
    }
}

/// A sync brings the folder back out of the trash, or switches the trash on
/// for one that is asked about because it was off. The question goes, and the
/// button that is there now deletes nothing for good.
#[gpui::test]
fn a_question_goes_when_the_folder_is_somewhere_else(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    app.lock_screen_is_gone(cx);
    let work = app.folder_id(cx, "Work");
    app.keys_to_folder(cx, "Work");
    app.keys(cx, "cmd-backspace");
    app.with(cx, |view, window, cx| {
        view.go_to(Place::Trash, window, cx);
        view.focus_list(window, cx);
    });
    app.keys(cx, "home");
    app.click_on(cx, "fp-quiet-verb");
    assert!(app.asks_to_delete(cx));
    app.wait(cx, Duration::from_millis(400));
    let button = app.at(cx, "fp-for-good").expect("the button").center();
    app.the_sync_does(cx, |database| {
        let root = database.root().id();
        change_folder(database, "Work", |mut group| {
            group.move_to(root).expect("moved");
        });
    });
    assert!(!app.asks_to_delete(cx));
    app.click(cx, button);
    app.wait(cx, Duration::from_millis(400));
    app.click(cx, button);
    assert_eq!(app.folder_id(cx, "Work"), work, "it is there and stays");

    app.unlock(cx, "Work", folders_without_a_trash());
    app.lock_screen_is_gone(cx);
    app.keys_to_folder(cx, "Work");
    app.keys(cx, "cmd-backspace");
    assert!(app.asks_to_delete(cx));
    app.wait(cx, Duration::from_millis(400));
    app.the_sync_does(cx, |database| {
        database.meta.recyclebin_enabled = Some(true);
    });
    assert!(!app.asks_to_delete(cx));
    let page = app.view.read_with(cx, |view, _| {
        view.vm.page().and_then(Page::folder).is_some()
    });
    assert!(!page, "the page was there for the question alone");
    app.click(cx, button);
    assert!(app.folder(cx, "Work").is_some());
}

/// Whatever takes a question back takes it off the screen as well.
#[gpui::test]
fn nothing_of_a_question_stays_on_the_page(cx: &mut TestAppContext) {
    let app = open(cx, super::trash::without_a_trash());
    app.lock_screen_is_gone(cx);
    let says = |cx: &mut TestAppContext| {
        app.view
            .read_with(cx, |view, cx| view.page_pane.read(cx).drawn_question)
    };
    let key = app.view.read_with(cx, |view, _| {
        view.vm.list().expect("a list").keys().next().cloned()
    });
    let key = key.expect("an entry");
    let asks = |cx: &mut TestAppContext| {
        app.with(cx, |view, window, cx| {
            view.pick(&key, window, cx);
            view.focus_list(window, cx);
        });
        app.keys(cx, "cmd-backspace");
        assert!(app.asks_to_delete(cx) && says(cx));
    };
    asks(cx);
    let title = app.view.read_with(cx, |view, _| view.shown_title());
    app.keys(cx, "cmd-f");
    app.with(cx, |view, window, cx| {
        let search = view.search.clone();
        let title = title.expect("a title");
        search.update(cx, |search, cx| search.set_value(title, window, cx));
        view.vm.set_query(view.search.read(cx).value().to_string());
        view.acted(window, cx);
    });
    assert_eq!(app.shown(cx).as_ref(), Some(&key), "it is shown still");
    assert!(!app.asks_to_delete(cx) && !says(cx), "another list");
    app.with(cx, |view, window, cx| view.clear_search(window, cx));

    asks(cx);
    app.the_sync_does(cx, |database| {
        database.meta.recyclebin_enabled = Some(true);
    });
    assert_eq!(app.shown(cx).as_ref(), Some(&key));
    assert!(!app.asks_to_delete(cx) && !says(cx), "the trash is on");
}
