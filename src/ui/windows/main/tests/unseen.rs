//! The vault changes between two frames, and a key or a click that was on its
//! way comes right after. It never does a thing to what nobody has seen.

use std::collections::BTreeMap;

use gpui_component::input;

use super::menu::MenuKind;
use super::on_screen::TheKeys;
use super::sign_in::Button;
use super::*;
use crate::app::actions::{DuplicateEntry, EditEntry, MoveEntryToGroup};
use crate::domain::VaultGroup;
use crate::ui::vm::main::{Goal, PressedBy, Zone};

const ROUNDS: usize = 200;

/// Numbers that look random and are the same in every run.
pub(super) struct Dice(pub u64);

impl Dice {
    pub fn below(&mut self, end: usize) -> usize {
        // SplitMix64.
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut next = self.0;
        next = (next ^ (next >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        next = (next ^ (next >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((next ^ (next >> 31)) % end as u64) as usize
    }

    pub fn one_of<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len())]
    }
}

/// What the screen says before anything happens.
struct Reads {
    key: EntryKey,
    /// It asks about a production system.
    asks: bool,
    takes_back: Option<EntryKey>,
    /// The folder in the row [`ROW`] of the sidebar. The keyboard is on it
    /// for the keys that change a folder, and the pointer for a drop.
    folder: Option<SharedString>,
}

/// There is one above it and one below it, so it is another folder's row once
/// the first folder is gone.
const ROW: usize = 2;

/// Everything a press can do to an entry.
#[derive(Clone, PartialEq)]
struct Done {
    launches: Vec<String>,
    copied: Option<String>,
    /// Whether each entry is in the trash, and a favorite, and which folder
    /// it is in.
    entries: BTreeMap<String, (bool, bool, String)>,
    /// Whether each folder is in the trash.
    folders: BTreeMap<String, bool>,
    overlay: Overlay,
    /// The one in the editor.
    edits: Option<EntryKey>,
    /// The title of the one a copy of which is in the editor.
    copies: Option<String>,
    revealed: Option<EntryKey>,
}

impl Done {
    /// What is another one than in `was`. What was copied is a password, so a
    /// message says only that.
    fn news(&self, was: &Self) -> Vec<&'static str> {
        let news = [
            (self.launches != was.launches, "signed in"),
            (self.copied != was.copied, "copied"),
            (self.entries != was.entries, "an entry"),
            (self.folders != was.folders, "a folder"),
            (self.overlay != was.overlay, "a dialog"),
            (self.copies != was.copies, "a copy"),
            (self.revealed != was.revealed, "revealed"),
        ];
        let news = news.into_iter().filter(|(is_new, _)| *is_new);
        news.map(|(_, what)| what).collect()
    }
}

fn reads(view: &MainView, cx: &gpui::App) -> Option<Reads> {
    let now = cx.background_executor().now();
    Some(Reads {
        key: view.shown()?.clone(),
        asks: view.vm.asks(),
        takes_back: view.vm.undoable(now).cloned(),
        folder: folder_in_the_row(view),
    })
}

fn folder_in_the_row(view: &MainView) -> Option<SharedString> {
    let row = view.rows_of(Zone::Middle).nth(ROW)?;
    row.folder().map(|id| id.to_string().into())
}

/// Which folder each entry is in, and whether each folder is in the trash.
fn filed(group: &VaultGroup, into: &mut (BTreeMap<String, String>, BTreeMap<String, bool>)) {
    for entry in &group.entries {
        into.0.insert(entry.id.clone(), group.id.clone());
    }
    for child in &group.groups {
        into.1.insert(child.id.clone(), child.in_recycle_bin);
        filed(child, into);
    }
}

