//! The keyboard in the sidebar. A key there means the row it is on, and never
//! the entry on the page: the row can be a place that is no folder, and a
//! folder can go while somebody is about to press.

use super::folders::{four_folders, with_folders};
use super::on_screen::TheKeys;
use super::*;
use crate::app::actions::{DeleteEntry, DuplicateEntry, EditEntry, MoveEntryToGroup};
use crate::ui::vm::main::{Naming, SidebarItem, Zone};

const READ: Duration = Duration::from_millis(300);

/// One folder, so that none is left without it.
fn one_folder() -> VaultDocument {
    vault(|root| {
        new("Mailbox").login("nora", "pw-mail").add(root);
        folder(root, "Work", |group| {
            new("Wiki").login("nora", "pw-wiki").add(group);
        });
    })
}

/// A customer under the head of all of them, and a folder.
fn customers() -> VaultDocument {
    vault(|root| {
        new("Mailbox").login("nora", "pw-mail").add(root);
        folder(root, "Customers", |group| {
            folder(group, "Nordhafen", |group| {
                new("Portal").login("nora", "pw").add(group);
            });
        });
        folder(root, "Work", |_| {});
    })
}

impl App {
    /// Puts the keyboard on a row of the sidebar and leaves it there.
    pub(super) fn keys_on(&self, cx: &mut TestAppContext, zone: Zone, name: &str) {
        self.keys(cx, "tab");
        self.place_row(cx, zone, name);
        self.with(cx, |view, window, cx| {
            window.focus(&view.zone_focus[zone as usize].clone(), cx);
        });
    }

    fn keys_on_the_head(&self, cx: &mut TestAppContext, name: &str) {
        let id = self.folder_id(cx, name);
        self.keys(cx, "tab");
        self.with(cx, |view, window, cx| {
            let focus = view.sidebar_pane.read(cx).head_focus(&id);
            window.focus(&focus.expect("its button"), cx);
        });
        assert_eq!(self.at_the_keys(cx).as_deref(), Some(name));
    }

    pub(super) fn keys_are_in_the_sidebar(&self, cx: &mut TestAppContext) -> bool {
        self.with(cx, |view, window, _| view.in_the_sidebar(window))
    }

    /// Nothing happened to the entry on the page, and nothing opened.
    fn left_alone(&self, cx: &mut TestAppContext, entry: &EntryKey, why: &str) {
        assert_eq!(self.in_trash(cx, entry), Some(false), "{why}");
        assert_eq!(self.overlay(cx), Overlay::None, "{why}");
        assert!(!self.is_editing(cx), "{why}");
        let entries = self.state.read_with(cx, |state, _| {
            let vault = state.open_vault().expect("a vault");
            let entries = vault.snapshot().entries_recursive().into_iter();
            entries.filter(|entry| entry.title == "Mailbox").count()
        });
        assert_eq!(entries, 1, "{why}: one of it");
    }
}

/// On a place that is no folder, and on the buttons of the sidebar, the keys
/// that change an entry or a folder do nothing.
#[gpui::test]
fn a_key_in_the_sidebar_never_changes_the_entry(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    app.lock_screen_is_gone(cx);
    let mail = app.pick(cx, "Mailbox");
    let vault = app.view.read_with(cx, |view, _| view.vault_name());
    let commands: [&dyn gpui::Action; 4] =
        [&DeleteEntry, &EditEntry, &DuplicateEntry, &MoveEntryToGroup];
    let nothing_happens = |cx: &mut TestAppContext, name: &str| {
        for keys in ["cmd-backspace", "cmd-e", "cmd-d"] {
            app.keys(cx, keys);
            app.left_alone(cx, &mail, &format!("{keys} on {name}"));
        }
        for command in commands {
            app.dispatch(cx, command);
            app.left_alone(cx, &mail, &format!("{} on {name}", command.name()));
        }
        assert_eq!(app.naming(cx), None, "{name}");
        assert!(app.keys_are_in_the_sidebar(cx), "{name}");
        let starred = app.view.read_with(cx, |view, _| view.vm.has_favorites());
        assert!(!starred, "{name}");
    };
    for (zone, name) in [
        (Zone::Top, "Favorites"),
        (Zone::Middle, &*vault),
        (Zone::Foot, "Trash"),
    ] {
        app.keys_on(cx, zone, name);
        nothing_happens(cx, name);
    }
    // The button behind the last row.
    app.keys(cx, "tab");
    let on_a_row = app.with(cx, |view, window, _| {
        view.zone_focus.iter().any(|zone| zone.is_focused(window))
    });
    assert!(!on_a_row);
    nothing_happens(cx, "a button");

    // "Security" is no folder either, also while its own list is there.
    app.keys_on(cx, Zone::Foot, "Security");
    nothing_happens(cx, "Security");
    app.keys(cx, "enter");
    app.pick(cx, "Mailbox");
    app.keys_on(cx, Zone::Foot, "Security");
    nothing_happens(cx, "Security, which is open");
}

