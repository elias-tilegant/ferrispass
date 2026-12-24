//! "Security" and "When someone leaves" with quick hands: keys that are held
//! or come one after another, the second half of a double click, and what
//! lies over the page meanwhile.

use gpui::{KeyboardClickEvent, size};

use super::menu::MenuKind;
use super::security::{click, two_weak_ones};
use super::unseen::Dice;
use super::*;
use crate::app::OpenVaultId;
use crate::app::actions::MainEscape;
use crate::app::settings::{TextSize, ThemeChoice};
use crate::i18n::{Language, shown_in};
use crate::ui::ds::components::main_window::heard;
use crate::ui::ds::components::security::DayPicked;
use crate::ui::ds::{self, A11yPrefs, Appearance};
use crate::ui::vm::main::{Apart, EndDoes};
use crate::ui::windows::panel::tests::run_in_own_home;

const LEAVES: &str = "When someone leaves";

fn many(of: &str) -> VaultDocument {
    vault(|root| {
        for at in 0..60 {
            new(&format!("{of} {at:02}"))
                .login("nora", "monkey12")
                .add(root);
        }
    })
}

fn one_more(title: &str) -> VaultDocument {
    vault(|root| {
        new(title).login("nora", "monkey14").add(root);
    })
}

impl App {
    fn hears_a_button(&self, cx: &mut TestAppContext, name: &str) -> Vec<heard::Heard> {
        let heard = heard::again(&mut self.see(cx)).into_iter();
        heard
            .filter(|node| node.pressable && node.name == name)
            .collect()
    }

    /// A shared vault with the page "When someone leaves" in front.
    /// The day is kept in a file, so each test has a vault of its own.
    fn someone_leaves(cx: &mut TestAppContext, vault: &str) -> Self {
        AppState::share_for_test(&path(vault));
        let app = open_locked(cx);
        app.unlock(cx, vault, two_weak_ones());
        app.lock_screen_is_gone(cx);
        app.go_to_security(cx);
        app.leave(cx);
        app
    }

    /// Two vaults other people read. The second one is shown.
    fn two_shared_ones(&self, cx: &mut TestAppContext) -> [OpenVaultId; 2] {
        for name in ["Ash", "Birch"] {
            AppState::share_for_test(&path(name));
        }
        self.unlock(cx, "Ash", two_weak_ones());
        self.lock_screen_is_gone(cx);
        let ash = self.vault_id(cx);
        self.unlock_as_well(cx, "Birch", two_weak_ones());
        [ash, self.vault_id(cx)]
    }

    fn leave(&self, cx: &mut TestAppContext) {
        self.open_leaving(cx);
        assert!(self.is_leaving(cx));
    }

    fn is_leaving(&self, cx: &mut TestAppContext) -> bool {
        matches!(self.apart(cx), Some(Apart::Leaving(_)))
    }

    fn calendar_is_open(&self, cx: &mut TestAppContext) -> bool {
        self.view
            .read_with(cx, |view, cx| view.security.day.read(cx).is_open())
    }

    /// Whether the field for the last day has one. Without one there is no
    /// calendar.
    fn holds_a_day(&self, cx: &mut TestAppContext) -> bool {
        self.with(cx, |view, window, cx| {
            view.security.day.update(cx, |field, cx| {
                field.open(window, cx);
                let opens = field.is_open();
                field.close(window, cx);
                opens
            })
        })
    }

    fn open_calendar(&self, cx: &mut TestAppContext) {
        self.click_on(cx, "fp-day-field");
        assert!(self.calendar_is_open(cx));
    }

    fn last_day(&self, cx: &mut TestAppContext) -> Option<chrono::NaiveDate> {
        self.view.read_with(cx, |view, _| {
            view.vm.leaving().expect("the page").day.chosen
        })
    }

    fn searches(&self, cx: &mut TestAppContext) -> bool {
        self.with(cx, |view, window, cx| view.search_has_focus(window, cx))
    }

    pub(super) fn list_has_the_keyboard(&self, cx: &mut TestAppContext) -> bool {
        self.with(cx, |view, window, _| view.list_focus.is_focused(window))
    }
}

// ----------------------------------------------------------------- Escape --

