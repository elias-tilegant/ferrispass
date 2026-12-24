//! The vault changes between two frames, and a key or a click that was on its
//! way comes right after. It never does a thing to what nobody has seen.

use std::collections::BTreeMap;

use gpui_component::input;

use super::menu::MenuKind;
use super::sign_in::Button;
use super::*;
use crate::app::actions::{DuplicateEntry, EditEntry, MoveEntryToGroup};
use crate::ui::vm::main::PressedBy;

const ROUNDS: usize = 160;

/// Numbers that look random and are the same in every run.
struct Dice(u64);

impl Dice {
    fn below(&mut self, end: usize) -> usize {
        // SplitMix64.
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut next = self.0;
        next = (next ^ (next >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        next = (next ^ (next >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((next ^ (next >> 31)) % end as u64) as usize
    }

    fn one_of<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len())]
    }
}

/// What the screen says before anything happens.
struct Reads {
    key: EntryKey,
    /// It asks about a production system.
    asks: bool,
    takes_back: Option<EntryKey>,
}

/// Everything a press can do to an entry.
#[derive(Clone, Debug, PartialEq)]
struct Done {
    launches: Vec<String>,
    copied: Option<String>,
    /// Whether each entry is in the trash, and a favorite.
    entries: BTreeMap<String, (bool, bool)>,
    overlay: Overlay,
    /// The one in the editor.
    edits: Option<EntryKey>,
    revealed: Option<EntryKey>,
}

fn reads(view: &MainView, cx: &gpui::App) -> Option<Reads> {
    let now = cx.background_executor().now();
    Some(Reads {
        key: view.shown()?.clone(),
        asks: view.vm.asks(),
        takes_back: view.vm.undoable(now).cloned(),
    })
}

fn done(view: &MainView, copied: Option<String>, cx: &gpui::App) -> Done {
    let state = view.state.read(cx);
    let vault = state.open_vault().expect("an open vault");
    let entries = vault.snapshot().entries_recursive().into_iter();
    let now = cx.background_executor().now();
    Done {
        launches: launches().into_iter().map(|(id, _)| id).collect(),
        copied,
        entries: entries
            .map(|entry| (entry.id.clone(), (entry.in_recycle_bin, entry.starred)))
            .collect(),
        overlay: state.overlay().clone(),
        edits: view.edited(),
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
}

const PRESSES: [Presses; 16] = [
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
}

const HAPPENS: [Happens; 13] = [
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
];

fn systems() -> VaultDocument {
    let mut database = consultant().database().clone();
    new("Router")
        .login("admin", "pw-router")
        .add(&mut database.root_mut());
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
        let in_trash = entries.iter().any(|(other, gone)| other == id && *gone);
        let other = entries
            .iter()
            .find(|(other, gone)| other != id && !gone)
            .map(|(other, _)| other.clone());
        let edit = |state: &mut AppState, cx: &mut Context<AppState>, title: &str, url: &str| {
            let opened = state.document_for_test().open_entry(id).expect("it");
            let mut mine = opened.fields().clone();
            mine.title = title.to_string();
            if !url.is_empty() {
                mine.url = url.to_string();
                mine.custom_fields.clear();
            }
            let _ = state.save_entry_edit(&opened, &mine, None, None, cx);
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
                let before = document.generation();
                *document = copy_of(document, document.trash_is_off());
                // The state after a sync has a number of its own.
                let any = entries.first().expect("an entry").0.clone();
                while state.document_for_test().generation() <= before {
                    let document = state.document_for_test();
                    document.toggle_starred(&any).expect("a star");
                    document.toggle_starred(&any).expect("none");
                }
            }
            Self::CopyOfTheVault => {
                let document = state.document_for_test();
                let copy = copy_of(document, !document.trash_is_off());
                state.open_for_test(path("Copy"), copy);
            }
            Self::Dialog => state.open_overlay(Overlay::About, cx),
            Self::TakenBack => {
                let _ = offered.map(|key| state.restore_entry(key.as_str(), cx));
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
}

impl Presses {
    fn goes_by(self) -> Part {
        match self {
            Self::Key("enter") | Self::MainButton | Self::SecondButton => Part::Buttons,
            Self::Key("cmd-z") | Self::Undo => Part::Undo,
            _ => Part::Entry,
        }
    }

    /// The press, once the vault has been drawn as it is, with `key` on the
    /// page. A key goes the whole way.
    fn on(
        self,
        app: &App,
        cx: &mut TestAppContext,
        key: &EntryKey,
        button: Option<Bounds<Pixels>>,
    ) {
        match self {
            Self::Key(keys) => app.keys(cx, keys),
            Self::Edit => app.dispatch(cx, &EditEntry),
            Self::Duplicate => app.dispatch(cx, &DuplicateEntry),
            Self::Move => app.dispatch(cx, &MoveEntryToGroup),
            Self::Undo => app.dispatch(cx, &input::Undo),
            Self::ToTrash => app.keys(cx, "enter"),
            Self::MainButton => {
                if let Some(button) = button {
                    app.click(cx, button.center());
                }
            }
            Self::SecondButton | Self::Star => {
                app.with(cx, |view, window, cx| self.at_once(view, key, window, cx));
            }
        }
    }

    /// The same without a frame in between: what the handlers of the last
    /// frame do with it.
    fn at_once(
        self,
        view: &mut MainView,
        key: &EntryKey,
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
            Self::Key("cmd-z") | Self::Undo => view.undo_delete(now, window, cx),
            Self::Duplicate => view.duplicate_shown(window, cx),
            Self::ToTrash => view.run_menu_row(MenuKind::Entry, 2, now, window, cx),
            Self::MainButton => view.pressed_with(&click, key, Button::Main, window, cx),
            Self::SecondButton => view.pressed_with(&click, key, Button::Second, window, cx),
            Self::Key("cmd-d") | Self::Star => {
                if view.means_what_shows(&click, key, window, cx) {
                    view.toggle_star(key, window, cx);
                }
            }
            Self::Key("cmd-e") | Self::Edit => view.edit_shown(window, cx),
            Self::Move => view.move_shown(window, cx),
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
        for (id, entry) in &is.entries {
            let new = !was.entries.contains_key(id) && press == Presses::Duplicate;
            assert!(
                new || id == key.as_str() || was.entries.get(id) == Some(entry),
                "{what}"
            );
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
    let same = |key: &EntryKey| {
        let (start, was) = (
            start.entries.get(key.as_str()),
            was.entries.get(key.as_str()),
        );
        was.is_some() && start == was
    };
    match press.goes_by() {
        Part::Undo => before.takes_back.as_ref().is_some_and(same),
        Part::Entry => same(&before.key) && happens != Happens::TrashSwitched,
        Part::Buttons => {
            let same_buttons = !matches!(
                happens,
                Happens::TrashSwitched | Happens::AnotherAction | Happens::AnotherSystem
            );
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
        app.wait(cx, Duration::from_secs(1));

        let press = PRESSES[round % PRESSES.len()];
        let in_the_trash = press == Presses::SecondButton;

        // Somebody deletes an entry or two and shows one. Only an entry in
        // the trash has a second button that does something to it.
        let titles = ["Mailbox", "NHD 200", "NHP 100", "NHQ 100", "Router"];
        let (first, deletes) = (dice.below(titles.len()), dice.below(3));
        let deletes = deletes.max(usize::from(in_the_trash));
        let title = |at: usize| titles[(first + at) % titles.len()];
        for at in 0..deletes {
            app.pick(cx, title(at));
            app.keys(cx, "cmd-backspace escape");
        }
        let gone = app
            .view
            .read_with(cx, |view, cx| reads(view, cx).and_then(|it| it.takes_back));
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
        cx.update(crate::app::services::clipboard::clear_owned);
        app.wait(cx, Duration::from_millis(700));

        let button = app.at(cx, "fp-main-action");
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
            let (now, was) = app.view.read_with(cx, |view, cx| {
                (reads(view, cx), done(view, app.copied(), cx))
            });
            let key = now.as_ref().map_or(&shown, |now| &now.key).clone();
            press.on(&app, cx, &key, button);
            (now, was)
        } else {
            app.with(cx, |view, window, cx| {
                view.state.update(cx, |state, cx| {
                    happens.to(state, &shown, before.takes_back.as_ref(), cx);
                });
                let was = done(view, app.copied(), cx);
                press.at_once(view, &shown, window, cx);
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
                "{what}: {was:#?}\n{is:#?}"
            );
            let on_the_screen = if same { Some(&before) } else { now.as_ref() };
            app.did_it_to(cx, press, on_the_screen, [&was, &is], &what);
            *acts.entry(press).or_default() += 1;
        }
        if is.overlay != Overlay::None {
            app.close_dialog(cx);
        }
        if is.edits.is_some() {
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
