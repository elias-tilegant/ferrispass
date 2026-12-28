//! The editor of an entry, which stands in the place of its page.
//!
//! What is in the form, what counts as a change, what may be saved and every
//! sentence about it is the model's, `app::editor`. Here is what a window
//! adds: the inputs, the lists over them, the focus and the ways out.
//!
//! The rules it keeps:
//!
//! 1. Only what a person types goes from an input into the form. What an
//!    input shows is never read back by itself, so a value that is only
//!    looked at stays as it is, down to its last blank.
//! 2. A secret is in an input only while somebody is in that field, and in a
//!    text on the page only while its eye is open. Neither lasts longer than
//!    the window is in front with nothing over it.
//! 3. The fields stay where they are while somebody types. The form is laid
//!    out anew when they are done with a field, or after a press. Only what
//!    happens to the entry from outside takes a line of its own at once.
//! 4. A value is judged when the cursor leaves its field.
//! 5. Whoever would lose something is asked before the editor closes, and
//!    then gets where they wanted to go ([`MainView::leave_then`]). A lock asks
//!    nobody and loses nothing: what is in the editor comes back after the
//!    unlock (`away.rs`).

mod answer;
mod away;
mod boxes;
mod copy;
mod dates;
mod draw;
mod fields;
mod leave;
mod lists;
mod save;

use std::cell::Cell;
use std::time::Instant;

use gpui::{
    AppContext as _, Context, Entity, FocusHandle, Focusable as _, ScrollHandle, SharedString,
    Subscription, Task, Window,
};
use gpui_component::input::InputState;
use zeroize::Zeroizing;

use super::MainView;
use super::on_screen::Drawn;
use crate::app::editor::{EditKind, EditSession, FormField, Slot};
use crate::app::read::SnapshotId;
use crate::app::services::settings::SettingsStore;
use crate::app::{AppState, EditorState, NeedsAKey};
use crate::domain::FaviconImage;
use crate::i18n::{current_language, fmt::written_date};
use crate::keepass::password_rule::PasswordRule;
use crate::keepass::{Deleted, EntryField, FieldQuestion, SaveTrouble};
use crate::platform::key_repeat;
use crate::tr;
use crate::ui::ds::components::main_window::HangRoom;
use crate::ui::vm::main::{EntryKey, field_name};
pub(super) use answer::Answer;
use answer::Asked;
use boxes::FieldBox;
pub(super) use copy::InForm;
use copy::NumberKey;
use leave::Then;
use lists::Open;
use save::Saving;

/// What can have the cursor. An own field goes by a number that it keeps: its
/// row changes when another one is removed, and its name when somebody types.
#[derive(Clone, PartialEq, Eq)]
enum Key {
    Field(FormField),
    OwnName(usize),
    OwnValue(usize),
}

impl From<EntryField> for Key {
    fn from(field: EntryField) -> Self {
        Self::Field(field.into())
    }
}

/// A field as it stands on the page.
struct Shown {
    slot: Slot,
    /// The number of an own field.
    number: Option<usize>,
}

/// An own field: its number, and what it was found by the last time.
struct Own {
    number: usize,
    row: usize,
    name: String,
}

/// Where somebody wants to begin in the form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Begin {
    /// At the end of the name.
    Name,
    /// In this field: it is missing or wrong, or to be another one. A day that
    /// is over is selected, to type the next one over it.
    In(EntryField),
    /// In the list of the places.
    Places,
}

/// The form and everything around it.
pub(super) struct Editor {
    /// Which editor of this view it is, for what comes back later.
    number: usize,
    session: EditSession,
    /// The entry, once it is in the vault.
    entry: Option<EntryKey>,
    state: EditorState,
    /// What the vault had for the last save of this editor.
    saving: Option<Saving>,

    /// The fields as they were laid out last.
    lines: Vec<Vec<Shown>>,
    boxes: Vec<FieldBox>,
    own: Vec<Own>,
    /// How many boxes and own fields there have been.
    numbers: usize,
    /// What each field was called when it was last on the page, for one that
    /// was removed.
    labels: Vec<(FormField, SharedString)>,

    /// The icon the vault has for the entry.
    icon: Option<FaviconImage>,

