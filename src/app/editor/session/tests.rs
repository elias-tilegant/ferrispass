use std::path::PathBuf;

use super::*;
use crate::app::AppState;
use crate::domain::{VaultGroup, VaultSnapshot};
use crate::keepass::VaultDocument;
use crate::keepass::password_rule::RuleKind;

fn extra(key: &str, value: &str) -> CustomField {
    CustomField {
        key: key.into(),
        value: value.into(),
        protected: false,
    }
}

fn in_file() -> EntryDraft {
    EntryDraft {
        title: "Mail".into(),
        username: "alice".into(),
        password: Zeroizing::new("in the file".into()),
        url: "https://mail.example".into(),
        notes: "one".into(),
        tags: vec!["work".into(), "mail".into()],
        otp: Zeroizing::new("JBSWY3DPEHPK3PXP".into()),
        expires: Some(NaiveDate::default().and_time(NaiveTime::MIN) + chrono::Days::new(20_000)),
        custom_fields: vec![extra("Portal", "north"), extra("Empty", "")],
        files: Vec::new(),
    }
}

struct Bench {
    state: AppState,
    root: String,
    other: String,
    entry: String,
}

fn bench() -> Bench {
    let mut document = VaultDocument::new(
        keepass::Database::new(),
        VaultSnapshot::new(VaultGroup::default()),
        "pw".into(),
        None,
    );
    let root = document.database().root().id().to_string();
    let other = document.create_group(&root, "Other").expect("a folder");
    let entry = document.create_entry(&root, &in_file()).expect("an entry");
    let mut state = AppState::default();
    state.open_for_test(PathBuf::from("/nonexistent/editor.kdbx"), document);
    Bench {
        state,
        root,
        other,
        entry,
    }
}

impl Bench {
    fn editor(&self) -> EditSession {
        self.state.open_editor(&self.entry).expect("the entry")
    }
}

const FIELDS: [EntryField; 6] = [
    EntryField::Title,
    EntryField::Username,
    EntryField::Password,
    EntryField::Url,
    EntryField::Notes,
    EntryField::OneTimeCode,
];

fn key(name: &str) -> EntryField {
    EntryField::Extra(name.into())
}

/// Each place counts once, typing it back by hand takes it off the count, and
/// so does its arrow, which touches nothing else.
#[test]
fn every_place_counts_once_until_it_is_back() {
    let bench = bench();
    let mut editor = bench.editor();
    assert_eq!(editor.changes(), []);
    assert!(!editor.has_changes());

    let mut fields: Vec<EntryField> = FIELDS.to_vec();
    fields.extend([key("Portal"), key("SAP_CLIENT")]);
    let was: Vec<_> = fields.iter().map(|field| editor.text(field)).collect();
    for (count, field) in fields.iter().enumerate() {
        editor.set_text(field, "x");
        editor.set_text(field, "xy");
        assert_eq!(editor.changes().len(), count + 1, "{field:?}");
        assert!(editor.is_changed(&field.clone().into()), "{field:?}");
    }
    let all = editor.changes().len();
    editor.set_folder(&bench.other);
    editor.set_tags(vec!["work".into()]);
    assert_eq!(editor.changes().len(), all + 2);
    assert!(editor.is_changed(&EntryField::Folder.into()));
    assert!(editor.is_changed(&FormField::Tags));

    for (left, (field, was)) in fields.iter().zip(&was).enumerate() {
        let mut by_hand = bench.editor();
        by_hand.set_text(field, "xy");
        by_hand.set_text(field, was);
        assert_eq!(by_hand.changes(), [], "{field:?} typed back");
        editor.take_back(&field.clone().into());
        assert_eq!(editor.text(field), *was, "{field:?}");
        assert_eq!(editor.changes().len(), all + 1 - left, "{field:?}");
    }
    editor.take_back(&FormField::Tags);
    editor.take_back(&EntryField::Folder.into());
    assert_eq!(editor.changes(), []);
    assert_eq!(editor.fields(), editor.fields_in_file());
    assert_eq!(editor.folder(), bench.root);
}

