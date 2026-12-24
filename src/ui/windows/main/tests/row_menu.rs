//! The menu of the right mouse button: on a row of the list, a folder and a
//! vault. It does what the keys and "More" do, on what it was opened on.

use super::folders::with_folders;
use super::menu::MenuKind;
use super::*;
use crate::app::actions::{
    CopyCode, CopyPassword, CopyUrl, CopyUsername, DeleteEntry, EditEntry, LockVault,
    MainNewFolder, MainPrimary, MainToggleStar, NewEntry, PerformAutoTypeForSelected, SyncNow,
};
use crate::app::registry::{CommandId, Surface, commands};
use crate::ui::vm::main::{Naming, Zone};
use gpui::MouseButton;

impl App {
    pub(super) fn right_click(&self, cx: &mut TestAppContext, at: Point<Pixels>) {
        let mut window = self.see(cx);
        let none = Modifiers::default();
        window.simulate_mouse_down(at, MouseButton::Right, none);
        window.simulate_mouse_up(at, MouseButton::Right, none);
        window.run_until_parked();
    }

    /// The middle of the row of `key` in the list.
    pub(super) fn row_of(&self, cx: &mut TestAppContext, key: &EntryKey) -> Point<Pixels> {
        let left = self.at(cx, "fp-entry-list").expect("the list").left();
        self.view.read_with(cx, |view, cx| {
            let (top, bottom) = view.rows_pane.read(cx).place_of(Some(key));
            point(left + px(60.), (top + bottom) / 2.)
        })
    }

    /// The middle of the row of the sidebar the keys come to for `folder`.
    pub(super) fn place_of(&self, cx: &mut TestAppContext, folder: &str) -> Point<Pixels> {
        self.keys_to_folder(cx, folder);
        let at = self.with(cx, |view, window, cx| {
            let (_, at) = view.row_at_the_keys(window, cx).expect("a row");
            view.focus_list(window, cx);
            at
        });
        cx.run_until_parked();
        at.center()
    }

    /// The folder the form for a new entry would put it into.
    pub(super) fn folder_of_the_new_entry(&self, cx: &mut TestAppContext) -> Option<String> {
        self.see(cx).update(|_, cx| {
            crate::app::with_shared_shell(cx, |shell, _| {
                shell.new_entry_target_group_id().map(str::to_string)
            })
            .expect("the shell")
        })
    }

    pub(super) fn row_menu_is_open(&self, cx: &mut TestAppContext) -> bool {
        self.view
            .read_with(cx, |view, _| view.menu_is_open(MenuKind::Row))
    }

    /// Chooses a command of the open menu with the mouse.
    pub(super) fn choose(&self, cx: &mut TestAppContext, id: CommandId) {
        let at = self.view.read_with(cx, |view, _| {
            let kind = view.menu.expect("an open menu").kind;
            let rows = view.menu_rows(kind);
            rows.iter()
                .position(|row| row.runs == menu::Runs::Command(id))
                .unwrap_or_else(|| panic!("no {}", id.as_str()))
        });
        self.click_on(cx, &*format!("fp-main-menu-row-{at}").leak());
        assert!(!self.menu_is_open(cx), "it closes");
    }
}

/// A right click picks the row it is on, so what the menu does is done to the
/// entry the page shows. Nothing in it is marked before the pointer or a key
/// moves, and Return does nothing then.
#[gpui::test]
fn a_right_click_picks_the_row_and_opens_its_menu(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "Mailbox");
    let key = app.id(cx, "Ticket portal");
    let row = app.row_of(cx, &key);
    app.right_click(cx, row);
    assert_eq!(app.shown(cx).as_ref(), Some(&key));
    assert!(app.row_menu_is_open(cx) && app.menu_is_painted(cx));
    let menu = app.at(cx, "fp-main-menu").expect("the menu");
    assert_eq!(menu.origin, row, "it hangs at the pointer");
    assert_eq!(
        app.view.read_with(cx, |view, _| view.menu.unwrap().at),
        None
    );
    app.keys(cx, "enter");
    assert!(!app.menu_is_open(cx), "Return closes it");
    assert_eq!(app.copied(), None);

    app.right_click(cx, row);
    app.choose(cx, CommandId::ENTRY_COPY_PASSWORD);
    assert_eq!(app.copied().as_deref(), Some("pw-tickets"));
    app.right_click(cx, row);
    app.choose(cx, CommandId::ENTRY_FAVORITE);
    let starred = |cx: &mut TestAppContext| {
        app.view.read_with(cx, |view, _| {
            view.vm
                .page()
                .and_then(Page::entry)
                .map(|page| page.starred)
        })
    };
    assert_eq!(starred(cx), Some(false), "it was one");
    app.right_click(cx, row);
    app.choose(cx, CommandId::ENTRY_TO_TRASH);
    assert_eq!(app.in_trash(cx, &key), Some(true));
    app.keys(cx, "cmd-z");
    assert_eq!(app.in_trash(cx, &key), Some(false));
}

