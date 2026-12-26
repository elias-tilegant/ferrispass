//! Folders in the sidebar: a name where the folder stands, the trash, and the
//! way back.

use super::on_screen::TheKeys;
use super::*;
use crate::app::actions::{DeleteEntry, EditEntry};
use crate::ui::vm::main::{Naming, Zone};
use gpui::{ClipboardItem, MouseButton};

const MIDDLE: usize = Zone::Middle as usize;

/// Two folders of the first level, and one more in the first of them, which
/// is folded in.
pub(super) fn with_folders() -> VaultDocument {
    vault(|root| {
        new("Mailbox").login("nora", "pw-mail").add(root);
        folder(root, "Private", |group| {
            group.is_expanded = false;
            new("Bank").login("nora", "pw-bank").add(group);
            folder(group, "Family", |group| {
                new("Portal").login("nora", "pw-portal").add(group);
            });
        });
        folder(root, "Work", |group| {
            new("Wiki").login("nora", "pw-wiki").add(group);
        });
    })
}

impl App {
    /// The folder with this name that is not in the trash: its id, and the
    /// name of the folder it is in.
    pub(super) fn folder(
        &self,
        cx: &mut TestAppContext,
        name: &str,
    ) -> Option<(SharedString, String)> {
        self.state.read_with(cx, |state, _| {
            let vault = state.open_vault().expect("an open vault");
            let mut look = vec![&vault.snapshot().root];
            while let Some(group) = look.pop() {
                for child in group.groups.iter().filter(|child| !child.in_recycle_bin) {
                    if child.name == name {
                        return Some((child.id.clone().into(), group.name.clone()));
                    }
                    look.push(child);
                }
            }
            None
        })
    }

    #[track_caller]
    pub(super) fn folder_id(&self, cx: &mut TestAppContext, name: &str) -> SharedString {
        let found = self.folder(cx, name);
        found.expect("a folder of this name").0
    }

    pub(super) fn go_to_folder(&self, cx: &mut TestAppContext, name: &str) {
        let id = self.folder_id(cx, name);
        self.with(cx, |view, window, cx| {
            view.go_to(Place::Group(id.to_string()), window, cx);
        });
    }

    /// Puts the keyboard on the row of a folder, as Tab and the arrow keys
    /// do.
    pub(super) fn keys_to_folder(&self, cx: &mut TestAppContext, name: &str) {
        let id = self.folder_id(cx, name);
        self.keys(cx, "tab");
        self.with(cx, |view, window, cx| {
            let at = view
                .rows_of(Zone::Middle)
                .position(|row| row.folder() == Some(&id));
            view.cursors[MIDDLE] = Some(at.expect("the row"));
            window.focus(&view.zone_focus[MIDDLE].clone(), cx);
            view.draw_all(cx);
        });
        assert_eq!(self.at_the_keys(cx).as_deref(), Some(name));
    }

    /// The name of the folder the keyboard is on.
    pub(super) fn at_the_keys(&self, cx: &mut TestAppContext) -> Option<String> {
        self.with(cx, |view, window, cx| {
            let id = view.folder_at_the_keys(window, cx)?;
            view.vm.folder_name(&id).map(|name| name.to_string())
        })
    }

    pub(super) fn naming(&self, cx: &mut TestAppContext) -> Option<Naming> {
        self.view.read_with(cx, |view, _| {
            assert_eq!(view.vm.naming().is_some(), view.naming.is_some());
            view.vm.naming().cloned()
        })
    }

    fn written(&self, cx: &mut TestAppContext) -> String {
        self.view.read_with(cx, |view, cx| {
            let field = view.naming.as_ref().expect("a field");
            field.input.read(cx).value().to_string()
        })
    }

    fn name_has_the_keys(&self, cx: &mut TestAppContext) -> bool {
        self.with(cx, |view, window, cx| view.name_has_focus(window, cx))
    }

    pub(super) fn list_has_the_keys(&self, cx: &mut TestAppContext) -> bool {
        self.with(cx, |view, window, _| view.list_focus.is_focused(window))
    }

    fn place(&self, cx: &mut TestAppContext) -> Place {
        self.view.read_with(cx, |view, _| view.vm.place().clone())
    }

