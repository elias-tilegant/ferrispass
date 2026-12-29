//! Another program has changed the file of the vault while an entry is edited.
//! The form says that nothing is saved, and leads to "Differences".

use std::cell::RefCell;
use std::rc::Rc;

use ::keepass::db::{Database, fields};
use ::keepass::{DatabaseKey, db::EntryId};

use super::*;
use crate::app::{EditorState, OpenVaultId};
use crate::keepass::SaveTrouble;
use crate::keepass::merge::Side;
use crate::ui::vm::main::{Apart, SyncState};
use crate::ui::windows::main::differences::Press;

fn id_of(database: &Database, title: &str) -> EntryId {
    let mut entries = database.iter_all_entries();
    let entry = entries.find(|entry| entry.get_title() == Some(title));
    entry.unwrap_or_else(|| panic!("no {title}")).id()
}

/// Gives an entry another name and another user, as another program does.
fn change(database: &mut Database, title: &str, to: &str, at: chrono::NaiveDateTime) {
    let entry = id_of(database, title);
    let mut entry = database.entry_mut(entry).expect("the entry");
    crate::keepass::archive(&mut entry);
    entry.set_unprotected(fields::TITLE, to);
    entry.set_unprotected(fields::USERNAME, "theirs");
    entry.times.last_modification = Some(at);
}

impl Saved {
    /// A vault whose file is there and was read by FerrisPass.
    pub(super) fn with_a_file(cx: &mut TestAppContext) -> Self {
        let saved = Self::open(cx, family());
        saved.app.edit_entry(cx, "Savings");
        saved.app.typed(cx, "!");
        saved.app.keys(cx, "cmd-s");
        assert_eq!(saved.titles(), ["Alarm", "Mailbox", "Savings!"]);
        saved
    }

    /// What another program does to the file, before a save that is on its way
    /// has looked at it.
    fn another_program(&self, changes: impl FnOnce(&mut Database)) {
        let key = || DatabaseKey::new().with_password("pw");
        let bytes = std::fs::read(self.there()).expect("the file");
        let mut database = Database::parse(&bytes, key()).expect("it opens");
        changes(&mut database);
        let mut bytes = Vec::new();
        database.save(&mut bytes, key()).expect("the bytes");
        std::fs::write(self.there(), bytes).expect("the file");
    }

    /// Another program gives the file another password. Returns what is in the
    /// file then.
    pub(super) fn gets_another_password(&self, password: &str) -> Vec<u8> {
        let bytes = std::fs::read(self.there()).expect("the file");
        let was = DatabaseKey::new().with_password("pw");
        let database = Database::parse(&bytes, was).expect("it opens");
        let mut bytes = Vec::new();
        let is = DatabaseKey::new().with_password(password);
        database.save(&mut bytes, is).expect("the bytes");
        std::fs::write(self.there(), &bytes).expect("the file");
        bytes
    }

    /// Somebody puts another vault in the place of the file. It has entries with
    /// the same names and opens with the same password.
    pub(super) fn gets_another_vault(&self) {
        let mut bytes = Vec::new();
        let key = DatabaseKey::new().with_password("pw");
        let another = family().database().clone();
        another.save(&mut bytes, key).expect("the bytes");
        std::fs::write(self.there(), bytes).expect("the file");
    }

    fn user_of(&self, title: &str) -> Option<String> {
        let file = self.in_file();
        let database = file.database();
        let entry = database.entry(id_of(database, title))?;
        entry.get_username().map(str::to_string)
    }

    /// When the entry was changed here.
    fn changed_at(&self, cx: &mut TestAppContext, title: &str) -> chrono::NaiveDateTime {
        self.app.state.update(cx, |state, _| {
            let database = state.document_for_test().database();
            let entry = database.entry(id_of(database, title)).expect("the entry");
            entry.times.last_modification.expect("a time")
        })
    }

    /// Types a name for "Mailbox" and saves it, while the other program gives
    /// it another one in the same second. So nothing says which is newer.
    pub(super) fn both_name_it(&self, cx: &mut TestAppContext) {
        self.app.edit_entry(cx, "Mailbox");
        self.app.typed(cx, "X");
        self.app.begins_to_save(cx);
        let at = self.changed_at(cx, "MailboxX");
        self.another_program(|theirs| change(theirs, "Mailbox", "Post", at));
    }

    /// Answers the one question on the page.
    fn choose(&self, cx: &mut TestAppContext, side: Side) {
        let app = &self.app;
        assert!(asks_on_the_page(app, cx) && !app.is_editing(cx));
        app.wait(cx, QUESTION_RESTS);
        app.presses(cx, Press::Answer(side));
        cx.run_until_parked();
    }
}