fn done(view: &MainView, copied: Option<String>, cx: &gpui::App) -> Done {
    let state = view.state.read(cx);
    let vault = state.open_vault().expect("an open vault");
    let entries = vault.snapshot().entries_recursive().into_iter();
    let mut filing = Default::default();
    filed(&vault.snapshot().root, &mut filing);
    let (is_in, folders) = filing;
    let now = cx.background_executor().now();
    Done {
        launches: launches().into_iter().map(|(id, _)| id).collect(),
        copied,
        entries: entries
            .map(|entry| {
                let folder = is_in[&entry.id].clone();
                let says = (entry.in_recycle_bin, entry.starred, folder);
                (entry.id.clone(), says)
            })
            .collect(),
        folders,
        overlay: state.overlay().clone(),
        edits: view.edited(),
        copies: view.copies(),
        revealed: view.vm.revealed(now).map(|reveal| reveal.key.clone()),
    }
}

/// What somebody presses, and which part of the screen it goes by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Presses {
    Key(&'static str),
    Edit,
    Duplicate,
    Move,
    /// "Undo" of the menu bar.
    Undo,
    /// Return on the last row of the menu of the entry.
    ToTrash,
    MainButton,
    SecondButton,
    Star,
    /// ⌘⌫ with the keyboard on a folder in the sidebar.
    FolderToTrash,
    /// The last row of the menu of that folder.
    FolderInMenu,
    /// The entry is let go on that folder.
    Drop,
    /// Return on "Security", which changes the password.
    Advice,
}

const PRESSES: [Presses; 20] = [
    Presses::Key("enter"),
    Presses::Key("cmd-c"),
    Presses::Key("cmd-shift-c"),
    Presses::Key("cmd-y"),
    Presses::Key("cmd-d"),
    Presses::Key("cmd-backspace"),
    Presses::Key("cmd-z"),
    Presses::Undo,
    Presses::Edit,
    Presses::Duplicate,
    Presses::Move,
    Presses::ToTrash,
    Presses::MainButton,
    Presses::SecondButton,
    Presses::Star,
    Presses::Key("cmd-e"),
    Presses::FolderToTrash,
    Presses::FolderInMenu,
    Presses::Drop,
    Presses::Advice,
];

/// What happens to the vault by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Happens {
    Nothing,
    /// To an entry that is not shown.
    ElsewhereStarred,
    ElsewhereGone,
    Gone,
    ToTrash,
    OutOfTrash,
    Starred,
    /// It is no SAP system any more, and signing in is a website.
    AnotherAction,
    AnotherSystem,
    TrashSwitched,
    /// A copy of the vault, with the same ids, takes its place.
    CopyOfTheVault,
    Dialog,
    /// What ⌘Z would take back is back already.
    TakenBack,
    /// The entry is in another folder.
    Moved,
    /// The first folder goes for good, and those below it move up.
    FolderGone,
}

const HAPPENS: [Happens; 15] = [
    Happens::Nothing,
    Happens::ElsewhereStarred,
    Happens::ElsewhereGone,
    Happens::Gone,
    Happens::ToTrash,
    Happens::OutOfTrash,
    Happens::Starred,
    Happens::AnotherAction,
    Happens::AnotherSystem,
    Happens::TrashSwitched,
    Happens::CopyOfTheVault,
    Happens::Dialog,
    Happens::TakenBack,
    Happens::Moved,
    Happens::FolderGone,
];

fn systems() -> VaultDocument {
    let mut database = consultant().database().clone();
    new("Router")
        .login("admin", "pw-router")
        .add(&mut database.root_mut());
    for name in ["Archive", "Bank", "Club", "Home"] {
        folder(&mut database.root_mut(), name, |group| {
            new(&format!("{name} account")).add(group);
        });
    }
    let snapshot = snapshot_from_database(&database);
    VaultDocument::new(database, snapshot, "pw".to_string(), None)
}

fn copy_of(document: &VaultDocument, trash_is_on: bool) -> VaultDocument {
    let mut database = document.database().clone();
    database.meta.recyclebin_enabled = Some(trash_is_on);
    let snapshot = snapshot_from_database(&database);
    VaultDocument::new(database, snapshot, "pw".to_string(), None)
}

