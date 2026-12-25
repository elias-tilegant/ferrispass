use keepass::Database;

use super::*;
use crate::domain::{VaultGroup, VaultSnapshot};

fn extra(key: &str, value: &str, protected: bool) -> CustomField {
    CustomField {
        key: key.into(),
        value: value.into(),
        protected,
    }
}

/// Sets one of the six fixed fields.
fn set(draft: &mut EntryDraft, field: &EntryField, value: &str) {
    match field {
        EntryField::Title => draft.title = value.into(),
        EntryField::Username => draft.username = value.into(),
        EntryField::Password => draft.password = Zeroizing::new(value.into()),
        EntryField::Url => draft.url = value.into(),
        EntryField::Notes => draft.notes = value.into(),
        EntryField::OneTimeCode => draft.otp = Zeroizing::new(value.into()),
        _ => panic!("not a fixed field"),
    }
}

fn get(draft: &EntryDraft, field: &EntryField) -> String {
    match field {
        EntryField::Title => draft.title.clone(),
        EntryField::Username => draft.username.clone(),
        EntryField::Password => draft.password.to_string(),
        EntryField::Url => draft.url.clone(),
        EntryField::Notes => draft.notes.clone(),
        EntryField::OneTimeCode => draft.otp.to_string(),
        _ => panic!("not a fixed field"),
    }
}

const FIXED: [EntryField; 6] = [
    EntryField::Title,
    EntryField::Username,
    EntryField::Password,
    EntryField::Url,
    EntryField::Notes,
    EntryField::OneTimeCode,
];

fn full_draft() -> EntryDraft {
    EntryDraft {
        title: "Mail".into(),
        username: "alice".into(),
        password: Zeroizing::new("first".into()),
        url: "https://mail.example".into(),
        notes: "one\ntwo".into(),
        tags: vec!["work".into()],
        otp: Zeroizing::new("JBSWY3DPEHPK3PXP".into()),
        expires: None,
        custom_fields: vec![extra("SAP_CLIENT", "100", false)],
        files: Vec::new(),
        standard_icon: None,
    }
}

/// What the entry holds after `merge` was written.
fn written(merge: &EditMerge, current: &EntryDraft) -> EntryDraft {
    let mut result = current.clone();
    for write in &merge.writes {
        match (&write.field, &write.value) {
            (EntryField::Extra(key), value) => {
                result.custom_fields.retain(|field| field.key != *key);
                if let Some(value) = value {
                    result
                        .custom_fields
                        .push(extra(key, &value.text, value.protected));
                }
            }
            (field, value) => set(&mut result, field, &value.as_ref().expect("a value").text),
        }
    }
    if let Some(tags) = &merge.tags {
        result.tags = tags.clone();
    }
    result
}

#[test]
fn each_field_is_written_only_when_this_side_alone_changed_it() {
    // (mine, theirs, what comes of it); the entry opened with "was".
    let table = [
        ("was", "was", Side::Current),
        ("mine", "was", Side::Mine),
        ("was", "theirs", Side::Current),
        ("same", "same", Side::Current),
        ("mine", "theirs", Side::Ask),
        ("", "was", Side::Mine),
        ("was", "", Side::Current),
        ("", "theirs", Side::Ask),
        ("mine", "", Side::Ask),
    ];
    for field in FIXED {
        for (mine_value, their_value, expected) in table {
            let (mut opened, mut mine, mut current) = (full_draft(), full_draft(), full_draft());
            set(&mut opened, &field, "was");
            set(&mut mine, &field, mine_value);
            set(&mut current, &field, their_value);

            let merge = merge_edit(&opened, &mine, &current);
            let case = format!("{field:?}: {mine_value:?} here, {their_value:?} there");
            match expected {
                Side::Current => assert_eq!(merge, EditMerge::default(), "{case}"),
                Side::Mine => {
                    assert!(merge.questions.is_empty(), "{case}");
                    assert_eq!(merge.writes.len(), 1, "{case}: only this field");
                    assert_eq!(
                        get(&written(&merge, &current), &field),
                        mine_value,
                        "{case}"
                    );
                }
                Side::Ask => {
                    assert!(merge.writes.is_empty(), "{case}");
                    let [question] = merge.questions.as_slice() else {
                        panic!("{case}: one question");
                    };
                    assert_eq!(question.field, field, "{case}");
                    let theirs = question.theirs.as_ref().expect("the other value");
                    assert_eq!(theirs.text.as_str(), their_value, "{case}");
                    assert_eq!(
                        question.secret,
                        matches!(field, EntryField::Password | EntryField::OneTimeCode),
                        "{case}"
                    );
                }
            }
        }
    }
}

