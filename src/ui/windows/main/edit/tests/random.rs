//! Anything a person can do in the form and in the window around it, in any
//! order. Whatever they do, nothing they typed is gone without an answer of
//! theirs, and no secret is where somebody could see it.

use std::collections::BTreeMap;
use std::time::Duration;

use ::keepass::db::fields;
use gpui::EntityInputHandler as _;

use super::*;
use crate::app::EditorState;
use crate::app::actions::{GeneratePassword, MoveEntryToGroup, OpenWhatsNew};
use crate::app::editor::Addition;
use crate::app::kinds::{KEY_CVV, KEY_HOLDER, KEY_NUMBER, KEY_PIN, KEY_SSID, ServerProgram};
use crate::keepass::{EntryDraft, append_version};
use crate::news::{About, RUNS as VERSION_THAT_RUNS};
use crate::ui::ds::components::main_window::KindPick;
use crate::ui::vm::main::{EntryKey, Place, SidebarItem};
use crate::ui::windows::main::tests::change_entry;
use crate::update::{UpdateStatus, fake};

const RUNS: u64 = 9;
const STEPS: usize = 60;

/// Always the same numbers for the same run.
pub(super) struct Dice(pub u64);

impl Dice {
    pub fn below(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((mixed ^ (mixed >> 31)) % limit as u64) as usize
    }

    pub fn of<T: Clone>(&mut self, all: &[T]) -> T {
        all[self.below(all.len())].clone()
    }
}

/// What the test compares of an entry.
type Look = Vec<String>;

const FIELDS: [EntryField; 5] = [
    EntryField::Title,
    EntryField::Username,
    EntryField::Password,
    EntryField::Url,
    EntryField::Notes,
];

/// What a card and a network have on top.
const OWN_LINES: [&str; 5] = [KEY_NUMBER, KEY_CVV, KEY_PIN, KEY_HOLDER, KEY_SSID];

/// What a step may do to the vault.
#[derive(Clone, PartialEq)]
enum May {
    Nothing,
    Save,
    /// The answer to the question on leaving, which is about the form alone.
    Discard,
    /// "Discard" in the bar that says that the save failed.
    GiveUp,
    /// Another copy of the vault brought other notes for this entry.
    Sync(String),
    /// The button on the page of an earlier version of this entry.
    BringBack(String),
}

/// What was saved of an entry and is not in the file.
struct Saved {
    look: Look,
    /// A sync was put over it, and the form with this number had it on show,
    /// if there was one. For any other form it is an earlier version that
    /// nobody has asked to clear away.
    covered: Option<Option<usize>>,
    /// Something typed went with that. If somebody had only taken something
    /// away, the version has nothing that is not elsewhere too.
    typed: bool,
}

struct Run {
    app: App,
    dice: Dice,
    /// The vault as its file has it, and the earlier versions there. What a
    /// sync has brought counts as if it was in the file.
    in_file: BTreeMap<String, Look>,
    versions_in_file: BTreeMap<String, Vec<Look>>,
    saved: BTreeMap<String, Saved>,
    /// What stays an earlier version for good, although no file had it: a form
    /// that had never shown it went on with the entry.
    left_behind: BTreeMap<String, Vec<Look>>,
    done: Vec<String>,
    dialog: bool,
    /// The form as it was opened, and whether a sync came since.
    opened: Look,
    synced: bool,
    /// Whether the file can be written.
    works: bool,
    /// Whether the form has something that was typed while a save was on its
    /// way, and that nobody has given up.
    typed_since: bool,
}

/// The places of the website and of the notes in [`Look`].
const WEBSITE: usize = 3;
const NOTES: usize = 4;

/// Whether the vault has at this place what the form shows there. A server
/// goes into the vault with the program that opens it.
fn has_it(vault: &Look, form: &Look, at: usize) -> bool {
    let is_server = |program: &ServerProgram| {
        let program = program.name().to_lowercase();
        vault[at] == format!("{program}://{}", form[at])
    };
    vault[at] == form[at] || at == WEBSITE && ServerProgram::ALL.iter().any(is_server)
}

/// The ids by what the entries say. By themselves they are in another order
/// each time, and a run could not be repeated.
fn in_order(entries: &BTreeMap<String, Look>) -> Vec<String> {
    let mut entries: Vec<_> = entries.iter().collect();
    entries.sort_by_key(|(_, look)| *look);
    entries.into_iter().map(|(id, _)| id.clone()).collect()
}

impl Run {
    /// Every entry of the open vault that is not in the trash.
    fn stored(&self, cx: &mut TestAppContext) -> BTreeMap<String, Look> {
        let entries = self.with_versions(cx).into_iter();
        entries.map(|(id, (look, _))| (id, look)).collect()
    }

    fn versions(&self, cx: &mut TestAppContext) -> BTreeMap<String, Vec<Look>> {
        let entries = self.with_versions(cx).into_iter();
        entries.map(|(id, (_, versions))| (id, versions)).collect()
    }