/// The last folder goes, by the same key or by a sync. The next press was
/// meant for it, whether somebody has seen that it is gone or not.
#[gpui::test]
fn the_key_for_a_folder_that_is_gone_does_nothing(cx: &mut TestAppContext) {
    let app = open(cx, one_folder());
    app.lock_screen_is_gone(cx);
    let mail = app.pick(cx, "Mailbox");
    for by_the_key in [true, false] {
        app.keys_to_folder(cx, "Work");
        if by_the_key {
            app.keys(cx, "cmd-backspace");
        } else {
            app.the_sync_takes(cx, "Work");
        }
        assert_eq!(app.folder(cx, "Work"), None);
        for waits in [Duration::ZERO, READ] {
            app.wait(cx, waits);
            for keys in ["cmd-backspace", "cmd-e"] {
                app.keys(cx, keys);
                app.left_alone(cx, &mail, &format!("{keys} after {waits:?}"));
            }
        }
        if by_the_key {
            app.keys(cx, "cmd-z");
            assert!(app.folder(cx, "Work").is_some());
        }
    }
}

/// The head with the customers in it goes, and its button with the keyboard
/// on it. That stays in the sidebar, where it can be seen, and it means the
/// row it is on now only once somebody could read that.
#[gpui::test]
fn the_keyboard_stays_when_the_head_it_is_on_goes(cx: &mut TestAppContext) {
    let app = open(cx, customers());
    app.lock_screen_is_gone(cx);
    let mail = app.pick(cx, "Mailbox");
    app.keys_on_the_head(cx, "Customers");
    app.the_sync_takes(cx, "Customers");
    assert!(app.keys_are_in_the_sidebar(cx));
    for keys in ["cmd-backspace", "cmd-e", "cmd-shift-n"] {
        app.keys(cx, keys);
        app.left_alone(cx, &mail, keys);
        assert!(app.folder(cx, "Work").is_some(), "{keys}");
        assert_eq!(app.naming(cx), None, "{keys}");
    }
    app.wait(cx, READ);
    assert_eq!(app.at_the_keys(cx).as_deref(), Some("Work"));
    app.keys(cx, "cmd-backspace");
    assert_eq!(app.folder(cx, "Work"), None);
}

/// A sync moves the rows, and not the keyboard. New folder, new entry and the
/// menu wait as well until somebody could read the row that is there now.
#[gpui::test]
fn what_a_key_begins_is_about_a_row_somebody_has_seen(cx: &mut TestAppContext) {
    let app = open(cx, four_folders());
    app.lock_screen_is_gone(cx);
    let keys = [
        "cmd-shift-n",
        "cmd-n",
        "ctrl-enter",
        "cmd-e",
        "cmd-backspace",
    ];
    for (on, gone, then) in [("Bank", "Archive", "Club"), ("Club", "Club", "Home")] {
        app.keys_to_folder(cx, on);
        app.the_sync_takes(cx, gone);
        for keys in keys {
            app.keys(cx, keys);
            assert_eq!(app.naming(cx), None, "{keys}");
            assert_eq!(app.overlay(cx), Overlay::None, "{keys}");
            assert!(!app.menu_is_open(cx), "{keys}");
            assert_eq!(app.at_the_keys(cx).as_deref(), Some(then), "{keys}");
        }
        app.wait(cx, READ);
    }
    let home = app.folder_id(cx, "Home");
    app.keys(cx, "cmd-shift-n");
    let inside = Some(home.clone());
    assert_eq!(app.naming(cx), Some(Naming::New { inside }));
    app.keys(cx, "escape ctrl-enter");
    assert!(app.menu_is_open(cx));
    app.keys(cx, "escape cmd-n");
    assert_eq!(app.folder_of_the_new_entry(cx).as_deref(), Some(&*home));
}