#[test]
fn an_extra_field_is_compared_by_its_key() {
    type Row = Option<(&'static str, bool)>;
    enum Expect {
        Keep,
        Write(Row),
        Ask { theirs: Row, removed_here: bool },
    }
    use Expect::{Ask, Keep, Write};
    let was: Row = Some(("100", false));
    let table: [(&str, Row, Row, Row, Expect); 14] = [
        (
            "untouched here, changed there",
            was,
            was,
            Some(("200", false)),
            Keep,
        ),
        ("untouched here, removed there", was, was, None, Keep),
        (
            "untouched here, protected there",
            was,
            was,
            Some(("100", true)),
            Keep,
        ),
        ("added there", None, None, was, Keep),
        (
            "changed here",
            was,
            Some(("300", false)),
            was,
            Write(Some(("300", false))),
        ),
        ("removed here", was, None, was, Write(None)),
        ("added here", None, was, None, Write(was)),
        (
            "protected here",
            was,
            Some(("100", true)),
            was,
            Write(Some(("100", true))),
        ),
        (
            "text here, protection there",
            was,
            Some(("300", false)),
            Some(("100", true)),
            Write(Some(("300", true))),
        ),
        (
            "protection here, text there",
            was,
            Some(("100", true)),
            Some(("200", false)),
            Write(Some(("200", true))),
        ),
        (
            "changed on both sides",
            was,
            Some(("300", false)),
            Some(("200", false)),
            Ask {
                theirs: Some(("200", false)),
                removed_here: false,
            },
        ),
        (
            "removed here, changed there",
            was,
            None,
            Some(("200", false)),
            Ask {
                theirs: Some(("200", false)),
                removed_here: true,
            },
        ),
        (
            "changed here, removed there",
            was,
            Some(("300", false)),
            None,
            Ask {
                theirs: None,
                removed_here: false,
            },
        ),
        (
            "added on both sides",
            None,
            Some(("300", false)),
            Some(("200", true)),
            Ask {
                theirs: Some(("200", true)),
                removed_here: false,
            },
        ),
    ];
    let draft = |row: Row| EntryDraft {
        custom_fields: row
            .map(|(value, protected)| extra("SAP_CLIENT", value, protected))
            .into_iter()
            .collect(),
        ..full_draft()
    };
    let value = |row: Row| row.map(|(text, protected)| FieldValue::new(text, protected));
    for (case, opened, mine, current, expected) in table {
        let merge = merge_edit(&draft(opened), &draft(mine), &draft(current));
        let field = EntryField::Extra("SAP_CLIENT".into());
        match expected {
            Keep => assert_eq!(merge, EditMerge::default(), "{case}"),
            Write(row) => assert_eq!(
                merge,
                EditMerge {
                    writes: vec![FieldWrite {
                        field,
                        value: value(row)
                    }],
                    ..EditMerge::default()
                },
                "{case}"
            ),
            Ask {
                theirs,
                removed_here,
            } => {
                assert!(merge.writes.is_empty(), "{case}");
                let [question] = merge.questions.as_slice() else {
                    panic!("{case}: one question");
                };
                assert_eq!(question.field, field, "{case}");
                assert_eq!(question.theirs, value(theirs), "{case}");
                assert_eq!(question.removed_here, removed_here, "{case}");
                let protected = [opened, mine, current]
                    .into_iter()
                    .flatten()
                    .any(|(_, protected)| protected);
                assert_eq!(question.secret, protected, "{case}");
            }
        }
    }
}

#[test]
fn a_row_without_a_key_and_blanks_around_a_key_are_no_change() {
    let opened = EntryDraft {
        custom_fields: vec![extra(" padded ", "1", false), extra("  ", "odd", false)],
        ..full_draft()
    };
    let mut mine = opened.clone();
    // The editor leaves rows without a key out.
    mine.custom_fields = vec![extra(" padded ", "1", false), extra(" New ", "2", false)];
    let merge = merge_edit(&opened, &mine, &opened);
    assert_eq!(
        merge.writes,
        vec![FieldWrite {
            field: EntryField::Extra("New".into()),
            value: Some(FieldValue::new("2", false)),
        }]
    );
}

#[test]
fn tags_are_added_and_taken_away_one_by_one() {
    let list = |tags: &[&str]| tags.iter().map(|tag| tag.to_string()).collect::<Vec<_>>();
    for (opened, mine, current, expected) in [
        (&["a"][..], &["a"][..], &["a", "b"][..], None),
        (&["a"], &["a", "c"], &["a", "b"], Some(&["a", "b", "c"][..])),
        (&["a", "b"], &["b"], &["a", "b", "c"], Some(&["b", "c"])),
        (&["a"], &["a", "b"], &["a", "b"], None),
        // Favorite taken away there, another tag added here.
        (&["Favorite"], &["Favorite", "x"], &[], Some(&["x"])),
        // Two spellings of one tag.
        (&[], &["Bank"], &["BANK"], None),
        (&["bank"], &["Bank"], &["bank", "x"], Some(&["Bank", "x"])),
        // Only the order is different.
        (&["a", "b"], &["b", "a"], &["a", "b"], Some(&["b", "a"])),
    ] {
        assert_eq!(
            merge_tags(&list(opened), &list(mine), &list(current)),
            expected.map(list),
            "{opened:?} opened, {mine:?} here, {current:?} there"
        );
    }
}

/// The same rule as [`merge_tags`], written the short and slow way.
fn merged_one_by_one(opened: &[String], mine: &[String], current: &[String]) -> Vec<String> {
    let find = |tags: &[String], tag: &str| -> Option<String> {
        let mut tags = tags.iter();
        tags.find(|other| other.to_lowercase() == tag.to_lowercase())
            .cloned()
    };
    let kept = current
        .iter()
        .filter_map(|tag| match (find(opened, tag), find(mine, tag)) {
            (Some(_), None) => None,
            (Some(was), Some(now)) if was == *tag => Some(now),
            _ => Some(tag.clone()),
        });
    let added = mine
        .iter()
        .filter(|tag| find(opened, tag).is_none() && find(current, tag).is_none());
    kept.chain(added.cloned()).collect()
}

proptest::proptest! {
    #[test]
    fn tags_changed_on_both_sides_are_put_together(
        opened in proptest::collection::vec("[aAbBcC]", 0..5),
        mine in proptest::collection::vec("[aAbBcC]", 0..5),
        current in proptest::collection::vec("[aAbBcC]", 0..5),
    ) {
        let merged = merge_tags(&opened, &mine, &current).unwrap_or_else(|| current.clone());
        let expected = match decide(&opened, &mine, &current) {
            Side::Current => current,
            Side::Mine => mine,
            Side::Ask => merged_one_by_one(&opened, &mine, &current),
        };
        proptest::prop_assert_eq!(merged, expected);
    }
}

/// A file can have a tag or a field for every few bytes in it.
#[test]
fn many_tags_and_fields_are_saved_in_a_moment() {
    let many = |word: &str| -> Vec<String> {
        (0..20_000)
            .map(|number| format!("{word} {number}"))
            .collect()
    };
    let start = std::time::Instant::now();
    let (opened, mut mine, mut current) = (many("Tag"), many("Tag"), many("Tag"));
    mine.push("here".into());
    current.push("there".into());
    let merged = merge_tags(&opened, &mine, &current).expect("both changed them");
    assert_eq!(merged.len(), 20_002);
    let fields: Vec<CustomField> = many("Field")
        .iter()
        .map(|name| extra(name, "", false))
        .collect();
    check_names(&fields, &[&fields]).expect("every name is there once");
    let taken = start.elapsed();
    assert!(taken.as_secs() < 5, "{taken:?}");
}

fn small_text() -> impl proptest::strategy::Strategy<Value = String> {
    // Few values, so that all three versions meet often.
    proptest::prop_oneof![
        proptest::strategy::Just(String::new()),
        proptest::strategy::Just("a".to_string()),
        proptest::strategy::Just("b".to_string()),
        proptest::strategy::Just("c".to_string()),
    ]
}

fn small_draft() -> impl proptest::strategy::Strategy<Value = EntryDraft> {
    use proptest::strategy::Strategy as _;
    (
        proptest::collection::vec(small_text(), 6),
        proptest::collection::vec(
            proptest::option::of((small_text(), proptest::arbitrary::any::<bool>())),
            3,
        ),
        proptest::sample::subsequence(vec!["Favorite", "x", "y"], 0..=3),
    )
        .prop_map(|(fixed, extras, tags)| {
            let mut draft = EntryDraft {
                tags: tags.into_iter().map(ToString::to_string).collect(),
                custom_fields: ["one", "two", "three"]
                    .iter()
                    .zip(extras)
                    .filter_map(|(key, row)| row.map(|(text, on)| extra(key, &text, on)))
                    .collect(),
                ..EntryDraft::default()
            };
            for (field, value) in FIXED.iter().zip(&fixed) {
                set(&mut draft, field, value);
            }
            draft
        })
}

fn row(draft: &EntryDraft, key: &str) -> Option<(String, bool)> {
    draft
        .custom_fields
        .iter()
        .find(|field| field.key == key)
        .map(|field| (field.value.clone(), field.protected))
}

fn opened_with(fields: &EntryDraft) -> OpenedEntry {
    OpenedEntry {
        entry_id: String::new(),
        group_id: String::new(),
        in_trash: false,
        fields: fields.clone(),
    }
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(4096))]

    /// For any three versions of an entry: a value that differs from the
    /// opened one on either side is in the result, or it is in a question.
    #[test]
    fn no_changed_value_is_lost_without_a_question(
        opened in small_draft(),
        mine in small_draft(),
        current in small_draft(),
    ) {
        let merge = merge_edit(&opened, &mine, &current);
        let result = written(&merge, &current);
        let asked = |field: &EntryField| merge.questions.iter().any(|q| q.field == *field);

        for field in &FIXED {
            let [was, here, there, now] =
                [&opened, &mine, &current, &result].map(|draft| get(draft, field));
            if asked(field) {
                proptest::prop_assert!(here != was && there != was && here != there);
                proptest::prop_assert_eq!(now, there, "nothing is written while it is asked");
                continue;
            }
            if here != was {
                proptest::prop_assert_eq!(&now, &here, "what was typed counts");
            }
            if there != was {
                proptest::prop_assert_eq!(&now, &there, "what changed elsewhere counts");
            }
        }
        for key in ["one", "two", "three"] {
            let [was, here, there, now] =
                [&opened, &mine, &current, &result].map(|draft| row(draft, key));
            let field = EntryField::Extra(key.to_string());
            if asked(&field) {
                proptest::prop_assert!(here != was && there != was && here != there);
                proptest::prop_assert_eq!(now, there);
                continue;
            }
            // Text and protection by themselves, where the field is there in
            // all versions.
            if let (Some(was), Some(here), Some(there)) = (&was, &here, &there) {
                let now = now.expect("the field stays");
                if here.0 != was.0 { proptest::prop_assert_eq!(&now.0, &here.0); }
                if there.0 != was.0 { proptest::prop_assert_eq!(&now.0, &there.0); }
                if here.1 != was.1 { proptest::prop_assert_eq!(now.1, here.1); }
                if there.1 != was.1 { proptest::prop_assert_eq!(now.1, there.1); }
            } else {
                let text = |row: &Option<(String, bool)>| row.as_ref().map(|row| row.0.clone());
                if here != was { proptest::prop_assert_eq!(text(&now), text(&here)); }
                if there != was { proptest::prop_assert_eq!(text(&now), text(&there)); }
            }
        }
        for tag in ["Favorite", "x", "y"] {
            let [was, here, there, now] = [&opened, &mine, &current, &result]
                .map(|draft| draft.tags.iter().any(|other| other == tag));
            if here != was { proptest::prop_assert_eq!(now, here); }
            if there != was { proptest::prop_assert_eq!(now, there); }
        }
    }

    /// An answer settles its question and no other one: "mine" writes what was
    /// typed, "the other one" leaves what is there, and a value that arrives
    /// after the question is never written over unasked.
    #[test]
    fn an_answer_counts_for_the_value_it_was_given_to(
        opened in small_draft(),
        mine in small_draft(),
        current in small_draft(),
        later in small_draft(),
        keep_mine in proptest::arbitrary::any::<bool>(),
    ) {
        let merge = merge_edit(&opened, &mine, &current);
        let mut held = opened_with(&opened);
        let mut mine = mine;
        for question in &merge.questions {
            held.answered(question, !keep_mine);
            if keep_mine {
                continue;
            }
            // What an editor does with "the other one".
            match (&question.field, &question.theirs) {
                (EntryField::Extra(key), None) => {
                    mine.custom_fields.retain(|field| field.key != *key);
                }
                (EntryField::Extra(key), Some(theirs)) => {
                    let was = row(&opened, key).map(|row| row.1);
                    match mine.custom_fields.iter_mut().find(|field| field.key == *key) {
                        Some(field) => {
                            field.value = theirs.text.to_string();
                            if was.is_none_or(|was| was == field.protected) {
                                field.protected = theirs.protected;
                            }
                        }
                        None => mine
                            .custom_fields
                            .push(extra(key, &theirs.text, theirs.protected)),
                    }
                }
                (field, theirs) => {
                    set(&mut mine, field, &theirs.as_ref().expect("a value").text);
                }
            }
        }

        // Nothing changed since: no question is left, and the answer holds.
        let settled = merge_edit(held.fields(), &mine, &current);
        proptest::prop_assert!(settled.questions.is_empty(), "{:?}", settled.questions);
        let result = written(&settled, &current);
        for question in &merge.questions {
            let of = |draft: &EntryDraft| match &question.field {
                EntryField::Extra(key) => row(draft, key).map(|row| row.0),
                field => Some(get(draft, field)),
            };
            let expected = if keep_mine { of(&mine) } else { of(&current) };
            proptest::prop_assert_eq!(of(&result), expected);
        }

        // Something changed since: the later value is there, or asked about.
        let again = merge_edit(held.fields(), &mine, &later);
        let result = written(&again, &later);
        for question in &merge.questions {
            let field = &question.field;
            let of = |draft: &EntryDraft| match field {
                EntryField::Extra(key) => row(draft, key).map(|row| row.0),
                field => Some(get(draft, field)),
            };
            let changed_again = of(&later) != of(&current);
            if changed_again && !again.questions.iter().any(|q| q.field == *field) {
                proptest::prop_assert_eq!(of(&result), of(&later));
            }
            // Whoever took the other field over as it was has no say in its
            // protection either.
            if let EntryField::Extra(key) = field
                && let (Some(now), Some(there), Some(was)) =
                    (row(&mine, key), row(&current, key), row(&later, key))
                && !keep_mine
                && now == there
                && !again.questions.iter().any(|q| q.field == *field)
            {
                proptest::prop_assert_eq!(row(&result, key), Some(was));
            }
        }
    }
}