    /// Each with its earlier versions, the oldest first.
    fn with_versions(&self, cx: &mut TestAppContext) -> BTreeMap<String, (Look, Vec<Look>)> {
        self.app.state.update(cx, |state, _| {
            let vault = state.open_vault().expect("an open vault");
            let live = vault.snapshot().live_entries();
            let ids: Vec<_> = live.iter().map(|entry| entry.id.clone()).collect();
            let database = state.document_for_test().database();
            let look = |entry: &::keepass::db::Entry| -> Look {
                let of_all = [
                    fields::TITLE,
                    fields::USERNAME,
                    fields::PASSWORD,
                    fields::URL,
                    fields::NOTES,
                ];
                let text = |key: &str| entry.get(key).unwrap_or_default().to_string();
                of_all.into_iter().chain(OWN_LINES).map(text).collect()
            };
            let entries = database.iter_all_entries();
            let live = entries.filter(|entry| ids.contains(&entry.id().to_string()));
            live.map(|entry| {
                let versions = entry.history.iter().flat_map(|it| it.get_entries());
                let versions = versions.map(look).collect();
                (entry.id().to_string(), (look(&entry), versions))
            })
            .collect()
        })
    }

    fn generation(&self, cx: &mut TestAppContext) -> u64 {
        let state = &self.app.state;
        state.update(cx, |state, _| state.document_for_test().generation())
    }

    /// The form with this number has saved the entry or given it up. It clears
    /// nothing away that it never showed.
    fn goes_on(&mut self, id: &str, form: Option<usize>, versions: [&Vec<Look>; 2]) {
        let Some(saved) = self.saved.remove(id) else {
            return;
        };
        if saved.covered.is_none_or(|shown| shown == form) {
            return;
        }
        let [before, after] = versions;
        let has_it = |versions: &Vec<Look>| versions.contains(&saved.look);
        let is_left = !saved.typed || !has_it(before) || has_it(after);
        assert!(is_left, "nobody has shown it: {:?}", self.done);
        let left = self.left_behind.entry(id.to_string());
        left.or_default().push(saved.look);
    }

    /// Whether these are the versions of the file, and what has to stay.
    fn has_no_others(&self, id: &str, versions: &[Look]) -> bool {
        let mut there = self.versions_in_file[id].iter().peekable();
        let left = self.left_behind.get(id);
        let mut others = versions.iter().filter(|look| {
            let is_next = there.peek() == Some(look);
            if is_next {
                there.next();
            }
            !is_next
        });
        let all_left = others.all(|look| left.is_some_and(|left| left.contains(look)));
        drop(others);
        all_left && there.next().is_none()
    }

    fn shows_news(&self, cx: &mut TestAppContext) -> bool {
        self.app
            .view
            .read_with(cx, |view, _| view.whats_new.is_some())
    }

    fn form_look(&self, cx: &mut TestAppContext) -> Look {
        self.app.form(cx, |form| {
            let text = |field: &EntryField| {
                let text = form.session.text(field.clone()).to_string();
                // A name in gray is the one it gets.
                let proposed = form.session.proposed(&field.clone().into());
                proposed.filter(|_| text.is_empty()).unwrap_or(text)
            };
            let own = OWN_LINES.map(|key| EntryField::Extra(key.to_string()));
            FIELDS.iter().chain(&own).map(text).collect()
        })
    }

    /// What the changes in the form are counted against.
    fn look_against(&self, cx: &mut TestAppContext) -> Look {
        self.app.form(cx, |form| {
            let own = OWN_LINES.map(|key| EntryField::Extra(key.to_string()));
            let fields = FIELDS.iter().chain(&own);
            let against = form.session.fields_in_file();
            let text = |field| against.value(field).map(|value| value.text.to_string());
            (fields.map(|field| text(field).unwrap_or_default())).collect()
        })
    }

    /// The places in [`Look`] with half a letter that the form has not got
    /// yet. `None` stands for a field no look has.
    fn half_typed(&self, cx: &mut TestAppContext) -> Vec<Option<usize>> {
        self.app.view.read_with(cx, |view, cx| {
            let boxes = view.editor.iter().flat_map(|editor| &editor.boxes);
            boxes
                .filter(|field| field.is_typed_in(cx))
                .map(|field| {
                    FIELDS
                        .iter()
                        .position(|it| Key::from(it.clone()) == field.key)
                })
                .collect()
        })
    }

    /// Which form is open.
    fn form(&self, cx: &mut TestAppContext) -> Option<usize> {
        self.app
            .view
            .read_with(cx, |view, _| view.editor.as_ref().map(|form| form.number))
    }

    /// The folder the vault has an entry in.
    fn folder_of(&self, id: &str, cx: &mut TestAppContext) -> Option<String> {
        self.app.state.update(cx, |state, _| {
            let opened = state.document_for_test().open_entry(id)?;
            Some(opened.group_id().to_string())
        })
    }

