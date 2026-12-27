//! A copy of another entry, which is a new entry with something in it.

use super::*;
use crate::app::editor::testing::copy_editor;
use crate::app::editor::{AfterRoll, Unready};
use crate::i18n::{Language, shown_in};
use crate::keepass::FAVORITE_TAG;

fn network() -> EntryDraft {
    EntryDraft {
        title: "Cabin".into(),
        custom_fields: vec![extra("SSID", "Seven Gulls")],
        standard_icon: Some(12),
        ..EntryDraft::default()
    }
}

fn server() -> EntryDraft {
    EntryDraft {
        title: "Build machine".into(),
        username: "root".into(),
        url: "ssh://root@build.example.com:2222".into(),
        ..EntryDraft::default()
    }
}

/// A card that only its icon says is one.
fn library_card() -> EntryDraft {
    EntryDraft {
        title: "Library".into(),
        custom_fields: vec![extra("Number", "0042")],
        standard_icon: Some(37),
        ..EntryDraft::default()
    }
}

#[test]
fn a_copy_begins_with_all_of_the_entry_and_without_a_change() {
    for (fields, kind) in [
        (in_file(), EditKind::Login),
        (system(), EditKind::Sap),
        (network(), EditKind::Wifi),
        (server(), EditKind::Server),
        (library_card(), EditKind::Card),
    ] {
        let copy = copy_editor(&fields);
        assert_eq!(copy.kind(), kind);
        assert_eq!(copy.kind_after_saving(), kind);
        assert!(copy.is_new() && copy.is_new_copy(), "{kind:?}");
        assert_eq!(copy.entry_id(), None, "{kind:?}: it is in the vault");
        assert!(copy.changes().is_empty(), "{kind:?}: {:?}", copy.changes());
        assert_eq!(copy.unready(), None, "{kind:?}");
        let expected = EntryDraft {
            title: format!("{} - Copy", fields.title),
            ..editor(&fields).fields().clone()
        };
        assert!(*copy.fields() == expected, "{kind:?}");
        assert!(copy.to_save() == expected, "{kind:?}: saved as another one");
    }
    let german = || copy_editor(&in_file()).text(EntryField::Title);
    let title = shown_in::with(Language::German, german);
    assert_eq!(*title, "Mail - Kopie");
    // Neither an entry that is there nor an empty one is a copy.
    assert!(!editor(&in_file()).is_new_copy());
    assert!(!new_editor(EditKind::Login).is_new_copy());
}

/// The changes are counted from the form as it was filled.
#[test]
fn what_somebody_changes_in_a_copy_can_be_changed_back() {
    let mut copy = copy_editor(&in_file());
    copy.set_text(EntryField::Username, "bob");
    copy.set_text(key("Portal"), "south");
    let changes = [EntryField::Username, key("Portal")].map(FormField::from);
    assert_eq!(copy.changes(), changes);
    copy.set_text(EntryField::Username, "alice");
    copy.take_back(&key("Portal").into());
    assert!(!copy.has_changes());

    copy.set_text(EntryField::Title, "");
    copy.set_text(EntryField::Url, "");
    assert_eq!(copy.unready(), Some(Unready::NoName));
}

/// The star goes along, and the field for the tags does not show it.
#[test]
fn a_copy_has_the_star_of_the_entry() {
    let mut fields = in_file();
    fields.tags.push(FAVORITE_TAG.into());
    let mut copy = copy_editor(&fields);
    assert_eq!(*copy.text(FormField::Tags), "work, mail");
    copy.set_text(FormField::Tags, "home");
    let mut tags = copy.to_save().tags;
    tags.sort();
    assert_eq!(tags, [FAVORITE_TAG, "home"]);
}

/// Nothing has to be changed anywhere else: the password of the other entry
/// is still the one that counts there.
#[test]
fn a_new_password_in_a_copy_replaces_none() {
    let rule = PasswordRule::new(RuleKind::SapGui);
    let mut there = editor(&system());
    there.roll_password(rule);
    assert!(there.replaces_password());
    let mut copy = copy_editor(&system());
    copy.roll_password(rule);
    assert!(copy.is_changed(&EntryField::Password.into()));
    assert!(!copy.replaces_password());
    let said: Option<AfterRoll> = copy.after_roll(true);
    assert_eq!(said, None);
    assert!(copy.sign_in_line().is_some(), "it has all that it needs");
}

/// The day came along with the rest, and nobody has typed it.
#[test]
fn a_copy_of_an_expired_entry_says_that_it_still_counts_as_expired() {
    let mut fields = in_file();
    fields.expires = Some(NaiveDate::default().and_time(NaiveTime::MIN));
    let mut copy = copy_editor(&fields);
    assert_eq!(copy.still_expired(), None);
    copy.set_text(EntryField::Password, "another");
    assert!(copy.still_expired().is_some());

    let mut new = new_editor(EditKind::Login);
    new.set_valid_until(Some(NaiveDate::default()));
    new.set_text(EntryField::Password, "another");
    assert_eq!(new.still_expired(), None, "somebody has just typed it");
}

