//! A menu hangs over the window until it is chosen from, or until something
//! else is done. However it ends, nothing of it stays: it is not on the
//! screen, and the keys mean the list again.

use super::menu::MenuKind;
use super::*;
use crate::app::actions::{DuplicateEntry, EditEntry, NewEntry, PerformAutoTypeForSelected};
use crate::autotype::typer::fake::take_typed;

impl App {
    pub(super) fn open_menu(&self, cx: &mut TestAppContext, kind: MenuKind) {
        self.with(cx, |view, window, cx| match kind {
            MenuKind::Row => {
                let pointer = point(px(400.), px(200.));
                view.open_row_menu(Subject::Shown, pointer, None, window, cx);
            }
            MenuKind::Kinds | MenuKind::Entry => {
                view.toggle_menu(kind, &ClickEvent::default(), window, cx);
            }
        });
        assert!(self.menu_is_open(cx), "the menu {kind:?} opens");
        assert!(self.menu_is_painted(cx), "and is on the screen");
    }

    pub(super) fn menu_is_open(&self, cx: &mut TestAppContext) -> bool {
        self.view.read_with(cx, |view, _| view.menu.is_some())
    }

    /// Whether the last frame has a menu in it, also when the pane it hangs
    /// in was taken from the frame before.
    pub(super) fn menu_is_painted(&self, cx: &mut TestAppContext) -> bool {
        self.see(cx).update(|window, cx| {
            let surface = cx.ds().colors.bg_elevated.hsla;
            let scale = window.scale_factor();
            let widths = [menu::WIDTH, menu::WIDTH + menu::MARKED].map(|wide| wide * scale);
            window.painted_quads().iter().any(|quad| {
                let wide = quad.bounds.size.width.0;
                quad.background == surface.into() && widths.iter().any(|w| (wide - w).abs() < 1.)
            })
        })
    }

    fn menu_has_the_keyboard(&self, cx: &mut TestAppContext) -> bool {
        self.with(cx, |view, window, _| view.menu_focus.is_focused(window))
    }
}