fn asks_on_the_page(app: &App, cx: &mut TestAppContext) -> bool {
    matches!(app.apart(cx), Some(Apart::Differences(_)))
}

const BOTH_CHANGED: EditorState = EditorState::NotSaved(SaveTrouble::BothChanged);

/// The form stays until somebody goes to the question, from its own button.
/// Then the entry has the version they have chosen, and nothing asks again.
fn the_page_shows_the_choice(side: Side, name: &str, cx: &mut TestAppContext) {
    let saved = Saved::with_a_file(cx);
    let app = &saved.app;
    saved.both_name_it(cx);
    cx.run_until_parked();
    assert_eq!((app.overlay(cx), app.apart(cx)), (Overlay::None, None));
    assert_eq!(app.form(cx, |form| form.state), BOTH_CHANGED);
    let words = app.form(cx, Editor::save_words);
    assert_eq!(words, Some(tr!("save.choose")));
    app.wait(cx, QUESTION_RESTS);
    app.keys(cx, "cmd-s");
    saved.choose(cx, side);
    assert_eq!(app.titles(cx)[1], name);
    assert_eq!(saved.titles()[1], name);
    // Nobody has touched this field here, so it is theirs with either answer.
    assert_eq!(saved.user_of(name).as_deref(), Some("theirs"));
    app.wait(cx, QUESTION_RESTS);
    app.keys(cx, "enter");
    assert_eq!(app.shown(cx), Some(app.id(cx, name)));
    app.wait(cx, QUESTION_RESTS);
    app.keys(cx, "cmd-e");
    assert!(app.is_editing(cx), "the keyboard is where it should be");
}

#[gpui::test]
fn the_form_waits_for_the_choice(cx: &mut TestAppContext) {
    the_page_shows_the_choice(Side::Local, "MailboxX", cx);
}

#[gpui::test]
fn the_other_version_can_be_chosen(cx: &mut TestAppContext) {
    the_page_shows_the_choice(Side::Remote, "Post", cx);
}

/// The other program has taken its change back, so nobody has to choose any
/// more. Neither the line over the fields nor the foot asks for it while the save
/// runs that puts both together.
#[gpui::test]
fn nothing_asks_for_a_choice_once_there_is_none(cx: &mut TestAppContext) {
    let saved = Saved::with_a_file(cx);
    let app = &saved.app;
    let before = std::fs::read(saved.there()).expect("the file");
    saved.both_name_it(cx);
    cx.run_until_parked();
    assert_eq!(app.form(cx, |form| form.state), BOTH_CHANGED);
    let at = saved.changed_at(cx, "MailboxX");
    std::fs::write(saved.there(), before).expect("the file");
    saved.another_program(|theirs| change(theirs, "Alarm", "Bell", at));
    let seen = Rc::new(RefCell::new(Vec::new()));
    let sees = Rc::clone(&seen);
    let view = app.view.clone();
    let _watch = cx.update(|cx| {
        // The view has heard of it first.
        cx.observe(&app.state, move |state, cx| {
            let view = view.read(cx);
            let state = state.read(cx);
            let form = view.editor.as_ref().filter(|form| form.is_on_its_way());
            let both_changed = state.save_trouble() == Some(SaveTrouble::BothChanged);
            if let Some(form) = form.filter(|_| both_changed) {
                let vault = state.open_vault().expect("a vault").id();
                let vault = OpenVaultId::of(vault.session()).expect("a vault");
                let is_asked = state.differences(vault).is_some();
                let foot = view.vm.sidebar().expect("a sidebar").sync;
                sees.borrow_mut()
                    .push((is_asked, form.failure(None).is_some(), foot));
            }
        })
    });
    app.state.update(cx, |state, cx| state.save_on_request(cx));
    cx.run_until_parked();
    let seen = seen.take();
    assert!(seen.iter().any(|(is_asked, ..)| *is_asked));
    assert!(seen.iter().any(|(is_asked, ..)| !is_asked));
    for (is_asked, line, foot) in seen {
        assert_eq!(line, is_asked, "the line stays while there is a choice");
        let says = if is_asked {
            SyncState::NotSaved
        } else {
            SyncState::Saving
        };
        assert_eq!(foot, says);
    }
    assert_eq!(saved.titles(), ["Bell", "MailboxX", "Savings!"]);
}