    pub(super) fn offers(&self, cx: &mut TestAppContext) -> Option<SharedString> {
        self.view.read_with(cx, |view, cx| match view.says(cx) {
            Some(list::Says::TakesBack(words)) => Some(words),
            _ => None,
        })
    }
}

// --------------------------------------------------------------- the names --

/// ⇧⌘N makes a folder at the top, also while another one is shown. On the row
/// of a folder in the sidebar it makes one in there, as the menu of that row
/// does.
///
/// A name and Return, and the folder is there and stays unfolded. Nothing is
/// made before there is a name. The keys are on the new row, and another
/// Return opens it.
#[gpui::test]
fn a_new_folder_comes_into_the_one_at_the_keys(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    app.go_to_folder(cx, "Private");
    app.with(cx, |view, window, cx| view.take_focus(window, cx));
    app.keys(cx, "cmd-shift-n");
    assert_eq!(app.naming(cx), Some(Naming::New { inside: None }));
    app.keys(cx, "escape");

    app.keys_to_folder(cx, "Private");
    app.keys(cx, "cmd-shift-n");
    assert!(app.name_has_the_keys(cx));
    assert!(app.at(cx, "fp-place-field").is_some(), "in the sidebar");
    app.keys(cx, "c l u b");
    assert_eq!(app.written(cx), "club");
    assert_eq!(app.folder(cx, "club"), None, "not before Return");
    let private = app.folder_id(cx, "Private");
    assert_eq!(
        app.view
            .read_with(cx, |view, _| view.vm.folded_on_the_way(&private)),
        std::slice::from_ref(&private),
        "nothing is unfolded for a folder nobody has made"
    );

    app.keys(cx, "enter");
    let (club, inside) = app.folder(cx, "club").expect("the folder");
    assert_eq!(inside, "Private");
    assert_eq!(app.naming(cx), None);
    assert!(
        app.view
            .read_with(cx, |view, _| view.vm.folded_on_the_way(&private).is_empty())
    );
    assert_eq!(app.place(cx), Place::Group(private.to_string()));
    assert_eq!(app.at_the_keys(cx).as_deref(), Some("club"));
    app.tap(cx, "enter");
    assert_eq!(app.place(cx), Place::Group(club.to_string()));
}

/// Escape, and a row without a name, make nothing. The keyboard goes back to
/// the list it came from.
#[gpui::test]
fn a_folder_without_a_name_is_not_made(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    let id = app.with(cx, |view, _, _| view.session);
    for keys in ["x escape", "enter", "space space enter", "tab"] {
        app.with(cx, |view, window, cx| view.take_focus(window, cx));
        app.keys(cx, "cmd-shift-n");
        assert!(app.naming(cx).is_some());
        app.keys(cx, keys);
        assert_eq!(app.naming(cx), None, "{keys}");
        if keys != "tab" {
            assert!(app.list_has_the_keys(cx), "{keys}");
        }
        let now = app.with(cx, |view, _, _| view.session);
        assert_eq!(now, id, "the vault is as it was after {keys}");
    }
}

/// A click on something else keeps the name, as in the Finder. The click does
/// what it was pressed on, although the rows move once the folder is there.
#[gpui::test]
fn a_click_keeps_the_name_and_means_what_it_was_on(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    app.keys(cx, "cmd-shift-n z z z");
    // The last row that carries the selector: the vault, below the folders.
    let vault = app.at(cx, "fp-place").expect("a row").center();
    let row = app.at(cx, "fp-place-naming").expect("the new row");
    let below = point(row.center().x, row.center().y + row.size.height);
    assert_ne!(vault, below);
    app.click(cx, below);
    let (_, inside) = app.folder(cx, "zzz").expect("it is kept");
    assert_eq!(inside, "Root");
    let private = app.folder_id(cx, "Private");
    assert_eq!(app.place(cx), Place::Group(private.to_string()));
    assert!(app.list_has_the_keys(cx));
}

/// A dialog and another app only come in between. Nothing is written
/// meanwhile, and the keyboard is in the field again after it.
#[gpui::test]
fn a_name_waits_for_a_dialog_and_for_another_app(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    app.keys(cx, "cmd-shift-n a b");
    app.open_dialog(cx);
    assert!(app.naming(cx).is_some());
    assert_eq!(app.folder(cx, "ab"), None);
    app.close_dialog(cx);
    assert!(app.name_has_the_keys(cx), "after the dialog");

    app.see(cx).deactivate_window();
    cx.run_until_parked();
    assert_eq!(app.folder(cx, "ab"), None);
    app.with(cx, |_, window, _| window.activate_window());
    app.keys(cx, "c enter");
    assert!(app.folder(cx, "abc").is_some());
}