// -- On the document -----------------------------------------------------

struct Bench {
    doc: VaultDocument,
    work: String,
    personal: String,
    entry: String,
}

fn bench() -> Bench {
    let mut doc = VaultDocument::new(
        Database::new(),
        VaultSnapshot::new(VaultGroup::default()),
        "pw".into(),
        None,
    );
    let root = doc.database.root().id().to_string();
    let work = doc.create_group(&root, "Work").expect("a folder");
    let personal = doc.create_group(&root, "Personal").expect("a folder");
    let entry = doc.create_entry(&work, &full_draft()).expect("an entry");
    Bench {
        doc,
        work,
        personal,
        entry,
    }
}

impl Bench {
    fn fields(&self) -> EntryDraft {
        self.doc
            .open_entry(&self.entry)
            .expect("the entry")
            .fields()
            .clone()
    }

    fn folder(&self) -> String {
        self.doc
            .open_entry(&self.entry)
            .expect("the entry")
            .group_id()
            .to_string()
    }

    fn versions(&self) -> usize {
        let id = find_entry_id(&self.doc.database, &self.entry).expect("the entry");
        self.doc
            .database
            .entry(id)
            .expect("the entry")
            .history
            .as_ref()
            .map_or(0, |history| history.get_entries().len())
    }

    /// A change as a sync brings it: past the editor.
    fn elsewhere(&mut self, change: impl FnOnce(&mut EntryDraft)) {
        self.doc
            .change_entry(&self.entry, change)
            .expect("a change elsewhere");
    }
}