/// The end of a day depends on where one is.
#[test]
fn an_entry_is_valid_until_the_day_is_over() {
    let day = NaiveDate::from_ymd_opt(2027, 1, 31).expect("a day");
    let east = chrono::FixedOffset::east_opt(3600).expect("a zone");
    let end = end_of_day(day, &east);
    assert_eq!(end.to_string(), "2027-01-31 22:59:59");
}

#[test]
fn the_expiry_is_one_change_by_its_day() {
    let bench = bench();
    let expires = FormField::from(EntryField::Expires);
    let mut editor = bench.editor();
    let was = editor.valid_until().expect("it expires");
    editor.set_valid_until(was.succ_opt());
    assert_eq!(editor.valid_until(), was.succ_opt());
    assert_eq!(editor.changes(), std::slice::from_ref(&expires));
    editor.set_valid_until(Some(was));
    assert_eq!(editor.changes(), [], "the time of the day is another one");
    editor.set_valid_until(None);
    assert_eq!(editor.valid_until(), None);
    assert_eq!(editor.changes(), std::slice::from_ref(&expires));
    editor.take_back(&expires);
    assert_eq!(editor.fields(), editor.fields_in_file());
}

#[test]
fn tags_in_another_order_are_no_change() {
    let bench = bench();
    let mut editor = bench.editor();
    editor.set_tags(vec!["mail".into(), "work".into()]);
    assert_eq!(editor.changes(), []);
    editor.set_tags(vec!["mail".into(), "mail".into()]);
    assert_eq!(editor.changes(), [FormField::Tags]);
}

/// An emptied field of a kind is none, so it does not stay behind without a
/// value. One the file has empty stays as it is.
#[test]
fn an_emptied_extra_field_goes_away() {
    let bench = bench();
    let mut editor = bench.editor();
    editor.set_text(key("SAP_CLIENT"), "100");
    editor.set_text(key("SAP_CLIENT"), "");
    editor.set_text(key("Empty"), "x");
    editor.set_text(key("Empty"), "");
    assert_eq!(editor.changes(), []);
    editor.set_text(key("Portal"), "");
    assert_eq!(editor.changes(), [key("Portal").into()]);
    assert!(editor.fields().value(&key("Portal")).is_none());
}

#[test]
fn an_extra_field_keeps_its_protection_while_it_is_typed() {
    let bench = bench();
    let mut editor = bench.editor();
    let row = editor.row_of("Portal").expect("the field");
    let mut hidden = extra("Portal", "north");
    hidden.protected = true;
    editor.set_extra(row, hidden);
    assert_eq!(editor.changes(), [key("Portal").into()], "covered now");
    editor.set_text(key("Portal"), "south");
    let value = editor.fields().value(&key("Portal")).expect("the field");
    assert!(value.protected);
}

/// A new name is one change, also with blanks around it, and its arrow brings
/// the old one back. A new name with a new value is two.
#[test]
fn an_extra_field_with_another_name_is_one_change() {
    let bench = bench();
    for (name, value, count) in [
        ("Gate", "north", 1),
        (" Gate ", "north", 1),
        ("Gate", "x", 2),
    ] {
        let mut editor = bench.editor();
        let row = editor.row_of("Portal").expect("the field");
        editor.set_extra(row, extra(name, value));
        let changes = editor.changes();
        assert_eq!(changes.len(), count, "{name:?}, {value:?}: {changes:?}");
        assert!(changes.contains(&key("Gate").into()));
        for change in &changes {
            editor.take_back(change);
        }
        assert_eq!(editor.changes(), []);
        assert_eq!(editor.text(key("Portal")).as_str(), "north");
    }
}