/// A dialog has opened, and the window has not heard of it yet. What opens
/// something else does nothing, and neither that nor a command writes half a
/// name.
#[gpui::test]
fn no_half_a_name_is_written_behind_a_dialog(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    app.lock_screen_is_gone(cx);
    app.keys(cx, "cmd-shift-n a b");
    let goes_on = |view: &MainView, why: &str| {
        assert!(view.naming.is_some(), "{why}");
        assert!(view.menu.is_none(), "{why}");
    };
    app.with(cx, |view, window, cx| {
        view.state.update(cx, |state, cx| {
            state.open_overlay(Overlay::VaultSwitcher, cx)
        });
        assert!(!view.covered, "it has not heard of it");
        assert!(view.of_a_new_entry(window, cx).is_none());
        goes_on(view, "a new entry");
        view.open_row_menu(Subject::NewVault, point(px(9.), px(9.)), None, window, cx);
        goes_on(view, "a menu");
        view.begin_folder(None, window, cx);
        goes_on(view, "another folder");
        view.put_away(window, cx);
        goes_on(view, "a command");
    });
    assert_eq!(app.folder(cx, "ab"), None);
    app.close_dialog(cx);
    assert!(app.name_has_the_keys(cx));
    app.keys(cx, "c enter");
    assert!(app.folder(cx, "abc").is_some());
}

/// ⌘E on the row of a folder is about the folder, with the whole name
/// selected. Anywhere else it is about the entry.
#[gpui::test]
fn the_key_to_edit_renames_the_folder_it_is_on(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    app.keys_to_folder(cx, "Work");
    let work = app.folder_id(cx, "Work");
    app.keys(cx, "cmd-e");
    assert_eq!(app.overlay(cx), Overlay::None, "no editor");
    assert_eq!(app.naming(cx), Some(Naming::Folder(work.clone())));
    assert_eq!(app.written(cx), "Work");
    app.keys(cx, "j o b enter");
    assert_eq!(app.folder(cx, "Work"), None);
    assert_eq!(app.folder_id(cx, "job"), work);
    assert_eq!(app.at_the_keys(cx).as_deref(), Some("job"));

    // Escape and an empty name leave it alone.
    for keys in ["cmd-e x escape", "cmd-e backspace enter"] {
        app.keys(cx, keys);
        assert_eq!(app.naming(cx), None);
        assert_eq!(app.folder_id(cx, "job"), work, "{keys}");
        assert_eq!(app.at_the_keys(cx).as_deref(), Some("job"), "{keys}");
    }

    app.pick(cx, "Mailbox");
    app.with(cx, |view, window, cx| view.take_focus(window, cx));
    app.dispatch(cx, &EditEntry);
    assert_eq!(app.naming(cx), None);
    assert!(app.is_editing(cx));
}

/// What is written in the field is the field's: ⌘Z takes a letter back and
/// not the entry that went to the trash before, and ⌘C copies no user.
#[gpui::test]
fn the_keys_of_a_text_field_mean_the_name(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    let mail = app.pick(cx, "Mailbox");
    app.keys(cx, "cmd-backspace cmd-shift-n a cmd-z");
    assert_eq!(app.in_trash(cx, &mail), Some(true));
    assert_eq!(app.written(cx), "");
    app.keys(cx, "cmd-c");
    assert_eq!(app.copied(), None);
    app.keys(cx, "a up down home end");
    assert!(app.name_has_the_keys(cx));
    app.keys(cx, "cmd-backspace");
    assert_eq!(app.written(cx), "", "to the beginning of the line");
    assert!(app.naming(cx).is_some());
}

/// With nothing to take back in the field the key still is the field's, and
/// brings no deleted entry back.
#[gpui::test]
fn a_key_with_nothing_to_do_in_a_name_does_nothing(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    let mail = app.pick(cx, "Mailbox");
    app.keys(cx, "cmd-backspace cmd-shift-n");
    assert_eq!(app.in_trash(cx, &mail), Some(true));
    assert!(app.name_has_the_keys(cx));
    for key in ["cmd-c", "cmd-x", "cmd-z", "cmd-shift-z"] {
        app.keys(cx, key);
        assert_eq!(app.in_trash(cx, &mail), Some(true), "{key}");
        assert!(app.copied().is_none(), "{key}");
        assert!(app.name_has_the_keys(cx), "{key}");
    }
}

