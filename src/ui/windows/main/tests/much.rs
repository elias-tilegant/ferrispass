//! A vault with far more folders and tags than fit on the screen. The window
//! draws those that show, and everything else about them is as in a small one.

use super::menu::MenuKind;
use super::*;
use crate::ui::shown::MOST_ROWS;
use crate::ui::vm::main::Zone;

const FOLDERS: usize = 400;

/// 400 folders under a head of their own, each with an entry.
fn many_folders() -> VaultDocument {
    vault(|root| {
        new("Mailbox").login("nora", "pw-mail").add(root);
        for at in 0..FOLDERS {
            folder(root, &format!("Folder {at:03}"), |group| {
                new(&format!("Entry {at:03}"))
                    .login("nora", "pw")
                    .add(group);
            });
        }
    })
}

/// Entries with a tag each.
fn many_tags(count: usize) -> VaultDocument {
    vault(|root| {
        new("Mailbox").login("nora", "pw-mail").add(root);
        for at in 0..count {
            new(&format!("Entry {at:04}"))
                .login("nora", "pw")
                .tag(&format!("tag{at:04}"))
                .add(root);
        }
    })
}

impl App {
    /// How many rows of the sidebar the last frame has.
    fn places_drawn(&self, cx: &mut TestAppContext) -> usize {
        self.view
            .read_with(cx, |view, cx| view.sidebar_pane.read(cx).rows.get())
    }

    /// Turns the wheel over `at`, down with a positive number.
    fn wheel(&self, cx: &mut TestAppContext, at: Point<Pixels>, by: f32) {
        self.see(cx).simulate_event(ScrollWheelEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.), px(-by))),
            ..ScrollWheelEvent::default()
        });
        cx.run_until_parked();
    }

    /// Every part of the open menu has something in it: a row, or what the
    /// menu says at its end.
    fn is_full(&self, cx: &mut TestAppContext, when: &str) {
        let menu = self.at(cx, "fp-main-menu").expect("the menu");
        let rows = self.with(cx, |view, _, _| view.menu_rows(MenuKind::Kinds).len());
        let mut drawn: Vec<Bounds<Pixels>> = (0..rows)
            .filter_map(|row| {
                let selector = Box::leak(format!("fp-main-menu-row-{row}").into_boxed_str());
                self.at(cx, selector)
            })
            .collect();
        drawn.extend(self.at(cx, "fp-main-menu-left-out"));
        let mut line = menu.top() + px(16.);
        while line < menu.bottom() - px(16.) {
            // Between two groups there is a little room.
            let is_near = |at: &Bounds<Pixels>| at.top() <= line + px(14.) && line < at.bottom();
            assert!(
                drawn.iter().any(is_near),
                "{when}: nothing at {line:?} of {menu:?}"
            );
            line += px(8.);
        }
    }

    fn places(&self, cx: &mut TestAppContext) -> Bounds<Pixels> {
        self.view
            .read_with(cx, |view, cx| view.sidebar_pane.read(cx).scroll_area())
    }

    fn shown_folder(&self, cx: &mut TestAppContext) -> Option<String> {
        self.view.read_with(cx, |view, _| match view.vm.place() {
            Place::Group(id) => Some(view.vm.folder_name(id)?.to_string()),
            _ => None,
        })
    }
}

/// The keys reach every folder, a click means the one under the pointer, and
/// only a part of them is ever drawn.
#[gpui::test]
fn of_many_folders_the_ones_in_view_are_drawn(cx: &mut TestAppContext) {
    let app = open(cx, many_folders());
    app.lock_screen_is_gone(cx);
    let few = 3..=150;
    assert!(few.contains(&app.places_drawn(cx)));
    for name in ["Folder 000", "Folder 399", "Folder 200", "Folder 213"] {
        app.keys_to_folder(cx, name);
        let row = app
            .view
            .read_with(cx, |view, cx| view.sidebar_pane.read(cx).measured());
        let row = row.unwrap_or_else(|| panic!("{name} is drawn"));
        let places = app.places(cx);
        assert!(
            places.contains(&row.center()),
            "{name}: {row:?} in {places:?}"
        );
        app.tap(cx, "enter");
        assert_eq!(app.shown_folder(cx).as_deref(), Some(name));
        assert!(few.contains(&app.places_drawn(cx)));
    }

    // The mouse, far from the row the keys are on.
    let (places, row) = (app.places(cx), app.place_of(cx, "Folder 213"));
    app.wheel(cx, places.center(), -28. * 100.);
    app.click(cx, row);
    assert_eq!(app.shown_folder(cx).as_deref(), Some("Folder 113"));
    app.wheel(cx, places.center(), 28. * 250.);
    app.click(cx, row);
    assert_eq!(app.shown_folder(cx).as_deref(), Some("Folder 363"));
    assert!(few.contains(&app.places_drawn(cx)));
}

