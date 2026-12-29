//! The editor in the window, driven as a person does.

mod after;
mod answers;
mod away;
mod blank_names;
mod changed_file;
mod closing;
mod copied;
mod copies;
mod covered;
mod during;
mod every_field;
mod failed;
mod fields;
mod focus;
mod idle;
mod kept;
mod kinds;
mod leaving;
mod lists;
mod news;
mod pasted;
mod random;
mod room;
mod saving;
mod secrets;
mod strength;
mod too_early;
mod untouched;

use std::path::PathBuf;

use gpui::{ClickEvent, EntityInputHandler as _, Keystroke, Modifiers, TestAppContext};

use super::*;
use crate::app::Overlay;
use crate::app::actions::OpenVaultSwitcher;
use crate::app::editor::FormField;
use crate::app::services::settings::keep_in_memory;
use crate::keepass::{KeePassRepository, VaultDocument};
use crate::ui::vm::question::QUESTION_RESTS;
use crate::ui::windows::main::tests::{self, App, consultant, folder, new, vault};

/// The window before a vault is open. A rule somebody picks for new passwords
/// is remembered, and the tests that run side by side share the file.
fn open_locked(cx: &mut TestAppContext) -> App {
    cx.update(keep_in_memory);
    tests::open_locked(cx)
}

fn open(cx: &mut TestAppContext, document: VaultDocument) -> App {
    cx.update(keep_in_memory);
    tests::open(cx, document)
}

/// A private vault: an account with a code, one without a password and a
/// note, two of them in folders.
fn family() -> VaultDocument {
    vault(|root| {
        new("Mailbox")
            .login("nora@example.org", "pw-mail")
            .url("https://mail.example.org")
            .notes("Since May")
            .add(root);
        folder(root, "Bank", |bank| {
            new("Savings")
                .login("4711", "pw-bank")
                .url("https://bank.example")
                .code()
                .secret("Phone PIN", "0000")
                .field("Branch", "Harbor")
                .add(bank);
            folder(bank, "Old", |_| {});
        });
        folder(root, "Home", |home| {
            new("Alarm").notes("In the kitchen").add(home);
        });
    })
}

impl MainView {
    /// Types into the name of the entry that is edited, without waiting.
    pub(in crate::ui::windows::main) fn type_the_name(
        &self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = self.editor.as_ref().expect("the editor is open");
        let name = editor.at(&Editor::name()).and_then(|field| field.line());
        name.expect("a line").clone().update(cx, |state, cx| {
            state.replace_text_in_range(None, text, window, cx);
        });
    }

    /// The title of the entry a copy of which is in the form.
    pub(in crate::ui::windows::main) fn copies(&self) -> Option<String> {
        let form = self.editor.as_ref().filter(|form| form.entry.is_none())?;
        let title = form.session.text(EntryField::Title).to_string();
        title.strip_suffix(" - Copy").map(str::to_string)
    }

    /// The password in the form, if one is open.
    pub(in crate::ui::windows::main) fn password_in_the_form(&self) -> Option<String> {
        let editor = self.editor.as_ref()?;
        let password = FormField::Entry(EntryField::Password);
        Some(editor.session.text(password).to_string())
    }
}

/// The app with a vault whose file is in a folder of its own, so that a save
/// gets there.
pub(in crate::ui::windows::main) struct Saved {
    pub(in crate::ui::windows::main) app: App,
    folder: tempfile::TempDir,
}

impl Saved {
    pub(in crate::ui::windows::main) fn open(
        cx: &mut TestAppContext,
        mut document: VaultDocument,
    ) -> Self {
        document.note_in_file(document.generation());
        let folder = tempfile::tempdir().expect("a folder");
        let app = open_locked(cx);
        let there = folder.path().join("Home.kdbx");
        app.state.update(cx, |state, cx| {
            state.open_for_test(there, document);
            cx.notify();
        });
        cx.run_until_parked();
        Self { app, folder }
    }

    fn there(&self) -> PathBuf {
        self.folder.path().join("Home.kdbx")
    }

    /// Without its folder the file cannot be written, until that is back.
    pub(in crate::ui::windows::main) fn disk_works(&self, works: bool) {
        let (here, away) = (
            self.folder.path(),
            self.folder.path().with_extension("away"),
        );
        let (from, to) = if works {
            (&*away, here)
        } else {
            (here, &*away)
        };
        std::fs::rename(from, to).expect("the folder");
    }

