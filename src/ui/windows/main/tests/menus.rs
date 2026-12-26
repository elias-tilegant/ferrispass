//! A menu hangs over the window until it is chosen from, or until something
//! else is done. However it ends, nothing of it stays: it is not on the
//! screen, and the keys mean the list again.

use super::menu::MenuKind;
use super::*;
use crate::app::actions::{DuplicateEntry, EditEntry, NewEntry, PerformAutoTypeForSelected};
use crate::app::registry::CommandId;
use crate::autotype::typer::fake::take_typed;
use crate::i18n::{Language, shown_in};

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
        app.state.update(cx, |state, cx| {
            state.open_overlay(Overlay::VaultSwitcher, cx)
        });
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
    app.with(cx, |view, window, cx| {
        let this = cx.weak_entity();
        assert!(menu::hanging(view, MenuKind::Kinds, &this, window, cx).is_some());
        view.vm = MainWindowVm::default();
        assert!(view.menu_rows(MenuKind::Kinds).is_empty());
        assert!(menu::hanging(view, MenuKind::Kinds, &this, window, cx).is_none());
    });
}

/// A sync takes a row out of the open menu, and those below it move up. The menu
/// goes, and the press that was on its way does not run the row that is there now.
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
    let portal = app.id(cx, "Portal");
    // It goes, and with it the only entry with its tag. Then it is back.
    for is_there in [true, false] {
        app.open_menu(cx, MenuKind::Kinds);
        app.keys(cx, "home down");
        app.state.update(cx, |state, cx| {
            let done = if is_there {
                state.delete_entry(portal.as_str(), cx)
            } else {
                state.restore_entry(portal.as_str(), cx)
            };
            done.expect("a change");
        });
        cx.run_until_parked();
        assert!(!app.menu_is_open(cx) && !app.menu_is_painted(cx));
        app.keys(cx, "enter");
        assert!(!narrows(cx));
        app.wait(cx, Duration::from_secs(1));
    }
}

/// The press that chooses a row began in the menu, whatever was clicked
/// before it opened.
#[gpui::test]
fn a_click_in_a_menu_began_there(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.lock_screen_is_gone(cx);
    let key = app.id(cx, "Ticket portal");
    let row = app.row_of(cx, &key);
    let second = Duration::from_secs(1);
    app.click(cx, row);
    app.wait(cx, second);
    app.right_click(cx, row);
    app.wait(cx, second);
    app.choose(cx, CommandId::ENTRY_COPY_PASSWORD);
    assert_eq!(app.copied().as_deref(), Some("pw-tickets"));

    app.pick(cx, "NHQ 100");
    app.wait(cx, second);
    app.open_menu(cx, MenuKind::Entry);
    app.wait(cx, second);
    app.choose(cx, CommandId::ENTRY_DUPLICATE);
    assert_ne!(app.shown(cx), Some(app.id(cx, "Mailbox")));
    let twice = app.state.read_with(cx, |state, _| {
        let vault = state.open_vault().expect("a vault");
        let live = vault.snapshot().live_entries().into_iter();
        live.filter(|entry| entry.username == "NWEISS_TEST").count()
    });
    assert_eq!(twice, 2);
}

/// The title of the second one is in the language of the app.
#[gpui::test]
fn a_duplicate_says_so_in_its_title(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            new("Portal").login("nora", "pw-portal").add(root);
        }),
    );
    for (language, title) in [
        (Language::English, "Portal - Copy"),
        (Language::German, "Portal - Kopie"),
    ] {
        app.pick(cx, "Portal");
        shown_in::with(language, || app.dispatch(cx, &DuplicateEntry));
        let titles = app.state.read_with(cx, |state, _| {
            let vault = state.open_vault().expect("a vault");
            let live = vault.snapshot().live_entries().into_iter();
            live.map(|entry| entry.title.clone()).collect::<Vec<_>>()
        });
        assert!(titles.contains(&title.into()), "{titles:?}");
    }
}