    /// The field somebody is in, and the last one somebody was in.
    cursor: Option<Key>,
    last: Option<Key>,
    /// The field to scroll to once it is drawn.
    bring: Cell<Option<usize>>,
    /// The fields the cursor has left with something wrong in them.
    judged: Vec<Key>,
    /// The secret whose eye is open, and the other version whose is.
    shown: Option<Key>,
    other_shown: Option<EntryField>,
    /// The list of the rule is open and has made the password that is there.
    /// It shows until the list closes, or somebody closes the eye.
    made_in_the_list: bool,
    /// Another window or a dialog is in front.
    covered: bool,
    /// A date nobody can read. The form still has the one before it.
    odd_date: Option<Zeroizing<String>>,
    /// The hidden secret somebody has begun to replace, as it was.
    replaced: Option<(Key, Zeroizing<String>)>,

    /// The password before the die was thrown, for ⌘Z.
    before_roll: Option<Zeroizing<String>>,
    /// Nothing was typed since the last roll.
    rolled_last: bool,
    rule: PasswordRule,
    /// The passwords that were copied from here before the file had them, each as a
    /// number that says nothing about it (`copy.rs`).
    copied_unsaved: Vec<u64>,
    number_key: NumberKey,

    open: Option<Open>,
    /// The key that is down has closed a list. Its repeats are for nothing
    /// that has the keyboard now.
    key_is_spent: bool,
    /// Where somebody wants to go, while they are asked whether to save.
    asks: Option<Then>,
    /// The question is about what was typed since the last save, which the
    /// vault has and the file does not.
    asks_about_the_rest: bool,
    /// Where they go once the save that runs is in the file. They have been
    /// asked and have answered.
    then: Option<Then>,
    questions: Vec<FieldQuestion>,
    /// The entry was deleted while it was edited.
    deleted: Option<Deleted>,
    times_asked: usize,
    /// The reason somebody was told that their save failed for, until they
    /// save again.
    told: Option<SaveTrouble>,
    /// The file is gone, and the sheet about the failed save can make it again.
    can_make_the_file_again: bool,
    /// What the bar of the last frame was about (`answer.rs`).
    bar_shown: Drawn<Asked>,
    /// Why nothing was saved, for what the model calls an error.
    refused: Option<SharedString>,
    /// Something was changed since the last save.
    touched: bool,

    room: HangRoom,
    scroll: ScrollHandle,
    folder_search: Entity<InputState>,
    /// The folders in the list that is open, by their ids, and when a sync
    /// put other ones into it.
    places: Vec<String>,
    places_moved: Option<Instant>,
    /// When lines moved last: one over them went or came back, or a file came
    /// in between.
    lines_moved: Option<Instant>,
    focus: Handles,
    /// Whether the page was narrow when the inputs got their gray words.
    narrow: Option<bool>,
    /// What the vault says about the choices: the lines of its systems, and
    /// whether somebody works with servers and systems here.
    system_lines: Vec<SharedString>,
    works: bool,
    /// The key that seals what is in here at a lock.
    _needs_a_key: Option<NeedsAKey>,
    /// Whom the change reaches, in a vault that others get to for certain. It
    /// was so when the editor opened: nothing comes in between while somebody
    /// writes.
    reaches: Option<SharedString>,
    _hides: Option<Task<()>>,
    _searches: Subscription,
}

/// The focus of everything in the editor that opens a list or is one. The
/// fields have their own.
struct Handles {
    kinds: FocusHandle,
    kind_list: FocusHandle,
    place: FocusHandle,
    place_list: FocusHandle,
    die: FocusHandle,
    rule: FocusHandle,
    rule_list: FocusHandle,
    pick_list: FocusHandle,
    keep: FocusHandle,
    close: FocusHandle,
    save: FocusHandle,
}

impl Handles {
    fn new(cx: &mut Context<MainView>) -> Self {
        let focus = || cx.focus_handle();
        Self {
            kinds: focus(),
            kind_list: focus(),
            place: focus(),
            place_list: focus(),
            die: focus(),
            rule: focus(),
            rule_list: focus(),
            pick_list: focus(),
            keep: focus(),
            close: focus(),
            save: focus(),
        }
    }
}