/// "Sign in" in the menu asks before a production system, as the large button
/// and Return do.
#[gpui::test]
fn the_menu_asks_before_a_production_system(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let key = app.pick(cx, "NHP 100");
    let row = app.row_of(cx, &key);
    app.right_click(cx, row);
    app.choose(cx, CommandId::ENTRY_PRIMARY);
    assert!(app.asks(cx));
    assert!(launches().is_empty(), "nothing was started");
}

/// In the trash there are the two ways out of it.
#[gpui::test]
fn the_menu_in_the_trash_leads_out_of_it(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let key = app.pick(cx, "Mailbox");
    app.keys(cx, "cmd-backspace");
    app.with(cx, |view, window, cx| view.go_to(Place::Trash, window, cx));
    let row = app.row_of(cx, &key);
    app.right_click(cx, row);
    app.choose(cx, CommandId::TRASH_DELETE_FOREVER);
    let asks = app.view.read_with(cx, |view, _| view.asks_to_delete(&key));
    assert!(asks, "it asks on the page");
    app.right_click(cx, row);
    app.choose(cx, CommandId::TRASH_RESTORE);
    assert_eq!(app.in_trash(cx, &key), Some(false));
}

/// The menu of a folder is about that folder and not about the one that is
/// shown. The list keeps the keyboard, and the row looks as under the pointer
/// while its menu is open.
#[gpui::test]
fn the_menu_of_a_folder_changes_that_folder(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    let shown = app.pick(cx, "Mailbox");
    let row = app.place_of(cx, "Work");
    let held = |cx: &mut TestAppContext| {
        app.view.read_with(cx, |view, _| {
            view.row_menu.as_ref().map(|menu| menu.about.clone())
        })
    };
    app.right_click(cx, row);
    let work = app.folder_id(cx, "Work");
    assert_eq!(held(cx), Some(Subject::Folder(work.clone())));
    assert_eq!(app.shown(cx).as_ref(), Some(&shown), "nothing is opened");
    app.keys(cx, "escape");
    assert_eq!(held(cx), None);
    assert!(app.with(cx, |view, window, _| view.list_focus.is_focused(window)));

    app.right_click(cx, row);
    app.choose(cx, CommandId::FOLDER_RENAME);
    let naming =
        |cx: &mut TestAppContext| app.view.read_with(cx, |view, _| view.vm.naming().cloned());
    assert_eq!(naming(cx), Some(Naming::Folder(work.clone())));
    app.keys(cx, "escape");

    app.right_click(cx, row);
    app.choose(cx, CommandId::FOLDER_NEW);
    let inside = Some(work.clone());
    assert_eq!(naming(cx), Some(Naming::New { inside }));
    app.keys(cx, "escape");

    app.right_click(cx, row);
    app.choose(cx, CommandId::APP_NEW_ENTRY);
    assert_eq!(app.overlay(cx), Overlay::AddEntry);
    assert_eq!(app.folder_of_the_new_entry(cx).as_deref(), Some(&*work));
    app.keys(cx, "escape");

    app.right_click(cx, row);
    app.choose(cx, CommandId::FOLDER_TO_TRASH);
    assert!(app.folder(cx, "Work").is_none(), "it is in the trash");
    app.keys(cx, "cmd-z");
    assert!(app.folder(cx, "Work").is_some());
}

/// ⌃Return opens the menu of the row the keyboard is on, with its first
/// command marked, and Escape gives the keyboard back to that row.
#[gpui::test]
fn the_menu_opens_by_key(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    let key = app.pick(cx, "Mailbox");
    app.keys(cx, "ctrl-enter");
    assert!(app.row_menu_is_open(cx));
    let menu = app.at(cx, "fp-main-menu").expect("the menu");
    let (_, bottom) = app
        .view
        .read_with(cx, |view, cx| view.rows_pane.read(cx).place_of(Some(&key)));
    assert_eq!(menu.top(), bottom, "under its row");
    assert_eq!(
        app.view.read_with(cx, |view, _| view.menu.unwrap().at),
        Some(0)
    );
    app.keys(cx, "ctrl-enter");
    assert!(!app.menu_is_open(cx), "the same key closes it");

    app.keys_to_folder(cx, "Private");
    app.keys(cx, "ctrl-enter");
    assert!(app.row_menu_is_open(cx));
    app.keys(cx, "escape");
    assert_eq!(app.at_the_keys(cx).as_deref(), Some("Private"));
    app.keys(cx, "ctrl-enter down down enter");
    let private = app.folder_id(cx, "Private");
    let naming = app.view.read_with(cx, |view, _| view.vm.naming().cloned());
    assert_eq!(naming, Some(Naming::Folder(private)));
    app.keys(cx, "escape");

    // "All entries" has no menu.
    app.with(cx, |view, window, cx| {
        window.focus(&view.zone_focus[Zone::Top as usize].clone(), cx);
    });
    app.keys(cx, "ctrl-enter");
    assert!(!app.menu_is_open(cx));
}