    fn would_lose(&self, cx: &mut TestAppContext) -> bool {
        self.app
            .view
            .read_with(cx, |view, cx| view.has_unsaved_entry(cx))
    }

    /// Nothing can save such a field, so it goes only when somebody says so.
    fn values_without_a_name(&self, cx: &mut TestAppContext) -> Vec<String> {
        self.app.form(cx, |form| {
            let own = form.session.fields().custom_fields.iter();
            let nameless = own.filter(|field| field.key.trim().is_empty());
            let values = nameless.map(|field| field.value.to_string());
            values.filter(|value| !value.is_empty()).collect()
        })
    }

    /// How many fields of the vault have one of these values.
    fn values_like(&self, values: &[String], cx: &mut TestAppContext) -> usize {
        self.app.state.update(cx, |state, _| {
            let database = state.document_for_test().database();
            let entries = database.iter_all_entries();
            let count = |entry: ::keepass::db::EntryRef<'_>| {
                let fields = entry.fields.values();
                fields.filter(|it| values.contains(it.get())).count()
            };
            entries.map(count).sum()
        })
    }

    /// A sync can come at any time, also under a dialog or a question.
    fn a_sync_comes(&mut self, cx: &mut TestAppContext) -> May {
        let ids = in_order(&self.in_file);
        let entry = self.app.view.read_with(cx, |view, _| {
            let entry = view.editor.as_ref().and_then(|form| form.entry.clone());
            entry.map(|entry| entry.as_str().to_string())
        });
        let mine = entry.filter(|entry| ids.contains(entry) && self.dice.below(2) == 0);
        let id = mine.unwrap_or_else(|| self.dice.of(&ids));
        let notes = format!("elsewhere {}", self.done.len());
        self.done.push(format!("a sync brings {id}"));
        let theirs = |fields: &mut EntryDraft| fields.notes = notes.clone();
        self.app.state.update(cx, |state, cx| {
            state.pretend_a_sync_came(&id, theirs, cx);
        });
        cx.run_until_parked();
        let look = self.in_file.get_mut(&id).expect("an entry of the file");
        let versions = self.versions_in_file.get_mut(&id).expect("its versions");
        versions.push(look.clone());
        look[NOTES] = notes;
        May::Sync(id)
    }

    /// Nobody has pressed anything, so the form is as it was. What it had in
    /// the vault and the sync took out again is a change of the form.
    fn after_a_sync(
        &self,
        id: &str,
        look: Option<Look>,
        before: &BTreeMap<String, Look>,
        cx: &mut TestAppContext,
    ) {
        let done = &self.done;
        let Some(look) = look.filter(|_| self.app.is_editing(cx)) else {
            return;
        };
        assert_eq!(self.form_look(cx), look, "the form changed: {done:?}");
        let entry = self.app.form(cx, |form| form.entry.clone());
        if entry.is_none_or(|entry| entry.as_str() != id) {
            return;
        }
        let (had, has) = (&before[id], &self.in_file[id]);
        let is_out = |at: &usize| look[*at] == had[*at] && had[*at] != has[*at];
        if (0..look.len())
            .filter(|at| *at != NOTES)
            .any(|at| is_out(&at))
        {
            assert!(self.would_lose(cx), "nobody would be asked: {done:?}");
        }
    }

    fn key_of(&self, id: &str, cx: &mut TestAppContext) -> EntryKey {
        self.app.view.read_with(cx, |view, _| {
            EntryKey::new(view.session.expect("a vault").session(), id)
        })
    }

    fn is_among_versions(&self, cx: &mut TestAppContext) -> bool {
        let view = &self.app.view;
        view.read_with(cx, |view, _| view.vm.is_among_versions())
    }

    /// With a key or with the mouse, which leave the keyboard elsewhere.
    fn a_click(&mut self) -> ClickEvent {
        let by_key = self.dice.below(2) == 0;
        self.done.push(if by_key { "key" } else { "mouse" }.into());
        if by_key {
            ClickEvent::Keyboard(gpui::KeyboardClickEvent::default())
        } else {
            ClickEvent::default()
        }
    }

    /// The first entry that has earlier versions, if there is one.
    fn opens_the_versions(&mut self, cx: &mut TestAppContext) -> bool {
        for id in in_order(&self.stored(cx)) {
            let key = self.key_of(&id, cx);
            self.done.push(format!("the versions of {id}"));
            self.app.with(cx, |view, window, cx| {
                let everything = SidebarItem::Place(Place::AllItems);
                view.open_row(&everything, &ClickEvent::default(), window, cx);
                view.pick(&key, window, cx);
            });
            self.app.wait(cx, QUESTION_RESTS);
            let click = self.a_click();
            self.app.with(cx, |view, window, cx| {
                view.open_versions(&click, &key, window, cx)
            });
            if self.is_among_versions(cx) {
                return true;
            }
        }
        false
    }

    /// On the two pages of the earlier versions.
    fn among_the_versions(&mut self, cx: &mut TestAppContext) -> May {
        let step = self.dice.below(9);
        self.done.push(format!("among versions {step}"));
        let click = self.a_click();
        let view = &self.app.view;
        let shown = view.read_with(cx, |view, _| view.vm.selected().cloned());
        let id = shown.expect("the entry").as_str().to_string();
        let app = &self.app;
        match step {
            0..=2 => app.with(cx, |view, window, cx| {
                view.open_version(&click, 0, window, cx);
            }),
            // While an edit waits for its file nothing comes back.
            3 | 4 if self.works || self.stored(cx)[&id] != self.in_file[&id] => {
                app.with(cx, |view, window, cx| view.bring_back(&click, window, cx));
                if self.works {
                    return May::BringBack(id);
                }
            }
            5 => app.keys(cx, "escape"),
            6 => app.keys(cx, "cmd-e"),
            7 => app.keys(cx, "cmd-n"),
            _ => app.keys(cx, "tab"),
        }
        May::Nothing
    }

    /// The form is still there while the bar asks, and so is the mouse.
    fn beside_the_question(&mut self, cx: &mut TestAppContext) -> May {
        let keys = self.app.form(cx, |form| {
            let keys = form.boxes.iter().map(|field| field.key.clone());
            keys.collect::<Vec<_>>()
        });
        let (key, step) = (self.dice.of(&keys), self.dice.below(3));
        self.done.push(format!("beside the question {step}"));
        self.app.wait(cx, QUESTION_RESTS);
        let click = ClickEvent::default();
        self.app.with(cx, |view, window, cx| match step {
            0 => view.answer(Answer::Discard, Some(&click), window, cx),
            1 => view.answer(Answer::Keep, Some(&click), window, cx),
            _ => view
                .editor
                .as_mut()
                .expect("the form")
                .go_to(&key, window, cx),
        });
        if step == 0 {
            May::Discard
        } else {
            May::Nothing
        }
    }

    /// More than one thing while the file is written.
    fn during_a_save(&mut self, cx: &mut TestAppContext) -> May {
        let other = self.dice.of(&in_order(&self.stored(cx)));
        let other = self.key_of(&other, cx);
        let steps = 1 + self.dice.below(6);
        let steps: Vec<_> = (0..steps)
            .map(|_| (self.dice.below(8), self.dice.below(100)))
            .collect();
        self.done
            .push(format!("saves, and meanwhile {steps:?} {}", other.as_str()));
        let done = self.done.clone();
        self.typed_since = self.app.with(cx, |view, window, cx| {
            view.answer(Answer::Save, None, window, cx);
            let mut typed = false;
            for (step, at) in steps {
                let is_open = |view: &MainView| {
                    let editor = view.editor.as_ref();
                    editor.is_some_and(|editor| editor.is_on_its_way())
                };
                if !is_open(view) {
                    break;
                }
                let inputs = |view: &MainView, cx: &gpui::App| -> Vec<FocusHandle> {
                    let boxes = view.editor.iter().flat_map(|editor| &editor.boxes);
                    boxes.map(|field| field.focus_handle(cx)).collect()
                };
                let before = inputs(view, cx);
                match step {
                    0 => {
                        view.type_the_name("Y", window, cx);
                        typed = true;
                    }
                    // A name without a value, or a value without a name.
                    1 | 2 => {
                        view.add_field(Addition::OwnField, window, cx);
                        let editor = view.editor.as_ref().expect("the form");
                        let number = editor.own.last().expect("the field").number;
                        let key = [Key::OwnName(number), Key::OwnValue(number)][step - 1].clone();
                        let line = editor.at(&key).and_then(|field| field.line());
                        line.expect("a line").clone().update(cx, |state, cx| {
                            state.replace_text_in_range(None, "Room", window, cx);
                        });
                        typed = true;
                    }
                    3 | 4 => view.pick(&other, window, cx),
                    5 => {
                        let editor = view.editor.as_mut().expect("the form");
                        let key = editor.boxes[at % editor.boxes.len()].key.clone();
                        editor.go_to(&key, window, cx);
                    }
                    _ if view.asks_to_save() => {
                        view.discard_changes(window, cx);
                        typed = false;
                    }
                    _ => view.answer(Answer::Leave, None, window, cx),
                }
                let now = inputs(view, cx);
                let focused = window
                    .focused(cx)
                    .filter(|focused| before.contains(focused));
                if let Some(focused) = focused.filter(|_| is_open(view)) {
                    assert!(now.contains(&focused), "the field is gone: {done:?}");
                }
            }
            typed
        });
        May::Save
    }

    fn step(&mut self, cx: &mut TestAppContext) -> May {
        // After a save that failed there is something it can take away.
        let has_failed = self.app.view.read_with(cx, |view, _| {
            let state = view.editor.as_ref().map(|form| form.state);
            matches!(state, Some(EditorState::NotSaved(_)))
        });
        let odds = if has_failed { 3 } else { 24 };
        if self.dice.below(odds) == 0 {
            return self.a_sync_comes(cx);
        }
        if self.dialog {
            self.done.push("the dialog closes".into());
            self.app.close_dialog(cx);
            self.dialog = false;
            return May::Nothing;
        }
        if !self.app.is_editing(cx) {
            // The page came up where "Save" was.
            self.app.wait(cx, QUESTION_RESTS);
            let news = self.shows_news(cx);
            if news && self.dice.below(3) > 0 {
                self.done.push("back from the page about a version".into());
                self.app.keys(cx, "escape");
                assert!(!self.shows_news(cx), "{:?}", self.done);
                return May::Nothing;
            }
            if !news && self.is_among_versions(cx) {
                return self.among_the_versions(cx);
            }
            if !news && self.dice.below(5) == 0 && self.opens_the_versions(cx) {
                return May::Nothing;
            }
            if self.dice.below(3) == 0 {
                self.done.push("a new entry".into());
                self.app.keys(cx, "cmd-n");
            } else {
                let ids = in_order(&self.stored(cx));
                let id = self.dice.of(&ids);
                self.done.push(format!("edit {id}"));
                self.app.with(cx, |view, window, cx| {
                    // "Security" does not list every one.
                    let everything = SidebarItem::Place(Place::AllItems);
                    view.open_row(&everything, &ClickEvent::default(), window, cx);
                    let key = EntryKey::new(view.session.expect("a vault").session(), &id);
                    view.pick(&key, window, cx);
                });
                self.app.with(cx, |view, window, cx| {
                    view.edit_shown(Begin::Name, window, cx)
                });
            }
            assert!(self.app.is_editing(cx), "{:?}", self.done);
            return May::Nothing;
        }
        if self.app.asks_to_save(cx) {
            if self.dice.below(3) == 0 {
                return self.beside_the_question(cx);
            }
            let key = self.dice.of(&["escape", "cmd-backspace", "cmd-s", "enter"]);
            self.done.push(format!("the answer {key}"));
            self.app.answers(cx, key);
            return match key {
                "cmd-backspace" => May::Discard,
                "cmd-s" => May::Save,
                _ => May::Nothing,
            };
        }
        let app = &self.app;
        if has_failed && self.dice.below(6) == 0 {
            self.done.push("gives up what was not saved".into());
            app.leave_the_editor(cx);
            return May::GiveUp;
        }
        // Without a password there is no die and no rule to press.
        let has_a_password = app.form(cx, |form| form.at(&EntryField::Password.into()).is_some());
        let step = match self.dice.below(37) {
            13 | 17 if !has_a_password => 21,
            step => step,
        };
        self.done.push(step.to_string());
        match step {
            0..=4 => {
                let letter = self.dice.of(&["a", "b", "7", "X"]);
                self.done.push(letter.into());
                app.typed(cx, letter);
            }
            5..=9 => {
                let key = self.dice.of(&[
                    "tab",
                    "shift-tab",
                    "enter",
                    "backspace",
                    "cmd-z",
                    "down",
                    "up",
                    "cmd-a",
                    "cmd-c",
                    "home",
                ]);
                self.done.push(key.into());
                app.keys(cx, key);
            }
            10 | 26 => {
                app.keys(cx, "cmd-s");
                return May::Save;
            }
            11 | 12 => app.keys(cx, "escape"),
            13 => app.with(cx, |view, window, cx| view.roll(window, cx)),
            14 => {
                let key = EntryField::Password.into();
                app.with(cx, |view, window, cx| view.toggle_eye(&key, window, cx));
            }
            15 => app.with(cx, |view, window, cx| view.open_places(window, cx)),
            16 => app.with(cx, |view, window, cx| {
                view.open_kinds(Some(0), window, cx);
            }),
            17 => app.with(cx, |view, window, cx| {
                view.open_rule(Some(0), window, cx);
            }),
            18 => {
                let what = self.dice.of(&[
                    Addition::OneTimeCode,
                    Addition::ValidUntil,
                    Addition::OwnField,
                ]);
                app.with(cx, |view, window, cx| view.add_field(what, window, cx));
            }
            19 => {
                app.open_dialog(cx);
                self.dialog = true;
            }
            20 => {
                let pick = KindPick::Kind(self.dice.below(5));
                app.with(cx, |view, window, cx| view.pick_kind(pick, window, cx));
            }
            21 => app.wait(cx, Duration::from_secs(self.dice.below(70) as u64)),
            22 => {
                let changes = app.form(cx, |form| form.changes());
                if !changes.is_empty() {
                    let field = self.dice.of(&changes);
                    app.with(cx, |view, window, cx| {
                        view.take_change_back(&field, window, cx)
                    });
                }
            }
            23 => {
                // Every line but the name has its cross.
                let keys = app.form(cx, |form| {
                    let keys = form.boxes.iter().map(|field| field.key.clone());
                    keys.filter(|key| *key != Editor::name())
                        .collect::<Vec<_>>()
                });
                if !keys.is_empty() {
                    let key = self.dice.of(&keys);
                    app.with(cx, |view, window, cx| view.remove_field(&key, window, cx));
                }
            }
            24 => {
                // The first half of a letter.
                let key = app.form(cx, |form| {
                    let field = form.cursor.as_ref().and_then(|key| form.at(key));
                    let line = field.filter(|field| field.line().is_some());
                    line.map(|field| field.key.clone())
                });
                if let Some(key) = key {
                    self.done.push("^".into());
                    app.compose(cx, key, |state, window, cx| {
                        state.replace_and_mark_text_in_range(None, "^", None, window, cx);
                    });
                }
            }
            25 => {
                let key = self.dice.of(&["backspace", "escape", "cmd-z", "down"]);
                self.done.push(format!("{key} held"));
                app.hold(cx, key, 3);
            }
            // What the window has around the form.
            27 | 28 => {
                app.keys(cx, "shift-cmd-n");
                app.typed(cx, "Cards");
                let key = self.dice.of(&["enter", "escape", "tab"]);
                self.done.push(format!("a folder, {key}"));
                app.keys(cx, key);
            }
            29 => app.dispatch(cx, &MoveEntryToGroup),
            30 => app.dispatch(cx, &GeneratePassword),
            31 => app.with(cx, |view, window, cx| {
                let click = ClickEvent::default();
                view.open_row(&SidebarItem::Security, &click, window, cx);
            }),
            // The page about the version that runs, or about a newer one.
            32 => app.dispatch(cx, &OpenWhatsNew),
            33 => app.with(cx, |view, window, cx| {
                let newer = About::Update(Box::new(fake::info("1.0.1")));
                view.open_news(newer, window, cx);
            }),
            34..=36 => return self.during_a_save(cx),
            _ => {
                // Somebody wants to see another entry.
                let ids = in_order(&self.stored(cx));
                let id = self.dice.of(&ids);
                app.with(cx, |view, window, cx| {
                    let key = EntryKey::new(view.session.expect("a vault").session(), &id);
                    view.pick(&key, window, cx);
                });
            }
        }
        May::Nothing
    }

    fn check(&self, cx: &mut TestAppContext) {
        let done = &self.done;
        // Return is for the form or its question, and never for that page.
        assert_eq!(fake::installed().len(), 0, "an update: {done:?}");
        if self.shows_news(cx) {
            assert!(!self.app.is_editing(cx), "form and page: {done:?}");
        }
        if !self.dialog {
            let is_somewhere = self.app.keyboard_is_on_something(cx);
            assert!(is_somewhere, "the keyboard is nowhere: {done:?}");
        }
        if !self.app.is_editing(cx) {
            return;
        }
        let secrets: Vec<Key> = self.app.form(cx, |form| {
            let secret = form.boxes.iter().filter(|field| field.secret);
            secret.map(|field| field.key.clone()).collect()
        });
        for key in secrets {
            let (is_in, shows) = self.app.form(cx, |form| {
                (form.cursor.as_ref() == Some(&key), form.shows(&key))
            });
            if !is_in {
                let is_out = self.app.input(cx, key.clone()).is_empty();
                assert!(is_out, "a secret stays in its input: {done:?}");
            }
            let masked = self.app.is_masked(cx, key.clone());
            assert!(masked || shows, "a secret shows: {done:?}");
        }
        if self.dialog {
            assert!(self.app.form(cx, |form| form.shown.is_none()), "{done:?}");
            assert!(!self.app.view.read_with(cx, |view, _| view.list_is_open()));
        }
    }
}