impl Happens {
    /// Lets it happen, as a sync does. `shown` is the entry on the screen, and
    /// `offered` the one that ⌘Z takes back.
    fn to(
        self,
        state: &mut AppState,
        shown: &EntryKey,
        offered: Option<&EntryKey>,
        cx: &mut Context<AppState>,
    ) {
        let id = shown.as_str();
        let entries: Vec<(String, bool)> = {
            let vault = state.open_vault().expect("an open vault");
            let entries = vault.snapshot().entries_recursive();
            let entries = entries.into_iter();
            entries
                .map(|entry| (entry.id.clone(), entry.in_recycle_bin))
                .collect()
        };
        let first_folder = {
            let vault = state.open_vault().expect("an open vault");
            let mut folders = vault.snapshot().root.groups.iter();
            let first = folders.find(|folder| !folder.in_recycle_bin);
            first.expect("a folder").id.clone()
        };
        let in_trash = entries.iter().any(|(other, gone)| other == id && *gone);
        let other = entries
            .iter()
            .find(|(other, gone)| other != id && !gone)
            .map(|(other, _)| other.clone());
        let edit = |state: &mut AppState, cx: &mut Context<AppState>, title: &str, url: &str| {
            let change = |mine: &mut crate::keepass::EntryDraft| {
                mine.title = title.to_string();
                if !url.is_empty() {
                    mine.url = url.to_string();
                    mine.custom_fields.clear();
                }
            };
            state.edit_for_test(id, change, cx);
        };
        match self {
            Self::Nothing => {}
            Self::ElsewhereStarred => {
                let _ = other.map(|other| state.toggle_starred(&other, cx));
            }
            Self::ElsewhereGone => {
                let _ = other.map(|other| state.delete_entry_permanent(&other, cx));
            }
            Self::Gone => {
                let _ = state.delete_entry_permanent(id, cx);
            }
            Self::ToTrash if !in_trash => {
                let _ = state.delete_entry(id, cx);
            }
            Self::OutOfTrash if in_trash => {
                let _ = state.restore_entry(id, cx);
            }
            Self::ToTrash | Self::OutOfTrash => {}
            Self::Starred => {
                let _ = state.toggle_starred(id, cx);
            }
            Self::AnotherAction if !in_trash => {
                edit(state, cx, "Status page", "https://status.example");
            }
            Self::AnotherSystem if !in_trash => edit(state, cx, "NHX 100", ""),
            Self::AnotherAction | Self::AnotherSystem => {}
            Self::TrashSwitched => {
                let document = state.document_for_test();
                let is_on = document.trash_is_off();
                document.synced_for_test(|database| {
                    database.meta.recyclebin_enabled = Some(is_on);
                });
            }
            Self::CopyOfTheVault => {
                let document = state.document_for_test();
                let copy = copy_of(document, !document.trash_is_off());
                state.open_for_test(path("Copy"), copy);
            }
            Self::Dialog => state.open_overlay(Overlay::VaultSwitcher, cx),
            Self::TakenBack => {
                let _ = offered.map(|key| state.restore_entry(key.as_str(), cx));
            }
            Self::Moved => {
                let _ = state.move_entry(id, &first_folder, cx);
            }
            Self::FolderGone => {
                state.document_for_test().synced_for_test(|database| {
                    let mut groups = database.iter_all_groups();
                    let first = groups.find(|group| group.id().to_string() == first_folder);
                    let first = first.map(|group| group.id()).expect("the folder");
                    drop(groups);
                    database.group_mut(first).expect("the folder").remove();
                });
            }
        }
        cx.notify();
    }
}

/// The part of the screen a press goes by.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Entry,
    Buttons,
    Undo,
    /// The row of a folder.
    Row,
    /// The menu of a folder, which is about that one wherever its row goes.
    Menu,
    /// The row of a folder, and the entry.
    Drop,
}