/// macOS repeats Escape while it is held. That is one press, so it takes back
/// one thing, whichever that is.
#[gpui::test]
fn an_escape_that_is_held_takes_back_one_thing(cx: &mut TestAppContext) {
    let app = App::someone_leaves(cx, "Held");
    app.open_calendar(cx);
    app.hold(cx, "escape", 5);
    assert!(!app.calendar_is_open(cx));
    assert!(app.is_leaving(cx), "the calendar was all it closed");
    app.hold(cx, "escape", 5);
    assert_eq!(app.apart(cx), Some(Apart::Security));

    let mail = app.pick(cx, "Mail");
    app.open_menu(cx, MenuKind::Row);
    app.hold(cx, "escape", 5);
    assert!(!app.menu_is_open(cx));
    assert_eq!(app.shown(cx).as_ref(), Some(&mail));
    app.keys(cx, "cmd-f b a n k");
    app.hold(cx, "escape", 5);
    assert_eq!(
        app.shown(cx).as_ref(),
        Some(&mail),
        "the search, and no more"
    );
    app.hold(cx, "escape", 5);
    assert_eq!(app.shown(cx), None);
    assert_eq!(app.apart(cx), Some(Apart::Security));
}

// ----------------------------------------------------------- the calendar --

/// The calendar is what lies on top, wherever the keyboard is: Escape closes
/// it first, the search closes it, and so does a dialog.
#[gpui::test]
fn the_calendar_closes_before_anything_else(cx: &mut TestAppContext) {
    let app = App::someone_leaves(cx, "On top");
    app.open_calendar(cx);
    app.keys(cx, "escape");
    assert!(!app.calendar_is_open(cx));
    assert!(app.is_leaving(cx), "one thing at a time");
    // It closes when the keyboard leaves it, which it hears with the next
    // frame. A key can come before that.
    app.open_calendar(cx);
    app.with(cx, |view, window, cx| {
        window.focus(&view.list_focus.clone(), cx);
        window.dispatch_action(Box::new(MainEscape), cx);
    });
    assert!(!app.calendar_is_open(cx));
    assert!(app.is_leaving(cx), "one thing at a time");

    app.open_calendar(cx);
    app.keys(cx, "cmd-f");
    assert!(!app.calendar_is_open(cx));
    assert!(app.searches(cx));
    app.keys(cx, "m a");
    assert!(app.searches(cx));
    let query = app
        .view
        .read_with(cx, |view, _| view.vm.query().to_string());
    assert_eq!(query, "ma");
    app.keys(cx, "escape escape");

    app.go_to_security(cx);
    app.leave(cx);
    app.open_calendar(cx);
    app.open_dialog(cx);
    assert!(!app.calendar_is_open(cx));
    app.close_dialog(cx);
    assert!(!app.calendar_is_open(cx), "nor does it come back");
    assert!(app.is_leaving(cx));
}

/// A day that is picked under a dialog nobody has seen yet is not kept.
#[gpui::test]
fn no_day_is_picked_under_a_dialog(cx: &mut TestAppContext) {
    let app = App::someone_leaves(cx, "Under");
    app.open_calendar(cx);
    let today = chrono::Local::now().date_naive();
    app.with(cx, |view, _, cx| {
        view.state
            .update(cx, |state, cx| state.open_overlay(Overlay::About, cx));
        view.security
            .day
            .update(cx, |_, cx| cx.emit(DayPicked(Some(today))));
    });
    assert_eq!(app.last_day(cx), None);
    app.close_dialog(cx);
    app.open_calendar(cx);
    app.keys(cx, "enter");
    assert_eq!(app.last_day(cx), Some(today), "without one it is");
}

/// Its page goes while the keyboard is in the search. The keyboard stays
/// there: only what had it in the calendar gives it back, and at once. A key
/// can come before the next frame.
#[gpui::test]
fn a_calendar_that_goes_takes_no_keyboard(cx: &mut TestAppContext) {
    let app = App::someone_leaves(cx, "Goes");
    app.open_calendar(cx);
    app.with(cx, |view, window, cx| {
        view.search
            .update(cx, |search, cx| search.focus(window, cx));
        view.open_security(window, cx);
    });
    assert!(!app.calendar_is_open(cx));
    assert!(app.searches(cx));

    app.leave(cx);
    app.open_calendar(cx);
    let at_once = app.with(cx, |view, window, cx| {
        view.open_security(window, cx);
        view.list_focus.is_focused(window)
    });
    assert!(at_once, "it was in the calendar");
    assert!(!app.calendar_is_open(cx));
}