#[test]
fn a_copy_keeps_its_icon_until_it_becomes_something_else() {
    let icon = |copy: &EditSession| copy.to_save().standard_icon;
    let with_icon = |icon, fields: EntryDraft| EntryDraft {
        standard_icon: icon,
        ..fields
    };
    // One that says nothing about the kind: somebody has chosen it, and other
    // programs leave out the one of a network.
    for source in [
        with_icon(Some(5), in_file()),
        with_icon(None, in_file()),
        with_icon(Some(5), network()),
        with_icon(None, network()),
        library_card(),
    ] {
        let copy = copy_editor(&source);
        assert_eq!(icon(&copy), source.standard_icon);
    }

    // Without its icon nobody could tell a card that has only a number.
    let mut card = copy_editor(&with_icon(Some(5), in_file()));
    card.set_kind(EditKind::Card);
    assert_eq!(icon(&card), Some(37));
    let mut login = copy_editor(&library_card());
    login.set_kind(EditKind::Login);
    assert_eq!(icon(&login), None, "it still counts as a card");
    let mut chosen = copy_editor(&with_icon(Some(5), network()));
    chosen.set_kind(EditKind::Login);
    chosen.remove_extra(0);
    assert_eq!(icon(&chosen), Some(5));
}

/// The file did not take the copy, and its editor was closed. Another one
/// knows no more that it is a copy.
#[test]
fn an_icon_stays_when_a_copy_is_saved_from_another_editor() {
    let mut bench = bench();
    let fields = EntryDraft {
        standard_icon: Some(5),
        ..in_file()
    };
    let document = bench.state.document_for_test();
    let source = document.create_entry(&bench.root, &fields);
    let source = source.expect("an entry");
    let copy = document.save_a_copy(&source, " - Copy").expect("a copy");
    let mut again = bench.state.open_editor(&copy).expect("the copy");
    assert!(again.is_new() && again.is_unsaved());
    again.set_text(EntryField::Username, "bob");
    let mine = again.to_save();
    let document = bench.state.document_for_test();
    let saved = document.save_editing(&mut again.editing, &mine, &bench.root, None, false);
    assert!(matches!(saved, Ok(EditOutcome::Done(_))));
    let now = document.open_entry(&copy).expect("the copy");
    assert_eq!(now.fields().username, "bob");
    assert_eq!(now.fields().standard_icon, Some(5));
}

/// Other programs can name a field with blanks or with nothing else. In a copy
/// that did not reach the file these are nobody's typing either.
#[test]
fn odd_names_stay_when_a_copy_is_saved_from_another_editor() {
    let mut bench = bench();
    let mut database = keepass::Database::new();
    let mut root = database.root_mut();
    let mut entry = root.add_entry();
    let names = [" Door ", "Door", "  "];
    for name in names {
        entry.set_unprotected(name, "4711");
    }
    let source = entry.id().to_string();
    bench.root = database.root().id().to_string();
    let snapshot = VaultSnapshot::new(VaultGroup::default());
    *bench.state.document_for_test() = VaultDocument::new(database, snapshot, "pw".into(), None);
    let document = bench.state.document_for_test();
    let copy = document.save_a_copy(&source, " - Copy").expect("a copy");
    let mut again = bench.state.open_editor(&copy).expect("the copy");
    assert!(again.is_new() && again.is_unsaved());
    again.set_text(EntryField::Username, "bob");
    assert_eq!(again.unready(), None);
    let mine = again.to_save();
    let document = bench.state.document_for_test();
    let saved = document.save_editing(&mut again.editing, &mine, &bench.root, None, false);
    assert!(matches!(saved, Ok(EditOutcome::Done(_))));
    let now = document.open_entry(&copy).expect("the copy");
    let kept = now.fields().custom_fields.iter();
    let kept = kept.map(|field| field.key.as_str());
    let kept = kept.collect::<std::collections::BTreeSet<_>>();
    assert_eq!(kept, names.into());

    // Another one without a name is still asked for one.
    let mut again = bench.state.open_editor(&copy).expect("the copy");
    let row = again.add_extra(extra("", "4712"));
    assert_eq!(again.nameless().collect::<Vec<_>>(), [row]);
}

/// A picture stays whatever the kind, so an entry that only a standard icon
/// would make a card is none after the save. The form must not say it is.
#[test]
fn a_copy_with_a_picture_does_not_promise_another_icon() {
    let mut bench = bench();
    let fields = EntryDraft {
        standard_icon: None,
        ..library_card()
    };
    let root = bench.root.clone();
    let document = bench.state.document_for_test();
    let source = document.create_entry(&root, &fields).expect("an entry");
    let picture = document.set_entry_custom_icon(&source, vec![1, 2, 3]);
    assert!(picture.is_ok());
    let copy = document.save_a_copy(&source, " - Copy").expect("a copy");

    let new = bench.state.open_copy(&source).expect("a copy");
    let again = bench.state.open_editor(&copy).expect("the copy");
    for (which, mut editor) in [("new", new), ("opened again", again)] {
        assert!(editor.is_new(), "{which}");
        let before = editor.kind();
        let was_changed = editor.is_changed(&FormField::Kind);
        assert_ne!(before, EditKind::Card, "{which}");
        editor.set_kind(EditKind::Card);
        assert_eq!(editor.to_save().standard_icon, None, "{which}");
        assert_eq!(editor.kind_after_saving(), before, "{which}");
        let is_changed = editor.is_changed(&FormField::Kind);
        assert_eq!(is_changed, was_changed, "{which}");
        // With a field that only a card has it is one, picture or not.
        editor.add_extra(extra("CVV", "123"));
        assert_eq!(editor.kind_after_saving(), EditKind::Card, "{which}");
        assert_eq!(editor.to_save().standard_icon, None, "{which}");
    }
    // Without a picture the icon makes it a card.
    let document = bench.state.document_for_test();
    let plain = document.create_entry(&root, &fields).expect("an entry");
    let mut editor = bench.state.open_copy(&plain).expect("a copy");
    editor.set_kind(EditKind::Card);
    assert_eq!(editor.kind_after_saving(), EditKind::Card);
}