impl Presses {
    fn goes_by(self) -> Part {
        match self {
            Self::Key("enter") | Self::MainButton | Self::SecondButton => Part::Buttons,
            Self::Key("cmd-z") | Self::Undo => Part::Undo,
            Self::FolderToTrash => Part::Row,
            Self::FolderInMenu => Part::Menu,
            Self::Drop => Part::Drop,
            _ => Part::Entry,
        }
    }

    /// The press, once the vault has been drawn as it is, with `key` on the
    /// page and `folder` in the row. A key goes the whole way.
    fn on(
        self,
        app: &App,
        cx: &mut TestAppContext,
        key: &EntryKey,
        folder: Option<&SharedString>,
        button: Option<Bounds<Pixels>>,
    ) {
        match self {
            Self::Key(keys) => app.keys(cx, keys),
            Self::Edit => app.dispatch(cx, &EditEntry),
            Self::Duplicate => app.dispatch(cx, &DuplicateEntry),
            Self::Move => app.dispatch(cx, &MoveEntryToGroup),
            Self::Undo => app.dispatch(cx, &input::Undo),
            // Another vault begins with a place, where Return signs in.
            Self::Advice if app.view.read_with(cx, |view, _| view.vm.apart()).is_none() => {}
            Self::ToTrash | Self::Advice => app.keys(cx, "enter"),
            // With another vault the menu and the keyboard are elsewhere.
            Self::FolderInMenu if app.menu_is_open(cx) => app.keys(cx, "enter"),
            Self::FolderToTrash if app.keys_are_in_the_sidebar(cx) => {
                app.keys(cx, "cmd-backspace");
            }
            Self::FolderInMenu | Self::FolderToTrash => {}
            Self::MainButton => {
                if let Some(button) = button {
                    app.click(cx, button.center());
                }
            }
            Self::SecondButton | Self::Star | Self::Drop => {
                app.with(cx, |view, window, cx| {
                    self.at_once(view, key, folder, window, cx);
                });
            }
        }
    }

    /// The same without a frame in between: what the handlers of the last
    /// frame do with it.
    fn at_once(
        self,
        view: &mut MainView,
        key: &EntryKey,
        folder: Option<&SharedString>,
        window: &mut Window,
        cx: &mut Context<MainView>,
    ) {
        let click = ClickEvent::default();
        let now = cx.background_executor().now();
        match self {
            Self::Key("enter") => view.press(PressedBy::Return, now, window, cx),
            Self::Key("cmd-c") => view.copy_by_key(FieldId::User, window, cx),
            Self::Key("cmd-shift-c") => view.copy_by_key(FieldId::Password, window, cx),
            Self::Key("cmd-y") => view.show_password(window, cx),
            Self::Key("cmd-backspace") => view.delete_by_key(window, cx),
            Self::Key("cmd-z") | Self::Undo => view.take_back(now, window, cx),
            Self::Duplicate => view.duplicate_shown(window, cx),
            Self::ToTrash => view.run_menu_row(MenuKind::Entry, 3, now, window, cx),
            Self::MainButton => view.pressed_with(&click, key, Button::Main, window, cx),
            Self::SecondButton => {
                // The first press on it asks, and the answer is a button too.
                let asks = view.asks_to_delete(key);
                let button = if asks {
                    Button::DeleteForever
                } else {
                    Button::Second
                };
                view.pressed_with(&click, key, button, window, cx);
            }
            Self::Key("cmd-d") | Self::Star => {
                if view.means_what_shows(&click, key, window, cx) {
                    view.toggle_star(key, window, cx);
                }
            }
            Self::FolderToTrash => match view.the_keys_mean(window, cx) {
                TheKeys::Folder(folder) => view.delete_folder(&folder, window, cx),
                TheKeys::Entry => view.delete_by_key(window, cx),
                TheKeys::Place | TheKeys::Nothing => {}
            },
            Self::FolderInMenu => {
                let last = view.menu_rows(MenuKind::Row).len().saturating_sub(1);
                view.run_menu_row(MenuKind::Row, last, now, window, cx);
            }
            Self::Drop => {
                if let Some(folder) = folder {
                    view.put(key, &Goal::Folder(folder.clone()), window, cx);
                }
            }
            Self::Advice => view.press_return_apart(window, cx),
            Self::Key("cmd-e") | Self::Edit => view.edit_shown(edit::Begin::Name, window, cx),
            Self::Move => view.edit_shown(edit::Begin::Places, window, cx),
            Self::Key(key) => unreachable!("{key} has no handler here"),
        }
    }
}