    /// The vault as the file has it.
    fn in_file(&self) -> VaultDocument {
        KeePassRepository::open_with_password(self.there(), "pw").expect("it opens")
    }

    /// The titles in the file, in the order of the alphabet.
    fn titles(&self) -> Vec<String> {
        let file = self.in_file();
        let entries = file.database().iter_all_entries();
        let mut titles: Vec<_> = entries
            .filter_map(|entry| entry.get_title().map(str::to_string))
            .collect();
        titles.sort();
        titles
    }
}

impl App {
    fn form<R>(&self, cx: &mut TestAppContext, look: impl FnOnce(&Editor) -> R) -> R {
        self.view.read_with(cx, |view, _| {
            look(view.editor.as_ref().expect("the editor is open"))
        })
    }

    /// The folder an entry nobody has saved yet goes into.
    pub(in crate::ui::windows::main) fn folder_of_the_new_entry(
        &self,
        cx: &mut TestAppContext,
    ) -> Option<String> {
        self.view.read_with(cx, |view, _| {
            let form = view.editor.as_ref().filter(|form| form.entry.is_none());
            form.map(|form| form.session.folder().to_string())
        })
    }

    /// The field of the entry the cursor is in, by its key in the vault.
    pub(in crate::ui::windows::main) fn field_with_the_cursor(
        &self,
        cx: &mut TestAppContext,
    ) -> Option<EntryField> {
        let field = self.view.read_with(cx, |view, _| {
            let editor = view.editor.as_ref()?;
            match editor.cursor.as_ref()? {
                Key::Field(FormField::Entry(field)) => Some(field.clone()),
                _ => None,
            }
        })?;
        assert!(self.cursor_is_in(cx, field.clone()), "and the focus");
        Some(field)
    }

    /// Whether the form shows its places to choose from.
    pub(in crate::ui::windows::main) fn chooses_a_place(&self, cx: &mut TestAppContext) -> bool {
        self.view.read_with(cx, |view, _| {
            let editor = view.editor.as_ref();
            editor.is_some_and(|editor| matches!(editor.open, Some(Open::Places { .. })))
        })
    }

    pub(in crate::ui::windows::main) fn asks_to_save(&self, cx: &mut TestAppContext) -> bool {
        self.view.read_with(cx, |view, _| view.asks_to_save())
    }

    /// Presses `keys` once somebody can have read what the bar asks.
    pub(in crate::ui::windows::main) fn answers(&self, cx: &mut TestAppContext, keys: &str) {
        self.wait(cx, QUESTION_RESTS);
        self.keys(cx, keys);
    }

    /// Somebody wants another vault, and the entry they edit asks first.
    fn wants_another_vault(&self, cx: &mut TestAppContext) {
        self.dispatch(cx, &OpenVaultSwitcher);
    }

    /// Whether they got there.
    fn chooses_a_vault(&self, cx: &mut TestAppContext) -> bool {
        self.overlay(cx) == Overlay::VaultSwitcher
    }

    /// Opens an entry in the editor, by its key.
    fn edit_entry(&self, cx: &mut TestAppContext, title: &str) -> EntryKey {
        // The page may have come up just now, after another one was closed.
        self.wait(cx, QUESTION_RESTS);
        let key = self.pick(cx, title);
        self.keys(cx, "cmd-e");
        assert!(self.is_editing(cx), "the entry is edited");
        assert_eq!(self.overlay(cx), Overlay::None, "the old editor is gone");
        key
    }

    /// Types `text`, letter by letter, as the keyboard sends it.
    pub(in crate::ui::windows::main) fn typed(&self, cx: &mut TestAppContext, text: &str) {
        for letter in text.chars() {
            let key = Keystroke {
                modifiers: Modifiers::default(),
                key: letter.to_lowercase().to_string(),
                key_char: Some(letter.to_string()),
            };
            self.window
                .update(cx, |_, window, cx| window.dispatch_keystroke(key, cx))
                .expect("the window");
            cx.run_until_parked();
        }
    }

    fn go(&self, cx: &mut TestAppContext, key: impl Into<Key>) {
        let key = key.into();
        self.with(cx, |view, window, cx| view.go_to_field(&key, window, cx));
        assert!(self.form(cx, |form| form.cursor.as_ref() == Some(&key)));
    }