// --------------------------------------------------------- another vault --

/// The next entry is in another vault, and its button comes up under the
/// mouse as well. The second half of a double click does not mean it. A key
/// does: somebody who presses Return twice sees where they are.
#[gpui::test]
fn a_double_click_goes_one_step_into_another_vault(cx: &mut TestAppContext) {
    let app = open(cx, two_weak_ones());
    let garden = app.id(cx, "Garden");
    app.unlock_as_well(cx, "Second", one_more("Radio"));
    app.go_to_security(cx);
    app.wait(cx, Duration::from_secs(2));
    app.click_on(cx, "fp-main-action");
    assert_eq!(app.shown(cx).as_ref(), Some(&garden));
    assert_eq!(app.vault_name(cx), "Work");
    app.wait(cx, Duration::from_millis(150));
    app.click_on(cx, "fp-main-action");
    assert_eq!(app.overlay(cx), Overlay::None);
    app.wait(cx, Duration::from_secs(2));
    app.click_on(cx, "fp-main-action");
    assert!(matches!(app.overlay(cx), Overlay::EditEntry { .. }));
    app.close_dialog(cx);

    let radio = app.lines(cx).iter().position(|line| line == "Radio");
    assert_eq!(radio, Some(3));
    app.keys(cx, "down down");
    assert_eq!(app.vault_name(cx), "Second");
    app.go_to_security(cx);
    app.keys(cx, "enter enter");
    assert_eq!(app.vault_name(cx), "Work");
    assert!(matches!(app.overlay(cx), Overlay::EditEntry { .. }));
}

/// Somebody whose keyboard is on the large button goes on with Return, and
/// the next Return counts at once: nothing came up under a mouse.
#[gpui::test]
fn a_key_on_the_large_button_goes_on_at_once(cx: &mut TestAppContext) {
    let app = open(cx, two_weak_ones());
    app.go_to_security(cx);
    let garden = app.pick(cx, "Garden");
    let mail = app.id(cx, "Mail");
    app.view
        .update(cx, |view, cx| view.password_saved(garden.as_str(), cx));
    app.edit(cx, &garden, |draft| {
        draft.password = zeroize::Zeroizing::new("Tq7!vX3?mK9+rLd".into());
    });
    app.state.update(cx, |state, cx| {
        state.save_for_test(garden.in_vault().expect("a vault").vault);
        cx.notify();
    });
    let press = |cx: &mut TestAppContext, click: &ClickEvent| {
        app.with(cx, |view, window, cx| view.press_advice(click, window, cx));
        assert_eq!(app.shown(cx).as_ref(), Some(&mail));
        app.keys(cx, "enter");
        matches!(app.overlay(cx), Overlay::EditEntry { .. })
    };
    app.wait(cx, Duration::from_secs(2));
    assert!(!press(cx, &click()));

    app.pick(cx, "Garden");
    app.wait(cx, Duration::from_secs(2));
    app.keys(cx, "tab");
    let by_key = ClickEvent::Keyboard(KeyboardClickEvent {
        bounds: Bounds::new(point(px(0.), px(0.)), size(px(80.), px(30.))),
        ..KeyboardClickEvent::default()
    });
    assert!(press(cx, &by_key));
}

/// The list goes through two vaults, one entry of each after the other, and
/// the keys come faster than anything is drawn. Wherever they stop, the entry
/// of that row is on the page and its vault is the one that shows.
#[gpui::test]
fn quick_keys_end_on_the_entry_and_in_its_vault(cx: &mut TestAppContext) {
    let every_other = |first: usize| {
        vault(|root| {
            for at in (first..12).step_by(2) {
                new(&format!("Entry {at:02}"))
                    .login("nora", &format!("monkey{at}"))
                    .add(root);
            }
        })
    };
    let app = open(cx, every_other(0));
    app.unlock_as_well(cx, "Second", every_other(1));
    app.go_to_security(cx);
    let rows: Vec<String> = app.lines(cx).into_iter().skip(1).collect();
    assert_eq!(rows.len(), 12);
    let mut dice = Dice(12);
    let mut at = 0usize;
    app.keys(cx, "down");
    for _ in 0..60 {
        let keys: Vec<&str> = (0..=dice.below(6))
            .map(|_| dice.one_of(&["down", "down", "down", "up", "up", "home", "end"]))
            .collect();
        for key in &keys {
            at = match *key {
                "down" => (at + 1).min(11),
                "up" => at.saturating_sub(1),
                "home" => 0,
                _ => 11,
            };
        }
        let keys = keys.join(" ");
        app.keys(cx, &keys);
        assert_eq!(app.title(cx).as_ref(), Some(&rows[at]), "{keys}");
        let vault = ["Work", "Second"][at % 2];
        assert_eq!(app.vault_name(cx), vault, "{keys}");
        assert_eq!(app.apart(cx), Some(Apart::Security), "{keys}");
        assert_eq!(app.lines(cx)[1..], rows);
    }
    app.keys(cx, "home down enter");
    let id = app.shown(cx).expect("an entry").as_str().to_string();
    assert_eq!(app.title(cx).as_ref(), Some(&rows[1]));
    assert_eq!(app.overlay(cx), Overlay::EditEntry { entry_id: id });
}