impl App {
    /// What was done between the two was done to the entry that `reads` shows,
    /// or that it offers to take back.
    fn did_it_to(
        &self,
        cx: &mut TestAppContext,
        press: Presses,
        reads: Option<&Reads>,
        [was, is]: [&Done; 2],
        what: &str,
    ) {
        let Some(reads) = reads else {
            return;
        };
        if matches!(press.goes_by(), Part::Row | Part::Menu) {
            let folder = reads.folder.as_ref().expect("a folder");
            for (id, in_trash) in &is.folders {
                let new = was.folders.get(id) != Some(in_trash);
                // The first one that goes there makes the trash as well.
                let made = !was.folders.contains_key(id);
                assert!(!new || made || id == folder, "{what}");
            }
            for (id, entry) in &was.entries {
                let same = is.entries.get(id) == Some(entry);
                assert!(same || entry.2 == folder.as_str(), "{what}");
            }
            return;
        }
        let key = match press.goes_by() {
            Part::Undo => reads.takes_back.as_ref().expect("an offer"),
            _ => &reads.key,
        };
        if is.launches != was.launches {
            assert_eq!(
                is.launches.last().map(String::as_str),
                Some(key.as_str()),
                "{what}"
            );
        }
        if let Some(copied) = is.copied.as_ref().filter(|_| is.copied != was.copied) {
            assert!(self.has_value(cx, key, copied), "{what}");
        }
        if let Some(revealed) = &is.revealed {
            assert_eq!(revealed, key, "{what}");
        }
        if let Some(edits) = &is.edits {
            assert_eq!(edits, key, "{what}");
        }
        if let Some(title) = &is.copies {
            let is_called = self.state.read_with(cx, |state, _| {
                let vault = state.open_vault().expect("an open vault");
                let entry = vault.snapshot().find_entry(key.as_str());
                entry.is_some_and(|entry| entry.title == *title)
            });
            assert!(is_called, "{what}");
        }
        if press == Presses::Drop {
            let folder = reads.folder.as_ref().map(SharedString::as_str);
            let is_in = is.entries.get(key.as_str()).map(|entry| entry.2.as_str());
            assert_eq!(is_in, folder, "{what}");
        }
        for (id, entry) in &is.entries {
            let same = was.entries.get(id) == Some(entry);
            assert!(same || id == key.as_str(), "{what}");
        }
        for id in was.entries.keys() {
            assert!(id == key.as_str() || is.entries.contains_key(id), "{what}");
        }
    }

    /// Everything about one entry that a copy can come from.
    fn has_value(&self, cx: &mut TestAppContext, key: &EntryKey, value: &str) -> bool {
        self.state.read_with(cx, |state, _| {
            let password = state.password_for_entry(key.as_str());
            let vault = state.open_vault().expect("an open vault");
            let entry = vault.snapshot().find_entry(key.as_str());
            entry.is_some_and(|entry| entry.username == value || entry.url == value)
                || password.is_some_and(|password| password.as_str() == value)
        })
    }
}

/// How long the press comes after the change is drawn. `None`: before that.
const AFTER: [Option<u64>; 6] = [None, Some(0), Some(100), Some(299), Some(300), Some(700)];