/// A folder gets its name in its own row, wherever the places are scrolled to.
#[gpui::test]
fn a_folder_far_away_gets_a_name(cx: &mut TestAppContext) {
    let app = open(cx, many_folders());
    app.lock_screen_is_gone(cx);
    let id = app.folder_id(cx, "Folder 300");
    app.with(cx, |view, window, cx| view.begin_rename(&id, window, cx));
    app.keys(cx, "cmd-a n e w enter");
    assert_eq!(app.folder(cx, "new").map(|(folder, _)| folder), Some(id));
    // One that is not there yet comes before all others.
    let places = app.places(cx);
    app.wheel(cx, places.center(), 5_000.);
    app.with(cx, |view, window, cx| view.begin_folder(None, window, cx));
    app.keys(cx, "f i r s t enter");
    assert!(app.folder(cx, "first").is_some());
}

/// An entry goes to the folder it is let go on, after the places have scrolled
/// under it to rows that were not drawn when it was picked up.
#[gpui::test]
fn an_entry_is_dropped_on_a_folder_far_away(cx: &mut TestAppContext) {
    let app = open(cx, many_folders());
    app.lock_screen_is_gone(cx);
    let (key, target) = (app.id(cx, "Entry 000"), app.place_of(cx, "Folder 005"));
    let (row, places) = (app.row_of(cx, &key), app.places(cx));
    app.press(cx, row);
    app.carry(cx, row + point(px(-20.), px(4.)));
    app.carry(cx, target);
    app.view.update(cx, |view, cx| {
        view.sidebar_pane.read(cx).scroll_a_bit(28. * 300.);
        view.draw_sidebar(cx);
    });
    cx.run_until_parked();
    app.wait(cx, Duration::from_millis(400));
    assert!(places.contains(&target));
    app.let_go(cx, target);
    let folder = app.view.read_with(cx, |view, _| {
        let folder = view.vm.folder_of(&key).expect("a folder");
        view.vm.folder_name(&folder).expect("its name").to_string()
    });
    assert_eq!(folder, "Folder 305");
}

/// The menu of 300 tags scrolls with the keys and the wheel, and a row does
/// what it says.
#[gpui::test]
fn of_many_tags_the_ones_in_view_are_drawn(cx: &mut TestAppContext) {
    let app = open(cx, many_tags(300));
    app.lock_screen_is_gone(cx);
    app.open_menu(cx, MenuKind::Kinds);
    let menu = app.at(cx, "fp-main-menu").expect("the menu");
    assert_eq!(app.at(cx, "fp-main-menu-row-250"), None, "not drawn");
    let rows = app.with(cx, |view, _, _| {
        let rows = view.menu_rows(MenuKind::Kinds);
        rows.into_iter().map(|row| row.label).collect::<Vec<_>>()
    });
    assert!(rows.len() > 300);

    let in_view = |cx: &mut TestAppContext, row: usize| {
        let selector = Box::leak(format!("fp-main-menu-row-{row}").into_boxed_str());
        let at = app.at(cx, selector).unwrap_or_else(|| panic!("row {row}"));
        assert!(menu.contains(&at.center()), "{row}: {at:?} in {menu:?}");
        at
    };
    let last = rows.len() - 1;
    app.keys(cx, "end");
    in_view(cx, last);
    for step in 1..20 {
        app.keys(cx, "up");
        in_view(cx, last - step);
    }
    app.keys(cx, "home");
    in_view(cx, 0);
    app.wheel(cx, menu.center(), 100. * 32.);
    // The pointer is on none of them yet, and the row it clicks does what the
    // screen says.
    let drawn: Vec<usize> = (0..rows.len())
        .filter(|row| {
            let selector = Box::leak(format!("fp-main-menu-row-{row}").into_boxed_str());
            let at = app.at(cx, selector);
            at.is_some_and(|at| at.contains(&menu.center()))
        })
        .collect();
    let [under] = drawn[..] else {
        panic!("one row is under the pointer: {drawn:?}");
    };
    assert!(under > 80, "{under}");
    app.click(cx, menu.center());
    let narrowed = app.view.read_with(cx, |view, _| {
        let head = &view.vm.list().expect("a list").head;
        let mut chosen = head.more.iter().filter(|choice| choice.chosen);
        chosen.next().map(|choice| choice.word.clone())
    });
    assert_eq!(narrowed.as_ref(), Some(&rows[under]));
    // It opens at the row that is chosen.
    app.open_menu(cx, MenuKind::Kinds);
    in_view(cx, under);
}