/// A copy of a vault has the same ids, and only the folders of the vault that
/// shows are in the sidebar. A row of the other one is not carried there, and
/// its twin stays where it is.
#[gpui::test]
fn a_row_of_another_vault_moves_no_twin(cx: &mut TestAppContext) {
    let document = vault(|root| {
        new("Garden").login("nora", "monkey12").add(root);
        folder(root, "Work", |_| {});
    });
    let copy = {
        let database = document.database().clone();
        let snapshot = snapshot_from_database(&database);
        VaultDocument::new(database, snapshot, "pw".to_string(), None)
    };
    let app = open(cx, document);
    let one = app.id(cx, "Garden");
    app.unlock_as_well(cx, "Copy", copy);
    let other = app.id(cx, "Garden");
    assert_eq!(one.as_str(), other.as_str());
    let work = app.place_of(cx, "Work");
    app.go_to_security(cx);
    app.with(cx, |view, window, cx| view.pick(&other, window, cx));
    let folders = |cx: &mut TestAppContext| {
        app.state.read_with(cx, |state, _| {
            [&one, &other].map(|key| {
                let key = key.in_vault().expect("a vault");
                state.entry_in(&key).expect("the entry").group_path.clone()
            })
        })
    };
    let before = folders(cx);
    app.drag(cx, &one, work);
    assert_eq!(folders(cx), before, "neither of the two");
    assert_eq!(app.vault_name(cx), "Copy");
    app.drag(cx, &other, work);
    let after = folders(cx);
    assert_eq!(after[0], before[0]);
    assert_ne!(after[1], before[1], "the one that shows can be moved");
}

/// VoiceOver says of each row which vault it is in, whichever shows.
#[gpui::test]
fn a_row_says_its_own_vault(cx: &mut TestAppContext) {
    let app = open(cx, two_weak_ones());
    let garden = app.id(cx, "Garden");
    app.unlock_as_well(cx, "Second", one_more("Garden"));
    app.go_to_security(cx);
    app.with(cx, |view, window, cx| view.pick(&garden, window, cx));
    assert_eq!(app.vault_name(cx), "Work");
    let heard = heard::again(&mut app.see(cx));
    for vault in ["Work", "Second"] {
        let rows = heard.iter().filter(|node| {
            node.place.is_some() && node.name.contains("Garden") && node.name.contains(vault)
        });
        assert_eq!(rows.count(), 1, "{vault}");
    }
}

/// A vault goes while its rows are in view, and another one comes to the
/// front. Its list begins at the top, and holds nothing of the one before.
#[gpui::test]
fn the_rows_of_a_vault_go_with_it(cx: &mut TestAppContext) {
    // Removing a vault writes the list of vaults.
    if !run_in_own_home(module_path!(), "the_rows_of_a_vault_go_with_it") {
        return;
    }
    let app = open(cx, many("Radio"));
    let first = app.id(cx, "Radio 00");
    app.unlock_as_well(cx, "Second", many("Garden"));
    app.go_to_security(cx);
    app.keys(cx, "end");
    app.keys(cx, "escape");
    assert_eq!(app.vault_name(cx), "Work");
    app.go_to_security(cx);
    app.with(cx, |view, window, cx| {
        let second = view.vm.list().expect("a list").keys().nth(50);
        let second = second.expect("a row").clone();
        view.pick(&second, window, cx);
        view.rows_pane.update(cx, |rows, _| rows.bring_into_view());
    });
    assert_eq!(app.vault_name(cx), "Second");
    app.state.update(cx, |state, cx| {
        state.remove_vault(&path("Second"), cx).expect("it goes");
    });
    cx.run_until_parked();
    assert_eq!(app.vault_name(cx), "Work");
    assert!(app.lines(cx).iter().all(|line| !line.contains("Garden")));
    let list = app.at(cx, "fp-entry-list").expect("the list");
    assert!(app.row_of(cx, &first).y < list.top() + px(90.));
}

