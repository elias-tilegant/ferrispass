use std::collections::HashMap;

use keepass::db::{AutoType, Color, CustomDataItem, CustomDataValue, Entry, Icon, Value, fields};

use super::super::random::Dice;
use super::super::tests::{Bench, bench};
use super::*;
use crate::domain::CustomField;
use crate::keepass::document::{EditOutcome, Editing, EntryField, FAVORITE_TAG};
use crate::keepass::merge::GENERATED_CUSTOM_DATA;

const ENDING: &str = " - Copy";

impl VaultDocument {
    /// Copies an entry as an editor does in which nobody changes anything.
    pub(crate) fn save_a_copy(
        &mut self,
        entry_id: &str,
        ending: &str,
    ) -> Result<String, MutationError> {
        let copy = self.copy_of(entry_id, ending)?;
        let (mine, folder) = (copy.fields(), copy.folder());
        let mut editing = Editing::of_a_copy(copy);
        save(self, &mut editing, &mine, &folder)
    }
}

/// What of an entry somebody can see or notice, apart from its times.
#[derive(Clone, PartialEq)]
struct Looks {
    fields: HashMap<String, Value<String>>,
    tags: Vec<String>,
    expiry: (Option<bool>, Option<chrono::NaiveDateTime>),
    autotype: Option<AutoType>,
    colors: [Option<Color>; 2],
    override_url: Option<String>,
    quality_check: Option<bool>,
    custom_data: HashMap<String, CustomDataItem>,
    icon: Option<Icon>,
    files: Vec<(String, Value<Vec<u8>>)>,
    versions: usize,
}

fn entry_of(doc: &VaultDocument, entry: &str) -> Entry {
    let id = find_entry_id(&doc.database, entry).expect("the entry");
    Entry::clone(&doc.database.entry(id).expect("the entry"))
}

fn looks(doc: &VaultDocument, entry: &str) -> Looks {
    let id = find_entry_id(&doc.database, entry).expect("the entry");
    let there = doc.database.entry(id).expect("the entry");
    let files = there.named_attachments();
    let mut files: Vec<_> = files
        .map(|(name, file)| (name.to_string(), file.data.clone()))
        .collect();
    files.sort_by(|(one, _), (other, _)| one.cmp(other));
    let entry = entry_of(doc, entry);
    let versions = entry.history.as_ref();
    Looks {
        fields: entry.fields.clone(),
        tags: entry.tags.clone(),
        expiry: (entry.times.expires, entry.times.expiry),
        autotype: entry.autotype.clone(),
        colors: [&entry.foreground_color, &entry.background_color].map(Clone::clone),
        override_url: entry.override_url.clone(),
        quality_check: entry.quality_check,
        custom_data: entry.custom_data.clone(),
        icon: entry.icon().cloned(),
        files,
        versions: versions.map_or(0, |versions| versions.get_entries().len()),
    }
}

/// How a copy looks of an entry that looks like this.
fn copied(source: &Looks) -> Looks {
    let mut copy = source.clone();
    let title = source.fields.get(fields::TITLE);
    let text = title.map_or("", |title| title.get());
    let text = format!("{text}{ENDING}");
    let is_protected = title.is_some_and(Value::is_protected);
    let title = if is_protected {
        Value::protected(text)
    } else {
        Value::unprotected(text)
    };
    copy.fields.insert(fields::TITLE.into(), title);
    copy.custom_data.retain(|key, _| {
        !GENERATED_CUSTOM_DATA.contains(&key.as_str())
            && !key.starts_with("FerrisPass.Answer.")
            && !key.starts_with("FerrisPass.Stayed.")
    });
    copy.versions = 0;
    copy
}

fn plugin_data(value: &str) -> CustomDataItem {
    CustomDataItem {
        value: Some(CustomDataValue::String(value.into())),
        last_modification_time: None,
    }
}