fn done(outcome: EditOutcome) -> EditDone {
    match outcome {
        EditOutcome::Done(done) => done,
        other => panic!("the edit is saved: {other:?}"),
    }
}

#[test]
fn a_change_elsewhere_survives_an_edit_of_another_field() {
    let mut bench = bench();
    let opened = bench.doc.open_entry(&bench.entry).expect("the entry");
    let mut mine = opened.fields().clone();
    mine.notes = "call before noon".into();

    bench.elsewhere(|entry| {
        entry.password = Zeroizing::new("from elsewhere".into());
        entry.custom_fields.push(extra("SAP_SYSNR", "00", false));
        entry.tags.push("Favorite".into());
    });
    let before = bench.versions();
    let outcome = bench.doc.save_edit(&opened, &mine, None, None);

    assert!(done(outcome.expect("saved")).fields_changed);
    let now = bench.fields();
    assert_eq!(now.password.as_str(), "from elsewhere");
    assert_eq!(now.notes, "call before noon");
    assert_eq!(now.tags, ["work", "Favorite"]);
    assert_eq!(now.custom_fields.len(), 2);
    assert_eq!(bench.versions(), before + 1, "one version in the history");
}

#[test]
fn a_question_writes_nothing_and_its_answer_writes_that_field() {
    for keep_mine in [true, false] {
        let mut bench = bench();
        let mut opened = bench.doc.open_entry(&bench.entry).expect("the entry");
        let mut mine = opened.fields().clone();
        mine.password = Zeroizing::new("typed here".into());
        mine.username = "bob".into();
        bench.elsewhere(|entry| entry.password = Zeroizing::new("from elsewhere".into()));

        let before = (bench.fields(), bench.versions());
        let EditOutcome::Ask(questions) = bench
            .doc
            .save_edit(&opened, &mine, None, None)
            .expect("a question")
        else {
            panic!("two passwords need a question");
        };
        assert_eq!(questions.len(), 1);
        assert!(
            before == (bench.fields(), bench.versions()),
            "not even the user name is written before the answer"
        );

        opened.answered(&questions[0], !keep_mine);
        if !keep_mine {
            mine.password = questions[0].theirs.clone().expect("the other value").text;
        }
        let outcome = bench.doc.save_edit(&opened, &mine, None, None);
        done(outcome.expect("saved"));
        let expected = if keep_mine {
            "typed here"
        } else {
            "from elsewhere"
        };
        assert_eq!(bench.fields().password.as_str(), expected);
        assert_eq!(bench.fields().username, "bob");
    }
}

