//! A field that was changed here and elsewhere: what each answer puts into the
//! form, and what the next save writes.

use super::*;
use crate::keepass::FieldQuestion;

impl Bench {
    fn elsewhere(&mut self, change: impl FnOnce(&mut EntryDraft)) {
        let document = self.state.document_for_test();
        document
            .change_entry(&self.entry, change)
            .expect("the entry");
    }

    /// What the save asks about. Without a question it is done.
    fn save(&mut self, editor: &mut EditSession) -> Vec<FieldQuestion> {
        let (fields, folder) = (editor.to_save(), editor.folder().to_string());
        let document = self.state.document_for_test();
        let saved = document.save_editing(&mut editor.editing, &fields, &folder, None, false);
        match saved {
            Ok(EditOutcome::Ask(questions)) => questions,
            Ok(EditOutcome::Done(_)) => Vec::new(),
            Ok(EditOutcome::Deleted(_)) => panic!("nobody has deleted it"),
            Err(error) => panic!("it can be saved: {error}"),
        }
    }

    fn in_vault(&mut self) -> EntryDraft {
        let document = self.state.document_for_test();
        let entry = document.open_entry(&self.entry).expect("the entry");
        entry.fields().clone()
    }

    fn extras(&mut self) -> Vec<(String, String)> {
        let extras = self.in_vault().custom_fields;
        let extras = extras.iter().map(|it| (it.key.clone(), it.value.clone()));
        extras.collect()
    }
}

fn asked(questions: &[FieldQuestion]) -> Vec<EntryField> {
    questions.iter().map(|it| it.field.clone()).collect()
}

/// An entry whose only extra field has blanks around its name, as another
/// program can write it.
fn with_blanks_in_a_name() -> Bench {
    let mut bench = bench();
    let document = bench.state.document_for_test();
    let mut database = document.database().clone();
    let id = crate::keepass::repository::find_entry_id(&database, &bench.entry);
    let mut entry = database
        .entry_mut(id.expect("the entry"))
        .expect("the entry");
    for key in ["Portal", "Empty"] {
        entry.fields.remove(key);
    }
    entry.set_unprotected(" Code ", "1");
    let changed = crate::keepass::DecodedDatabase::new(database, document.known_icons());
    document.replace_database(changed);
    bench
}

fn pair(key: &str, value: &str) -> (String, String) {
    (key.into(), value.into())
}

/// The extra field with this name. The vault has them in an order of its own.
fn extra_in<'a>(entry: &'a mut EntryDraft, name: &str) -> &'a mut CustomField {
    let mut extras = entry.custom_fields.iter_mut();
    extras.find(|it| it.key == name).expect("the field")
}

/// A value from elsewhere can have line breaks where the field shows none, and
/// look like what was typed. What was typed is written.
#[test]
fn keeping_mine_writes_what_was_typed() {
    let mut bench = bench();
    let mut editor = bench.editor();
    editor.set_text(EntryField::Title, "Untitled");
    editor.set_text(EntryField::Username, "ab");
    editor.set_text(EntryField::Notes, "ab");
    bench.elsewhere(|entry| {
        entry.title = String::new();
        entry.username = "a\nb".into();
        entry.notes = "a\r\nb".into();
    });
    let questions = bench.save(&mut editor);
    let fields = [EntryField::Title, EntryField::Username, EntryField::Notes];
    assert_eq!(asked(&questions), fields);
    for question in &questions {
        editor.answer(question, false);
    }
    assert_eq!(asked(&bench.save(&mut editor)), []);
    let now = bench.in_vault();
    assert_eq!(now.title, "Untitled");
    assert_eq!(now.username, "ab");
    assert_eq!(now.notes, "ab");
}

