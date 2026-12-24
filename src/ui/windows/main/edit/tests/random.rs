//! Anything a person can do in the form, in any order. Whatever they do,
//! nothing they typed is gone without an answer of theirs, and no secret is
//! where somebody could see it.

use std::collections::BTreeMap;
use std::time::Duration;

use gpui::EntityInputHandler as _;

use super::*;
use crate::app::EditorState;
use crate::app::editor::Addition;
use crate::app::kinds::{KEY_CVV, KEY_HOLDER, KEY_NUMBER, KEY_PIN, KEY_SSID};
use crate::ui::ds::components::main_window::KindPick;
use crate::ui::vm::main::EntryKey;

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
#[derive(Clone, Copy, PartialEq)]
enum May {
    Nothing,
    Save,
    Discard,
}

struct Run {
    app: App,
    dice: Dice,
    /// The vault as its file has it.
    in_file: BTreeMap<String, Look>,
    done: Vec<String>,
    dialog: bool,
}

impl Run {
    /// Every entry of the open vault that is not in the trash.
    fn stored(&self, cx: &mut TestAppContext) -> BTreeMap<String, Look> {
        self.app.state.update(cx, |state, _| {
            let vault = state.open_vault().expect("an open vault");
            let live = vault.snapshot().live_entries();
            let ids: Vec<_> = live.iter().map(|entry| entry.id.clone()).collect();
            let look = |id: String| {
                let opened = state.document_for_test().open_entry(&id);
                let opened = opened.expect("the entry");
                let fields = opened.fields();
                let mut look = vec![
                    fields.title.clone(),
                    fields.username.clone(),
                    fields.password.to_string(),
                    fields.url.clone(),
                    fields.notes.clone(),
                ];
                look.extend(OWN_LINES.iter().map(|key| {
                    let field = fields.custom_fields.iter().find(|field| field.key == *key);
                    field
                        .map(|field| field.value.to_string())
                        .unwrap_or_default()
                }));
                (id, look)
            };
            ids.into_iter().map(look).collect()
        })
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

    fn would_lose(&self, cx: &mut TestAppContext) -> bool {
        self.app
            .view
            .read_with(cx, |view, cx| view.has_unsaved_entry(cx))
    }

    fn step(&mut self, cx: &mut TestAppContext) -> May {
        if self.dialog {
            self.done.push("the dialog closes".into());
            self.app.close_dialog(cx);
            self.dialog = false;
            return May::Nothing;
        }
        if !self.app.is_editing(cx) {
            // The page came up where "Save" was.
            self.app.wait(cx, QUESTION_RESTS);
            if self.dice.below(3) == 0 {
                self.done.push("a new entry".into());
                self.app.keys(cx, "cmd-n");
            } else {
                let ids: Vec<_> = self.stored(cx).into_keys().collect();
                let id = self.dice.of(&ids);
                self.done.push(format!("edit {id}"));
                self.app.with(cx, |view, window, cx| {
                    let key = EntryKey::new(view.session.expect("a vault").session(), &id);
                    view.pick(&key, window, cx);
                });
                self.app
                    .with(cx, |view, window, cx| view.edit_shown(window, cx));
            }
            assert!(self.app.is_editing(cx), "{:?}", self.done);
            return May::Nothing;
        }
        if self.app.asks_to_save(cx) {
            let key = self.dice.of(&["escape", "cmd-backspace", "cmd-s", "enter"]);
            self.done.push(format!("the answer {key}"));
            self.app.answers(cx, key);
            return match key {
                "cmd-backspace" => May::Discard,
                "cmd-s" => May::Save,
                _ => May::Nothing,
            };
        }
        let step = self.dice.below(28);
        self.done.push(step.to_string());
        let app = &self.app;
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
                    app.with(cx, |view, window, cx| view.take_back(&field, window, cx));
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
            _ => {
                // Somebody wants to see another entry.
                let ids: Vec<_> = self.stored(cx).into_keys().collect();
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
                assert_eq!(self.app.input(cx, key.clone()), "", "{done:?}");
            }
            let masked = self.app.is_masked(cx, key.clone());
            assert!(masked || shows, "a secret shows: {done:?}");
        }
        if self.dialog {
            assert!(self.app.form(cx, |form| form.shown.is_none()), "{done:?}");
            assert!(!self.app.view.read_with(cx, |view, _| view.list_is_open()));
            return;
        }
        let has_the_focus = self.app.with(cx, |view, window, cx| {
            let focused = window.focused(cx);
            focused.is_some_and(|focused| view.host.focus.contains(&focused, window))
        });
        assert!(has_the_focus, "the keyboard is nowhere: {done:?}");
    }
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
        done: Vec::new(),
        dialog: false,
    };
    for number in 0..RUNS {
        let mut document = family();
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
        run.dice = Dice(number);
        run.done = vec![format!("run {number}")];
        run.in_file = run.stored(cx);
        for _ in 0..STEPS {
            let before = run.stored(cx);
            let was_editing = run.app.is_editing(cx);
            let look = was_editing.then(|| run.form_look(cx));
            let half = run.half_typed(cx);
            let could_lose = was_editing && run.would_lose(cx);
            let entry = was_editing.then(|| run.app.form(cx, |form| form.entry.clone()));
            let may = run.step(cx);
            let after = run.stored(cx);
            let done = &run.done;
            if !run.app.is_editing(cx) {
                assert!(!could_lose || may != May::Nothing, "it is lost: {done:?}");
            }
            match may {
                May::Nothing => assert!(after == before, "the vault changed: {done:?}"),
                // This entry is as in the file, and the others stay.
                May::Discard => {
                    let mut wanted = before;
                    if let Some(entry) = entry.flatten() {
                        let id = entry.as_str().to_string();
                        match run.in_file.get(&id) {
                            Some(look) => wanted.insert(id, look.clone()),
                            None => wanted.remove(&id),
                        };
                    }
                    assert!(after == wanted, "it is not as it was: {done:?}");
                }
                May::Save if after != before => {
                    saves += 1;
                    let look = look.expect("a form");
                    let changed: Vec<_> = after
                        .iter()
                        .filter(|(id, look)| before.get(*id) != Some(look))
                        .map(|(_, look)| look.clone())
                        .collect();
                    if half.is_empty() {
                        assert!(changed == [look], "not what was in the form: {done:?}");
                    }
                    for at in half.iter().flatten() {
                        assert!(changed[0][*at].contains('^'), "half a letter: {done:?}");
                    }
                }
                May::Save => {}
            }
            if there.exists() {
                run.in_file = run.stored(cx);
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
        if run.app.is_editing(cx) {
            run.app.leave_the_editor(cx);
        }
    }
    assert!(saves * 2 > RUNS as usize, "too few saves: {saves}");
}
