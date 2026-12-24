//! Anything a person can do in the form and in the window around it, in any
//! order. Whatever they do, nothing they typed is gone without an answer of
//! theirs, and no secret is where somebody could see it.

use std::collections::BTreeMap;
use std::time::Duration;

use gpui::EntityInputHandler as _;

use super::*;
use crate::app::EditorState;
use crate::app::actions::{GeneratePassword, MoveEntryToGroup};
use crate::app::editor::Addition;
use crate::app::kinds::{KEY_CVV, KEY_HOLDER, KEY_NUMBER, KEY_PIN, KEY_SSID};
use crate::keepass::EntryDraft;
use crate::ui::ds::components::main_window::KindPick;
use crate::ui::vm::main::{EntryKey, Place, SidebarItem};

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
}

struct Run {
    app: App,
    dice: Dice,
    /// The vault as its file has it.
    in_file: BTreeMap<String, Look>,
    done: Vec<String>,
    dialog: bool,
    /// The form as it was opened, and whether a sync came since.
    opened: Look,
    synced: bool,
}

/// The place of the notes in [`Look`].
const NOTES: usize = 4;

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
    fn has_a_value_without_a_name(&self, cx: &mut TestAppContext) -> bool {
        self.app.form(cx, |form| {
            let mut own = form.session.fields().custom_fields.iter();
            own.any(|field| field.key.trim().is_empty() && !field.value.is_empty())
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
        let step = match self.dice.below(34) {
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
        opened: Look::new(),
        synced: false,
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
            let form = run.form(cx);
            let look = was_editing.then(|| run.form_look(cx));
            let half = run.half_typed(cx);
            let could_lose = was_editing && run.would_lose(cx);
            let nameless = was_editing && run.has_a_value_without_a_name(cx);
            let entry = was_editing.then(|| run.app.form(cx, |form| form.entry.clone()));
            let place =
                was_editing.then(|| run.app.form(cx, |form| form.session.folder().to_string()));
            let may = run.step(cx);
            let after = run.stored(cx);
            let done = &run.done;
            let form_now = run.form(cx);
            if form_now != form {
                let is_over = match &may {
                    May::Save | May::Discard | May::GiveUp => true,
                    // After a save that failed the vault has what is in the
                    // form, and nobody has to be asked.
                    May::Nothing | May::Sync(_) => {
                        let entry = entry.iter().flatten().next();
                        let stored = entry.and_then(|entry| after.get(entry.as_str()));
                        let is_there = |stored: &Look, look: &Look| {
                            (0..look.len()).all(|at| {
                                stored[at] == look[at] || at == NOTES && look[at] == run.opened[at]
                            })
                        };
                        let both = stored.zip(look.as_ref());
                        half.is_empty()
                            && both.is_some_and(|(a, b)| is_there(a, b))
                            && entry.and_then(|entry| run.folder_of(entry.as_str(), cx)) == place
                    }
                };
                assert!(!could_lose || is_over, "it is lost: {done:?}");
                let is_given_up = matches!(may, May::Discard | May::GiveUp);
                assert!(!nameless || is_given_up, "a value is lost: {done:?}");
            }
            let opened = (form_now.is_some() && form_now != form).then(|| run.form_look(cx));
            let is_saved = may == May::Save && after != before;
            match may {
                // What was saved stays, in the file or not.
                May::Nothing | May::Discard => {
                    assert!(after == before, "the vault changed: {done:?}");
                }
                May::Sync(id) => {
                    let mut wanted = before.clone();
                    wanted.insert(id.clone(), run.in_file[&id].clone());
                    assert!(after == wanted, "it is not what came: {done:?}");
                    run.after_a_sync(&id, look, &before, cx);
                    run.synced = true;
                }
                // This entry is as in the file, and the others stay.
                May::GiveUp => {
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
                    let mut changed = after
                        .iter()
                        .filter(|(id, look)| before.get(*id) != Some(look));
                    let (id, saved) = changed.next().expect("it changed");
                    assert!(changed.next().is_none(), "another entry: {done:?}");
                    // What nobody touched stays as a sync has brought it.
                    let is_kept = |at: usize| {
                        let old = before.get(id).map(|old| &old[at]);
                        run.synced && look[at] == run.opened[at] && old == Some(&saved[at])
                    };
                    if half.is_empty() {
                        let is_right = |at: &usize| saved[*at] == look[*at] || is_kept(*at);
                        let wrong = (0..look.len()).find(|at| !is_right(at));
                        assert_eq!(wrong, None, "not what was in the form: {done:?}");
                    }
                    for at in half.iter().flatten() {
                        assert!(saved[*at].contains('^'), "half a letter: {done:?}");
                    }
                }
                May::Save => {}
            }
            if there.exists() {
                run.in_file = run.stored(cx);
            }
            // The form goes on from what the vault has after a save.
            let goes_on = is_saved && form_now.is_some() && form_now == form;
            let opened = opened.or_else(|| goes_on.then(|| run.form_look(cx)));
            if let Some(opened) = opened {
                (run.opened, run.synced) = (opened, false);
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