impl Editor {
    fn new(
        number: usize,
        session: EditSession,
        rule: PasswordRule,
        window: &mut Window,
        cx: &mut Context<MainView>,
    ) -> Self {
        let folder_search = cx.new(|cx| InputState::new(window, cx));
        let searches = cx.subscribe_in(&folder_search, window, |main, _, event, window, cx| {
            main.folder_was_typed(event, window, cx);
        });
        Self {
            number,
            session,
            entry: None,
            state: EditorState::InFile,
            saving: None,
            lines: Vec::new(),
            boxes: Vec::new(),
            own: Vec::new(),
            numbers: 0,
            labels: Vec::new(),
            icon: None,
            cursor: None,
            last: None,
            bring: Cell::new(None),
            judged: Vec::new(),
            shown: None,
            other_shown: None,
            made_in_the_list: false,
            covered: false,
            odd_date: None,
            replaced: None,
            before_roll: None,
            rolled_last: false,
            rule,
            copied_unsaved: Vec::new(),
            number_key: NumberKey::new(),
            open: None,
            key_is_spent: false,
            asks: None,
            asks_about_the_rest: false,
            then: None,
            questions: Vec::new(),
            deleted: None,
            times_asked: 0,
            told: None,
            can_make_the_file_again: false,
            bar_shown: Drawn::default(),
            refused: None,
            touched: false,
            room: HangRoom::default(),
            scroll: ScrollHandle::new(),
            folder_search,
            places: Vec::new(),
            places_moved: None,
            lines_moved: None,
            focus: Handles::new(cx),
            narrow: None,
            system_lines: Vec::new(),
            works: false,
            _needs_a_key: None,
            reaches: None,
            _hides: None,
            _searches: searches,
        }
    }

    /// Lays the fields out as the form has them now. The numbers of the own
    /// fields go along with them.
    fn lay_out(&mut self, vault: Option<SnapshotId>) {
        self.entry = vault
            .zip(self.session.entry_id())
            .map(|(vault, id)| EntryKey::new(vault.session(), id));
        if self.has_month() {
            self.odd_date = None;
        }
        let lines = self.session.lines();
        let own = lines.iter().flatten();
        let own: Vec<_> = own
            .filter_map(|slot| Some((slot.own?, slot.label.clone())))
            .collect();
        let shown = self.shown_own_field();
        self.own = follow(std::mem::take(&mut self.own), &own, &mut self.numbers);
        // The number may stand for another field by now, and nobody has opened
        // the eye of that one.
        if shown != self.shown_own_field() {
            self.shown = None;
        }
        let number = |slot: &Slot| {
            let own = self.own.iter().find(|own| Some(own.row) == slot.own)?;
            Some(own.number)
        };
        self.lines = lines
            .into_iter()
            .map(|line| {
                line.into_iter()
                    .map(|slot| Shown {
                        number: number(&slot),
                        slot,
                    })
                    .collect()
            })
            .collect();
        for shown in self.lines.iter().flatten() {
            let label = match shown.number {
                Some(_) => field_name(&shown.slot.label),
                None => shown.slot.label.clone().into(),
            };
            let known = self
                .labels
                .iter_mut()
                .find(|(field, _)| *field == shown.slot.field);
            match known {
                Some((_, known)) => *known = label,
                None => self.labels.push((shown.slot.field.clone(), label)),
            }
        }
    }

    fn name() -> Key {
        EntryField::Title.into()
    }

    /// What tells the own field whose eye is open from the others: its name.
    /// Where others are called the same, it is that one for sure only while
    /// all of them are in the rows they were in.
    fn shown_own_field(&self) -> Option<(String, Vec<usize>)> {
        let Some(Key::OwnValue(number)) = &self.shown else {
            return None;
        };
        let own = self.own.iter().find(|own| own.number == *number)?;
        let namesakes = self.own.iter().filter(|other| other.name == own.name);
        let mut rows: Vec<_> = namesakes.map(|own| own.row).collect();
        if rows.len() == 1 {
            rows.clear();
        }
        Some((own.name.clone(), rows))
    }

    /// Whether the day the entry expires is written as a month, as it stands
    /// on a card. The model reads that one itself.
    fn has_month(&self) -> bool {
        self.session.kind() == EditKind::Card
    }

    /// The row of an own field.
    fn row(&self, number: usize) -> Option<usize> {
        let own = self.own.iter().find(|own| own.number == number)?;
        Some(own.row)
    }