/// Gives the entry some of all that one can have.
fn fill(bench: &mut Bench, dice: &mut Dice) {
    let picture = vec![dice.below(250) as u8; 4];
    let id = find_entry_id(&bench.doc.database, &bench.entry).expect("the entry");
    let mut entry = bench.doc.database.entry_mut(id).expect("the entry");
    entry.fields.clear();
    let names = [
        fields::TITLE,
        fields::USERNAME,
        fields::PASSWORD,
        fields::URL,
        fields::NOTES,
        fields::OTP,
        "SAP_SID",
        "Card Number",
        "PIN",
        " with blanks ",
        "with blanks",
        "  ",
    ];
    for name in names {
        let text = ["", " x ", "some text", "ssh://root@host:22", "one\ntwo"][dice.below(5)];
        match dice.below(3) {
            0 => {}
            1 => entry.set_protected(name, text),
            _ => entry.set_unprotected(name, text),
        }
    }
    let tags = ["Work", FAVORITE_TAG, "work", " "];
    let tags = tags.iter().filter(|_| dice.one_in(2));
    entry.tags = tags.map(|tag| tag.to_string()).collect();
    let day = |days| chrono::DateTime::from_timestamp(days * 86_400, 0).expect("a day");
    entry.times.expires = [None, Some(false), Some(true)][dice.below(3)];
    entry.times.expiry = dice
        .one_in(2)
        .then(|| day(dice.below(40_000) as i64).naive_utc());
    entry.autotype = dice.one_in(2).then(|| AutoType {
        enabled: dice.one_in(2),
        default_sequence: Some("{PASSWORD}{ENTER}".into()),
        ..AutoType::default()
    });
    let red = Color { r: 200, g: 0, b: 0 };
    entry.foreground_color = dice.one_in(2).then(|| red.clone());
    entry.background_color = dice.one_in(2).then_some(red);
    entry.override_url = dice.one_in(2).then(|| "cmd://x".to_string());
    entry.quality_check = [None, Some(false), Some(true)][dice.below(3)];
    let data = [
        "_LAST_MODIFIED",
        "KPXC_RANDOM_SLUG",
        "Plugin.Setting",
        "FerrisPass.Answer.1766000000",
        "FerrisPass.Stayed.1766000000",
        "FerrisPass.Later",
    ];
    let data = data.iter().filter(|_| dice.one_in(2));
    entry.custom_data = data
        .map(|key| (key.to_string(), plugin_data("value")))
        .collect();
    match dice.below(4) {
        0 => entry.set_icon_none(),
        1 => entry.set_icon_builtin(dice.below(69)),
        _ => {
            entry.set_icon_custom_new(picture);
        }
    }
    for name in ["a.pdf", "b.txt"] {
        let contents = name.as_bytes().to_vec();
        let contents = match dice.below(3) {
            0 => continue,
            1 => Value::unprotected(contents),
            _ => Value::protected(contents),
        };
        entry.add_attachment(name, contents);
    }
    bench.doc.refresh_snapshot();
    if dice.one_in(2) {
        bench.star();
    }
    bench.doc.note_in_file(bench.doc.generation());
}

/// Saves the copy with `mine` in the form.
fn save(
    doc: &mut VaultDocument,
    editing: &mut Editing,
    mine: &EntryDraft,
    folder: &str,
) -> Result<String, MutationError> {
    let done = doc.save_editing(editing, mine, folder, None, false)?;
    let EditOutcome::Done(done) = done else {
        panic!("a new entry has no questions");
    };
    Ok(done.new_entry.expect("it is a new one"))
}

/// The form for a copy, as an editor opens it.
fn form_of_a_copy(bench: &Bench) -> (Editing, EntryDraft, String) {
    let copy = bench.doc.copy_of(&bench.entry, ENDING).expect("a copy");
    let (mine, folder) = (copy.fields(), copy.folder());
    (Editing::of_a_copy(copy), mine, folder)
}