#[test]
fn a_change_between_the_answer_and_the_write_is_asked_about_again() {
    let mut bench = bench();
    let mut opened = bench.doc.open_entry(&bench.entry).expect("the entry");
    let mut mine = opened.fields().clone();
    mine.password = Zeroizing::new("typed here".into());
    bench.elsewhere(|entry| entry.password = Zeroizing::new("second".into()));
    let Ok(EditOutcome::Ask(questions)) = bench.doc.save_edit(&opened, &mine, None, None) else {
        panic!("a question");
    };

    bench.elsewhere(|entry| entry.password = Zeroizing::new("third".into()));
    opened.answered(&questions[0], false);
    let Ok(EditOutcome::Ask(questions)) = bench.doc.save_edit(&opened, &mine, None, None) else {
        panic!("the answer was about another password");
    };
    let theirs = questions[0].theirs.as_ref().expect("the other value");
    assert_eq!(theirs.text.as_str(), "third");
    assert_eq!(bench.fields().password.as_str(), "third");
}

#[test]
fn an_edit_that_changed_nothing_leaves_no_trace() {
    let mut bench = bench();
    let opened = bench.doc.open_entry(&bench.entry).expect("the entry");
    let (before, generation) = (bench.versions(), bench.doc.generation());
    let outcome = bench
        .doc
        .save_edit(&opened, opened.fields(), Some(&bench.work), None);
    assert!(!done(outcome.expect("nothing to do")).wrote());
    assert_eq!(bench.versions(), before);
    assert_eq!(bench.doc.generation(), generation);
}

fn time(day: u64) -> Option<NaiveDateTime> {
    let first = chrono::DateTime::UNIX_EPOCH.naive_utc();
    Some(first + chrono::Days::new(day))
}

/// `None` is an entry that never expires, and as much an answer as a date.
#[test]
fn the_expiry_is_written_when_this_side_alone_changed_it() {
    let table = [
        (time(1), time(1), Side::Current),
        (time(2), time(1), Side::Mine),
        (None, time(1), Side::Mine),
        (time(1), time(3), Side::Current),
        (time(3), time(3), Side::Current),
        (time(2), time(3), Side::Ask),
        (None, time(3), Side::Ask),
        (time(2), None, Side::Ask),
    ];
    for (mine_value, their_value, expected) in table {
        let with = |expires| EntryDraft {
            expires,
            ..full_draft()
        };
        let merge = merge_edit(&with(time(1)), &with(mine_value), &with(their_value));
        let case = format!("{mine_value:?} here, {their_value:?} there");
        let times = |value: &Option<FieldValue>| value.as_ref().and_then(FieldValue::time);
        match expected {
            Side::Current => assert_eq!(merge, EditMerge::default(), "{case}"),
            Side::Mine => {
                assert!(merge.questions.is_empty(), "{case}");
                assert_eq!(merge.writes.len(), 1, "{case}");
                assert_eq!(merge.writes[0].field, EntryField::Expires, "{case}");
                assert_eq!(times(&merge.writes[0].value), mine_value, "{case}");
            }
            Side::Ask => {
                assert!(merge.writes.is_empty(), "{case}");
                assert_eq!(merge.questions.len(), 1, "{case}");
                let question = &merge.questions[0];
                assert_eq!(question.field, EntryField::Expires, "{case}");
                assert_eq!(times(&question.theirs), their_value, "{case}");
                assert_eq!(question.removed_here, mine_value.is_none(), "{case}");
                let mut taken = with(mine_value);
                taken.put(&question.field, question.theirs.clone());
                assert_eq!(taken.expires, their_value, "{case}");
            }
        }
    }
}