/// Whatever a name comes out of, such as a table, it is one line, for a folder
/// and for a search.
#[gpui::test]
fn what_is_pasted_is_one_line(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    let paste = |cx: &mut TestAppContext, text: &str| {
        cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
        app.keys(cx, "cmd-v");
    };
    app.keys(cx, "cmd-shift-n");
    paste(cx, "Team\r\nBeratung\r\n");
    assert_eq!(app.written(cx), "Team Beratung");
    app.keys(cx, "escape cmd-f");
    paste(cx, "nora\tbank\r\n");
    let searched = app
        .view
        .read_with(cx, |view, _| view.vm.query().to_string());
    assert_eq!(searched, "nora bank");
}

/// The sidebar is where a folder gets its name, so it comes when it is
/// hidden. A lock drops the name.
#[gpui::test]
fn the_sidebar_comes_for_a_new_folder(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    app.keys(cx, "ctrl-cmd-s cmd-shift-n s e c r e t");
    assert!(app.view.read_with(cx, |view, _| view.has_sidebar()));
    assert!(app.name_has_the_keys(cx));
    app.lock(cx);
    assert_eq!(app.naming(cx), None);
    app.unlock(cx, "Work", with_folders());
    assert_eq!(app.folder(cx, "secret"), None);
    assert!(app.list_has_the_keys(cx));
}

/// A name never goes into another vault than the one it was written for. The
/// switcher drops it, and a click on the other vault keeps it first.
#[gpui::test]
fn a_name_goes_into_its_own_vault(cx: &mut TestAppContext) {
    let app = App::with_two_vaults(cx);
    let home = Some(path("Home"));
    let work = app.vault_shown(cx);
    app.keys(cx, "cmd-shift-n o n e cmd-o enter");
    assert_eq!(app.vault_shown(cx), home);
    assert_eq!(app.naming(cx), None);
    assert_eq!(app.folder(cx, "one"), None);
    app.keys(cx, "cmd-o enter");
    assert_eq!(app.vault_shown(cx), work);
    assert_eq!(app.folder(cx, "one"), None);

    app.keys(cx, "cmd-shift-n t w o");
    let row = app.place_row(cx, Zone::Middle, "Home");
    app.click(cx, row);
    assert_eq!(app.vault_shown(cx), home);
    assert_eq!(app.naming(cx), None);
    assert_eq!(app.folder(cx, "two"), None);
    app.keys(cx, "cmd-o enter");
    assert_eq!(app.vault_shown(cx), work);
    assert!(app.folder(cx, "two").is_some());
}

/// The first folder of a vault has a row that begins it, and the button in
/// the head of the folders begins every other.
#[gpui::test]
fn the_mouse_begins_a_folder_in_the_sidebar(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            new("Mailbox").login("nora", "pw").add(root);
        }),
    );
    let first = app.at(cx, "fp-place-head").expect("the last head");
    // The row for the first folder is above the head of the vaults.
    app.click(cx, point(first.center().x, first.top() - px(8.)));
    assert_eq!(app.naming(cx), Some(Naming::New { inside: None }));
    let list_is_on =
        |cx: &mut TestAppContext| app.with(cx, |view, window, cx| view.list_has_focus(window, cx));
    assert!(!list_is_on(cx), "the keys are in the name, not in the list");
    app.keys(cx, "o n e enter");
    assert!(app.folder(cx, "one").is_some());
    app.click_on(cx, "fp-place-adds-0");
    app.keys(cx, "t w o enter");
    assert!(app.folder(cx, "two").is_some());
}