/// Nothing goes on after a lock: neither the rows nor the last day, nor the
/// wait for the moment an entry expires.
#[gpui::test]
fn nothing_is_kept_of_a_locked_vault(cx: &mut TestAppContext) {
    let app = App::someone_leaves(cx, "Locked");
    app.open_calendar(cx);
    app.keys(cx, "enter");
    assert!(app.last_day(cx).is_some());
    assert!(app.holds_a_day(cx));
    app.view.read_with(cx, |view, cx| {
        assert!(view.security.ends.is_some());
        assert!(view.rows_pane.read(cx).holds_rows());
    });
    app.lock(cx);
    assert!(!app.holds_a_day(cx));
    app.view.read_with(cx, |view, cx| {
        assert!(view.security.ends.is_none());
        assert!(!view.rows_pane.read(cx).holds_rows());
    });
}

/// The page can be about another vault than the one on the screen, and it can
/// go away by itself: nobody else reads that vault any more, or it is gone. The
/// day goes with it. The calendar is closed on the way back, and the keyboard
/// is in the list, not on a row that is not there.
#[gpui::test]
fn the_last_day_goes_with_its_page(cx: &mut TestAppContext) {
    // Removing a vault writes the list of vaults.
    if !run_in_own_home(module_path!(), "the_last_day_goes_with_its_page") {
        return;
    }
    let app = open_locked(cx);
    let [ash, _] = app.two_shared_ones(cx);
    let not_shared = |cx: &mut TestAppContext| {
        AppState::share_no_more_for_test(&path("Ash"));
        app.state.update(cx, |_, cx| cx.notify());
    };
    for way in ["left", "not shared", "not shared, closed", "removed"] {
        AppState::share_for_test(&path("Ash"));
        app.go_to_security(cx);
        app.with(cx, |view, window, cx| {
            view.press_end(EndDoes::SomeoneLeaves(ash), &click(), window, cx);
        });
        assert_eq!(app.vault_name(cx), "Birch");
        assert!(!app.calendar_is_open(cx), "{way}");
        app.open_calendar(cx);
        match way {
            "left" => {
                app.keys(cx, "enter");
                assert!(app.holds_a_day(cx));
                app.keys(cx, "escape");
            }
            "not shared" => not_shared(cx),
            "not shared, closed" => {
                // The keyboard is on the field then.
                app.keys(cx, "escape");
                assert!(!app.calendar_is_open(cx) && app.is_leaving(cx));
                not_shared(cx);
            }
            _ => app.state.update(cx, |state, cx| {
                state.remove_vault(&path("Ash"), cx).expect("it goes");
            }),
        }
        cx.run_until_parked();
        assert!(!app.is_leaving(cx), "{way}");
        assert!(app.list_has_the_keyboard(cx), "{way}");
        assert!(!app.holds_a_day(cx), "{way}");
        assert_eq!(app.vault_name(cx), "Birch");
    }
}

// --------------------------------------------------- its row in the sidebar --

/// In the smallest window with large text only the number stands beside
/// "Sicherheit", and VoiceOver reads the same as ever.
#[gpui::test]
fn the_row_in_the_sidebar_keeps_its_name(cx: &mut TestAppContext) {
    let _mode = ds::tests::lock_mode();
    shown_in::with(Language::German, || {
        let app = open(cx, many("Radio"));
        app.wait(cx, Duration::from_secs(2));
        let least = size(px(LEAST_SIZE.0), px(LEAST_SIZE.1));
        for (window, text, has_word) in [
            (size(px(1180.), px(760.)), TextSize::Standard, true),
            (least, TextSize::Standard, true),
            (least, TextSize::Large, false),
        ] {
            let look = Appearance {
                choice: ThemeChoice::Light,
                prefs: A11yPrefs::default(),
                text_size: ds::text_size_points(text),
            };
            cx.update(|cx| ds::apply(cx, look));
            app.see(cx).simulate_resize(window);
            app.with(cx, |view, _, cx| view.draw_all(cx));
            let what = format!("{text:?} in {window:?}");
            assert_eq!(app.at(cx, "fp-wording-0").is_some(), has_word, "{what}");
            let alone = app.at(cx, "fp-wording-last").is_some();
            assert_eq!(alone, !has_word, "{what}");
            let said = heard::again(&mut app.see(cx));
            let says = "Sicherheit, 60 Hinweise";
            assert!(said.iter().any(|node| node.name == says), "{what}");
        }
    });
}