/// Fields, tags, expiry and folder are one change of the entry, so they are
/// one earlier version and one step of its clock.
#[test]
fn everything_changed_at_once_leaves_one_earlier_version() {
    let mut bench = bench();
    let opened = bench.doc.open_entry(&bench.entry).expect("the entry");
    let before = bench.versions();
    let mut mine = opened.fields().clone();
    mine.password = Zeroizing::new("second".into());
    mine.notes = "three".into();
    mine.custom_fields[0].value = "200".into();
    mine.tags = vec!["home".into()];
    mine.expires = time(20_000);
    let personal = bench.personal.clone();
    let saved = bench.doc.save_edit(&opened, &mine, Some(&personal), None);
    assert!(done(saved.expect("it works")).wrote());
    assert_eq!(bench.versions(), before + 1);
    assert_eq!(bench.fields(), mine);
    assert_eq!(bench.folder(), personal);
}

/// Other programs write a date into every entry, also into one that never
/// expires. It means nothing there, and it stays when an entry stops expiring.
#[test]
fn a_date_that_does_not_count_is_left_alone() {
    let mut bench = bench();
    let id = find_entry_id(&bench.doc.database, &bench.entry).expect("the entry");
    let times = |bench: &Bench| {
        let entry = bench.doc.database.entry(id).expect("the entry");
        (entry.times.expires, entry.times.expiry)
    };
    for expires in [Some(false), None] {
        let mut entry = bench.doc.database.entry_mut(id).expect("the entry");
        entry.times.expires = expires;
        entry.times.expiry = time(7);
        assert_eq!(bench.fields().expires, None);
        let opened = bench.doc.open_entry(&bench.entry).expect("the entry");
        let mut mine = opened.fields().clone();
        mine.notes.push('x');
        let saved = bench.doc.save_edit(&opened, &mine, None, None);
        done(saved.expect("it works"));
        assert_eq!(times(&bench), (expires, time(7)));
    }
    for (expires, there) in [
        (time(9), (Some(true), time(9))),
        (None, (Some(false), time(9))),
    ] {
        let changed = bench
            .doc
            .change_entry(&bench.entry, |entry| entry.expires = expires);
        changed.expect("the entry");
        assert_eq!(times(&bench), there);
        assert_eq!(bench.fields().expires, expires);
    }
}

/// A new entry can have all of it from the start.
#[test]
fn a_new_entry_can_expire() {
    let mut bench = bench();
    let draft = EntryDraft {
        expires: time(20_000),
        ..full_draft()
    };
    bench.entry = bench
        .doc
        .create_entry(&bench.work, &draft)
        .expect("an entry");
    assert_eq!(bench.fields(), draft);
}

#[test]
fn an_untouched_field_keeps_its_protection_and_a_changed_one_too() {
    let mut bench = bench();
    let id = find_entry_id(&bench.doc.database, &bench.entry).expect("the entry");
    {
        // As another client writes it.
        let mut entry = bench.doc.database.entry_mut(id).expect("the entry");
        entry.set_protected(fields::USERNAME, "alice");
        entry.set_protected(fields::URL, "https://mail.example");
        entry.fields.remove(fields::OTP);
    }
    bench
        .doc
        .change_entry(&bench.entry, |entry| {
            entry.url = "https://new.example".into()
        })
        .expect("a change");

    let entry = bench.doc.database.entry(id).expect("the entry");
    for key in [fields::USERNAME, fields::URL] {
        assert!(entry.fields[key].is_protected(), "{key} stays protected");
    }
    assert!(!entry.fields.contains_key(fields::OTP), "no field is added");
}

#[test]
fn an_entry_moved_elsewhere_stays_there_unless_it_was_moved_here_too() {
    // Untouched here: it stays where it is now, and the outcome says where.
    let mut bench = bench();
    let opened = bench.doc.open_entry(&bench.entry).expect("the entry");
    let mut mine = opened.fields().clone();
    mine.title = "Mail, new".into();
    bench
        .doc
        .move_entry(&bench.entry, &bench.personal)
        .expect("moved elsewhere");
    let saved = done(
        bench
            .doc
            .save_edit(&opened, &mine, None, None)
            .expect("saved"),
    );
    assert_eq!(saved.found_in.as_ref(), Some(&bench.personal));
    assert_eq!(saved.moved_to, None);
    assert_eq!(bench.folder(), bench.personal);
    assert_eq!(bench.fields().title, "Mail, new");

    // Moved on both sides, to different folders: a question.
    let third = {
        let root = bench.doc.database.root().id().to_string();
        bench.doc.create_group(&root, "Third").expect("a folder")
    };
    let mut opened = bench.doc.open_entry(&bench.entry).expect("the entry");
    bench
        .doc
        .move_entry(&bench.entry, &bench.work)
        .expect("moved elsewhere");
    let outcome = bench
        .doc
        .save_edit(&opened, &mine, Some(&third), None)
        .expect("a question");
    let EditOutcome::Ask(questions) = outcome else {
        panic!("two folders need a question");
    };
    assert_eq!(questions[0].field, EntryField::Folder);
    assert_eq!(
        questions[0]
            .theirs
            .as_ref()
            .map(|there| there.text.as_str()),
        Some(bench.work.as_str())
    );
    assert_eq!(
        bench.folder(),
        bench.work,
        "nothing moves before the answer"
    );

    opened.answered(&questions[0], false);
    let outcome = bench.doc.save_edit(&opened, &mine, Some(&third), None);
    assert_eq!(
        done(outcome.expect("saved")).moved_to.as_ref(),
        Some(&third)
    );
    assert_eq!(bench.folder(), third);

    // Moved on both sides to the same folder: that is where the person put it.
    let opened = bench.doc.open_entry(&bench.entry).expect("the entry");
    bench
        .doc
        .move_entry(&bench.entry, &bench.work)
        .expect("moved elsewhere");
    mine.title = "Mail, newer".into();
    let outcome = bench.doc.save_edit(&opened, &mine, Some(&bench.work), None);
    let saved = done(outcome.expect("saved"));
    assert!(saved.fields_changed);
    assert_eq!((saved.moved_to, saved.found_in), (None, None));
}