/// A sync gives a row other words and another meaning. The press that was on
/// its way was for the one before.
#[gpui::test]
fn a_row_with_other_words_is_not_run(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            new("Portal").login("nora", "pw-portal").add(root);
            folder(root, "Work", |_| {});
        }),
    );
    app.lock_screen_is_gone(cx);
    app.pick(cx, "Portal");
    app.keys(cx, "ctrl-enter");
    assert!(app.row_menu_is_open(cx));
    app.the_sync_does(cx, |database| {
        change_entry(database, "Portal", |mut entry| {
            entry.set_unprotected(fields::URL, "https://portal.example");
        });
    });
    app.keys(cx, "enter");
    assert_eq!(cx.opened_url(), None, "it was to copy the password");
    assert_eq!(app.copied(), None);
    app.keys(cx, "ctrl-enter");
    app.wait(cx, Duration::from_millis(300));
    app.keys(cx, "enter");
    assert_eq!(cx.opened_url().as_deref(), Some("https://portal.example/"));

    // The last command of a folder goes by the trash.
    app.keys_to_folder(cx, "Work");
    app.keys(cx, "ctrl-enter end");
    app.the_sync_does(cx, |database| {
        database.meta.recyclebin_enabled = Some(false);
    });
    app.keys(cx, "enter");
    assert!(app.view.read_with(cx, |view, _| view.deleting.is_none()));
    assert!(app.folder(cx, "Work").is_some());
}

/// A sync puts the entry into the trash whose menu is open, and there it has
/// none. The menu closes, and the keyboard is in the list again.
#[gpui::test]
fn a_menu_without_rows_closes(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.lock_screen_is_gone(cx);
    let key = app.pick(cx, "Mailbox");
    app.keys(cx, "cmd-backspace cmd-z");
    app.open_menu(cx, MenuKind::Entry);
    app.state.update(cx, |state, cx| {
        state.delete_entry(key.as_str(), cx).expect("a sync");
    });
    cx.run_until_parked();
    let rows = app.view.read_with(cx, |view, _| {
        view.menu.map(|menu| view.menu_rows(menu.kind).len())
    });
    assert_ne!(rows, Some(0), "an open menu with nothing in it");
    assert_eq!(app.menu_is_open(cx), app.menu_is_painted(cx));
    assert_eq!(app.menu_has_the_keyboard(cx), app.menu_is_open(cx));
}

/// No row of a menu runs under a dialog, also when that opened after the last
/// frame.
#[gpui::test]
fn no_menu_runs_under_a_dialog(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.lock_screen_is_gone(cx);
    app.open_menu(cx, MenuKind::Kinds);
    app.wait(cx, Duration::from_secs(1));
    app.with(cx, |view, window, cx| {
        view.state.update(cx, |state, cx| {
            state.open_overlay(Overlay::VaultSwitcher, cx)
        });
        let now = cx.background_executor().now();
        view.run_menu_row(MenuKind::Kinds, 1, now, window, cx);
        assert!(view.vm.filter().is_none());
    });
}

/// The page asks about a production system. "Sign in" in a menu is no answer
/// to that, neither with the mouse nor with Return, however long the question
/// has been there.
#[gpui::test]
fn a_menu_answers_no_question_that_was_open(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.lock_screen_is_gone(cx);
    let key = app.pick(cx, "NHP 100");
    let row = app.row_of(cx, &key);
    let second = Duration::from_secs(1);
    app.keys(cx, "enter");
    app.wait(cx, second);
    app.right_click(cx, row);
    app.wait(cx, second);
    app.choose(cx, CommandId::ENTRY_PRIMARY);
    assert!(app.asks(cx) && launches().is_empty(), "with the mouse");
    app.wait(cx, second);
    app.keys(cx, "ctrl-enter");
    app.wait(cx, second);
    app.keys(cx, "enter");
    assert!(app.asks(cx) && launches().is_empty(), "with Return");
    app.wait(cx, second);
    app.keys(cx, "enter");
    assert_eq!(launches().len(), 1, "Return in the list is the answer");
}