/// Something that is done while a menu is open.
type Way = (&'static str, fn(&App, &mut TestAppContext));

const WAYS: [Way; 17] = [
    ("a copy", |app, cx| app.keys(cx, "cmd-shift-c")),
    ("a look at the password", |app, cx| app.keys(cx, "cmd-y")),
    ("the star", |app, cx| app.keys(cx, "cmd-d")),
    ("the trash", |app, cx| app.keys(cx, "cmd-backspace")),
    ("taking back", |app, cx| app.keys(cx, "cmd-z")),
    ("a second one like it", |app, cx| {
        app.dispatch(cx, &DuplicateEntry);
    }),
    ("the editor", |app, cx| app.dispatch(cx, &EditEntry)),
    ("a new entry", |app, cx| app.dispatch(cx, &NewEntry)),
    ("typing into another window", |app, cx| {
        app.dispatch(cx, &PerformAutoTypeForSelected);
        app.wait(cx, Duration::from_secs(4));
        assert_eq!(take_typed(), "NWEISS_TEST\tpw-nhq\n");
    }),
    ("the search", |app, cx| app.keys(cx, "cmd-f")),
    ("the sidebar goes", |app, cx| app.keys(cx, "ctrl-cmd-s")),
    ("Tab", |app, cx| app.keys(cx, "tab")),
    ("Escape", |app, cx| app.keys(cx, "escape")),
    ("a place", |app, cx| {
        app.with(cx, |view, window, cx| {
            view.go_to(Place::Favorites, window, cx);
        });
    }),
    ("a dialog", |app, cx| {
        app.state
            .update(cx, |state, cx| state.open_overlay(Overlay::About, cx));
        cx.run_until_parked();
    }),
    ("another entry, asked for elsewhere", |app, cx| {
        let other = app.id(cx, "Mailbox");
        app.state
            .update(cx, |state, cx| state.select_entry(other.as_str(), cx));
        cx.run_until_parked();
    }),
    ("the entry is gone", |app, cx| {
        let key = app.shown(cx).expect("an entry");
        app.state.update(cx, |state, cx| {
            state
                .delete_entry_permanent(key.as_str(), cx)
                .expect("the sync removes it");
        });
        cx.run_until_parked();
    }),
];

/// Whatever ends a menu takes it off the screen and out of the way of the
/// keys. The menu of the kinds is about the list, so it stays open when only
/// the entry changes.
#[gpui::test]
fn nothing_of_a_menu_stays_however_it_ends(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let mut wrong = Vec::new();
    for kind in [MenuKind::Kinds, MenuKind::Entry, MenuKind::Row] {
        for (name, way) in WAYS {
            app.unlock(cx, "Work", consultant());
            app.state.update(cx, |state, cx| {
                state.close_overlay(cx);
            });
            app.with(cx, |view, window, cx| {
                view.go_to(Place::AllItems, window, cx);
                view.take_focus(window, cx);
            });
            app.pick(cx, "NHQ 100");
            app.open_menu(cx, kind);
            way(&app, cx);
            let stays = kind == MenuKind::Kinds
                && ["the entry is gone", "another entry, asked for elsewhere"].contains(&name);
            if app.menu_is_open(cx) != stays {
                wrong.push(format!("{kind:?}, {name}: open {}", !stays));
            } else if app.menu_is_painted(cx) != stays {
                wrong.push(format!("{kind:?}, {name}: painted {}", !stays));
            } else if app.menu_has_the_keyboard(cx) != stays {
                wrong.push(format!(
                    "{kind:?}, {name}: the keyboard is in it {}",
                    !stays
                ));
            }
            app.keys(cx, "escape");
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A click on a row while a menu is open closes the menu, also when the row
/// is the one that is shown already.
#[gpui::test]
fn a_click_on_a_row_ends_a_menu(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHQ 100");
    for kind in [MenuKind::Kinds, MenuKind::Entry, MenuKind::Row] {
        app.open_menu(cx, kind);
        app.with(cx, |view, window, cx| {
            let row = view.vm.list().and_then(|list| {
                let selected = view.vm.selected()?;
                list.keys().find(|key| *key == selected).cloned()
            });
            view.click_row(&row.expect("the row"), window, cx);
        });
        assert!(
            !app.menu_is_open(cx) && !app.menu_is_painted(cx),
            "{kind:?}"
        );
        assert!(!app.menu_has_the_keyboard(cx), "{kind:?}");
    }
}

/// A menu whose rows went while it was open is no empty box.
#[gpui::test]
fn a_menu_without_a_row_is_not_drawn(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHQ 100");
    app.open_menu(cx, MenuKind::Kinds);
    app.with(cx, |view, _, cx| {
        let this = cx.weak_entity();
        assert!(menu::hanging(view, MenuKind::Kinds, &this, cx).is_some());
        view.vm = MainWindowVm::default();
        assert!(view.menu_rows(MenuKind::Kinds).is_empty());
        assert!(menu::hanging(view, MenuKind::Kinds, &this, cx).is_none());
    });
}

/// A sync puts another row into the open menu, and those below it move. The
/// press that was on its way does not run the row that is there now.
#[gpui::test]
fn a_row_that_moved_is_not_run(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            new("Mailbox").login("nora", "pw").add(root);
            new("Portal").login("nora", "pw").tag("Alpha").add(root);
            new("Router").login("nora", "pw").tag("Beta").add(root);
        }),
    );
    app.lock_screen_is_gone(cx);
    let narrows =
        |cx: &mut TestAppContext| app.view.read_with(cx, |view, _| view.vm.filter().is_some());
    let labels = |cx: &mut TestAppContext| {
        app.view.read_with(cx, |view, _| {
            let rows = view.menu_rows(MenuKind::Kinds);
            rows.into_iter().map(|row| row.label).collect::<Vec<_>>()
        })
    };
    let portal = app.id(cx, "Portal");
    for (waits, runs) in [(0, false), (300, true)] {
        app.open_menu(cx, MenuKind::Kinds);
        let before = labels(cx);
        app.keys(cx, "home down");
        // It goes, and with it the only entry with its tag. Then it is back.
        let is_there = app.in_trash(cx, &portal) == Some(false);
        app.state.update(cx, |state, cx| {
            let done = if is_there {
                state.delete_entry(portal.as_str(), cx)
            } else {
                state.restore_entry(portal.as_str(), cx)
            };
            done.expect("a change");
        });
        cx.run_until_parked();
        assert_ne!(labels(cx), before);
        app.wait(cx, Duration::from_millis(waits));
        app.keys(cx, "enter");
        assert!(!app.menu_is_open(cx), "it closes in any case");
        assert_eq!(narrows(cx), runs, "after {waits} ms");
    }
}