/// A folder called "Customers" is a head and has no row. The button in that
/// head stands for it: the same keys rename it and delete it.
#[gpui::test]
fn the_folder_with_the_customers_can_be_renamed_and_deleted(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            folder(root, "Customers", |group| {
                folder(group, "Nordhafen", |group| {
                    new("Portal").login("nora", "pw").add(group);
                });
            });
        }),
    );
    let customers = app.folder_id(cx, "Customers");
    let to_the_head = |app: &App, cx: &mut TestAppContext| {
        app.with(cx, |view, window, cx| {
            let focus = view.sidebar_pane.read(cx).head_focus(&customers);
            window.focus(&focus.expect("the button"), cx);
        });
    };
    to_the_head(&app, cx);
    app.keys(cx, "cmd-e");
    assert_eq!(app.naming(cx), Some(Naming::Folder(customers.clone())));
    assert_eq!(app.written(cx), "Customers");
    assert!(app.at(cx, "fp-place-field").is_some(), "in the head");
    app.keys(cx, "escape");
    to_the_head(&app, cx);
    app.keys(cx, "cmd-backspace");
    assert_eq!(app.folder(cx, "Customers"), None);
    app.keys(cx, "cmd-z");
    assert_eq!(app.folder_id(cx, "Customers"), customers);
}

// --------------------------------------------------------------- the trash --

/// ⌘⌫ on the row of a folder takes the folder and not the entry beside it.
/// The head of the list offers the way back, and the keys stay where they
/// are.
#[gpui::test]
fn the_key_to_delete_takes_the_folder_it_is_on(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    let mail = app.pick(cx, "Mailbox");
    let (bank, portal) = (app.id(cx, "Bank"), app.id(cx, "Portal"));
    app.keys_to_folder(cx, "Private");
    app.hold(cx, "cmd-backspace", 3);
    assert_eq!(app.folder(cx, "Private"), None);
    assert!(app.folder(cx, "Work").is_some(), "a held key takes one");
    assert_eq!(app.in_trash(cx, &mail), Some(false));
    for key in [&bank, &portal] {
        assert_eq!(app.in_trash(cx, key), Some(true));
    }
    assert_eq!(app.offers(cx).as_deref(), Some("In the trash: Private"));
    assert_eq!(app.shown(cx).as_ref(), Some(&mail));
    assert_eq!(app.at_the_keys(cx).as_deref(), Some("Work"));

    app.keys(cx, "cmd-z");
    let (_, inside) = app.folder(cx, "Private").expect("it is back");
    assert_eq!(inside, "Root");
    for key in [&bank, &portal] {
        assert_eq!(app.in_trash(cx, key), Some(false));
    }
    assert_eq!(app.offers(cx), None);
    assert_eq!(app.place(cx), Place::AllItems, "nobody was in it");
}

/// Somebody was in the folder that goes. ⌘Z leads back into it.
#[gpui::test]
fn undo_leads_back_into_the_folder(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    app.go_to_folder(cx, "Work");
    let work = app.place(cx);
    app.keys_to_folder(cx, "Work");
    app.dispatch(cx, &DeleteEntry);
    assert_eq!(app.place(cx), Place::AllItems);
    app.keys(cx, "cmd-z");
    assert_eq!(app.place(cx), work);
}

/// The page of a deleted folder brings it back with Return, and deletes it
/// for good only after a question. The key for its name says why it does
/// nothing. Those that only an entry has say nothing: they do nothing for a
/// folder that is back either.
#[gpui::test]
fn a_deleted_folder_comes_back_or_goes_for_good(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    let show = |app: &App, cx: &mut TestAppContext| {
        app.keys_to_folder(cx, "Private");
        app.keys(cx, "cmd-backspace");
        app.with(cx, |view, window, cx| {
            view.go_to(Place::Trash, window, cx);
            view.take_focus(window, cx);
        });
        app.keys(cx, "home");
        let is_folder = app.view.read_with(cx, |view, _| {
            view.vm.page().and_then(Page::folder).is_some()
        });
        assert!(is_folder, "the folder is the first line");
        app.shown(cx).expect("a page")
    };
    show(&app, cx);
    let news = |cx: &mut TestAppContext| app.view.read_with(cx, |view, _| view.news.clone());
    for keys in ["cmd-d", "cmd-c", "cmd-shift-c", "cmd-y"] {
        app.keys(cx, keys);
        assert_eq!(news(cx), None, "{keys}");
    }
    app.keys(cx, "cmd-e");
    assert_eq!(news(cx), Some(tr!("main.folder.restore_first")));
    app.keys(cx, "cmd-backspace");
    app.tap(cx, "enter");
    assert!(app.folder(cx, "Private").is_some(), "Return restores");

    let key = show(&app, cx);
    let asks = |app: &App, cx: &mut TestAppContext| {
        app.view.read_with(cx, |view, _| view.asks_to_delete(&key))
    };
    app.click_on(cx, "fp-quiet-verb");
    assert!(asks(&app, cx));
    app.keys(cx, "enter");
    assert!(asks(&app, cx), "Return in the list is no answer");
    app.keys(cx, "escape");
    assert!(!asks(&app, cx));
    assert_eq!(app.shown(cx).as_ref(), Some(&key), "the page stays");

    app.click_on(cx, "fp-quiet-verb");
    app.wait(cx, Duration::from_secs(1));
    app.click_on(cx, "fp-main-action");
    let gone = app.state.read_with(cx, |state, _| {
        let vault = state.open_vault().expect("a vault");
        vault.snapshot().find_group(key.as_str()).is_none()
    });
    assert!(gone, "for good");
    assert_eq!(app.offers(cx), None, "nothing brings it back");
}