    /// What a field holds, as its input shows it.
    fn text(&self, key: &Key) -> Zeroizing<String> {
        let extra = |number| {
            let row = self.row(number)?;
            self.session.fields().custom_fields.get(row)
        };
        match key {
            Key::Field(FormField::Entry(EntryField::Expires)) if !self.has_month() => {
                match &self.odd_date {
                    Some(typed) => typed.clone(),
                    None => {
                        let day = self.session.valid_until();
                        let day = day.map(|day| written_date(day, current_language()));
                        Zeroizing::new(day.unwrap_or_default())
                    }
                }
            }
            Key::Field(field) => self.session.text(field.clone()),
            Key::OwnName(number) => {
                let name = extra(*number).map(|extra| extra.key.clone());
                Zeroizing::new(name.unwrap_or_default())
            }
            Key::OwnValue(number) => {
                let value = extra(*number).map(|extra| extra.value.clone());
                Zeroizing::new(value.unwrap_or_default())
            }
        }
    }

    /// Everything that differs from the file. A date nobody can read is in no
    /// form yet, and still something somebody typed.
    fn changes(&self) -> Vec<FormField> {
        let mut changes = self.session.changes();
        let date = FormField::from(EntryField::Expires);
        if self.odd_date.is_some() && !changes.contains(&date) {
            changes.push(date);
        }
        changes
    }

    /// How many changes the bar speaks of. An own field without a name of its
    /// own is one: it is asked about on leaving, and the bar would not have
    /// said a word of it.
    fn how_many_changes(&self) -> usize {
        self.changes().len() + self.session.left_out()
    }

    /// Every change that somebody makes comes by here. Who goes on editing
    /// does not leave, so the question on leaving is over.
    fn is_changed_by_hand(&mut self) {
        self.touched = true;
        self.refused = None;
        self.stays();
    }

    /// Somebody has given up what they typed, and the form shows what was
    /// saved. All that is only about what they typed goes with it. Every field
    /// has its name here, so that a new one does not compile until somebody
    /// says which kind it is.
    fn forget_what_was_typed(&mut self) {
        let Self {
            touched,
            odd_date,
            judged,
            refused,
            questions,
            deleted,
            replaced,
            before_roll,
            rolled_last,
            // An eye was opened for the text that is gone.
            shown,
            other_shown,
            made_in_the_list,
            _hides,
            // One that was copied can be what was saved, and the file may never get it.
            copied_unsaved: _,
            number_key: _,
            // What was saved, and where that is.
            number: _,
            session: _,
            entry: _,
            state: _,
            saving: _,
            told: _,
            can_make_the_file_again: _,
            // Where somebody wants to go.
            asks: _,
            asks_about_the_rest: _,
            then: _,
            times_asked: _,
            // What is on the page is laid out anew from what the form has.
            lines: _,
            boxes: _,
            own: _,
            numbers: _,
            labels: _,
            // Whom a change reaches is about the vault.
            reaches: _,
            icon: _,
            cursor: _,
            last: _,
            bring: _,
            covered: _,
            rule: _,
            open: _,
            key_is_spent: _,
            bar_shown: _,
            room: _,
            scroll: _,
            folder_search: _,
            places: _,
            places_moved: _,
            lines_moved: _,
            focus: _,
            narrow: _,
            system_lines: _,
            works: _,
            _needs_a_key: _,
            _searches: _,
        } = self;
        *touched = false;
        *odd_date = None;
        judged.clear();
        *refused = None;
        questions.clear();
        *deleted = None;
        *replaced = None;
        *before_roll = None;
        *rolled_last = false;
        *shown = None;
        *other_shown = None;
        *made_in_the_list = false;
        *_hides = None;
    }

    /// Whoever wanted to go elsewhere does not any more.
    fn stays(&mut self) {
        self.asks = None;
        self.then = None;
    }

    /// Whether closing the editor now would lose something. What was saved
    /// and is not in the file yet stays in the vault, and a new entry has a
    /// name from the search that nobody typed in here.
    fn would_lose(&self, state: &AppState) -> bool {
        self.may_lose() && (self.has_loose_ends() || !self.is_in_the_vault(state))
    }

    /// The same for who cannot look into the vault. It is also true when
    /// somebody has typed something and deleted it again since the last save.
    fn may_lose(&self) -> bool {
        self.touched && (self.session.is_unsaved() || self.has_more())
    }

    /// Whether the form has something that no save has taken along.
    fn has_more(&self) -> bool {
        !self.changes().is_empty() || self.has_loose_ends()
    }