/// The menu of a folder shows keys beside its commands. While it is open they
/// mean that folder, wherever the keyboard was, and not the entry.
#[gpui::test]
fn the_keys_in_the_menu_of_a_folder_mean_that_folder(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    app.lock_screen_is_gone(cx);
    let mail = app.pick(cx, "Mailbox");
    let row = app.place_of(cx, "Work");
    let work = app.folder_id(cx, "Work");
    let with_its_menu = |cx: &mut TestAppContext, keys: &str| {
        app.right_click(cx, row);
        assert!(app.row_menu_is_open(cx));
        app.keys(cx, keys);
        assert!(!app.menu_is_open(cx));
        app.left_alone(cx, &mail, keys);
    };
    with_its_menu(cx, "cmd-e");
    assert_eq!(app.naming(cx), Some(Naming::Folder(work.clone())));
    app.keys(cx, "escape");
    with_its_menu(cx, "cmd-shift-n");
    let inside = Some(work.clone());
    assert_eq!(app.naming(cx), Some(Naming::New { inside }));
    app.keys(cx, "escape");
    with_its_menu(cx, "cmd-backspace");
    assert_eq!(app.folder(cx, "Work"), None);
    app.keys(cx, "cmd-z");
    app.right_click(cx, row);
    app.keys(cx, "cmd-n");
    assert_eq!(app.folder_of_the_new_entry(cx).as_deref(), Some(&*work));
    app.keys(cx, "escape");

    // The menu of a vault has none of them.
    let vault = app.view.read_with(cx, |view, _| view.vault_name());
    let row = app.place_row(cx, Zone::Middle, &vault);
    for keys in ["cmd-backspace", "cmd-e"] {
        app.right_click(cx, row);
        assert!(app.row_menu_is_open(cx));
        app.keys(cx, keys);
        app.left_alone(cx, &mail, keys);
    }
}

/// A sync takes the folder away whose menu is open. The menu goes with it,
/// and the key that was on its way means nothing: neither the entry nor what
/// Return would do with it.
#[gpui::test]
fn a_menu_that_goes_leaves_its_keys_to_nothing(cx: &mut TestAppContext) {
    let app = open(cx, one_folder());
    app.lock_screen_is_gone(cx);
    let mail = app.pick(cx, "Mailbox");
    let row = app.place_of(cx, "Work");
    app.right_click(cx, row);
    app.the_sync_takes(cx, "Work");
    assert!(!app.menu_is_open(cx));
    for keys in ["cmd-backspace", "cmd-e", "enter"] {
        app.keys(cx, keys);
        app.left_alone(cx, &mail, keys);
        assert_eq!(app.copied(), None, "{keys}");
    }
    app.wait(cx, READ);
    app.keys(cx, "cmd-backspace");
    assert_eq!(app.in_trash(cx, &mail), Some(true), "now it is the entry's");
}

/// The same on "Security": Return neither begins with the first entry nor
/// changes the password of the one that is shown.
#[gpui::test]
fn a_menu_that_goes_leaves_return_to_nothing_on_security(cx: &mut TestAppContext) {
    let app = open(cx, customers());
    app.lock_screen_is_gone(cx);
    app.the_sync_does(cx, |database| {
        change_entry(database, "Mailbox", |mut entry| {
            entry.times.expiry = Some(chrono::DateTime::UNIX_EPOCH.naive_utc());
            entry.times.expires = Some(true);
        });
    });
    app.with(cx, |view, window, cx| {
        view.open_row(&SidebarItem::Security, &ClickEvent::default(), window, cx);
    });
    let its_menu_goes = |cx: &mut TestAppContext, name: &str| {
        app.wait(cx, READ);
        let row = app.place_of(cx, name);
        app.right_click(cx, row);
        assert!(app.menu_is_open(cx));
        app.the_sync_takes(cx, name);
        assert!(!app.menu_is_open(cx));
        app.keys(cx, "enter");
    };
    its_menu_goes(cx, "Work");
    assert_eq!(app.shown(cx), None);
    app.wait(cx, READ);
    app.keys(cx, "enter");
    let mail = app.shown(cx).expect("the first entry");
    its_menu_goes(cx, "Nordhafen");
    app.left_alone(cx, &mail, "enter");
    app.wait(cx, READ);
    app.keys(cx, "enter");
    assert_eq!(app.edited(cx), app.shown(cx));
}