// ------------------------------------------------------ the large button --

/// The large button is about the entry on the page, wherever the keyboard is:
/// on a folder in the sidebar, or in the name of one.
#[gpui::test]
fn the_large_button_means_the_entry(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.go_to_security(cx);
    let system = app.pick(cx, "NHQ 100");
    let edits = Overlay::EditEntry {
        entry_id: system.as_str().to_string(),
    };
    let folder = app.folder_id(cx, "Nordhafen AG");
    for naming in [false, true] {
        app.keys_to_folder(cx, "Nordhafen AG");
        if naming {
            app.with(cx, |view, window, cx| {
                view.begin_rename(&folder, window, cx);
            });
            app.keys(cx, "x");
            assert!(app.naming(cx).is_some());
        }
        app.wait(cx, Duration::from_secs(2));
        assert_eq!(app.shown(cx).as_ref(), Some(&system));
        app.click_on(cx, "fp-main-action");
        assert_eq!(app.naming(cx), None, "{naming}");
        assert_eq!(app.overlay(cx), edits, "{naming}");
        app.close_dialog(cx);
    }
}

/// A search that finds nothing has a page without that button, and Return
/// does not press it.
#[gpui::test]
fn return_presses_no_button_of_a_page_that_is_not_there(cx: &mut TestAppContext) {
    let app = open(cx, two_weak_ones());
    app.go_to_security(cx);
    app.wait(cx, Duration::from_secs(2));
    app.keys(cx, "cmd-f q q q");
    assert!(app.view.read_with(cx, |view, _| {
        matches!(view.vm.page(), Some(Page::NoMatch(_))) && view.advised().is_none()
    }));
    app.wait(cx, Duration::from_secs(2));
    app.keys(cx, "enter");
    assert_eq!(app.shown(cx), None);
    assert_eq!(app.overlay(cx), Overlay::None);
}

// ------------------------------------------------- the end of the list --

/// What stands under the entries can be reached from the top of a list of any
/// length: VoiceOver has it, Tab leads to it and brings it into view, and the
/// keyboard does not stay on a row that is gone.
#[gpui::test]
fn the_end_of_a_long_list_is_one_tab_away(cx: &mut TestAppContext) {
    AppState::share_for_test(&path("Long"));
    let app = open_locked(cx);
    for count in [3, 40, 5_000] {
        app.unlock(
            cx,
            "Long",
            vault(|root| {
                for at in 0..count {
                    new(&format!("Entry {at:04}"))
                        .login("nora", "monkey12")
                        .add(root);
                }
            }),
        );
        app.lock_screen_is_gone(cx);
        app.go_to_security(cx);
        app.with(cx, |view, window, cx| view.focus_list(window, cx));
        assert_eq!(app.lines(cx).len(), count + 2, "all of them");
        assert_eq!(app.hears_a_button(cx, LEAVES).len(), 1, "{count}");
        let list = app.at(cx, "fp-entry-list").expect("the list");
        let end = |cx: &mut TestAppContext| app.at(cx, "fp-list-end").expect("the row");
        assert_eq!(end(cx).bottom() > list.bottom(), count > 3, "{count}");

        app.keys(cx, "tab");
        assert!(!app.list_has_the_keyboard(cx), "{count}");
        let row = end(cx);
        assert!(row.bottom() <= list.bottom(), "{count}: {row:?} {list:?}");
        assert!(row.top() >= list.top(), "{count}: {row:?} {list:?}");
        assert!(app.at(cx, "fp-focus-ring-inside").is_some(), "{count}");
        assert_eq!(app.hears_a_button(cx, LEAVES).len(), 1, "{count}");
        app.keys(cx, "shift-tab");
        assert!(app.list_has_the_keyboard(cx), "{count}");
        app.keys(cx, "tab");
        app.tap(cx, "enter");
        assert!(app.is_leaving(cx), "{count}");
        assert!(app.list_has_the_keyboard(cx), "{count}");
        app.keys(cx, "escape");
        assert_eq!(app.apart(cx), Some(Apart::Security), "{count}");

        // Under the last entry, as it was.
        let last = app.view.read_with(cx, |view, _| {
            let list = view.vm.list().expect("a list");
            list.keys().last().cloned()
        });
        app.keys(cx, "end");
        let bottom = app.view.read_with(cx, |view, cx| {
            view.rows_pane.read(cx).place_of(last.as_ref()).1
        });
        let gap = end(cx).top() - bottom;
        assert!((gap - px(17.)).abs() < px(1.), "{count}: {gap:?}");
        app.lock(cx);
    }
}