/// An entry with something of everything that no form shows.
fn full() -> Bench {
    let mut bench = bench();
    let id = find_entry_id(&bench.doc.database, &bench.entry).expect("the entry");
    let mut entry = bench.doc.database.entry_mut(id).expect("the entry");
    entry.set_protected(fields::TITLE, "Mail");
    entry.set_protected("PIN", "4711");
    entry.set_unprotected("Room", "12");
    entry.override_url = Some("cmd://x".into());
    entry.quality_check = Some(false);
    entry.foreground_color = Some(Color { r: 200, g: 0, b: 0 });
    entry.autotype = Some(AutoType {
        enabled: false,
        default_sequence: Some("{PASSWORD}{ENTER}".into()),
        ..AutoType::default()
    });
    let item = plugin_data("value");
    entry.custom_data.insert("Plugin.Setting".into(), item);
    entry.set_icon_custom_new(vec![1, 2, 3]);
    entry.add_attachment("letter.pdf", Value::protected(b"letter".to_vec()));
    bench.doc.refresh_snapshot();
    bench.star();
    bench.doc.note_in_file(bench.doc.generation());
    bench
}

#[test]
fn a_copy_saved_without_a_change_has_everything_of_the_entry() {
    for run in 0..500 {
        let mut dice = Dice(run);
        let mut bench = bench();
        fill(&mut bench, &mut dice);
        let source = looks(&bench.doc, &bench.entry);
        let pictures = bench.doc.database.num_custom_icons();

        let before = bench.doc.generation();
        let (mut editing, mine, folder) = form_of_a_copy(&bench);
        assert_eq!(bench.doc.generation(), before, "run {run}: it is there");
        let new = save(&mut bench.doc, &mut editing, &mine, &folder).expect("it is saved");
        assert!(looks(&bench.doc, &new) == copied(&source), "run {run}");
        assert!(looks(&bench.doc, &bench.entry) == source, "run {run}");
        assert_eq!(bench.doc.database.num_custom_icons(), pictures, "run {run}");
        let shown = bench.doc.snapshot().find_entry_group_id(&new);
        assert_eq!(shown.as_ref(), Some(&bench.folder), "run {run}");
    }
}

/// A sync can do anything to the other entry while the form is open. What gets
/// saved is what the form shows, and what it does not show is of that time.
#[test]
fn what_becomes_of_the_other_entry_is_no_change_of_the_copy() {
    type Change = fn(&mut Bench);
    let changes: [(&str, Change); 5] = [
        ("changed", |bench| {
            let id = find_entry_id(&bench.doc.database, &bench.entry).expect("the entry");
            let mut entry = bench.doc.database.entry_mut(id).expect("the entry");
            entry.set_unprotected(fields::USERNAME, "somebody else");
            entry.set_unprotected("PIN", "0000");
            entry.set_unprotected("New", "elsewhere");
            entry.tags.clear();
            entry.override_url = None;
            entry.quality_check = None;
            entry.foreground_color = None;
            entry.autotype = None;
            entry.custom_data.clear();
            entry.history = None;
            entry.remove_attachment_by_name("letter.pdf");
            entry.set_icon_builtin(4);
            bench.doc.refresh_snapshot();
        }),
        ("moved", |bench| {
            let root = bench.doc.database.root().id().to_string();
            bench.doc.move_entry(&bench.entry, &root).expect("moved");
        }),
        ("in the trash", |bench| {
            bench.doc.delete_entry(&bench.entry).expect("deleted");
        }),
        ("deleted for good", |bench| {
            let deleted = bench.doc.delete_entry_permanent(&bench.entry);
            deleted.expect("deleted");
        }),
        ("deleted with its picture", |bench| {
            let deleted = bench.doc.delete_entry_permanent(&bench.entry);
            deleted.expect("deleted");
            assert_eq!(bench.doc.database.num_custom_icons(), 0);
        }),
    ];
    for (what, change) in changes {
        let mut bench = full();
        let expected = copied(&looks(&bench.doc, &bench.entry));
        let (mut editing, mine, folder) = form_of_a_copy(&bench);
        change(&mut bench);
        let new = save(&mut bench.doc, &mut editing, &mine, &folder).expect("it is saved");

        let entry = entry_of(&bench.doc, &new);
        let Some(Icon::Custom(picture)) = entry.icon() else {
            panic!("{what}: the picture is gone");
        };
        let picture = bench.doc.database.custom_icon(*picture);
        assert_eq!(picture.expect("a picture").data, [1, 2, 3], "{what}");
        // The vault may have given it another number.
        let new_looks = Looks {
            icon: expected.icon.clone(),
            ..looks(&bench.doc, &new)
        };
        assert!(new_looks == expected, "{what}");
        let shown = bench.doc.snapshot().find_entry_group_id(&new);
        assert_eq!(shown.as_ref(), Some(&bench.folder), "{what}");
    }
}