/// The same with the keyboard in the sidebar. Once the menu is gone it is on
/// another folder there, and the key does not mean that one either: whether
/// the menu came by key on the row itself or with the mouse on another one,
/// and whether the window has heard of the sync yet or not.
#[gpui::test]
fn a_menu_that_goes_leaves_its_keys_to_no_other_folder(cx: &mut TestAppContext) {
    let names = ["A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L"];
    let app = open(
        cx,
        vault(|root| {
            new("Mailbox").login("nora", "pw-mail").add(root);
            for name in names {
                folder(root, name, |_| {});
            }
        }),
    );
    app.lock_screen_is_gone(cx);
    let mail = app.pick(cx, "Mailbox");
    let mut left = names.to_vec();
    for by_key in [true, false] {
        for heard in [true, false] {
            let why = format!("by key: {by_key}, heard: {heard}");
            // The menu of the first one, and the keys on that or the next.
            let gone = left.remove(0);
            let row = app.place_of(cx, gone);
            app.keys_to_folder(cx, if by_key { gone } else { left[0] });
            app.wait(cx, READ);
            if by_key {
                app.keys(cx, "ctrl-enter");
            } else {
                app.right_click(cx, row);
            }
            app.wait(cx, READ);
            assert!(app.row_menu_is_open(cx), "{why}");
            if heard {
                app.the_sync_takes(cx, gone);
            } else {
                app.with(cx, |view, window, cx| {
                    view.state.update(cx, |state, _| {
                        state.document_for_test().synced_for_test(|database| {
                            change_folder(database, gone, |group| group.remove());
                        });
                    });
                    let keys = view.the_keys_mean(window, cx);
                    assert!(keys == TheKeys::Nothing, "{why}");
                });
            }
            assert!(!app.menu_is_open(cx), "{why}");
            for keys in ["cmd-backspace", "cmd-e", "cmd-n", "cmd-shift-n"] {
                app.keys(cx, keys);
                app.left_alone(cx, &mail, &format!("{keys}, {why}"));
                assert_eq!(app.naming(cx), None, "{keys}, {why}");
                for name in &left {
                    assert!(app.folder(cx, name).is_some(), "{name}, {keys}, {why}");
                }
            }
            app.wait(cx, READ);
            let now = app.at_the_keys(cx).expect("a folder");
            app.keys(cx, "cmd-backspace");
            assert_eq!(app.folder(cx, &now), None, "somebody could read it, {why}");
            left.retain(|name| *name != now);
        }
    }
}

/// With the keyboard in the list or the search, the keys in the menu of a
/// folder for a new one and for a new entry mean neither the vault nor the
/// folder that is shown, once a sync has closed that menu.
#[gpui::test]
fn a_menu_that_goes_begins_nothing_new(cx: &mut TestAppContext) {
    let app = open(cx, four_folders());
    app.lock_screen_is_gone(cx);
    let mail = app.pick(cx, "Mailbox");
    for (name, comes_from) in [("Archive", "home"), ("Bank", "cmd-f")] {
        let row = app.place_of(cx, name);
        app.keys(cx, comes_from);
        app.right_click(cx, row);
        assert!(app.row_menu_is_open(cx));
        app.the_sync_takes(cx, name);
        assert!(!app.menu_is_open(cx));
        assert!(!app.keys_are_in_the_sidebar(cx));
        for keys in ["cmd-n", "cmd-shift-n"] {
            app.keys(cx, keys);
            app.left_alone(cx, &mail, keys);
            assert_eq!(app.naming(cx), None, "{keys} after {comes_from}");
        }
        app.wait(cx, READ);
        app.keys(cx, "cmd-shift-n");
        assert_eq!(app.naming(cx), Some(Naming::New { inside: None }));
        app.keys(cx, "escape");
    }
}