/// Whether what `press` went by is the same after `happens`, read from the
/// vault and not from the window.
fn is_still_there(before: &Reads, press: Presses, happens: Happens, by_then: [&Done; 2]) -> bool {
    let [start, was] = by_then;
    if matches!(happens, Happens::CopyOfTheVault | Happens::Dialog) {
        return false;
    }
    let entry = |of: &Done, key: &EntryKey| of.entries.get(key.as_str()).cloned();
    let same = |key: &EntryKey| {
        let says = |of| entry(of, key).map(|(in_trash, starred, _)| (in_trash, starred));
        says(was).is_some() && says(start) == says(was)
    };
    // ⌘Z names the entry, and says nothing about its star.
    let same_place = |key: &EntryKey| {
        let is_in = |of| entry(of, key).map(|(in_trash, _, folder)| (in_trash, folder));
        is_in(was).is_some() && is_in(start) == is_in(was)
    };
    match press.goes_by() {
        Part::Undo => before.takes_back.as_ref().is_some_and(same_place),
        Part::Menu => true,
        Part::Row | Part::Drop => happens != Happens::FolderGone,
        Part::Entry => same(&before.key) && happens != Happens::TrashSwitched,
        Part::Buttons => {
            // Nobody edits an entry in the trash, see `Happens::to`.
            let in_trash = entry(start, &before.key).is_some_and(|(in_trash, ..)| in_trash);
            let same_buttons = match happens {
                Happens::TrashSwitched => false,
                Happens::AnotherAction | Happens::AnotherSystem => in_trash,
                _ => true,
            };
            // The question goes with any change of the vault.
            same(&before.key) && same_buttons && !(before.asks && start.entries != was.entries)
        }
    }
}