/// Each vault other people read has a row of its own there. Tab stops at each,
/// and Return opens the page about that vault.
#[gpui::test]
fn each_shared_vault_can_be_reached_there(cx: &mut TestAppContext) {
    let app = open_locked(cx);
    let vaults = app.two_shared_ones(cx);
    for (before, vault) in vaults.into_iter().enumerate() {
        app.go_to_security(cx);
        app.with(cx, |view, window, cx| view.focus_list(window, cx));
        for _ in 0..=before {
            app.keys(cx, "tab");
            assert!(!app.list_has_the_keyboard(cx), "{before}");
            assert!(app.at(cx, "fp-focus-ring-inside").is_some(), "{before}");
        }
        app.tap(cx, "enter");
        assert_eq!(app.apart(cx), Some(Apart::Leaving(vault)), "{before}");
        assert!(app.list_has_the_keyboard(cx), "{before}");
        app.keys(cx, "escape");
        assert_eq!(app.apart(cx), Some(Apart::Security), "{before}");
    }
}

/// Another vault is shared while the keyboard is on the row of the first and
/// the list is scrolled away from it. The list stays where it is, and the new
/// row comes into view as soon as the keyboard is on it.
#[gpui::test]
fn a_row_that_comes_later_is_brought_into_view(cx: &mut TestAppContext) {
    let app = open_locked(cx);
    AppState::share_for_test(&path("Beech"));
    app.unlock(cx, "Alder", many("Radio"));
    app.lock_screen_is_gone(cx);
    let alder = app.vault_id(cx);
    app.unlock_as_well(cx, "Beech", many("Entry"));
    app.go_to_security(cx);
    let ends = |cx: &mut TestAppContext| {
        let lines = app.lines(cx);
        lines.iter().filter(|line| line.starts_with('>')).count()
    };
    let ring = |cx: &mut TestAppContext| app.at(cx, "fp-focus-ring-inside").expect("a ring");
    assert_eq!(ends(cx), 1);
    app.with(cx, |view, window, cx| view.focus_list(window, cx));
    app.keys(cx, "tab");
    let list = app.at(cx, "fp-entry-list").expect("the list");
    assert!(ring(cx).bottom() <= list.bottom());
    app.see(cx).simulate_event(ScrollWheelEvent {
        position: list.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(100_000.))),
        ..ScrollWheelEvent::default()
    });
    cx.run_until_parked();
    assert!(ring(cx).top() > list.bottom());

    AppState::share_for_test(&path("Alder"));
    app.state.update(cx, |_, cx| cx.notify());
    app.wait(cx, Duration::from_secs(2));
    assert_eq!(ends(cx), 2);
    assert!(ring(cx).top() > list.bottom(), "the list did not move");
    app.keys(cx, "shift-tab");
    let row = ring(cx);
    assert!(row.top() >= list.top() && row.bottom() <= list.bottom());
    app.tap(cx, "enter");
    assert_eq!(app.apart(cx), Some(Apart::Leaving(alder)));
}

