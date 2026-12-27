mod answers;
mod copies;

use std::path::PathBuf;

use super::super::testing::{editor, new_editor, system};
use super::*;
use crate::app::AppState;
use crate::domain::{VaultGroup, VaultSnapshot};
use crate::keepass::password_rule::RuleKind;
use crate::keepass::{EditOutcome, VaultDocument};
use crate::launch::sap::KEY_HOST;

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
        standard_icon: None,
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

/// The star of an entry is a tag in the file. Nobody typed it, and nobody may
/// take it away by emptying the field.
#[test]
fn the_star_is_not_among_the_tags() {
    let tags = ["mail", "favorite", "work"].map(str::to_string).to_vec();
    let mut editor = editor(&EntryDraft {
        tags: tags.clone(),
        ..in_file()
    });
    let text = |editor: &EditSession| editor.text(FormField::Tags).to_string();
    assert_eq!(text(&editor), "mail, work");
    for (at, (typed, saved, is_change)) in [
        ("mail, work", vec!["mail", "favorite", "work"], false),
        ("work, mail", vec!["mail", "favorite", "work"], false),
        (
            "mail, work, FAVORITE",
            vec!["mail", "favorite", "work"],
            false,
        ),
        ("mail", vec!["mail", "favorite"], true),
        (
            "work, new, old",
            vec!["work", "favorite", "new", "old"],
            true,
        ),
        ("", vec!["favorite"], true),
    ]
    .into_iter()
    .enumerate()
    {
        editor.set_text(FormField::Tags, typed);
        assert_eq!(editor.fields().tags, saved, "number {at}");
        assert_eq!(
            editor.is_changed(&FormField::Tags),
            is_change,
            "number {at}"
        );
    }
    assert_eq!(text(&editor), "");
    editor.take_back(&FormField::Tags);
    assert_eq!(editor.fields().tags, tags);

    // Without a star, the word sets one, as it does in other apps.
    let mut editor = bench().editor();
    editor.set_text(FormField::Tags, "Favorite, mail, favorite");
    assert_eq!(text(&editor), "Favorite, mail");
    assert_eq!(editor.changes(), [FormField::Tags]);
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
    for (at, (name, value, count)) in [
        ("Gate", "north", 1),
        (" Gate ", "north", 1),
        ("Gate", "x", 2),
    ]
    .into_iter()
    .enumerate()
    {
        let mut editor = bench.editor();
        let row = editor.row_of("Portal").expect("the field");
        editor.set_extra(row, extra(name, value));
        let changes = editor.changes();
        assert_eq!(changes.len(), count, "number {at}: {changes:?}");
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
    for field in [EntryField::Password, EntryField::Folder, key("Portal")] {
        for take_other in [true, false] {
            let mut bench = bench();
            let mut editor = bench.editor();
            editor.roll_password(PasswordRule::new(RuleKind::Mixed));
            editor.set_text(key("Portal"), "mine");
            let document = bench.state.document_for_test();
            let mine = document.create_group(&bench.root, "Mine");
            editor.set_folder(&mine.expect("a folder"));
            let changed = match &field {
                EntryField::Folder => document.move_entry(&bench.entry, &bench.other),
                EntryField::Password => document.change_entry(&bench.entry, |fields| {
                    fields.password = Zeroizing::new("theirs".into());
                }),
                _ => document.change_entry(&bench.entry, |fields| {
                    fields.custom_fields.retain(|extra| extra.key != "Portal");
                }),
            };
            changed.expect("the entry");
            let (fields, folder) = (editor.to_save(), editor.folder().to_string());
            let saved = document.save_editing(&mut editor.editing, &fields, &folder, None, false);
            let Ok(EditOutcome::Ask(questions)) = saved else {
                panic!("both have changed it: {saved:?}");
            };
            assert_eq!(questions.len(), 1);
            assert_eq!(questions[0].field, field);

            editor.answer(&questions[0], take_other);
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
    editor.set_text(EntryField::Expires, "31/97");
    let printed = format!("{editor:?} {:?}", editor.changes());
    let secrets = [
        "in the file",
        "alice",
        "Portal",
        "south",
        "JBSW",
        "mail",
        "31/97",
    ];
    for (at, secret) in secrets.into_iter().enumerate() {
        assert!(!printed.contains(secret), "number {at}");
    }
}

/// Blanks around a name are dropped when it is saved, so the row has that name
/// already.
#[test]
fn an_extra_field_goes_by_the_name_it_will_have() {
    let file = EntryDraft {
        title: "Mail".into(),
        custom_fields: vec![extra("Foo", "old")],
        ..EntryDraft::default()
    };
    let rows = |editor: &EditSession| {
        let rows = editor.fields().custom_fields.iter();
        rows.map(|row| (row.key.clone(), row.value.clone()))
            .collect::<Vec<_>>()
    };
    let foo = |text: &str| ("Foo".to_string(), text.to_string());
    let typed = || {
        let mut editor = editor(&file);
        editor.set_extra(0, extra(" Foo ", "new"));
        assert_eq!(editor.text(key("Foo")).as_str(), "new");
        assert_eq!(editor.changes(), [key("Foo").into()]);
        editor
    };
    let mut back = typed();
    back.take_back(&key("Foo").into());
    assert_eq!(rows(&back), [foo("old")]);

    for theirs in [Some("theirs"), None] {
        let mut asked = typed();
        let question = FieldQuestion {
            field: key("Foo"),
            theirs: theirs.map(|text| FieldValue {
                text: Zeroizing::new(text.into()),
                protected: false,
            }),
            removed_here: false,
            secret: false,
        };
        asked.answer(&question, true);
        assert_eq!(rows(&asked), Vec::from_iter(theirs.map(foo)));
    }

    // A second row with the name of the first goes when that is taken back.
    let mut twice = editor(&file);
    twice.add_extra(extra("Foo ", "other"));
    twice.add_extra(extra("Bar", "1"));
    twice.add_extra(extra("Bar", "2"));
    for name in ["Foo", "Bar"] {
        twice.take_back(&key(name).into());
    }
    assert_eq!(rows(&twice), [foo("old")]);
    assert!(!twice.has_changes());

    // An entry from another program can have both, and then they are two.
    let mut database = keepass::Database::new();
    let mut root = database.root_mut();
    let mut entry = root.add_entry();
    entry.set_unprotected(" Foo", "1");
    entry.set_unprotected("Foo", "2");
    let id = entry.id().to_string();
    let mut both = super::super::testing::editor_in(database, &id);
    assert_eq!(both.fields().custom_fields.len(), 2);
    both.set_extra(0, extra(" Foo", "x"));
    assert_eq!(both.text(key(" Foo")).as_str(), "x");
    assert_eq!(both.text(key("Foo")).as_str(), "2");
    assert_eq!(both.changes(), [key(" Foo").into()]);
    both.take_back(&key(" Foo").into());
    assert!(!both.has_changes());
}

/// Emptying one field of a system and filling another with the same text is no
/// new name for the first.
#[test]
fn a_value_that_went_into_another_field_is_two_changes() {
    let mut nhp = editor(&system());
    nhp.set_text(key(KEY_HOST), "");
    nhp.set_text(key("SAP_LINE"), "sap.example.com");
    let changes = nhp.changes();
    assert_eq!(changes, [key(KEY_HOST).into(), key("SAP_LINE").into()]);

    // An own field that goes, and a field of a system with the same value.
    let mut own = editor(&EntryDraft {
        title: "Mail".into(),
        username: "alice".into(),
        custom_fields: vec![extra("Line", "db02")],
        ..EntryDraft::default()
    });
    own.remove_extra(0);
    own.set_kind(EditKind::Sap);
    own.set_text(key("SAP_LINE"), "db02");
    assert_eq!(own.changes(), [key("Line").into(), key("SAP_LINE").into()]);

    // The other way round.
    let mut nhp = editor(&system());
    nhp.set_text(key(KEY_HOST), "");
    nhp.add_extra(extra("Old host", "sap.example.com"));
    let changes = nhp.changes();
    assert_eq!(changes, [key("Old host").into(), key(KEY_HOST).into()]);
}

/// Other programs write what they like into a date.
#[test]
fn no_date_in_a_file_is_too_far_away() {
    for expires in [NaiveDateTime::MAX, NaiveDateTime::MIN] {
        let mut odd = editor(&EntryDraft {
            title: "Mail".into(),
            ..EntryDraft::default()
        });
        odd.form.fields.expires = Some(expires);
        assert!(odd.valid_until().is_some());
        odd.set_valid_until(odd.valid_until());
        odd.set_valid_until(None);
        for hours in [-12, 14] {
            let zone = chrono::FixedOffset::east_opt(hours * 3600).expect("a zone");
            let day = day_of(&expires, &zone);
            assert!((day - expires.date()).num_days().abs() <= 1);
        }
    }
    for day in [NaiveDate::MAX, NaiveDate::MIN] {
        let mut odd = new_editor(EditKind::Login);
        odd.set_valid_until(Some(day));
    }
}

/// A zone where the clocks went from 23:30 to 00:30 on the first of March.
#[derive(Clone, Debug)]
struct ShortDay;

impl TimeZone for ShortDay {
    type Offset = chrono::FixedOffset;

    fn from_offset(_: &Self::Offset) -> Self {
        Self
    }

    fn offset_from_local_date(&self, day: &NaiveDate) -> chrono::LocalResult<Self::Offset> {
        self.offset_from_local_datetime(&day.and_time(NaiveTime::MIN))
    }

    fn offset_from_local_datetime(
        &self,
        local: &NaiveDateTime,
    ) -> chrono::LocalResult<Self::Offset> {
        let hours = |hours: i32| chrono::FixedOffset::east_opt(hours * 3600).expect("a zone");
        let gap = march(1).and_hms_opt(23, 30, 0).expect("a time");
        if *local < gap {
            chrono::LocalResult::Single(hours(1))
        } else if *local >= gap + TimeDelta::hours(1) {
            chrono::LocalResult::Single(hours(2))
        } else {
            chrono::LocalResult::None
        }
    }

    fn offset_from_utc_date(&self, day: &NaiveDate) -> Self::Offset {
        self.offset_from_utc_datetime(&day.and_time(NaiveTime::MIN))
    }

    fn offset_from_utc_datetime(&self, utc: &NaiveDateTime) -> Self::Offset {
        let is_after = *utc >= march(1).and_hms_opt(22, 30, 0).expect("a time");
        chrono::FixedOffset::east_opt(if is_after { 7200 } else { 3600 }).expect("a zone")
    }
}

fn march(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2027, 3, day).expect("a day")
}

#[test]
fn a_day_the_clocks_cut_short_ends_within_itself() {
    for (day, hour, minute) in [(1, 22, 29), (2, 21, 59)] {
        let end = end_of_day(march(day), &ShortDay);
        let expected = march(day).and_hms_opt(hour, minute, 59).expect("a time");
        assert_eq!(end, expected);
        assert_eq!(day_of(&end, &ShortDay), march(day));
    }
}

/// Choosing another kind writes nothing by itself. It is a change once the
/// fields tell it.
#[test]
fn a_kind_that_is_not_saved_is_no_change() {
    let mut mail = editor(&in_file());
    assert_eq!(mail.kind(), EditKind::Login);
    mail.set_kind(EditKind::Remote);
    assert!(!mail.has_changes());
    mail.set_text(key("REMOTE_CLIENT"), "Citrix");
    let expected = [FormField::Kind, key("REMOTE_CLIENT").into()];
    assert_eq!(mail.changes(), expected);
}

fn card(expires: Option<NaiveDateTime>) -> EntryDraft {
    EntryDraft {
        title: "Everyday".into(),
        expires,
        custom_fields: vec![extra("Number", "4000 0012"), extra("PIN", "4711")],
        ..EntryDraft::default()
    }
}

/// The month on a card stands for its last day, and one the file has already
/// is no change, whatever day of it the file names.
#[test]
fn a_card_is_valid_until_the_end_of_a_month() {
    let expires = FormField::from(EntryField::Expires);
    let day = |year, month, day| NaiveDate::from_ymd_opt(year, month, day).expect("a day");
    let mut plain = editor(&card(None));
    assert_eq!(plain.kind(), EditKind::Card);
    assert_eq!(plain.text(&expires).as_str(), "");
    plain.set_text(&expires, "11/29");
    assert_eq!(plain.valid_until(), Some(day(2029, 11, 30)));
    assert_eq!(plain.changes(), std::slice::from_ref(&expires));
    assert_eq!(
        plain.fields().expires,
        Some(end_of_day(day(2029, 11, 30), &Local))
    );
    plain.set_text(&expires, " ");
    assert_eq!(plain.valid_until(), None);
    assert!(!plain.has_changes());

    let on_the_ninth = end_of_day(day(2029, 11, 9), &Local);
    let mut dated = editor(&card(Some(on_the_ninth)));
    assert_eq!(dated.text(&expires).as_str(), "11/29");
    for same in ["11/29", "11/2029", " 11 / 29"] {
        dated.set_text(&expires, same);
        assert!(!dated.has_changes(), "{same}");
        assert_eq!(dated.fields().expires, Some(on_the_ninth));
        assert_eq!(dated.text(&expires).as_str(), same, "as it was typed");
    }
    dated.set_text(&expires, "12/29");
    assert_eq!(dated.changes(), std::slice::from_ref(&expires));
    dated.take_back(&expires);
    assert_eq!(dated.text(&expires).as_str(), "11/29");
    assert!(!dated.has_changes());
}

/// While somebody types, it is no month for a moment. That stays in the field,
/// the date in the file stays as well, and nothing can be saved.
#[test]
fn half_a_month_changes_no_date() {
    let expires = FormField::from(EntryField::Expires);
    let in_file = Some(end_of_day(march(14), &Local));
    let mut card = editor(&card(in_file));
    card.set_text(&expires, "11/28");
    card.set_text(&expires, "11/2");
    assert_eq!(card.text(&expires).as_str(), "11/2");
    assert_eq!(card.fields().expires, in_file);
    assert_eq!(card.changes(), std::slice::from_ref(&expires));
    assert!(card.has_no_month());

    // Whatever puts another date there takes the text away.
    let mut others: Vec<(&str, EditSession)> = Vec::new();
    for way in ["taken back", "another kind", "a day", "an answer"] {
        let mut card = editor(&self::card(in_file));
        card.set_text(&expires, "11/2");
        match way {
            "taken back" => card.take_back(&expires),
            "another kind" => card.set_kind(EditKind::Login),
            "a day" => card.set_valid_until(Some(march(14))),
            _ => {
                let question = FieldQuestion {
                    field: EntryField::Expires,
                    theirs: card.fields_in_file().value(&EntryField::Expires),
                    removed_here: false,
                    secret: false,
                };
                card.answer(&question, true);
            }
        }
        others.push((way, card));
    }
    for (way, card) in others {
        assert!(!card.has_no_month(), "{way}");
        assert_ne!(card.text(&expires).as_str(), "11/2", "{way}");
    }
}

/// KeePassDX leaves the number of a card open. A new one is protected here,
/// and one that is there keeps what it has.
#[test]
fn the_secrets_of_a_new_card_are_protected() {
    let protected = |editor: &EditSession, name: &str| {
        let value = editor.fields().value(&key(name));
        value.expect("a value").protected
    };
    let mut new = new_editor(EditKind::Card);
    for name in ["Number", "CVV", "PIN", "Holder"] {
        new.set_text(key(name), "1");
        assert_eq!(protected(&new, name), name != "Holder", "{name}");
    }
    let mut network = new_editor(EditKind::Wifi);
    network.set_text(key("SSID"), "Seven Gulls");
    assert!(!protected(&network, "SSID"));

    let mut there = editor(&card(None));
    there.set_text(key("Number"), "4000 0099");
    assert!(!protected(&there, "Number"));
    there.set_text(key("Number"), "");
    there.set_text(key("Number"), "4000 0099");
    assert!(!protected(&there, "Number"), "typed again");
}

/// The icon is for other programs, and for a card with nothing but a number.
/// It counts as no change, and an entry that exists keeps what it has.
#[test]
fn a_new_card_or_network_gets_its_icon() {
    for (kind, icon) in [
        (EditKind::Wifi, Some(12)),
        (EditKind::Card, Some(37)),
        (EditKind::Login, None),
        (EditKind::Sap, None),
    ] {
        let new = new_editor(kind);
        assert_eq!(new.to_save().standard_icon, icon, "{kind:?}");
        assert!(!new.has_changes());
    }
    let mut library = new_editor(EditKind::Card);
    library.set_text(key("Number"), "0042");
    assert_eq!(library.kind_after_saving(), EditKind::Card);
    // Nobody chose the kind, but the fields say it.
    let mut cabin = new_editor(EditKind::Login);
    cabin.add_extra(extra("SSID", "Seven Gulls"));
    assert_eq!(cabin.to_save().standard_icon, Some(12));

    let mut mail = editor(&in_file());
    mail.set_kind(EditKind::Card);
    mail.set_text(key("Number"), "0042");
    assert_eq!(mail.to_save().standard_icon, None);
    let starred = EntryDraft {
        standard_icon: Some(5),
        ..in_file()
    };
    assert_eq!(editor(&starred).to_save().standard_icon, Some(5));
}

/// Nobody can see that the two that show dots are open in the file, nor change
/// it there. The number can be read, and KeePassDX leaves it open.
#[test]
fn what_shows_dots_on_a_card_is_protected_once_it_is_written() {
    let mut fields = card(None);
    fields.custom_fields.retain(|it| it.key == "Number");
    fields.custom_fields.push(extra("CVV", "123"));
    fields.custom_fields.push(extra("PIN", "4711"));
    let mut there = editor(&fields);
    for name in ["CVV", "PIN"] {
        let now = |editor: &EditSession| {
            let value = editor.to_save().value(&key(name)).expect("a value");
            (value.text.to_string(), value.protected)
        };
        let was = now(&there);
        assert!(there.shows_dots(&key(name).into()));
        there.set_text(key(name), "5678");
        assert_eq!(now(&there), ("5678".to_string(), true), "{name}");
        there.set_text(key(name), "");
        there.set_text(key(name), "5678");
        assert_eq!(now(&there), ("5678".to_string(), true), "{name} again");
        there.set_text(key(name), &was.0);
        assert_eq!(now(&there), was, "as in the file");
        assert!(!there.has_changes());
    }
    // On anything else it is a field somebody gave this name.
    let mut mail = editor(&in_file());
    mail.add_extra(extra("PIN", ""));
    mail.set_text(key("PIN"), "1");
    assert!(!mail.fields().value(&key("PIN")).expect("a value").protected);
}

/// Somebody has typed a name that a system has a field for, and taken it back.
/// The value that is typed there later did not come from another field.
#[test]
fn a_name_that_was_given_up_makes_no_field_a_renamed_one() {
    let line = "SAP_LINE";
    let mut fields = system();
    fields.custom_fields.push(extra("Note1", "sap02"));
    let row_of = |nhp: &EditSession, name: &str| {
        let mut rows = nhp.fields().custom_fields.iter();
        rows.position(|it| it.key == name).expect("the field")
    };
    let renamed_and_back = |nhp: &mut EditSession| {
        nhp.set_extra(row_of(nhp, "Note1"), extra(line, "sap02"));
        assert_eq!(nhp.changes(), [key(line).into()], "one that was renamed");
        nhp.take_back(&key(line).into());
    };
    let added_and_removed = |nhp: &mut EditSession| {
        let row = nhp.add_extra(extra(line, ""));
        nhp.remove_extra(row);
    };
    let ways: [&dyn Fn(&mut EditSession); 2] = [&renamed_and_back, &added_and_removed];
    for (way, change) in ways.into_iter().enumerate() {
        let mut nhp = editor(&fields);
        change(&mut nhp);
        assert!(!nhp.has_changes(), "{way}");
        nhp.remove_extra(row_of(&nhp, "Note1"));
        nhp.set_text(key(line), "sap02");
        let changes = nhp.changes();
        assert!(changes.contains(&key("Note1").into()), "{way}");
        assert!(changes.contains(&key(line).into()), "{way}");
    }
}