/// While somebody writes a name, "Delete" and "Edit" of the menu bar are not
/// about the entry, and the name stays open.
#[gpui::test]
fn the_menu_bar_leaves_a_name_alone(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    app.lock_screen_is_gone(cx);
    let mail = app.pick(cx, "Mailbox");
    for written in ["", "a b"] {
        app.keys(cx, "cmd-shift-n");
        app.keys(cx, written);
        let commands: [&dyn gpui::Action; 2] = [&DeleteEntry, &EditEntry];
        for command in commands {
            app.dispatch(cx, command);
            app.left_alone(cx, &mail, command.name());
            assert_eq!(app.naming(cx), Some(Naming::New { inside: None }));
        }
        app.keys(cx, "escape");
    }
}

/// ⇧⌘N while a name is written keeps it and begins the next folder beside it.
#[gpui::test]
fn one_folder_after_another_is_made_side_by_side(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    app.keys_to_folder(cx, "Work");
    let work = app.folder_id(cx, "Work");
    app.keys(cx, "cmd-shift-n o n e cmd-shift-n");
    let inside = Some(work.clone());
    assert_eq!(app.naming(cx), Some(Naming::New { inside }));
    app.keys(cx, "t w o enter");
    for name in ["one", "two"] {
        let (_, inside) = app.folder(cx, name).expect(name);
        assert_eq!(inside, "Work", "{name}");
    }
    app.with(cx, |view, window, cx| view.focus_list(window, cx));
    app.keys(cx, "cmd-shift-n s i x cmd-shift-n");
    assert_eq!(app.naming(cx), Some(Naming::New { inside: None }));
    // A new entry goes into the folder that has just got its name.
    app.keys(cx, "t e n cmd-n");
    let ten = app.folder_id(cx, "ten");
    assert_eq!(app.folder_of_the_new_entry(cx).as_deref(), Some(&*ten));
}

/// The keyboard goes back to where it was when a name is dropped, and to the
/// folder when it has one.
#[gpui::test]
fn a_name_gives_the_keyboard_back(cx: &mut TestAppContext) {
    let app = open(cx, customers());
    let focus_is = |cx: &mut TestAppContext, of: &dyn Fn(&MainView, &gpui::App) -> FocusHandle| {
        app.with(cx, |view, window, cx| of(view, cx).is_focused(window))
    };
    app.keys(cx, "cmd-f cmd-shift-n escape");
    let search = |view: &MainView, cx: &gpui::App| view.search.read(cx).focus_handle(cx);
    assert!(focus_is(cx, &search), "in the search");
    app.keys_on(cx, Zone::Top, "Favorites");
    app.keys(cx, "cmd-shift-n x escape");
    let top = |view: &MainView, _: &gpui::App| view.zone_focus[Zone::Top as usize].clone();
    assert!(focus_is(cx, &top), "on the first places");

    let customers = app.folder_id(cx, "Customers");
    let work = app.folder_id(cx, "Work");
    app.keys_on_the_head(cx, "Customers");
    for keys in ["cmd-e escape", "cmd-e enter", "cmd-shift-n escape"] {
        app.keys(cx, keys);
        assert_eq!(app.at_the_keys(cx).as_deref(), Some("Customers"), "{keys}");
    }
    let head = |view: &MainView, cx: &gpui::App| {
        let pane = view.sidebar_pane.read(cx);
        pane.head_focus(&customers).expect("its button")
    };
    assert!(focus_is(cx, &head));

    // It becomes a row, and a row becomes a head.
    app.keys(cx, "cmd-e c l u b enter");
    assert_eq!(app.at_the_keys(cx).as_deref(), Some("club"));
    app.keys(cx, "cmd-e shift-c u s t o m e r s enter");
    assert_eq!(app.at_the_keys(cx).as_deref(), Some("Customers"));
    assert!(focus_is(cx, &head));
    app.keys_to_folder(cx, "Work");
    app.keys(cx, "cmd-e escape");
    assert_eq!(app.folder_id(cx, "Work"), work);
    assert_eq!(app.at_the_keys(cx).as_deref(), Some("Work"));
}