/// An extra field called like a built-in one would replace it, and a second
/// one of a name would replace the first, both past every question.
#[test]
fn an_extra_field_with_a_name_that_is_taken_is_refused() {
    let mut bench = bench();
    let id = find_entry_id(&bench.doc.database, &bench.entry).expect("the entry");
    {
        // As another client writes it.
        let mut entry = bench.doc.database.entry_mut(id).expect("the entry");
        entry.set_unprotected(" Code ", "1");
    }
    bench.doc.refresh_snapshot();
    let opened = bench.doc.open_entry(&bench.entry).expect("the entry");
    let before = (bench.fields(), bench.doc.generation());
    let with = |added: &[CustomField]| {
        let mut mine = opened.fields().clone();
        mine.custom_fields.extend_from_slice(added);
        mine
    };
    for name in STANDARD_FIELDS {
        for key in [name.to_string(), format!(" {name} ")] {
            let mine = with(&[extra(&key, "typed", false)]);
            let refused = |result: Result<(), MutationError>| matches!(result, Err(MutationError::BuiltInFieldName(it)) if it == *name);
            let saved = bench.doc.save_edit(&opened, &mine, None, None);
            assert!(refused(saved.map(drop)), "{key:?} in the editor");
            let fields = mine.custom_fields.clone();
            let changed = bench
                .doc
                .change_entry(&bench.entry, |entry| entry.custom_fields = fields);
            assert!(refused(changed), "{key:?} on the command line");
            let created = bench.doc.create_entry(&bench.work, &mine);
            assert!(refused(created.map(drop)), "{key:?} in a new entry");
        }
    }
    let twice = with(&[extra("PIN", "1", false), extra(" PIN", "2", false)]);
    let saved = bench.doc.save_edit(&opened, &twice, None, None);
    assert!(matches!(saved, Err(MutationError::FieldNameTwice)));
    assert!(before == (bench.fields(), bench.doc.generation()));

    // Two names in the vault that differ by blanks are two fields, a name in
    // other letters is another one, and a row without a name is none.
    let mine = with(&[
        extra("Code", "2", false),
        extra("password", "3", false),
        extra(" ", "", false),
        extra("", "", false),
    ]);
    let saved = bench.doc.save_edit(&opened, &mine, None, None);
    done(saved.expect("saved"));
    let saved = bench.fields();
    for (key, value) in [(" Code ", "1"), ("Code", "2"), ("password", "3")] {
        let kept = row(&saved, key).map(|row| row.0);
        assert_eq!(kept.as_deref(), Some(value), "{key:?}");
    }
}

/// The question is about the text. The editor doesn't say that the field is
/// protected elsewhere by now, so keeping the own text must not undo that.
#[test]
fn keeping_mine_takes_no_protection_away() {
    let mut bench = bench();
    bench.elsewhere(|entry| entry.custom_fields = vec![extra("PIN", "1", false)]);
    let mut opened = bench.doc.open_entry(&bench.entry).expect("the entry");
    let mut mine = opened.fields().clone();
    mine.custom_fields = vec![extra("PIN", "2", false)];
    bench.elsewhere(|entry| entry.custom_fields = vec![extra("PIN", "3", true)]);
    let outcome = bench.doc.save_edit(&opened, &mine, None, None);
    let Ok(EditOutcome::Ask(questions)) = outcome else {
        panic!("a question: {outcome:?}");
    };
    opened.answered(&questions[0], false);
    let outcome = bench.doc.save_edit(&opened, &mine, None, None);
    done(outcome.expect("saved"));
    assert_eq!(row(&bench.fields(), "PIN"), Some(("2".into(), true)));
}

/// Another client can protect the user name or the notes. The question about
/// such a field covers the other value like that of a password.
#[test]
fn a_field_another_client_protects_is_covered_in_its_question() {
    let mut bench = bench();
    let id = find_entry_id(&bench.doc.database, &bench.entry).expect("the entry");
    let opened = bench.doc.open_entry(&bench.entry).expect("the entry");
    let mut mine = opened.fields().clone();
    mine.username = "bob".into();
    mine.notes = "typed here".into();
    {
        let mut entry = bench.doc.database.entry_mut(id).expect("the entry");
        entry.set_protected(fields::USERNAME, "carol");
        entry.set_unprotected(fields::NOTES, "from elsewhere");
    }
    let outcome = bench.doc.save_edit(&opened, &mine, None, None);
    let Ok(EditOutcome::Ask(questions)) = outcome else {
        panic!("two questions: {outcome:?}");
    };
    let secret: Vec<_> = questions.iter().map(|it| (&it.field, it.secret)).collect();
    assert_eq!(
        secret,
        [(&EntryField::Username, true), (&EntryField::Notes, false)]
    );
}