/// What somebody typed is written, and what they left alone keeps what no form
/// shows about it.
#[test]
fn the_form_is_written_over_the_copy() {
    let mut bench = full();
    let source = looks(&bench.doc, &bench.entry);
    let (mut editing, mut mine, _) = form_of_a_copy(&bench);
    mine.title = "Second mailbox".into();
    mine.put(&EntryField::Password, None);
    mine.password = zeroize::Zeroizing::new("another".into());
    mine.custom_fields.retain(|field| field.key != "Room");
    mine.custom_fields.push(CustomField {
        key: " Floor ".into(),
        value: "3".into(),
        protected: false,
    });
    mine.tags = vec!["Private".into()];
    let photo = zeroize::Zeroizing::new(b"photo".to_vec());
    let photo = EntryFile::new("photo.png", photo).expect("a file");
    mine.files = vec![photo.clone()];
    let files = bench.doc.database.num_attachments();
    let day = chrono::DateTime::from_timestamp(2_000_000_000, 0).expect("a day");
    mine.expires = Some(day.naive_utc());
    let root = bench.doc.database.root().id().to_string();
    let new = save(&mut bench.doc, &mut editing, &mine, &root).expect("it is saved");

    let mut expected = copied(&source);
    let title = Value::protected("Second mailbox");
    expected.fields.insert(fields::TITLE.into(), title);
    let password = Value::protected("another");
    expected.fields.insert(fields::PASSWORD.into(), password);
    expected.fields.remove("Room");
    let floor = Value::unprotected("3");
    expected.fields.insert("Floor".into(), floor);
    expected.tags = vec!["Private".into()];
    expected.files = vec![("photo.png".into(), photo.value())];
    expected.expiry = (Some(true), Some(day.naive_utc()));
    assert!(looks(&bench.doc, &new) == expected);
    assert!(looks(&bench.doc, &bench.entry) == source);
    assert_eq!(bench.doc.database.num_attachments(), files + 1);
    let shown = bench.doc.snapshot().find_entry_group_id(&new);
    assert_eq!(shown.as_ref(), Some(&root));
}

/// Half of a copy would be in the next save, and no list would show it.
#[test]
fn what_is_refused_leaves_nothing_in_the_vault() {
    let mut bench = full();
    let (mut editing, mine, folder) = form_of_a_copy(&bench);
    let expected = copied(&looks(&bench.doc, &bench.entry));
    let is_as_before = |bench: &Bench, before: (u64, usize)| {
        let now = (bench.doc.generation(), bench.doc.database.num_entries());
        assert_eq!(now, before);
        assert!(!bench.doc.has_unsaved_edits());
    };
    let root = bench.doc.database.root().id().to_string();
    let gone = bench.doc.create_group(&root, "Gone").expect("a folder");
    bench.doc.delete_group(&gone).expect("deleted");
    let before = (bench.doc.generation(), bench.doc.database.num_entries());

    let refused = save(&mut bench.doc, &mut editing, &mine, &gone);
    assert!(matches!(refused, Err(MutationError::GroupInRecycleBin)));
    is_as_before(&bench, before);
    let refused = save(&mut bench.doc, &mut editing, &mine, "no folder");
    assert!(matches!(refused, Err(MutationError::GroupNotFound)));
    is_as_before(&bench, before);

    let mut twice = mine.clone();
    twice.custom_fields.push(twice.custom_fields[0].clone());
    let refused = save(&mut bench.doc, &mut editing, &twice, &folder);
    assert!(matches!(refused, Err(MutationError::FieldNameTwice)));
    is_as_before(&bench, before);

    // The editor still has all of it.
    let new = save(&mut bench.doc, &mut editing, &mine, &folder).expect("it is saved");
    assert!(looks(&bench.doc, &new) == expected);
}