/// A row that is half in view is pressed. The list does not scroll away under
/// the pointer, so the press ends on it.
#[gpui::test]
fn a_row_at_the_lower_edge_can_be_clicked(cx: &mut TestAppContext) {
    AppState::share_for_test(&path("Edge"));
    let app = open_locked(cx);
    app.unlock(cx, "Edge", many("Entry"));
    app.lock_screen_is_gone(cx);
    app.go_to_security(cx);
    let list = app.at(cx, "fp-entry-list").expect("the list");
    let row = app.at(cx, "fp-list-end").expect("the row").center();
    app.see(cx).simulate_event(ScrollWheelEvent {
        position: list.center(),
        delta: ScrollDelta::Pixels(point(px(0.), list.bottom() - px(8.) - row.y)),
        ..ScrollWheelEvent::default()
    });
    cx.run_until_parked();
    let row = app.at(cx, "fp-list-end").expect("the row");
    assert!(row.center().y < list.bottom() && row.bottom() > list.bottom());
    app.click(cx, row.center());
    assert!(app.is_leaving(cx));
}

/// "Show" puts the hidden entries into the list, and its row is gone then.
#[gpui::test]
fn the_keyboard_leaves_a_row_that_goes(cx: &mut TestAppContext) {
    let app = open(cx, two_weak_ones());
    app.go_to_security(cx);
    app.pick(cx, "Garden");
    app.with(cx, |view, window, cx| {
        view.hide_shown_notice(true, window, cx)
    });
    assert_eq!(app.lines(cx), ["[Easy to guess]", "Mail", "> 1 hidden"]);
    app.with(cx, |view, window, cx| view.focus_list(window, cx));
    app.keys(cx, "tab");
    app.tap(cx, "enter");
    assert!(app.lines(cx).contains(&"Garden".to_string()));
    assert!(app.list_has_the_keyboard(cx));
}

/// The keyboard is on "Unlock" when that vault leaves the list, and the row
/// of the next one comes up in its place. Return does not mean that one.
#[gpui::test]
fn a_button_goes_with_its_vault(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "a_button_goes_with_its_vault") {
        return;
    }
    let app = open(cx, two_weak_ones());
    app.state.update(cx, |state, _| {
        state.remember_for_test(path("Home"));
        state.remember_for_test(path("Old"));
    });
    let asks_for = |cx: &mut TestAppContext| {
        app.state
            .read_with(cx, |state, _| match state.vault_status() {
                VaultStatus::AwaitingPassword { path, .. } => Some(path.clone()),
                _ => None,
            })
    };
    let go = |cx: &mut TestAppContext, tabs: usize| {
        app.go_to_security(cx);
        app.with(cx, |view, window, cx| view.focus_list(window, cx));
        app.keys(cx, &["tab"].repeat(tabs).join(" "));
    };
    // How far it is from the list to that button.
    let tabs = (1..10).find(|tabs| {
        go(cx, *tabs);
        app.tap(cx, "enter");
        app.close_dialog(cx);
        asks_for(cx).is_some()
    });
    let tabs = tabs.expect("the button");
    assert_eq!(asks_for(cx), Some(path("Home")));
    app.state
        .update(cx, |state, cx| state.request_password(path("Work"), cx));
    cx.run_until_parked();
    app.lock_screen_is_gone(cx);

    go(cx, tabs);
    app.state.update(cx, |state, cx| {
        state.remove_vault(&path("Home"), cx).expect("it goes");
    });
    cx.run_until_parked();
    app.tap(cx, "enter");
    assert!(app.is_open(cx), "nobody asked for another vault");
    app.close_dialog(cx);
    go(cx, tabs);
    app.tap(cx, "enter");
    assert_eq!(asks_for(cx), Some(path("Old")));
}

/// Each button of the overview says which vault it is about.
#[gpui::test]
fn a_button_of_the_overview_names_its_vault(cx: &mut TestAppContext) {
    let app = open(cx, two_weak_ones());
    app.go_to_security(cx);
    let bank = app.id(cx, "Bank");
    // The folder of the vault does not exist.
    app.edit(cx, &bank, |draft| draft.username = "nora2".into());
    let label = app.view.read_with(cx, |view, _| {
        let page = view.vm.security().expect("the page").clone();
        match &page.beside {
            crate::ui::vm::security::Beside::Overview(overview) => {
                overview.unsaved[0].verb.clone().expect("a verb")
            }
            crate::ui::vm::security::Beside::Entry { .. } => panic!("the overview"),
        }
    });
    let buttons = app.hears_a_button(cx, &label);
    assert_eq!(buttons.len(), 1);
    assert_eq!(buttons[0].description, "Work");
}