/// ⌘N with the keyboard on a folder makes the entry in that one, as the menu
/// of the folder says.
#[gpui::test]
fn a_new_entry_comes_into_the_folder_at_the_keys(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    app.keys_to_folder(cx, "Work");
    app.keys(cx, "cmd-n");
    let work = app.folder_id(cx, "Work");
    assert_eq!(app.folder_of_the_new_entry(cx).as_deref(), Some(&*work));
}

/// The menu of a vault shows it, or asks for its password when it is locked.
/// Nothing is left of a menu whose vault is not known any more.
#[gpui::test]
fn the_menu_of_a_vault_opens_it(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.state.update(cx, |state, cx| {
        state.remember_for_test("/tmp/Archive.kdbx");
        cx.notify();
    });
    cx.run_until_parked();
    let archive = Subject::Vault("/tmp/Archive.kdbx".into());
    let opens = |cx: &mut TestAppContext| {
        app.with(cx, |view, window, cx| {
            let at = point(px(40.), px(300.));
            view.open_row_menu(archive.clone(), at, None, window, cx);
        });
        assert!(app.row_menu_is_open(cx));
    };
    opens(cx);
    app.choose(cx, CommandId::VAULT_UNLOCK);
    assert!(!app.is_open(cx), "the lock screen of the other one");
}

/// Every key a menu of a row shows does what its row says, in this window.
#[gpui::test]
fn the_keys_in_the_menus_are_the_keys_of_the_window(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let expected: [(CommandId, Box<dyn gpui::Action>); 16] = [
        (CommandId::ENTRY_PRIMARY, Box::new(MainPrimary)),
        (CommandId::ENTRY_COPY_USERNAME, Box::new(CopyUsername)),
        (CommandId::ENTRY_COPY_PASSWORD, Box::new(CopyPassword)),
        (CommandId::ENTRY_COPY_CODE, Box::new(CopyCode)),
        (CommandId::ENTRY_COPY_URL, Box::new(CopyUrl)),
        (CommandId::ENTRY_EDIT, Box::new(EditEntry)),
        (CommandId::ENTRY_FAVORITE, Box::new(MainToggleStar)),
        (CommandId::ENTRY_TYPE, Box::new(PerformAutoTypeForSelected)),
        (CommandId::ENTRY_TO_TRASH, Box::new(DeleteEntry)),
        (CommandId::TRASH_RESTORE, Box::new(MainPrimary)),
        (CommandId::APP_NEW_ENTRY, Box::new(NewEntry)),
        (CommandId::FOLDER_NEW, Box::new(MainNewFolder)),
        (CommandId::FOLDER_RENAME, Box::new(EditEntry)),
        (CommandId::FOLDER_TO_TRASH, Box::new(DeleteEntry)),
        (CommandId::VAULT_SYNC, Box::new(SyncNow)),
        (CommandId::APP_LOCK_ALL, Box::new(LockVault)),
    ];
    for spec in commands() {
        let menus = Surface::OF_A_ROW;
        if !menus.iter().any(|menu| spec.surfaces.contains(menu)) || spec.keys.is_empty() {
            continue;
        }
        let name = spec.id.as_str();
        let action = expected.iter().find(|(id, _)| *id == spec.id);
        let (_, action) = action.unwrap_or_else(|| panic!("{name} is not in the list"));
        let keys = gpui::Keystroke::parse(spec.keys[0]).expect(name);
        let runs = app.see(cx).update(|window, cx| {
            let context = window.context_stack();
            let keymap = cx.key_bindings();
            let (found, _) = keymap.borrow().bindings_for_input(&[keys], &context);
            found.first().map(|binding| binding.action().boxed_clone())
        });
        let runs = runs.unwrap_or_else(|| panic!("{name}: nothing is on its key"));
        assert!(runs.partial_eq(&**action), "{name}: {}", runs.name());
    }
}