/// Entries whose pages have other things to press: one with a password and no
/// website, and one that had other passwords before.
fn vault_for_a_run() -> VaultDocument {
    let mut document = family();
    document.synced_for_test(|database| {
        // However many a run makes, none has to go.
        database.meta.history_max_items = Some(1_000);
        let mut root = database.root_mut();
        new("Safe").login("", "pw-safe").add(&mut root);
        change_entry(database, "Mailbox", |mut entry| {
            for password in ["pw-mail-2", "pw-mail-3"] {
                append_version(&mut entry);
                entry.set_protected(fields::PASSWORD, password);
            }
        });
    });
    document
}

#[gpui::test]
fn nothing_is_lost_whatever_somebody_does(cx: &mut TestAppContext) {
    let mut saves = 0;
    let app = open_locked(cx);
    let folder = tempfile::tempdir().expect("a folder");
    let mut run = Run {
        app,
        dice: Dice(0),
        in_file: BTreeMap::new(),
        versions_in_file: BTreeMap::new(),
        saved: BTreeMap::new(),
        left_behind: BTreeMap::new(),
        done: Vec::new(),
        dialog: false,
        opened: Look::new(),
        synced: false,
        works: true,
        typed_since: false,
    };
    VERSION_THAT_RUNS.set(Some((1, 0, 0)));
    fake::reset();
    run.app.state.update(cx, |state, cx| {
        state.pretend_the_update_is(UpdateStatus::Available(fake::info("1.0.1")), cx);
    });
    for number in 0..RUNS {
        let mut document = vault_for_a_run();
        document.note_in_file(document.generation());
        // In every third run the file cannot be written.
        let mut there = folder.path().to_path_buf();
        if number % 3 == 0 {
            there.push("not there");
        }
        there.push(format!("{number}.kdbx"));
        run.app.state.update(cx, |state, cx| {
            state.open_for_test(there.clone(), document);
            cx.notify();
        });
        cx.run_until_parked();
        run.works = there.parent().is_some_and(|folder| folder.exists());
        run.dice = Dice(number);
        run.done = vec![format!("run {number}")];
        run.in_file = run.stored(cx);
        run.versions_in_file = run.versions(cx);
        run.saved.clear();
        run.left_behind.clear();
        for _ in 0..STEPS {
            let before = run.stored(cx);
            let generation = run.generation(cx);
            let versions_before = run.versions(cx);
            let was_editing = run.app.is_editing(cx);
            let form = run.form(cx);
            let look = was_editing.then(|| run.form_look(cx));
            let against = was_editing.then(|| run.look_against(cx));
            let half = run.half_typed(cx);
            let could_lose = was_editing && run.would_lose(cx);
            let nameless = match was_editing {
                true => run.values_without_a_name(cx),
                false => Vec::new(),
            };
            let there_before = run.values_like(&nameless, cx);
            let entry = was_editing.then(|| run.app.form(cx, |form| form.entry.clone()));
            let place =
                was_editing.then(|| run.app.form(cx, |form| form.session.folder().to_string()));
            run.typed_since = false;
            let may = run.step(cx);
            let after = run.stored(cx);
            let versions_after = run.versions(cx);
            let done = &run.done;
            let form_now = run.form(cx);
            if form_now != form {
                assert!(!run.typed_since, "what was typed since is lost: {done:?}");
                let is_over = match &may {
                    May::Save | May::Discard | May::GiveUp => true,
                    // After a save that failed the vault has what is in the
                    // form, and nobody has to be asked.
                    May::Nothing | May::Sync(_) | May::BringBack(_) => {
                        let entry = entry.iter().flatten().next();
                        let stored = entry.and_then(|entry| after.get(entry.as_str()));
                        let is_there = |stored: &Look, look: &Look| {
                            (0..look.len()).all(|at| {
                                has_it(stored, look, at)
                                    || at == NOTES && look[at] == run.opened[at]
                            })
                        };
                        let both = stored.zip(look.as_ref());
                        half.is_empty()
                            && both.is_some_and(|(a, b)| is_there(a, b))
                            && entry.and_then(|entry| run.folder_of(entry.as_str(), cx)) == place
                    }
                };
                assert!(!could_lose || is_over, "it is lost: {done:?}");
                // Half a letter can have been the name of one. Then the vault
                // has the value under it.
                let is_given_up = matches!(may, May::Discard | May::GiveUp);
                let is_there = run.values_like(&nameless, cx) >= there_before + nameless.len();
                assert!(is_given_up || is_there, "a value is lost: {done:?}");
            }
            let opened = (form_now.is_some() && form_now != form).then(|| run.form_look(cx));
            let is_a_save = may == May::Save;
            let (edited, versions_then) = (entry.clone().flatten(), versions_before.clone());
            let is_saved = is_a_save && after != before;
            match may {
                // What was saved stays, in the file or not.
                May::Nothing | May::Discard => {
                    let same = after == before && versions_after == versions_before;
                    assert!(same, "the vault changed: {done:?}");
                }
                May::Sync(id) => {
                    let mut wanted = before.clone();
                    wanted.insert(id.clone(), run.in_file[&id].clone());
                    assert!(after == wanted, "it is not what came: {done:?}");
                    run.after_a_sync(&id, look.clone(), &before, cx);
                    run.synced = true;
                    let is_its_form = entry.iter().flatten().any(|entry| entry.as_str() == id);
                    let saved = run.saved.get_mut(&id);
                    if let Some(saved) = saved.filter(|saved| saved.covered.is_none()) {
                        saved.covered = Some(form.filter(|_| is_its_form));
                        let in_file = run.versions_in_file[&id].last().expect("the one before");
                        saved.typed = (0..saved.look.len()).any(|at| {
                            let typed = &saved.look[at];
                            let others = [&in_file[at], &after[&id][at]];
                            !typed.is_empty() && !others.contains(&typed)
                        });
                    }
                }
                May::BringBack(id) => {
                    let mut wanted = before.clone();
                    wanted.insert(id.clone(), after[&id].clone());
                    assert!(after == wanted, "it is another entry: {done:?}");
                }
                // This entry is as in the file, with the versions it has
                // there, and the others stay.
                May::GiveUp => {
                    let (mut wanted, mut versions) = (before, versions_before);
                    if let Some(entry) = entry.flatten() {
                        let id = entry.as_str().to_string();
                        match run.in_file.get(&id) {
                            Some(look) => {
                                wanted.insert(id.clone(), look.clone());
                                let now = &versions_after[&id];
                                run.goes_on(&id, form, [&versions[&id], now]);
                                let same = run.has_no_others(&id, now);
                                assert!(same, "other versions than before: {:?}", run.done);
                                versions.insert(id.clone(), now.clone());
                                // The next edit is made on top of these.
                                run.versions_in_file.insert(id.clone(), now.clone());
                                run.left_behind.remove(&id);
                            }
                            None => {
                                versions.remove(&id);
                                wanted.remove(&id);
                            }
                        }
                    }
                    let done = &run.done;
                    assert!(after == wanted, "it is not as it was: {done:?}");
                    let same = versions_after == versions;
                    assert!(same, "versions of another entry: {done:?}");
                }
                May::Save if after != before => {
                    saves += 1;
                    let look = look.as_ref().expect("a form");
                    let mut changed = after
                        .iter()
                        .filter(|(id, look)| before.get(*id) != Some(look));
                    let (id, saved) = changed.next().expect("it changed");
                    assert!(changed.next().is_none(), "another entry: {done:?}");
                    // What nobody touched stays as a sync has brought it, and
                    // so does what somebody has put back.
                    let is_kept = |at: usize| {
                        let old = before.get(id).map(|old| &old[at]);
                        let is_put_back = against.as_ref().is_some_and(|it| it[at] == look[at])
                            && run.in_file.get(id).is_some_and(|it| it[at] == saved[at]);
                        let is_untouched = look[at] == run.opened[at] || is_put_back;
                        run.synced && is_untouched && old == Some(&saved[at])
                    };
                    if half.is_empty() {
                        let is_right = |at: &usize| has_it(saved, look, *at) || is_kept(*at);
                        let wrong = (0..look.len()).find(|at| !is_right(at));
                        assert_eq!(wrong, None, "not what was in the form: {done:?}");
                    }
                    for at in half.iter().flatten() {
                        assert!(saved[*at].contains('^'), "half a letter: {done:?}");
                    }
                }
                May::Save => {}
            }
            if is_a_save && run.generation(cx) != generation {
                let id = edited.as_ref().map(|entry| entry.as_str());
                if let Some(id) = id.filter(|id| run.in_file.contains_key(*id)) {
                    run.goes_on(id, form, [&versions_then[id], &versions_after[id]]);
                    let saved = Saved {
                        look: after[id].clone(),
                        covered: None,
                        typed: false,
                    };
                    run.saved.insert(id.to_string(), saved);
                }
            }
            if there.exists() {
                run.in_file = run.stored(cx);
                run.versions_in_file = run.versions(cx);
                run.saved.clear();
                run.left_behind.clear();
            }
            // The form goes on from what the vault has after a save. That can
            // be more than it had saved: what a sync has brought before.
            let goes_on = form_now.is_some() && form_now == form;
            let opened = opened.or_else(|| {
                let (is_untouched, entry) = goes_on.then(|| {
                    let look = |form: &Editor| (!form.touched, form.entry.clone());
                    run.app.form(cx, look)
                })?;
                let follows = is_a_save && is_untouched && Some(run.form_look(cx)) != look;
                let saved = after.get(entry?.as_str());
                saved.filter(|_| is_saved || follows).cloned()
            });
            if let Some(opened) = opened {
                (run.opened, run.synced) = (opened, false);
            } else if let Some(look) = look.filter(|_| goes_on && is_a_save) {
                // Somebody has typed on. What the form took from the vault
                // with the save is nothing they have typed.
                let now = run.form_look(cx);
                let entry = run.app.form(cx, |form| form.entry.clone());
                if let Some(saved) = entry.and_then(|entry| after.get(entry.as_str())) {
                    let is_taken = |at: &usize| now[*at] != look[*at] && now[*at] == saved[*at];
                    for at in (0..now.len()).filter(is_taken) {
                        run.opened[at].clone_from(&now[at]);
                    }
                }
            }
            run.check(cx);
        }
        // The file has what the vault has, once nothing waits for it.
        let is_in_file =
            !run.app.is_editing(cx) || run.app.form(cx, |form| form.state) == EditorState::InFile;
        if is_in_file && there.exists() {
            let file = KeePassRepository::open_with_password(there, "pw").expect("it opens");
            let live = file.snapshot().live_entries();
            let mut titles: Vec<_> = live.iter().map(|entry| entry.title.clone()).collect();
            titles.sort();
            assert_eq!(titles, run.app.titles(cx), "{:?}", run.done);
        }
        if run.dialog {
            run.app.close_dialog(cx);
            run.dialog = false;
        }
        // Where somebody was on their way to, another form can come up.
        if run.app.is_editing(cx) && run.app.asks_to_save(cx) {
            run.app.answers(cx, "escape");
        }
        if run.app.is_editing(cx) {
            run.app.leave_the_editor(cx);
        }
    }
    assert!(saves * 2 > RUNS as usize, "too few saves: {saves}");
}