/// The other value goes into the vault as it is, and not as a field shows it.
#[test]
fn the_other_value_keeps_its_line_breaks() {
    let mut bench = bench();
    let mut editor = bench.editor();
    editor.set_text(EntryField::Notes, "typed here");
    editor.set_text(key("Portal"), "typed here");
    bench.elsewhere(|entry| {
        entry.notes = "one\r\ntwo".into();
        extra_in(entry, "Portal").value = "three\nfour\n".into();
    });
    let questions = bench.save(&mut editor);
    assert_eq!(asked(&questions), [EntryField::Notes, key("Portal")]);
    for question in &questions {
        editor.answer(question, true);
    }
    assert_eq!(asked(&bench.save(&mut editor)), []);
    let mut now = bench.in_vault();
    assert_eq!(now.notes, "one\r\ntwo");
    assert_eq!(extra_in(&mut now, "Portal").value, "three\nfour\n");
}

/// Two names can differ by the blanks around them only.
#[test]
fn an_answer_reaches_the_field_it_was_asked_about() {
    let mut bench = with_blanks_in_a_name();
    let mut editor = bench.editor();
    editor.add_extra(extra("Code", "2"));
    bench.elsewhere(|entry| entry.custom_fields.push(extra("Code", "3")));
    let questions = bench.save(&mut editor);
    assert_eq!(asked(&questions), [key("Code")]);
    editor.answer(&questions[0], true);
    assert_eq!(asked(&bench.save(&mut editor)), []);
    assert_eq!(bench.extras(), [pair(" Code ", "1"), pair("Code", "3")]);

    // Another name here, another value there.
    let mut bench = with_blanks_in_a_name();
    let mut editor = bench.editor();
    editor.set_extra(0, extra("Code", "1"));
    bench.elsewhere(|entry| entry.custom_fields[0].value = "2".into());
    // The name without its blanks is the same name, so it is no other field.
    let questions = bench.save(&mut editor);
    assert_eq!(asked(&questions), [key(" Code ")]);
    editor.answer(&questions[0], true);
    assert_eq!(asked(&bench.save(&mut editor)), []);
    assert_eq!(bench.extras(), [pair(" Code ", "2"), pair("Code", "1")]);

    // Both are there. One is removed here and changed there.
    let mut bench = with_blanks_in_a_name();
    bench.elsewhere(|entry| entry.custom_fields.push(extra("Code", "1")));
    let mut editor = bench.editor();
    let rows = &editor.fields().custom_fields;
    let row = rows.iter().position(|extra| extra.key == "Code");
    editor.remove_extra(row.expect("its row"));
    bench.elsewhere(|entry| extra_in(entry, "Code").value = "3".into());
    let questions = bench.save(&mut editor);
    assert_eq!(asked(&questions), [key("Code")]);
    assert!(questions[0].removed_here);
    editor.answer(&questions[0], true);
    assert_eq!(asked(&bench.save(&mut editor)), []);
    assert_eq!(bench.extras(), [pair(" Code ", "1"), pair("Code", "3")]);
}

/// Taking the other value takes its protection, in the form and in the vault.
/// If that goes away elsewhere before the save, it is nobody's change here.
#[test]
fn the_other_value_comes_with_its_protection() {
    let secret = |protected| {
        let mut field = extra("Portal", "secret");
        field.protected = protected;
        field
    };
    for goes_away in [false, true] {
        let mut bench = bench();
        let mut editor = bench.editor();
        editor.set_text(EntryField::Password, "typed here");
        editor.set_text(key("Portal"), "south");
        bench.elsewhere(|entry| {
            entry.password = Zeroizing::new("from elsewhere".into());
            *extra_in(entry, "Portal") = secret(true);
        });
        let questions = bench.save(&mut editor);
        assert_eq!(asked(&questions), [EntryField::Password, key("Portal")]);
        editor.answer(&questions[1], true);
        assert!(editor.fields().custom_fields.contains(&secret(true)));
        if goes_away {
            bench.elsewhere(|entry| *extra_in(entry, "Portal") = secret(false));
        }
        let questions = bench.save(&mut editor);
        assert_eq!(asked(&questions), [EntryField::Password], "still open");
        editor.answer(&questions[0], false);
        assert_eq!(asked(&bench.save(&mut editor)), []);
        let now = extra_in(&mut bench.in_vault(), "Portal").clone();
        assert!(now == secret(!goes_away));
    }
}