#[test]
fn a_row_can_be_added_and_removed() {
    let bench = bench();
    let mut editor = bench.editor();
    let row = editor.add_extra(extra("", ""));
    assert_eq!(editor.changes(), [], "it has no name yet");
    editor.set_extra(row, extra("Gate", "x"));
    assert_eq!(editor.changes(), [key("Gate").into()]);
    editor.remove_extra(row);
    assert_eq!(editor.changes(), []);
    editor.remove_extra(99);
    editor.set_extra(99, extra("Gate", "x"));
    assert_eq!(editor.changes(), []);
}

/// The rule belongs to the password it made, and to no other.
#[test]
fn a_rolled_password_is_known_until_another_one_is_there() {
    let bench = bench();
    let rule = PasswordRule::new(RuleKind::Mixed);
    let password = FormField::from(EntryField::Password);
    let typed = |editor: &mut EditSession| editor.set_text(EntryField::Password, "typed");
    let taken_back = |editor: &mut EditSession| editor.take_back(&password);
    let ways: [&dyn Fn(&mut EditSession); 2] = [&typed, &taken_back];
    for way in ways {
        let mut editor = bench.editor();
        editor.roll_password(rule);
        assert_eq!(editor.rolled(), Some(rule));
        assert_eq!(editor.changes(), std::slice::from_ref(&password));
        let same = editor.text(EntryField::Password);
        editor.set_text(EntryField::Password, &same);
        assert_eq!(
            editor.rolled(),
            Some(rule),
            "the field only told what it has"
        );
        way(&mut editor);
        assert_eq!(editor.rolled(), None);
    }
}

#[test]
fn a_new_entry_counts_from_nothing() {
    let bench = bench();
    let editor = bench.state.open_new_editor(EditKind::Login, &bench.other);
    let mut editor = editor.expect("the vault is open");
    assert!(editor.is_new());
    assert_eq!(editor.entry_id(), None);
    assert_eq!(editor.folder(), bench.other);
    assert_eq!(editor.changes(), []);
    editor.set_text(EntryField::Title, "New");
    editor.set_folder(&bench.root);
    assert_eq!(editor.changes().len(), 2);
    editor.take_back(&EntryField::Folder.into());
    assert_eq!(editor.folder(), bench.other);
}

/// "The other one" is in the form afterwards and no change, "mine" stays a
/// change.
#[test]
fn an_answer_decides_what_is_in_the_form() {
    let bench = bench();
    let value = |text: &str| {
        Some(FieldValue {
            text: Zeroizing::new(text.into()),
            protected: false,
        })
    };
    for (field, theirs) in [
        (EntryField::Password, value("theirs")),
        (EntryField::Folder, value(&bench.other)),
        (key("Portal"), None),
    ] {
        for take_other in [true, false] {
            let mut editor = bench.editor();
            editor.roll_password(PasswordRule::new(RuleKind::Mixed));
            editor.set_folder("somewhere");
            editor.set_text(key("Portal"), "mine");
            let question = FieldQuestion {
                field: field.clone(),
                theirs: theirs.clone(),
                removed_here: false,
                secret: false,
            };
            editor.answer(&question, take_other);
            let is_changed = editor.is_changed(&field.clone().into());
            assert_eq!(is_changed, !take_other, "{field:?}");
            assert_eq!(editor.changes().len(), if take_other { 2 } else { 3 });
            let password_is_mine = field != EntryField::Password || !take_other;
            assert_eq!(editor.rolled().is_some(), password_is_mine);
        }
    }
}

#[test]
fn a_session_prints_no_value() {
    let bench = bench();
    let mut editor = bench.editor();
    editor.set_text(key("Portal"), "south");
    let printed = format!("{editor:?} {:?}", editor.changes());
    for (at, secret) in ["in the file", "alice", "Portal", "south", "JBSW", "mail"]
        .into_iter()
        .enumerate()
    {
        assert!(!printed.contains(secret), "number {at}");
    }
}