/// The form of "Mailbox", with a user typed after a save that failed because
/// another program has changed the entry too.
fn typed_after_the_save(cx: &mut TestAppContext) -> Saved {
    let saved = Saved::with_a_file(cx);
    let app = &saved.app;
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.begins_to_save(cx);
    // A time nobody can have written yet decides nothing, whenever the next
    // save is.
    let someday = saved.changed_at(cx, "MailboxX") + chrono::TimeDelta::days(30);
    saved.another_program(|theirs| change(theirs, "Mailbox", "Post", someday));
    app.with(cx, |view, _, _| {
        let editor = view.editor.as_mut().expect("the form");
        editor.session.set_text(EntryField::Username, "nora");
        editor.touched = true;
    });
    saved
}

/// Whoever types on while the file is written is not interrupted. The form
/// says what is the matter. Its button saves what they typed first, and then
/// leads to the question.
#[gpui::test]
fn the_question_waits_for_who_types_on(cx: &mut TestAppContext) {
    let saved = typed_after_the_save(cx);
    let app = &saved.app;
    assert_eq!(app.overlay(cx), Overlay::None);
    assert_eq!(app.form(cx, |form| form.state), BOTH_CHANGED);
    assert_eq!(app.value(cx, EntryField::Username), "nora");
    assert!(app.form(cx, |form| form.failure(None)).is_some());

    // The button in the sidebar leads to the question, and not over the form
    // while that has something to lose.
    let words = |cx: &mut TestAppContext| app.form(cx, Editor::save_words);
    assert_eq!(words(cx), Some(tr!("main.edit.save")));
    app.with(cx, |view, window, cx| {
        view.about_the_failed_save(window, cx)
    });
    cx.run_until_parked();
    assert!(app.asks_to_save(cx));
    app.answers(cx, "cmd-s");
    assert!(!app.asks_to_save(cx) && app.is_editing(cx));
    assert_eq!(words(cx), Some(tr!("save.choose")));
    app.wait(cx, QUESTION_RESTS);
    app.tap(cx, "enter");
    saved.choose(cx, Side::Local);
    assert_eq!(saved.titles(), ["Alarm", "MailboxX", "Savings!"]);
    assert_eq!(saved.user_of("MailboxX").as_deref(), Some("nora"));
}

/// "Save" in the form takes what was typed first, and asks nothing about it.
#[gpui::test]
fn what_was_typed_is_saved_before_the_differences(cx: &mut TestAppContext) {
    let saved = typed_after_the_save(cx);
    let app = &saved.app;
    app.wait(cx, QUESTION_RESTS);
    app.keys(cx, "cmd-s");
    assert!(!app.asks_to_save(cx) && app.is_editing(cx));
    assert!(!app.form(cx, |form| form.touched));
    let words = app.form(cx, Editor::save_words);
    assert_eq!(words, Some(tr!("save.choose")));
}

/// The question is about another entry, and the form of this one leads there as
/// well: nothing gets into the file before. What was saved here is lost with
/// neither answer.
#[gpui::test]
fn the_question_can_be_about_another_entry(cx: &mut TestAppContext) {
    let saved = Saved::with_a_file(cx);
    let app = &saved.app;
    let alarm = app.id(cx, "Alarm");
    app.state.update(cx, |state, _| {
        let document = state.document_for_test();
        let renamed = document.change_entry(alarm.as_str(), |entry| entry.title = "Siren".into());
        renamed.expect("the entry is there");
    });
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.begins_to_save(cx);
    let at = saved.changed_at(cx, "Siren");
    saved.another_program(|theirs| change(theirs, "Alarm", "Bell", at));
    cx.run_until_parked();
    assert_eq!(app.form(cx, |form| form.state), BOTH_CHANGED);
    app.wait(cx, QUESTION_RESTS);
    app.keys(cx, "cmd-s");
    saved.choose(cx, Side::Remote);
    assert_eq!(app.titles(cx), ["Bell", "MailboxX", "Savings!"]);
    assert_eq!(saved.titles(), ["Bell", "MailboxX", "Savings!"]);
}

/// Whoever goes on with something else leaves the question where it is, and the
/// change stays in the open vault.
#[gpui::test]
fn leaving_the_question_loses_nothing(cx: &mut TestAppContext) {
    let saved = Saved::with_a_file(cx);
    let app = &saved.app;
    saved.both_name_it(cx);
    cx.run_until_parked();
    app.keys(cx, "cmd-n");
    assert!(app.form(cx, |form| form.session.is_new()));
    app.keys(cx, "escape");
    assert_eq!(app.titles(cx), ["Alarm", "MailboxX", "Savings!"]);
    assert_eq!(app.unsaved(cx), 1);
    app.with(cx, |view, window, cx| {
        view.about_the_failed_save(window, cx)
    });
    assert!(asks_on_the_page(app, cx));
}