    /// Whether somebody typed something that is no change for the model yet: a
    /// date nobody can read, or an own field without a name of its own.
    fn has_loose_ends(&self) -> bool {
        self.odd_date.is_some() || self.session.left_out() > 0
    }

    /// Whether the vault has what is in the form, and only the file does not.
    fn is_in_the_vault(&self, state: &AppState) -> bool {
        self.session.is_unsaved() && state.vault_has_all_of(&self.session)
    }

    /// Whether a save is on its way to the file.
    fn is_on_its_way(&self) -> bool {
        self.state == EditorState::OnItsWay
    }
}

/// The own fields at `rows`, each with its row and its name, with the numbers
/// they had. The name tells most of them. One that got another name is the
/// one that is left over.
fn follow(mut known: Vec<Own>, rows: &[(usize, String)], numbers: &mut usize) -> Vec<Own> {
    let mut found: Vec<Option<usize>> = vec![None; rows.len()];
    type Test = fn(&Own, &(usize, String)) -> bool;
    let tests: [Test; 3] = [
        |own, (row, name)| own.row == *row && own.name == *name,
        |own, (_, name)| own.name == *name,
        |_, _| true,
    ];
    for is_it in tests {
        for (found, row) in found.iter_mut().zip(rows) {
            if found.is_none()
                && let Some(at) = known.iter().position(|own| is_it(own, row))
            {
                *found = Some(known.remove(at).number);
            }
        }
    }
    rows.iter()
        .zip(found)
        .map(|((row, name), number)| Own {
            number: number.unwrap_or_else(|| {
                *numbers += 1;
                *numbers
            }),
            row: *row,
            name: name.clone(),
        })
        .collect()
}

impl MainView {
    /// The entry that is edited, once it is in the vault.
    pub(super) fn edited(&self) -> Option<EntryKey> {
        self.editor.as_ref()?.entry.clone()
    }

    pub(crate) fn is_editing(&self) -> bool {
        self.editor.is_some()
    }

    /// Whether the cursor is in a field of the form.
    pub(super) fn is_typing(&self) -> bool {
        let editor = self.editor.as_ref();
        editor.is_some_and(|editor| editor.cursor.is_some())
    }

    /// Opens the entry that is shown in the editor, where `begin` says. In a
    /// form that is open already only the list of the places opens.
    pub(super) fn edit_shown(&mut self, begin: Begin, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_editing() {
            if matches!(begin, Begin::Places) {
                self.open_places(window, cx);
            }
            return;
        }
        let Some(key) = self.live_or_say(window, cx) else {
            return;
        };
        if !self.decides_first(&key, &begin, window, cx) {
            self.edit_entry(key, begin, window, cx);
        }
    }

    /// Opens the entry in the editor, which is on the page or is about to be.
    pub(super) fn edit_entry(
        &mut self,
        key: EntryKey,
        begin: Begin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = self.state.read(cx);
        let Some(session) = state.open_editor(key.as_str()) else {
            // One that a sync has just taken away goes from the page as well.
            let vault = state.open_vault();
            if vault.is_some_and(|vault| vault.snapshot().find_entry(key.as_str()).is_some()) {
                self.say(tr!("editor.too_much"), cx);
            }
            return;
        };
        // The page is about this entry from now on, also when the list goes on
        // to another one by itself.
        self.vm.pick(&key);
        self.begin(session, window, cx);
        match begin {
            Begin::Name => {}
            Begin::In(EntryField::Expires) => self.ask_for_a_new_date(window, cx),
            Begin::In(field) => {
                let key = self
                    .editor
                    .as_ref()
                    .and_then(|editor| editor.key_of(&field.into()));
                if let Some(key) = key {
                    self.go_to_field(&key, window, cx);
                }
            }
            Begin::Places => self.open_places(window, cx),
        }
    }