/// The rows that show are drawn wherever a long menu was scrolled to. It goes when
/// a sync takes half of them away.
#[gpui::test]
fn a_long_menu_is_full_until_it_goes(cx: &mut TestAppContext) {
    let app = open(cx, many_tags(300));
    app.lock_screen_is_gone(cx);
    app.open_menu(cx, MenuKind::Kinds);
    let menu = app.at(cx, "fp-main-menu").expect("the menu");
    app.wheel(cx, menu.center(), 100_000.);
    app.is_full(cx, "at the end");
    app.the_sync_does(cx, |database| {
        for at in 150..300 {
            change_entry(database, &format!("Entry {at:04}"), |entry| entry.remove());
        }
    });
    assert!(!app.menu_is_open(cx) && !app.menu_is_painted(cx));
}

/// Where a long menu was left says nothing about where the next one begins.
#[gpui::test]
fn a_menu_begins_at_its_own_start(cx: &mut TestAppContext) {
    let app = open(cx, many_tags(300));
    app.lock_screen_is_gone(cx);
    app.open_menu(cx, MenuKind::Kinds);
    let menu = app.at(cx, "fp-main-menu").expect("the menu");
    app.wheel(cx, menu.center(), 2_000.);
    app.keys(cx, "escape");
    app.open_menu(cx, MenuKind::Kinds);
    app.with(cx, |view, _, _| {
        assert_eq!(view.menu_scroll.offset().y, px(0.));
    });
}

/// With more tags than anybody has made the menu says how many it leaves out.
#[gpui::test]
fn a_menu_says_that_it_leaves_tags_out(cx: &mut TestAppContext) {
    menu_of_tags(cx, MOST_ROWS + 3, 3);
}

#[gpui::test]
fn a_menu_with_all_tags_says_nothing(cx: &mut TestAppContext) {
    menu_of_tags(cx, MOST_ROWS, 0);
}

fn menu_of_tags(cx: &mut TestAppContext, tags: usize, not_there: usize) {
    let app = open(cx, many_tags(tags));
    app.lock_screen_is_gone(cx);
    app.open_menu(cx, MenuKind::Kinds);
    app.keys(cx, "end");
    let left_out = app.view.read_with(cx, |view, _| {
        view.vm.list().expect("a list").head.more_left_out
    });
    assert_eq!(left_out, not_there);
    let says_so = app.at(cx, "fp-main-menu-left-out");
    assert_eq!(says_so.is_some(), not_there > 0);
    // Whoever goes to the end sees it.
    if let Some(says_so) = says_so {
        let menu = app.at(cx, "fp-main-menu").expect("the menu");
        assert!(says_so.bottom() <= menu.bottom(), "{says_so:?} in {menu:?}");
        app.is_full(cx, "at the end");
    }
}

/// The places of the top and the foot are never scrolled, and all are there.
#[gpui::test]
fn the_other_places_are_always_drawn(cx: &mut TestAppContext) {
    let app = open(cx, many_folders());
    app.lock_screen_is_gone(cx);
    let places = app.places(cx);
    app.wheel(cx, places.center(), 5_000.);
    for (zone, name) in [(Zone::Top, "Favorites"), (Zone::Foot, "Trash")] {
        let at = app.place_row(cx, zone, name);
        assert!(!places.contains(&at), "{name}");
        app.click(cx, at);
        let shown = app.view.read_with(cx, |view, _| view.vm.place().clone());
        let expected = match zone {
            Zone::Top => Place::Favorites,
            _ => Place::Trash,
        };
        assert_eq!(shown, expected);
    }
}
