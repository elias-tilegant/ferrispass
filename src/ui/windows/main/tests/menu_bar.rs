//! What the menu bar offers. macOS shows a command there as one to choose as
//! long as the window listens for it, so the window listens for nothing its
//! key would refuse.

use super::folders::with_folders;
use super::menu::MenuKind;
use super::*;
use crate::app::actions::{
    CopyCode, CopyPassword, CopyUrl, CopyUsername, DeleteEntry, DuplicateEntry, EditEntry,
    MainToggleStar, MoveEntryToGroup, OpenWhatsNew, PerformAutoTypeForSelected,
};
use crate::app::registry::CommandId;
use crate::keepass::EntryField;
use crate::ui::vm::main::{Place, Zone};

/// What can be done with an entry wherever the keyboard is.
const ANYWHERE: [&str; 5] = ["user", "password", "code", "address", "type"];
/// What a key means that is there for a folder too.
const EITHER: [&str; 2] = ["edit", "delete"];
/// What it means only for the entry.
const FROM_THE_LIST: [&str; 3] = ["star", "duplicate", "move"];
/// ⌘C on the page about a version is there for the text somebody selects.
const TEXT: [&str; 1] = ["user"];

/// What the last frame of the window offers.
pub(super) fn offered_in(window: &Window, cx: &gpui::App) -> Vec<&'static str> {
    let commands: [(&'static str, &dyn gpui::Action); 10] = [
        ("user", &CopyUsername),
        ("password", &CopyPassword),
        ("code", &CopyCode),
        ("address", &CopyUrl),
        ("type", &PerformAutoTypeForSelected),
        ("edit", &EditEntry),
        ("delete", &DeleteEntry),
        ("star", &MainToggleStar),
        ("duplicate", &DuplicateEntry),
        ("move", &MoveEntryToGroup),
    ];
    let there = |it: &(_, &dyn gpui::Action)| window.is_action_available(it.1, cx);
    let there = commands.into_iter().filter(there);
    there.map(|(name, _)| name).collect()
}

impl App {
    pub(super) fn offered(&self, cx: &mut TestAppContext) -> Vec<&'static str> {
        self.window
            .update(cx, |_, window, cx| offered_in(window, cx))
            .expect("the window")
    }

    #[track_caller]
    pub(super) fn has(&self, cx: &mut TestAppContext, groups: &[&[&str]], when: &str) {
        assert_eq!(self.offered(cx), groups.concat(), "{when}");
    }
}

pub(super) const ALL: [&[&str]; 3] = [&ANYWHERE, &EITHER, &FROM_THE_LIST];

#[gpui::test]
fn nothing_is_offered_without_an_entry(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.lock_screen_is_gone(cx);
    app.has(cx, &[], "with nothing selected");
    app.pick(cx, "NHQ 100");
    app.has(cx, &ALL, "with an entry");

    app.dispatch(cx, &OpenWhatsNew);
    app.has(cx, &[&TEXT], "behind the page about a version");
    app.keys(cx, "escape");
    app.has(cx, &ALL, "when it is there again");

    app.keys(cx, "cmd-f");
    app.has(cx, &ALL, "from the search field");
    app.keys(cx, "z z z z");
    app.has(cx, &[], "when a search finds nothing");
    app.keys(cx, "escape escape");
    app.has(cx, &ALL, "after the search");

    app.go_to_security(cx);
    app.has(cx, &[], "on the overview of a page that is no place");
    app.keys(cx, "down");
    app.has(cx, &ALL, "with an entry of it");
}