/// A vault without a trash asks on the page, with the list of what would go
/// beside it. Every "no" takes the page away.
#[gpui::test]
fn without_a_trash_a_folder_is_asked_about(cx: &mut TestAppContext) {
    let app = open(cx, folders_without_a_trash());
    let work = app.folder_id(cx, "Work");
    let page_of_a_folder = |app: &App, cx: &mut TestAppContext| {
        app.view.read_with(cx, |view, _| {
            view.vm.page().and_then(Page::folder).is_some()
        })
    };
    for no in ["escape", "the button", "another place"] {
        app.keys_to_folder(cx, "Work");
        app.keys(cx, "cmd-backspace");
        assert!(page_of_a_folder(&app, cx), "{no}");
        assert_eq!(app.place(cx), Place::Group(work.to_string()));
        match no {
            "escape" => app.keys(cx, "escape"),
            "the button" => app.click_on(cx, "fp-quiet-verb"),
            _ => app.with(cx, |view, window, cx| {
                view.go_to(Place::AllItems, window, cx);
            }),
        }
        assert!(!page_of_a_folder(&app, cx), "{no}");
        assert!(app.view.read_with(cx, |view, _| view.deleting.is_none()));
        assert!(app.folder(cx, "Work").is_some(), "{no}");
    }
    app.keys_to_folder(cx, "Work");
    app.keys(cx, "cmd-backspace");
    app.click_on(cx, "fp-main-action");
    assert!(app.folder(cx, "Work").is_some(), "nobody has read it");
    app.wait(cx, Duration::from_millis(300));
    app.click_on(cx, "fp-main-action");
    assert_eq!(app.folder(cx, "Work"), None);
    assert_eq!(app.place(cx), Place::AllItems);
}

pub(super) fn folders_without_a_trash() -> VaultDocument {
    let mut database = with_folders().database().clone();
    database.meta.recyclebin_enabled = Some(false);
    let snapshot = snapshot_from_database(&database);
    VaultDocument::new(database, snapshot, "pw".to_string(), None)
}

/// The page says how much goes with a folder. When a sync puts more into it,
/// the answer that was on its way was not about that.
#[gpui::test]
fn the_answer_goes_by_how_much_the_page_says(cx: &mut TestAppContext) {
    let app = open(cx, folders_without_a_trash());
    let (mail, work) = (app.id(cx, "Mailbox"), app.folder_id(cx, "Work"));
    app.keys_to_folder(cx, "Work");
    app.keys(cx, "cmd-backspace");
    app.wait(cx, Duration::from_millis(300));
    app.state.update(cx, |state, cx| {
        state.move_entry(mail.as_str(), &work, cx).expect("moved");
    });
    cx.run_until_parked();
    app.click_on(cx, "fp-main-action");
    assert!(app.folder(cx, "Work").is_some());
    app.wait(cx, Duration::from_millis(300));
    app.click_on(cx, "fp-main-action");
    assert_eq!(app.folder(cx, "Work"), None);
}

/// Four folders, for a sync that takes the first one away.
pub(super) fn four_folders() -> VaultDocument {
    vault(|root| {
        new("Mailbox").login("nora", "pw-mail").add(root);
        for name in ["Archive", "Bank", "Club", "Home"] {
            folder(root, name, |_| {});
        }
    })
}