/// Any change of the vault between two frames, and then any key or button.
#[gpui::test]
fn a_press_never_acts_on_what_nobody_has_seen(cx: &mut TestAppContext) {
    let mut dice = Dice(7);
    let app = open(cx, systems());
    let mut acts: BTreeMap<Presses, usize> = BTreeMap::new();
    let mut held_back = 0;
    for round in 0..ROUNDS {
        let document = copy_of(&systems(), dice.below(4) > 0);
        app.unlock(cx, ["Even", "Odd"][round % 2], document);
        // The question about a folder leaves the vault in that folder.
        app.with(cx, |view, window, cx| {
            view.go_to(Place::AllItems, window, cx);
        });
        app.wait(cx, Duration::from_secs(1));

        let press = PRESSES[round % PRESSES.len()];
        let in_the_trash = press == Presses::SecondButton;

        // Somebody deletes an entry or two and shows one. Only an entry in
        // the trash has a second button that does something to it. Sometimes
        // the last one goes to a folder instead.
        let titles = ["Mailbox", "NHD 200", "NHP 100", "NHQ 100", "Router"];
        let (first, deletes) = (dice.below(titles.len()), dice.below(3));
        let deletes = deletes.max(usize::from(in_the_trash));
        let title = |at: usize| titles[(first + at) % titles.len()];
        let moves = !in_the_trash && dice.below(4) == 0;
        for at in 0..deletes {
            let key = app.pick(cx, title(at));
            if moves && at + 1 == deletes {
                app.with(cx, |view, window, cx| {
                    let folder = folder_in_the_row(view).expect("a folder");
                    view.put(&key, &Goal::Folder(folder), window, cx);
                });
            } else {
                app.keys(cx, "cmd-backspace escape");
            }
        }
        let gone = app
            .view
            .read_with(cx, |view, cx| reads(view, cx).and_then(|it| it.takes_back))
            .filter(|key| app.in_trash(cx, key) == Some(true));
        let shown = match gone {
            Some(key) if in_the_trash || dice.below(3) == 0 => {
                app.with(cx, |view, window, cx| {
                    view.go_to(Place::Trash, window, cx);
                    view.pick(&key, window, cx);
                });
                key
            }
            _ => app.pick(cx, title(deletes)),
        };
        let shown = if press == Presses::Advice {
            app.with(cx, |view, window, cx| view.open_security(window, cx));
            app.pick(cx, title(deletes))
        } else {
            shown
        };
        if in_the_trash || press.goes_by() == Part::Buttons && dice.below(2) == 0 {
            // The question about a production system, or whether to delete.
            app.with(cx, |view, window, cx| {
                let page = view.vm.page().and_then(Page::entry).expect("the page");
                let button = if page.in_trash {
                    Button::Second
                } else if page.production {
                    Button::Main
                } else {
                    return;
                };
                view.pressed_with(&ClickEvent::default(), &shown, button, window, cx);
            });
        }
        if press == Presses::ToTrash {
            app.with(cx, |view, window, cx| {
                view.toggle_menu(MenuKind::Entry, &ClickEvent::default(), window, cx);
            });
            app.keys(cx, "down down");
        }
        if matches!(press.goes_by(), Part::Row | Part::Menu) {
            let folder = app.with(cx, |view, _, _| folder_in_the_row(view));
            let name = app.view.read_with(cx, |view, _| {
                view.vm.folder_name(&folder.expect("a folder"))
            });
            app.keys_to_folder(cx, &name.expect("its name"));
        }
        if press == Presses::FolderInMenu {
            app.keys(cx, "ctrl-enter end");
        }
        cx.update(crate::app::services::clipboard::clear_owned);
        app.wait(cx, Duration::from_millis(700));

        // While it asks whether to delete, the answer has another place.
        let for_good = app.at(cx, "fp-for-good");
        let button = for_good.or_else(|| app.at(cx, "fp-main-action"));
        let (before, start) = app.view.read_with(cx, |view, cx| {
            let before = reads(view, cx).expect("an entry");
            (before, done(view, app.copied(), cx))
        });
        assert_eq!(before.key, shown);
        let (happens, after) = (dice.one_of(&HAPPENS), dice.one_of(&AFTER));
        let what = format!("round {round}: {happens:?}, then {press:?} after {after:?}");

        let (now, was) = if let Some(millis) = after {
            app.state.update(cx, |state, cx| {
                happens.to(state, &shown, before.takes_back.as_ref(), cx);
            });
            app.wait(cx, Duration::from_millis(millis));
            let (mut now, was) = app.view.read_with(cx, |view, cx| {
                (reads(view, cx), done(view, app.copied(), cx))
            });
            if let Some(now) = now.as_mut().filter(|_| press == Presses::Drop) {
                // It is on its way already, whatever the page shows by now.
                now.key = shown.clone();
            }
            let read = now.as_ref().unwrap_or(&before);
            press.on(&app, cx, &read.key, read.folder.as_ref(), button);
            (now, was)
        } else {
            app.with(cx, |view, window, cx| {
                view.state.update(cx, |state, cx| {
                    happens.to(state, &shown, before.takes_back.as_ref(), cx);
                });
                let was = done(view, app.copied(), cx);
                press.at_once(view, &shown, before.folder.as_ref(), window, cx);
                (None, was)
            })
        };
        let is = app
            .view
            .read_with(cx, |view, cx| done(view, app.copied(), cx));

        let same = is_still_there(&before, press, happens, [&start, &was]);
        let is_read = after.is_some_and(|after| after >= 300) && happens != Happens::Dialog;
        if is == was {
            held_back += usize::from(!same);
        } else {
            let closed = Done {
                overlay: was.overlay.clone(),
                ..is.clone()
            };
            assert!(
                same || is_read || (happens == Happens::Dialog && closed == was),
                "{what}: {:?}",
                is.news(&was)
            );
            let on_the_screen = if same { Some(&before) } else { now.as_ref() };
            app.did_it_to(cx, press, on_the_screen, [&was, &is], &what);
            *acts.entry(press).or_default() += 1;
        }
        if is.overlay != Overlay::None {
            app.close_dialog(cx);
        }
        if is.edits.is_some() || is.copies.is_some() {
            // The list of the folders first.
            app.keys(cx, "escape escape");
        }
    }
    for press in PRESSES {
        assert!(
            acts.contains_key(&press),
            "{press:?} never did a thing: {acts:?}"
        );
    }
    assert!(held_back > ROUNDS / 8, "{held_back} were held back");
}