#[test]
fn an_entry_that_no_editor_can_show_has_no_copy() {
    let mut bench = full();
    bench.doc.delete_entry(&bench.entry).expect("deleted");
    let refused = bench.doc.copy_of(&bench.entry, ENDING);
    assert!(matches!(refused, Err(MutationError::EntryInRecycleBin)));
    let refused = bench.doc.copy_of("no entry", ENDING);
    assert!(matches!(refused, Err(MutationError::EntryNotFound)));

    let mut bench = full();
    let id = find_entry_id(&bench.doc.database, &bench.entry).expect("the entry");
    let mut entry = bench.doc.database.entry_mut(id).expect("the entry");
    entry.set_unprotected(fields::NOTES, "x".repeat(1_000_001));
    bench.doc.refresh_snapshot();
    let refused = bench.doc.copy_of(&bench.entry, ENDING);
    assert!(matches!(refused, Err(MutationError::TooMuchToEdit)));
}

/// The file did not take it, and somebody gave it up. The form shows the copy
/// again, and the next save has to have all of it as well.
#[test]
fn a_copy_that_was_given_up_can_be_saved_once_more() {
    let mut bench = full();
    let expected = copied(&looks(&bench.doc, &bench.entry));
    let before = bench.doc.database.num_entries();
    let (mut editing, mine, folder) = form_of_a_copy(&bench);
    save(&mut bench.doc, &mut editing, &mine, &folder).expect("it is saved");
    assert!(editing.is_unsaved());
    bench.doc.discard_editing(&mut editing).expect("given up");
    assert_eq!(bench.doc.database.num_entries(), before);
    assert!(editing.in_vault().is_none());

    let new = save(&mut bench.doc, &mut editing, &mine, &folder).expect("it is saved");
    assert!(looks(&bench.doc, &new) == expected);
    // Once more on top of that, which is one entry and no earlier version.
    let mut mine = mine;
    mine.title = "Second mailbox".into();
    let again = bench
        .doc
        .save_editing(&mut editing, &mine, &folder, None, false);
    assert!(matches!(again, Ok(EditOutcome::Done(done)) if done.fields_changed));
    let title = Value::protected("Second mailbox");
    let mut expected = expected;
    expected.fields.insert(fields::TITLE.into(), title);
    assert!(looks(&bench.doc, &new) == expected);
    assert_eq!(bench.doc.database.num_entries(), before + 1);
}

/// The times of the other entry are about that one.
#[test]
fn a_copy_is_new() {
    let mut bench = full();
    let root = bench.doc.database.root().id();
    let id = find_entry_id(&bench.doc.database, &bench.entry).expect("the entry");
    let mut entry = bench.doc.database.entry_mut(id).expect("the entry");
    let long_ago = chrono::DateTime::from_timestamp(1_000_000_000, 0).expect("a day");
    let long_ago = Some(long_ago.naive_utc());
    entry.times.creation = long_ago;
    entry.times.last_modification = long_ago;
    entry.times.location_changed = long_ago;
    entry.previous_parent_group = Some(root);
    bench.doc.refresh_snapshot();
    let (mut editing, mine, folder) = form_of_a_copy(&bench);
    let new = save(&mut bench.doc, &mut editing, &mine, &folder).expect("it is saved");
    let entry = entry_of(&bench.doc, &new);
    for time in [
        entry.times.creation,
        entry.times.last_modification,
        entry.times.location_changed,
    ] {
        assert!(time > long_ago);
    }
    assert_eq!(entry.previous_parent_group, None);
}

#[test]
fn a_copy_prints_nothing_of_what_it_holds() {
    let bench = full();
    let (editing, _, _) = form_of_a_copy(&bench);
    let printed = format!("{editing:?}");
    assert!(printed.contains("EntryCopy { .. }"), "{printed}");
    for text in ["Mail", "4711", "PIN", "in the file", "letter"] {
        assert!(!printed.contains(text), "{printed}");
    }
}