#[test]
fn a_deleted_entry_comes_back_only_when_asked_to() {
    let mut bench = bench();
    let opened = bench.doc.open_entry(&bench.entry).expect("the entry");
    let mut mine = opened.fields().clone();
    mine.username = "bob".into();
    bench
        .doc
        .delete_entry(&bench.entry)
        .expect("deleted elsewhere");

    let before = bench.doc.generation();
    let mut asked = Vec::new();
    for answer in [None, Some(Deleted::ForGood)] {
        let outcome = bench.doc.save_edit(&opened, &mine, None, answer);
        let Ok(EditOutcome::Deleted(deleted @ Deleted::InTrash(_))) = outcome else {
            panic!("{outcome:?}");
        };
        asked.push(deleted);
    }
    assert_eq!(bench.doc.generation(), before, "nothing was written");

    // Restored and deleted again before the answer: that one is not about
    // this deletion.
    bench.doc.restore_entry(&bench.entry).expect("restored");
    bench.doc.delete_entry(&bench.entry).expect("deleted again");
    let outcome = bench.doc.save_edit(&opened, &mine, None, Some(asked[0]));
    let Ok(EditOutcome::Deleted(again)) = outcome else {
        panic!("it came back although somebody has deleted it since: {outcome:?}");
    };
    assert_ne!(again, asked[0]);

    let outcome = bench.doc.save_edit(&opened, &mine, None, Some(again));
    let saved = done(outcome.expect("brought back"));
    assert!(saved.brought_back);
    assert_eq!(
        saved.moved_to.as_ref(),
        Some(&bench.work),
        "back in its folder"
    );
    assert_eq!(bench.folder(), bench.work);
    assert_eq!(bench.fields().username, "bob");

    // Restored before the answer: nothing to bring back any more.
    mine.username = "carol".into();
    let opened = bench.doc.open_entry(&bench.entry).expect("the entry");
    let outcome = bench
        .doc
        .save_edit(&opened, &mine, Some(&bench.personal), Some(again));
    let saved = done(outcome.expect("saved"));
    assert!(!saved.brought_back && saved.moved_to.is_some());
}

#[test]
fn an_entry_deleted_for_good_is_saved_as_a_new_one_only_when_asked_to() {
    let mut bench = bench();
    let opened = bench.doc.open_entry(&bench.entry).expect("the entry");
    let mut mine = opened.fields().clone();
    mine.username = "bob".into();
    bench
        .doc
        .delete_entry_permanent(&bench.entry)
        .expect("deleted elsewhere");

    // The answer to "it is in the Trash" is not one to "it is gone".
    for answer in [None, Some(Deleted::InTrash(None))] {
        assert_eq!(
            bench
                .doc
                .save_edit(&opened, &mine, None, answer)
                .expect("a question"),
            EditOutcome::Deleted(Deleted::ForGood)
        );
    }
    let outcome = bench
        .doc
        .save_edit(&opened, &mine, None, Some(Deleted::ForGood));
    let new_entry = done(outcome.expect("saved")).new_entry.expect("a new one");
    assert_ne!(new_entry, bench.entry);
    bench.entry = new_entry;
    assert!(bench.fields() == mine, "everything that was typed is there");
    assert_eq!(bench.folder(), bench.work);

    // Its folder is gone as well: the top of the vault.
    let opened = bench.doc.open_entry(&bench.entry).expect("the entry");
    bench.doc.delete_group(&bench.work).expect("the folder");
    bench
        .doc
        .delete_entry_permanent(&bench.entry)
        .expect("deleted elsewhere");
    let outcome = bench
        .doc
        .save_edit(&opened, &mine, None, Some(Deleted::ForGood));
    let root = bench.doc.database.root().id().to_string();
    assert_eq!(done(outcome.expect("saved")).moved_to, Some(root));
}

#[test]
fn a_fetched_icon_goes_only_to_the_entry_it_was_fetched_for() {
    let icon = || b"an icon".to_vec();
    let mut bench = bench();
    let id = find_entry_id(&bench.doc.database, &bench.entry).expect("the entry");
    let url = "https://mail.example";

    bench.elsewhere(|entry| entry.url = "https://other.example".into());
    let set = bench.doc.set_fetched_icon(&bench.entry, url, icon());
    assert!(!set.expect("the entry"), "its address is another one now");
    bench.elsewhere(|entry| entry.url = url.into());

    bench
        .doc
        .set_entry_custom_icon(&bench.entry, b"the person's own".to_vec())
        .expect("an icon elsewhere");
    let set = bench.doc.set_fetched_icon(&bench.entry, url, icon());
    assert!(!set.expect("the entry"), "it has an icon by now");
    let held = |doc: &VaultDocument| {
        doc.database
            .entry(id)
            .expect("the entry")
            .custom_icon()
            .map(|icon| icon.data.clone())
    };
    assert_eq!(held(&bench.doc), Some(b"the person's own".to_vec()));

    let other = bench
        .doc
        .create_entry(&bench.work, &full_draft())
        .expect("an entry");
    let set = bench.doc.set_fetched_icon(&other, url, icon());
    assert!(set.expect("the entry"));
}

#[test]
fn nothing_here_prints_a_value() {
    let mut secret = full_draft();
    secret.password = Zeroizing::new("S3NTINEL".into());
    secret.custom_fields = vec![extra("S3NTINEL-key", "S3NTINEL", true)];
    let mut mine = secret.clone();
    mine.password = Zeroizing::new("S3NTINEL-2".into());
    mine.custom_fields[0].value = "S3NTINEL-2".into();
    mine.tags.push("S3NTINEL-tag".into());
    let mut other = secret.clone();
    other.password = Zeroizing::new("S3NTINEL-3".into());
    other.custom_fields[0].value = "S3NTINEL-3".into();

    let asked = merge_edit(&secret, &mine, &other);
    let write = merge_edit(&secret, &mine, &secret);
    assert_eq!((asked.questions.len(), write.writes.len()), (2, 2));
    let printed = format!(
        "{asked:?} {write:?} {:?} {:?}",
        opened_with(&secret),
        EditOutcome::Ask(asked.questions.clone()),
    );
    assert!(!printed.contains("S3NTINEL"), "{printed}");
}
