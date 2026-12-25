//! The question which of two versions stays, when another program has changed
//! the file of the vault while an entry is edited.

use ::keepass::db::{Database, fields};
use ::keepass::{DatabaseKey, db::EntryId};

use super::*;
use crate::app::EditorState;
use crate::keepass::SaveTrouble;
use crate::keepass::merge::Side;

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
    fn with_a_file(cx: &mut TestAppContext) -> Self {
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
    fn both_name_it(&self, cx: &mut TestAppContext) {
        self.app.edit_entry(cx, "Mailbox");
        self.app.typed(cx, "X");
        self.app.begins_to_save(cx);
        let at = self.changed_at(cx, "MailboxX");
        self.another_program(|theirs| change(theirs, "Mailbox", "Post", at));
    }

    fn choose(&self, cx: &mut TestAppContext, side: Side) {
        self.app.state.update(cx, |state, cx| {
            assert_eq!(state.overlay(), &Overlay::FileConflict);
            state.set_all_conflict_picks(side, cx);
            state.apply_file_conflict(cx);
        });
        cx.run_until_parked();
    }
}

const BOTH_CHANGED: EditorState = EditorState::NotSaved(SaveTrouble::BothChanged);

/// The question lies over the form, which stays until it has its answer. Then
/// the page shows the version somebody has chosen, and nothing asks again.
fn the_page_shows_the_choice(side: Side, name: &str, cx: &mut TestAppContext) {
    let saved = Saved::with_a_file(cx);
    let app = &saved.app;
    saved.both_name_it(cx);
    cx.run_until_parked();
    assert_eq!(app.overlay(cx), Overlay::FileConflict);
    assert_eq!(app.form(cx, |form| form.state), BOTH_CHANGED);
    saved.choose(cx, side);
    assert_eq!(app.overlay(cx), Overlay::None);
    assert!(!app.is_editing(cx));
    assert_eq!(app.shown(cx), Some(app.id(cx, name)));
    assert_eq!(app.titles(cx)[1], name);
    assert_eq!(saved.titles()[1], name);
    // A field nobody touched here goes along with the choice.
    let theirs = saved.user_of(name).as_deref() == Some("theirs");
    assert_eq!(theirs, side == Side::Remote);
    app.wait(cx, QUESTION_RESTS);
    app.keys(cx, "cmd-e");
    assert!(app.is_editing(cx), "the keyboard is where it should be");
}

#[gpui::test]
fn the_form_waits_for_the_choice(cx: &mut TestAppContext) {
    the_page_shows_the_choice(Side::Local, "MailboxX", cx);
}

#[gpui::test]
fn the_other_version_closes_the_form(cx: &mut TestAppContext) {
    the_page_shows_the_choice(Side::Remote, "Post", cx);
}

/// Whoever types on while the file is written is not interrupted. The form
/// says what is the matter, and the next save asks.
#[gpui::test]
fn the_question_waits_for_who_types_on(cx: &mut TestAppContext) {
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
    assert_eq!(app.overlay(cx), Overlay::None);
    assert_eq!(app.form(cx, |form| form.state), BOTH_CHANGED);
    assert_eq!(app.value(cx, EntryField::Username), "nora");
    assert!(app.form(cx, Editor::failure).is_some());

    // The button in the sidebar leads to the question, and not over the form
    // while that has something to lose.
    app.with(cx, |view, window, cx| {
        view.about_the_failed_save(window, cx)
    });
    cx.run_until_parked();
    assert!(app.asks_to_save(cx));
    app.answers(cx, "cmd-s");
    assert!(!app.asks_to_save(cx));
    saved.choose(cx, Side::Local);
    assert!(!app.is_editing(cx));
    assert_eq!(saved.titles(), ["Alarm", "MailboxX", "Savings!"]);
    assert_eq!(saved.user_of("MailboxX").as_deref(), Some("nora"));
}

/// The question is about another entry, and with its answer the one in the
/// form is gone. Nobody has chosen that, so the form stays and says so.
#[gpui::test]
fn what_the_answer_takes_away_is_said(cx: &mut TestAppContext) {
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
    let later = saved.changed_at(cx, "MailboxX") + chrono::TimeDelta::seconds(5);
    saved.another_program(|theirs| {
        change(theirs, "Alarm", "Bell", at);
        change(theirs, "Mailbox", "Post", later);
    });
    cx.run_until_parked();
    saved.choose(cx, Side::Remote);
    assert_eq!(app.titles(cx), ["Bell", "Post", "Savings!"]);
    let state = app.form(cx, |form| form.state);
    assert_eq!(state, EditorState::Replaced { is_gone: false });
    assert!(app.form(cx, Editor::replaced).is_some());
    assert_eq!(app.value(cx, EntryField::Title), "MailboxX");
}

/// What leads away while the question is on the screen asks where somebody can
/// see it, and the change stays in the open vault.
#[gpui::test]
fn leaving_from_the_question_loses_nothing(cx: &mut TestAppContext) {
    let saved = Saved::with_a_file(cx);
    let app = &saved.app;
    saved.both_name_it(cx);
    cx.run_until_parked();
    assert_eq!(app.overlay(cx), Overlay::FileConflict);
    app.keys(cx, "cmd-n");
    assert_eq!(app.overlay(cx), Overlay::None);
    assert!(app.form(cx, |form| form.session.is_new()));
    app.keys(cx, "escape");
    assert_eq!(app.titles(cx), ["Alarm", "MailboxX", "Savings!"]);
    assert_eq!(app.unsaved(cx), 1, "and the next save asks again");
}