/// In the sidebar the keys mean the folder they are on. What copies from the
/// entry works there as well.
#[gpui::test]
fn a_folder_has_what_its_keys_do(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    app.lock_screen_is_gone(cx);
    app.pick(cx, "Mailbox");
    app.keys_to_folder(cx, "Work");
    app.has(cx, &[&ANYWHERE, &EITHER], "on a folder");
    app.keys(cx, "cmd-e");
    app.has(cx, &[&ANYWHERE], "while somebody writes its name");
    app.keys(cx, "escape");
    app.has(cx, &[&ANYWHERE, &EITHER], "with the name as it was");
    app.keys_on(cx, Zone::Top, "Favorites");
    app.has(cx, &[&ANYWHERE], "on a place that is no folder");
    app.dispatch(cx, &OpenWhatsNew);
    app.keys_to_folder(cx, "Work");
    app.has(
        cx,
        &[&EITHER],
        "on a folder beside the page about a version",
    );

    // One of the trash is a row of its list, and has a page.
    app.keys(cx, "escape");
    app.keys_to_folder(cx, "Work");
    app.keys(cx, "cmd-backspace");
    app.with(cx, |view, window, cx| {
        view.go_to(Place::Trash, window, cx);
        view.take_focus(window, cx);
    });
    app.keys(cx, "home");
    app.view.read_with(cx, |view, _| {
        assert!(view.vm.page().and_then(Page::folder).is_some());
    });
    app.has(cx, &[&EITHER], "with a folder of the trash on the page");
}

/// It goes with the entry, also when nobody here has taken it away.
#[gpui::test]
fn the_offer_goes_with_the_entry(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            new("Alone").login("nora", "pw-alone").add(root);
        }),
    );
    app.lock_screen_is_gone(cx);
    app.pick(cx, "Alone");
    app.has(cx, &ALL, "with the entry");
    app.the_sync_does(cx, |database| {
        change_entry(database, "Alone", |entry| entry.remove());
    });
    app.has(cx, &[], "after a sync took it away");
}

/// While a countdown runs, a press of its key ends it wherever somebody went
/// meanwhile, so the menu has it for as long.
#[gpui::test]
fn a_countdown_can_be_ended_without_the_entry(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.lock_screen_is_gone(cx);
    for ends in ["by itself", "by a press", "by quick access"] {
        app.pick(cx, "NHQ 100");
        app.dispatch(cx, &PerformAutoTypeForSelected);
        app.wait(cx, Duration::from_secs(1));
        app.with(cx, |view, window, cx| view.go_to(Place::Trash, window, cx));
        app.has(cx, &[&["type"]], "while it counts");
        if ends == "by a press" {
            app.dispatch(cx, &PerformAutoTypeForSelected);
        } else {
            if ends == "by quick access" {
                app.state
                    .update(cx, |state, _| state.rotate_auto_type_context());
            }
            app.wait(cx, Duration::from_secs(3));
        }
        app.has(cx, &[], ends);
        app.with(cx, |view, window, cx| {
            view.go_to(Place::AllItems, window, cx)
        });
    }
}

/// The menu of the entry means the entry, also when the keyboard was on a folder
/// that has no such command.
#[gpui::test]
fn a_menu_does_what_a_folder_has_no_key_for(cx: &mut TestAppContext) {
    let app = open(cx, with_folders());
    app.lock_screen_is_gone(cx);
    app.pick(cx, "Mailbox");
    app.keys_to_folder(cx, "Work");
    app.open_menu(cx, MenuKind::Entry);
    app.wait(cx, Duration::from_secs(1));
    app.choose(cx, CommandId::ENTRY_DUPLICATE);
    let title = app.stands_in(cx, EntryField::Title);
    assert_eq!(title, "Mailbox - Copy");
}

/// The shell has the same commands on the same element. It does not take up
/// what the view leaves out.
#[gpui::test]
fn what_is_not_offered_does_nothing(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.lock_screen_is_gone(cx);
    let key = app.pick(cx, "NHQ 100");
    app.keys(cx, "cmd-e");
    app.close_dialog(cx);
    app.dispatch(cx, &OpenWhatsNew);
    let commands: [&dyn gpui::Action; 9] = [
        &CopyUsername,
        &CopyPassword,
        &CopyCode,
        &CopyUrl,
        &PerformAutoTypeForSelected,
        &EditEntry,
        &DeleteEntry,
        &DuplicateEntry,
        &MoveEntryToGroup,
    ];
    for command in commands {
        app.dispatch(cx, command);
        let name = command.name();
        assert!(app.copied().is_none(), "{name}");
        assert_eq!(app.overlay(cx), Overlay::None, "{name}");
        assert_eq!(app.in_trash(cx, &key), Some(false), "{name}");
        assert!(!app.is_editing(cx), "{name}");
    }
}