    /// Opens a copy of the entry that is shown in the editor, as a new entry
    /// that the vault does not have before somebody saves it. Its name is
    /// selected, to type another one over it.
    pub(super) fn duplicate_shown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.live_or_say(window, cx) else {
            return;
        };
        let state = self.state.read(cx);
        let session = match state.open_copy(key.as_str()) {
            Ok(session) => session,
            Err(error) => {
                self.failed(&error, cx);
                return;
            }
        };
        let vault = state.open_vault();
        let entry = vault.and_then(|vault| vault.snapshot().find_entry(key.as_str()));
        let icon = entry.and_then(|entry| entry.favicon.image.clone());
        // Whoever cancels sees this entry again, also when the list goes on to
        // another one by itself.
        self.vm.pick(&key);
        self.begin(session, window, cx);
        if let Some(editor) = &mut self.editor {
            editor.icon = icon;
        }
        self.go_over_the_text_in(&Editor::name(), window, cx);
    }

    /// A new entry, once the one that is edited is closed. It begins with what
    /// was searched for as its name, in the folder that is shown.
    /// `with_a_password` has one made for it at once.
    pub(crate) fn begin_new_entry(
        &mut self,
        with_a_password: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // By the time an answer is there the search may be another one.
        let Some((title, folder)) = self.of_a_new_entry(window, cx) else {
            return;
        };
        let begins = move |main: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            main.edit_new(&title, folder, window, cx);
            if with_a_password && main.is_editing() {
                main.roll(window, cx);
                main.go_to_field(&Editor::name(), window, cx);
            }
        };
        self.leave_then(begins, window, cx);
    }

    /// The same in this folder, from its menu.
    pub(super) fn new_entry_in(
        &mut self,
        folder: &SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let folder = folder.to_string();
        let begins = move |main: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            main.edit_new("", Some(folder), window, cx);
        };
        self.leave_then(begins, window, cx);
    }

    /// Opens an empty form with this name and this place. Without a folder, or
    /// with one that is gone, the place is the vault itself.
    fn edit_new(
        &mut self,
        title: &str,
        folder: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let folder = folder
            .filter(|folder| self.folder_name(folder, cx).is_some())
            .unwrap_or_else(|| self.top_folder(cx));
        let session = self
            .state
            .read(cx)
            .open_new_editor(EditKind::Login, &folder);
        let Some(mut session) = session else {
            return;
        };
        if !title.is_empty() {
            session.set_text(EntryField::Title, title);
        }
        self.begin(session, window, cx);
    }

    /// The id of the vault itself, for an entry without a folder.
    fn top_folder(&self, cx: &gpui::App) -> String {
        let vault = self.state.read(cx).open_vault();
        vault.map_or_else(String::new, |vault| vault.snapshot().root.id.clone())
    }

    fn begin(&mut self, mut session: EditSession, window: &mut Window, cx: &mut Context<Self>) {
        self.close_menu(window, cx);
        // Nothing lies over the window now, but the first start can wait for a
        // file. A form ends that, as everything does that somebody opens.
        self.state.update(cx, |state, cx| state.close_overlay(cx));
        // It would stand where the form is drawn.
        self.leave_news(cx);
        self.hide_secrets(cx);
        self.told = None;
        self.deleting = None;
        self.vm.answer_no();
        self.editors += 1;
        let rule = self.rule_for(session.kind(), cx);
        // An edit of this entry may still wait for its file.
        let state = self.state.read(cx).editor_state(&mut session);
        let mut editor = Editor::new(self.editors, session, rule, window, cx);
        editor.state = state;
        editor.can_make_the_file_again =
            (self.state.read(cx)).the_file_can_be_made_again_for(&editor.session);
        editor.told = editor.trouble();
        editor.learn(self.state.read(cx));
        editor.learn_the_icon(self.state.read(cx));
        // A lock can come at any time, and this takes a moment.
        editor._needs_a_key = (self.state).update(cx, |state, cx| state.readies_a_draft_key(cx));
        editor.reaches = self.whom_a_change_reaches(cx);
        self.editor = Some(editor);
        self.lay_out_form(window, cx);
        self.go_to_field(&Editor::name(), window, cx);
        self.settle(window, cx);
        self.draw_all(cx);
    }

    fn whom_a_change_reaches(&self, cx: &gpui::App) -> Option<SharedString> {
        let state = self.state.read(cx);
        let vault = state.open_vault()?;
        let others = state.others_get_to_it(vault.path());
        others.then(|| tr!("main.edit.applies_to", vault = self.vault_name()))
    }

    /// The rule for the next password of an entry of this kind.
    fn rule_for(&self, kind: EditKind, cx: &mut Context<Self>) -> PasswordRule {
        let settings = SettingsStore::handle(cx);
        settings.read(cx).get().password_rules.get(kind)
    }

    /// The form, for a change with something else than a letter. What stands
    /// in the inputs goes into it first: half a letter is in no form yet, and
    /// would be written over when the form is laid out anew.
    fn form_at_hand(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<&mut Editor> {
        let editor = self.editor.as_mut()?;
        editor.take_all(window, cx);
        Some(editor)
    }

    /// Somebody changed the form with something else than a letter.
    fn form_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.editor {
            editor.is_changed_by_hand();
            editor.pastes_are_past(cx);
        }
        self.lay_out_form(window, cx);
        self.keep_the_keyboard(window, cx);
    }

    /// The question is gone, and "Keep editing" with it. If the keyboard was
    /// there it goes back to the form.
    fn keep_the_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.editor
            && editor.asks.is_none()
            && editor.focus.keep.is_focused(window)
        {
            editor.go_to_the_last(window, cx);
        }
    }

    /// Lays the form out and brings the inputs in line with it.
    fn lay_out_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let narrow = self.shape(window, cx).narrow();
        if let Some(editor) = &mut self.editor {
            editor.lay_out(self.session);
            editor.renew_boxes(window, cx);
            editor.say_in_gray(narrow, window, cx);
        }
        self.draw_page(cx);
    }

    fn draw_page(&self, cx: &mut Context<Self>) {
        self.page_pane.update(cx, |_, cx| cx.notify());
    }

    /// Lets go of the form. Whatever takes its place is drawn with the next
    /// frame.
    fn close_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(mut editor) = self.editor.take() {
            editor.empty(window, cx);
            // Another one can have waited for this one, but what comes next can
            // open an editor as well.
            cx.defer_in(window, Self::bring_back_the_draft);
        }
        self.settle(window, cx);
        self.draw_all(cx);
    }

    /// The state changed while the form is open: a save got to the file or did
    /// not.
    pub(super) fn editor_hears(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.look_at_the_save(window, cx);
        if let Some(editor) = &mut self.editor {
            editor.learn_the_icon(self.state.read(cx));
            // The vault can have got another key.
            (self.state).update(cx, |state, cx| state.keeps_a_draft_key_ready(cx));
        }
        self.places_follow(false, cx);
        self.draw_page(cx);
    }

    /// Something lies over the window, or another app is in front.
    pub(super) fn cover_the_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.is_none() {
            return;
        }
        self.look_at_the_cover(window);
        self.hide_in_the_editor(cx);
        self.close_list(false, window, cx);
    }

    /// Where the entry the page shows is, for the row that is marked in the
    /// list. A new entry has none.
    pub(super) fn marked_row(&self) -> Option<&EntryKey> {
        match &self.editor {
            Some(editor) => editor.entry.as_ref(),
            None => self.vm.selected(),
        }
    }

    /// ⌘Z. A throw of the die comes back at once. What was typed is the
    /// input's to take back, and a secret that was replaced is there again
    /// once nothing of the new one is left. In a search or in the name of a
    /// folder it is about what was typed there.
    pub(super) fn undo_in_the_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let searches = self.editor.as_ref().is_some_and(|editor| {
            let search = editor.folder_search.read(cx).focus_handle(cx);
            search.is_focused(window)
        });
        if searches || self.search_has_focus(window, cx) || self.name_has_focus(window, cx) {
            return false;
        }
        // One that is held goes on through the letters and not through this.
        if !key_repeat::is_a_repeat() && self.undo_roll(window, cx) {
            return true;
        }
        cx.defer_in(window, |main, window, cx| {
            main.undone_in_a_secret(window, cx);
        });
        false
    }

    /// Goes to a field and selects what is in it, to type something else over
    /// it.
    fn go_over_the_text_in(&mut self, key: &Key, window: &mut Window, cx: &mut Context<Self>) {
        self.go_to_field(key, window, cx);
        let field = self.editor.as_ref().and_then(|editor| editor.at(key));
        if let Some(state) = field.and_then(|field| field.line()) {
            state.update(cx, |state, cx| {
                let end = state.value().len();
                state.set_selected_range(0..end, cx);
            });
        }
    }

    /// Puts the cursor into a field, at its end.
    fn go_to_field(&mut self, key: &Key, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.editor {
            editor.go_to(key, window, cx);
        }
    }
}

#[cfg(test)]
pub(super) mod tests;