/// Of the buttons that add a folder one at a time shows the keys: the one that
/// does what they do now.
#[gpui::test]
fn one_plus_shows_the_keys_for_a_new_folder(cx: &mut TestAppContext) {
    let app = open(cx, customers());
    let head = app.folder_id(cx, "Customers");
    let shows = |cx: &mut TestAppContext, inside: Option<&SharedString>| {
        app.with(cx, |view, window, cx| {
            let pane = view.sidebar_pane.read(cx);
            view.new_folder_comes_into(inside, pane, window)
        })
    };
    assert!(shows(cx, None) && !shows(cx, Some(&head)));
    app.keys_on_the_head(cx, "Customers");
    assert!(!shows(cx, None) && shows(cx, Some(&head)));
    // It makes one in there, which none of the two does.
    app.keys_to_folder(cx, "Work");
    assert!(!shows(cx, None) && !shows(cx, Some(&head)));
}

/// While a name is written or a menu is open the keyboard is on no row. The
/// button that shows the keys goes by what is open then, as they do.
#[gpui::test]
fn the_plus_with_the_keys_goes_by_what_is_open(cx: &mut TestAppContext) {
    let app = open(cx, customers());
    app.lock_screen_is_gone(cx);
    let head = app.folder_id(cx, "Customers");
    let work = app.folder_id(cx, "Work");
    let vault = app.view.read_with(cx, |view, _| view.vault_name());
    let of_the_vault = app.place_row(cx, Zone::Middle, &vault);
    let of_work = app.place_of(cx, "Work");
    // What is open, the keys that open it, and where the next folder comes.
    let opens = [
        ("a new customer", "Customers", "cmd-shift-n", Some(&head)),
        ("a new folder", "", "cmd-shift-n", None),
        ("another name", "Work", "cmd-e", None),
        (
            "the menu of the customers",
            "Customers",
            "ctrl-enter",
            Some(&head),
        ),
        ("the menu of a folder", "", "", Some(&work)),
        ("the menu of a vault", "Customers", "", None),
    ];
    for (what, on, keys, inside) in opens {
        app.with(cx, |view, window, cx| view.focus_list(window, cx));
        match on {
            "Customers" => app.keys_on_the_head(cx, on),
            "" => {}
            folder => app.keys_to_folder(cx, folder),
        }
        match (keys, inside) {
            ("", Some(_)) => app.right_click(cx, of_work),
            ("", None) => app.right_click(cx, of_the_vault),
            _ => app.keys(cx, keys),
        }
        app.wait(cx, READ);
        let (at_the_top, in_the_head) = app.with(cx, |view, window, cx| {
            let pane = view.sidebar_pane.read(cx);
            let shows = |inside| view.new_folder_comes_into(inside, pane, window);
            (shows(None), shows(Some(&head)))
        });
        assert_eq!(at_the_top, inside.is_none(), "{what}");
        assert_eq!(in_the_head, inside == Some(&head), "{what}");
        app.keys(cx, "cmd-shift-n");
        let inside = inside.cloned();
        assert_eq!(app.naming(cx), Some(Naming::New { inside }), "{what}");
        app.keys(cx, "escape");
    }
}

/// The menu of the row that is selected opens by key also when that row was
/// scrolled out of sight.
#[gpui::test]
fn the_menu_opens_for_a_row_out_of_sight(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            for at in 0..80 {
                new(&format!("Entry {at:02}")).login("nora", "pw").add(root);
            }
        }),
    );
    app.lock_screen_is_gone(cx);
    app.keys(cx, "end");
    let list = app.at(cx, "fp-entry-list").expect("the list");
    app.see(cx).simulate_event(ScrollEvent {
        position: list.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(9000.))),
        ..ScrollEvent::default()
    });
    cx.run_until_parked();
    app.keys(cx, "ctrl-enter");
    assert!(app.menu_is_open(cx));
    let menu = app.at(cx, "fp-main-menu").expect("the menu");
    let shown = app.shown(cx).expect("an entry");
    let row = app.row_of(cx, &shown);
    assert!(list.contains(&row), "the row is in sight again");
    assert!(menu.left() >= list.left() && menu.left() < list.right());
}