    /// What the form has in a field.
    pub(in crate::ui::windows::main) fn value(
        &self,
        cx: &mut TestAppContext,
        field: impl Into<FormField>,
    ) -> String {
        let field = field.into();
        self.form(cx, |form| form.session.text(field).to_string())
    }

    /// What stands in the input of a field of the entry.
    pub(in crate::ui::windows::main) fn stands_in(
        &self,
        cx: &mut TestAppContext,
        field: EntryField,
    ) -> String {
        self.input(cx, field)
    }

    /// What stands in the input of a field.
    fn input(&self, cx: &mut TestAppContext, key: impl Into<Key>) -> String {
        let key = key.into();
        self.view.read_with(cx, |view, cx| {
            let editor = view.editor.as_ref().expect("the editor is open");
            match &editor.at(&key).expect("the field").body {
                boxes::Body::Line(state) => state.read(cx).value().to_string(),
                boxes::Body::Area(state) => state.read(cx).value().to_string(),
                boxes::Body::Pick(_) => String::new(),
            }
        })
    }

    /// Whether dots are over the input of a field.
    fn is_masked(&self, cx: &mut TestAppContext, key: impl Into<Key>) -> bool {
        let key = key.into();
        self.view.read_with(cx, |view, cx| {
            let editor = view.editor.as_ref().expect("the editor is open");
            let field = editor.at(&key).expect("the field");
            let state = field.line().expect("a line");
            state.read(cx).presentation().is_masked()
        })
    }

    fn cursor_is_in(&self, cx: &mut TestAppContext, key: impl Into<Key>) -> bool {
        let key = key.into();
        let focus = self.view.read_with(cx, |view, cx| {
            let editor = view.editor.as_ref().expect("the editor is open");
            editor.at(&key).map(|field| field.focus_handle(cx))
        });
        let Some(focus) = focus else {
            return false;
        };
        self.window
            .update(cx, |_, window, _| focus.is_focused(window))
            .expect("the window")
    }

    /// Whether the handle `find` picks has the focus.
    fn is_focused(
        &self,
        cx: &mut TestAppContext,
        find: impl FnOnce(&MainView) -> gpui::FocusHandle,
    ) -> bool {
        let focus = self.view.read_with(cx, |view, _| find(view));
        self.window
            .update(cx, |_, window, _| focus.is_focused(window))
            .expect("the window")
    }

    fn focus_of(
        &self,
        cx: &mut TestAppContext,
        find: impl FnOnce(&Handles) -> &FocusHandle,
    ) -> bool {
        self.is_focused(cx, |view| {
            let editor = view.editor.as_ref().expect("the editor is open");
            find(&editor.focus).clone()
        })
    }

    fn list_has_focus(&self, cx: &mut TestAppContext) -> bool {
        self.is_focused(cx, |view| view.list_focus.clone())
    }

    /// The titles of the entries that are not in the trash, in the order of
    /// the alphabet.
    fn titles(&self, cx: &mut TestAppContext) -> Vec<String> {
        self.state.read_with(cx, |state, _| {
            let vault = state.open_vault().expect("an open vault");
            let live = vault.snapshot().live_entries();
            let mut titles: Vec<_> = live.iter().map(|entry| entry.title.clone()).collect();
            titles.sort();
            titles
        })
    }

    fn says(&self, cx: &mut TestAppContext) -> Option<SharedString> {
        self.view.read_with(cx, |view, _| view.news.clone())
    }
}

/// An own field keeps its number whatever happens to the others.
#[test]
fn own_fields_keep_their_numbers() {
    let mut numbers = 0;
    let row = |row: usize, name: &str| (row, name.to_string());
    let of = |own: &[Own]| own.iter().map(|own| own.number).collect::<Vec<_>>();
    let own = follow(Vec::new(), &[row(0, "a"), row(2, "b")], &mut numbers);
    assert_eq!(of(&own), [1, 2]);
    // One above them is gone.
    let own = follow(own, &[row(0, "a"), row(1, "b")], &mut numbers);
    assert_eq!(of(&own), [1, 2]);
    // The first one is gone, and the other one has another name.
    let own = follow(own, &[row(0, "b")], &mut numbers);
    assert_eq!(of(&own), [2]);
    let own = follow(own, &[row(0, "c"), row(1, "")], &mut numbers);
    assert_eq!(of(&own), [2, 3]);
}