impl App {
    pub(super) fn the_sync_takes(&self, cx: &mut TestAppContext, folder: &str) {
        self.the_sync_does(cx, |database| {
            change_folder(database, folder, |group| group.remove());
        });
    }
}

/// A sync takes a folder away, and the rows below it move up under the
/// keyboard. The key that was on its way does not mean the folder that is
/// there now.
#[gpui::test]
fn a_key_never_means_a_folder_nobody_has_seen(cx: &mut TestAppContext) {
    let app = open(cx, four_folders());
    app.keys_to_folder(cx, "Bank");
    app.with(cx, |view, window, cx| {
        assert!(matches!(view.the_keys_mean(window, cx), TheKeys::Folder(_)));
        // Not even drawn yet.
        view.state.update(cx, |state, cx| {
            state.document_for_test().synced_for_test(|database| {
                change_folder(database, "Archive", |group| group.remove());
            });
            cx.notify();
        });
        assert!(view.the_keys_mean(window, cx) == TheKeys::Nothing);
    });
    for keys in ["cmd-backspace", "cmd-e"] {
        app.keys(cx, keys);
        assert_eq!(app.at_the_keys(cx).as_deref(), Some("Club"));
        assert_eq!(app.naming(cx), None, "{keys}");
        assert_eq!(app.overlay(cx), Overlay::None, "nor the entry");
        assert_eq!(app.offers(cx), None, "{keys}");
    }
    app.wait(cx, Duration::from_millis(300));
    app.keys(cx, "cmd-backspace");
    assert_eq!(app.folder(cx, "Club"), None, "now somebody could read it");
    assert!(app.folder(cx, "Bank").is_some() && app.folder(cx, "Home").is_some());

    // Who goes to a row by hand waits for it, also right after a sync.
    app.keys_to_folder(cx, "Home");
    app.the_sync_takes(cx, "Bank");
    app.keys_to_folder(cx, "Home");
    app.keys(cx, "cmd-backspace");
    assert_eq!(app.folder(cx, "Home"), None);
}

/// The head of the customers gets its name in place too, and is brought into
/// view for that, like the row of a folder.
#[gpui::test]
fn a_head_that_gets_a_name_is_in_view(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            folder(root, "Customers", |customers| {
                for at in 0..60 {
                    folder(customers, &format!("Customer {at:02}"), |_| {});
                }
            });
            new("Mailbox").login("nora", "pw").add(root);
        }),
    );
    app.lock_screen_is_gone(cx);
    let head = app.folder_id(cx, "Customers");
    let scrolled = |cx: &mut TestAppContext| {
        app.view.read_with(cx, |view, cx| {
            f32::from(-view.sidebar_pane.read(cx).scrolled())
        })
    };
    app.view.update(cx, |view, cx| {
        view.sidebar_pane.read(cx).scroll_a_bit(600.);
        view.draw_all(cx);
    });
    cx.run_until_parked();
    assert!(scrolled(cx) > 300.);
    app.with(cx, |view, window, cx| view.begin_rename(&head, window, cx));
    cx.run_until_parked();
    assert!(app.name_has_the_keys(cx));
    assert!(scrolled(cx) < 1., "{}", scrolled(cx));
}

/// A lock takes the name that was being written, and the button of the mouse
/// that was down then. Tab keeps a name afterwards as before.
#[gpui::test]
fn a_lock_leaves_no_name_and_no_press(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    app.keys(cx, "cmd-shift-n");
    app.keys(cx, "s e c r e t");
    let input = app.view.read_with(cx, |view, _| {
        let field = view.naming.as_ref().expect("a field");
        field.input.clone()
    });
    assert_eq!(input.read_with(cx, |input, _| input.value()), "secret");
    let page = app.at(cx, "fp-entry-list").expect("the list").center();
    app.see(cx)
        .simulate_mouse_down(page, MouseButton::Left, Modifiers::default());
    app.lock(cx);
    assert_eq!(input.read_with(cx, |input, _| input.value()), "");

    app.unlock(cx, "Work", with_folders());
    app.lock_screen_is_gone(cx);
    app.keys(cx, "cmd-shift-n");
    app.keys(cx, "n e w tab");
    assert_eq!(app.naming(cx), None);
    assert!(app.folder(cx, "new").is_some(), "Tab keeps the name");
}
