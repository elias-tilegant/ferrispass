//! What a list of versions says, and that bringing one back loses nothing.
//!
//! The entries here are made up, and still no message prints one of their
//! values: it says which case it is.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use keepass::Database;
use keepass::db::{
    AutoType, Color, CustomDataItem, CustomDataValue, EntryId, EntryMut, GroupId, Value,
};
use proptest::prelude::*;

use super::super::clock::{self, stopped::Clock};
use super::super::open_steps::OpenSince;
use super::*;
use crate::keepass::repository::snapshot_from_database;
use crate::keepass::{FAVORITE_TAG, KeePassRepository};

type Change = fn(&mut EntryMut<'_>);

const MINUTE: i64 = 60;

fn at(minute: i64) -> NaiveDateTime {
    DateTime::from_timestamp(1_700_000_000 + minute * MINUTE, 0)
        .expect("a time")
        .naive_utc()
}

fn document(database: Database) -> VaultDocument {
    let snapshot = snapshot_from_database(&database);
    VaultDocument::new(database, snapshot, "vault-pw".into(), None)
}

/// An entry that has everything an entry can have.
fn full(entry: &mut EntryMut<'_>) {
    entry.set_unprotected(fields::TITLE, "Bookshop");
    entry.set_unprotected(fields::USERNAME, "nora");
    entry.set_protected(fields::PASSWORD, "pw-one");
    entry.set_unprotected(fields::URL, "https://shop.example");
    entry.set_unprotected(fields::NOTES, "a note");
    entry.set_protected(fields::OTP, "JBSWY3DPEHPK3PXP");
    entry.set_protected("KPEX_PASSKEY_USERNAME", "nora");
    entry.set_unprotected("Customer number", "4711");
    entry.set_protected("PIN", "0815");
    entry.tags = vec!["books".into(), "home".into()];
    entry.times.expires = Some(true);
    entry.times.expiry = Some(at(90_000));
    entry.set_icon_builtin(12);
    entry.add_attachment("receipt.txt", Value::unprotected(b"one".to_vec()));
    entry.times.location_changed = Some(at(0));
}

/// An entry that was `full` and then went through `changes`, a minute apart
/// and each of them kept.
fn grown(changes: &[Change]) -> (VaultDocument, String) {
    let mut database = Database::new();
    let mut root = database.root_mut();
    let mut entry = root.add_entry();
    full(&mut entry);
    entry.times.last_modification = Some(at(0));
    for (minute, change) in (1..).zip(changes) {
        history::append(&mut entry);
        change(&mut entry);
        entry.times.last_modification = Some(at(minute));
    }
    let id = entry.id().uuid().to_string();
    (document(database), id)
}

fn entry_id(id: &str) -> EntryId {
    EntryId::from_uuid(id.parse().expect("an id"))
}

/// Changes the entry without any of the document's own ways, as a merge does.
fn edit(document: &mut VaultDocument, id: &str, change: impl FnOnce(&mut EntryMut<'_>)) {
    change(
        &mut document
            .database
            .entry_mut(entry_id(id))
            .expect("the entry"),
    );
    document.refresh_snapshot();
}

#[track_caller]
fn listed(document: &VaultDocument, id: &str) -> EntryVersions {
    document.versions(id, usize::MAX).expect("an entry")
}

#[track_caller]
fn bring_back(document: &mut VaultDocument, id: &str, number: usize) -> BroughtBack {
    let seen = listed(document, id).seen;
    let came = document.bring_back(id, number, seen, false);
    came.expect("an entry that is there")
}

/// Whether two places hold the same in everything a version holds.
#[track_caller]
fn same(document: &VaultDocument, id: &str, one: Option<usize>, other: &Held) -> bool {
    Held::of(document, id, one) == *other
}

/// What the entry holds, or its version with this number: every value, file
/// and picture. Neither its folder nor its times, nor what FerrisPass marks,
/// nor the numbers that files and pictures have in one database.
#[derive(Clone, PartialEq)]
struct Held {
    fields: HashMap<String, Value<String>>,
    files: Vec<(String, Vec<u8>)>,
    tags: Vec<String>,
    expires_at: Option<DateTime<Utc>>,
    built_in: Option<usize>,
    picture: Option<Vec<u8>>,
    autotype: Option<AutoType>,
    colors: [Option<Color>; 2],
    override_url: Option<String>,
    quality_check: Option<bool>,
    plugins: BTreeMap<String, Option<CustomDataValue>>,
}

impl Held {
    #[track_caller]
    fn of(document: &VaultDocument, id: &str, number: Option<usize>) -> Self {
        let entry = document.database.entry(entry_id(id)).expect("the entry");
        match number {
            None => Self::read(&entry),
            Some(number) => Self::read(&nth(&entry, number).expect("a version")),
        }
    }

    fn read(it: &EntryRef<'_>) -> Self {
        let files = it.named_attachments();
        let files = files.map(|(name, file)| (name.to_string(), file.data.get().clone()));
        let mut files: Vec<_> = files.collect();
        files.sort();
        let plugins = it.custom_data.iter();
        let plugins = plugins.filter(|(key, _)| !is_ferrispass_marker(key));
        Self {
            fields: it.fields.clone(),
            files,
            tags: it.tags.clone(),
            expires_at: expires_at(&it.times),
            built_in: match it.icon() {
                Some(Icon::BuiltIn(icon)) => Some(*icon),
                _ => None,
            },
            picture: it.custom_icon().map(|icon| icon.data.clone()),
            autotype: it.autotype.clone(),
            colors: [it.foreground_color.clone(), it.background_color.clone()],
            override_url: it.override_url.clone(),
            quality_check: it.quality_check,
            plugins: plugins
                .map(|(key, item)| (key.clone(), item.value.clone()))
                .collect(),
        }
    }
}

fn item(text: &str) -> CustomDataItem {
    CustomDataItem {
        value: Some(CustomDataValue::String(text.into())),
        last_modification_time: None,
    }
}

/// Every kind of change, with what the list calls it.
fn changes() -> Vec<(&'static str, Change, VersionPart)> {
    use VersionPart as Part;
    let field = |name: &str| Part::Field(name.to_string());
    vec![
        (
            "a new password",
            |entry| entry.set_protected(fields::PASSWORD, "pw-two"),
            Part::Password,
        ),
        (
            "no password",
            |entry| drop(entry.fields.remove(fields::PASSWORD)),
            Part::Password,
        ),
        (
            "another user",
            |entry| entry.set_unprotected(fields::USERNAME, "nora@post.example"),
            Part::User,
        ),
        (
            "another address",
            |entry| entry.set_unprotected(fields::URL, "https://books.example"),
            Part::Address,
        ),
        (
            "another title",
            |entry| entry.set_unprotected(fields::TITLE, "Books"),
            Part::Title,
        ),
        (
            "another seed",
            |entry| entry.set_protected(fields::OTP, "KRSXG5CTMVRXEZLU"),
            Part::OneTimeCode,
        ),
        (
            "the seed of another program",
            |entry| entry.set_protected("TimeOtp-Secret-Base32", "KRSXG5CTMVRXEZLU"),
            Part::OneTimeCode,
        ),
        (
            "another passkey",
            |entry| entry.set_protected("KPEX_PASSKEY_USERNAME", "somebody"),
            Part::Passkey,
        ),
        (
            "other notes",
            |entry| entry.set_unprotected(fields::NOTES, "another note"),
            Part::Notes,
        ),
        (
            "a new field",
            |entry| entry.set_unprotected("Shop", "at the market"),
            field("Shop"),
        ),
        (
            "a new field with nothing in it",
            |entry| entry.set_unprotected("Shop", ""),
            field("Shop"),
        ),
        (
            "a changed field",
            |entry| entry.set_protected("PIN", "0816"),
            field("PIN"),
        ),
        (
            "a field that is covered now",
            |entry| entry.set_protected("Customer number", "4711"),
            field("Customer number"),
        ),
        (
            "a field that is gone",
            |entry| drop(entry.fields.remove("PIN")),
            field("PIN"),
        ),
        (
            "another last day",
            |entry| entry.times.expiry = Some(at(95_000)),
            Part::Expires,
        ),
        (
            "no last day",
            |entry| entry.times.expires = Some(false),
            Part::Expires,
        ),
        (
            "a new file",
            |entry| {
                entry.add_attachment("map.png", Value::protected(vec![1, 2]));
            },
            Part::Files,
        ),
        (
            "a file with other contents",
            |entry| {
                entry.remove_attachment_by_name("receipt.txt");
                entry.add_attachment("receipt.txt", Value::unprotected(b"two".to_vec()));
            },
            Part::Files,
        ),
        (
            "a file that is gone",
            |entry| entry.remove_attachment_by_name("receipt.txt"),
            Part::Files,
        ),
        (
            "other tags",
            |entry| entry.tags = vec!["books".into()],
            Part::Tags,
        ),
        (
            "another built-in icon",
            |entry| entry.set_icon_builtin(3),
            Part::Icon,
        ),
        (
            "a picture",
            |entry| {
                entry.set_icon_custom_new(vec![1, 2, 3]);
            },
            Part::Icon,
        ),
        ("no icon", |entry| entry.set_icon_none(), Part::Icon),
        (
            "Auto-Type",
            |entry| {
                entry.autotype = Some(AutoType {
                    enabled: false,
                    default_sequence: None,
                    data_transfer_obfuscation: None,
                    associations: Vec::new(),
                });
            },
            Part::Other,
        ),
        (
            "the data of another program",
            |entry| drop(entry.custom_data.insert("Plugin".into(), item("1"))),
            Part::Other,
        ),
        (
            "a color",
            |entry| entry.foreground_color = Some(Color { r: 1, g: 2, b: 3 }),
            Part::Other,
        ),
        (
            "another way to open",
            |entry| entry.override_url = Some("cmd://x".into()),
            Part::Other,
        ),
        (
            "left out of the check",
            |entry| entry.quality_check = Some(false),
            Part::Other,
        ),
    ]
}

/// What programs write on their own, or what says the same in another way.
fn noise() -> Vec<(&'static str, Change)> {
    vec![
        ("nothing", |_| {}),
        ("used", |entry| {
            entry.times.last_access = Some(at(7));
            entry.times.usage_count = Some(9);
        }),
        ("a password that is not covered", |entry| {
            entry.set_unprotected(fields::PASSWORD, "pw-one");
        }),
        ("the tags in another order", |entry| entry.tags.reverse()),
        ("a tag twice", |entry| entry.tags.push("home".into())),
        ("the default of the check", |entry| {
            entry.quality_check = Some(true);
        }),
        ("a mark of FerrisPass", |entry| {
            entry
                .custom_data
                .insert("FerrisPass.Example".into(), item("1"));
        }),
        ("the same file again", |entry| {
            entry.remove_attachment_by_name("receipt.txt");
            entry.add_attachment("receipt.txt", Value::protected(b"one".to_vec()));
        }),
    ]
}

// ----------------------------------------------------------- the list --

#[test]
fn a_version_says_what_was_different_in_the_one_after_it() {
    for (case, change, part) in changes() {
        let (document, id) = grown(&[change]);
        let versions = listed(&document, &id);
        assert_eq!(versions.count, 1, "{case}");
        let [version] = versions.list.as_slice() else {
            panic!("{case}: one version");
        };
        let parts = [part];
        assert_eq!(version.changed_after.parts, parts, "{case}");
        assert_eq!(version.changed_after.more, 0, "{case}");
        let whole = document.version(&id, 0).expect("the version");
        assert_eq!(whole.changes.parts, parts, "{case}: also from today");
    }
}

#[test]
fn what_programs_write_by_themselves_is_no_difference() {
    for (case, change) in noise() {
        let (mut document, id) = grown(&[change]);
        let versions = listed(&document, &id);
        assert!(versions.list[0].changed_after.is_empty(), "{case}");
        let before = document.database.clone();
        assert_eq!(
            bring_back(&mut document, &id, 0),
            BroughtBack::IsTheSame,
            "{case}"
        );
        assert!(*document.database == before, "{case}: nothing is written");
    }
}

/// A usual field another program leaves out when it is empty.
#[test]
fn an_empty_usual_field_is_the_same_as_none() {
    let (document, id) = grown(&[
        |entry| drop(entry.fields.remove(fields::NOTES)),
        |entry| entry.set_unprotected(fields::NOTES, ""),
    ]);
    let versions = listed(&document, &id).list;
    assert!(versions[0].changed_after.is_empty());
    assert_eq!(versions[1].changed_after.parts, [VersionPart::Notes]);
}

#[test]
fn each_version_is_compared_with_the_one_after_it() {
    let (document, id) = grown(&[
        |entry| entry.set_protected(fields::PASSWORD, "pw-two"),
        |entry| entry.set_unprotected(fields::NOTES, "another note"),
        |entry| entry.set_protected(fields::PASSWORD, "pw-one"),
    ]);
    let versions = listed(&document, &id).list;
    let parts: Vec<_> = versions
        .iter()
        .map(|version| version.changed_after.parts.clone())
        .collect();
    assert_eq!(
        parts,
        [
            vec![VersionPart::Password],
            vec![VersionPart::Notes],
            vec![VersionPart::Password]
        ]
    );
    // From today the first password is no difference: it is the same again.
    let oldest = document.version(&id, 2).expect("the oldest");
    assert_eq!(oldest.changes.parts, [VersionPart::Notes]);
}

#[test]
fn the_three_that_matter_most_are_named_and_the_rest_counted() {
    let (document, id) = grown(&[|entry| {
        entry.tags.clear();
        entry.set_unprotected(fields::NOTES, "");
        entry.set_unprotected("B", "2");
        entry.set_unprotected("A", "1");
        entry.set_unprotected(fields::USERNAME, "somebody");
        entry.set_protected(fields::PASSWORD, "pw-two");
    }]);
    let difference = &listed(&document, &id).list[0].changed_after;
    assert_eq!(
        difference.parts,
        [VersionPart::Password, VersionPart::User, VersionPart::Notes]
    );
    assert_eq!(difference.more, 3);
}

#[test]
fn a_move_into_another_folder_is_named_and_is_nothing_to_bring_back() {
    let (mut document, id) = grown(&[|entry| entry.times.location_changed = Some(at(5))]);
    let version = &listed(&document, &id).list[0];
    assert_eq!(version.changed_after.parts, [VersionPart::Folder]);
    let whole = document.version(&id, 0).expect("the version");
    assert!(whole.changes.is_empty());
    assert_eq!(bring_back(&mut document, &id, 0), BroughtBack::IsTheSame);
}

/// Like its folder, the star says where somebody finds the entry. Who wants
/// last year's password back does not want the entry to leave the favorites,
/// or to turn up there again.
#[test]
fn the_star_stays_as_it_is_today() {
    let tags = |own: &str, star: Option<&str>| -> Vec<String> {
        let own = std::iter::once(own);
        own.chain(star).map(ToString::to_string).collect()
    };
    // Another program may write the word in its own way.
    let ways = [None, Some(FAVORITE_TAG), Some("favorite")];
    for (case, (then, now)) in ways
        .iter()
        .flat_map(|then| ways.iter().map(move |now| (*then, *now)))
        .enumerate()
    {
        for other_tags in [true, false] {
            let (mut document, id) = grown(&[]);
            edit(&mut document, &id, |entry| {
                entry.tags = tags("home", then);
                history::append(entry);
                entry.tags = tags(if other_tags { "books" } else { "home" }, now);
                entry.times.last_modification = Some(at(1));
            });
            let named = &listed(&document, &id).list[0].changed_after.parts;
            let is_named = named.contains(&VersionPart::Star);
            assert_eq!(is_named, then.is_some() != now.is_some(), "{case}");
            let changes = document.version(&id, 0).expect("the version").changes;
            let came = bring_back(&mut document, &id, 0);
            if other_tags {
                assert_eq!(changes.parts, [VersionPart::Tags], "{case}");
                assert_eq!(came, BroughtBack::Done, "{case}");
            } else {
                assert!(changes.is_empty(), "{case}: nothing to bring back");
                assert_eq!(came, BroughtBack::IsTheSame, "{case}");
            }
            let entry = document.database.entry(entry_id(&id)).expect("it");
            assert_eq!(entry.tags, tags("home", now), "{case}");
        }
    }
}

#[test]
fn the_list_is_as_long_as_it_was_asked_for() {
    let (mut document, id) = grown(&[]);
    edit(&mut document, &id, |entry| {
        let mut was = Entry::clone(entry);
        let earlier = (0..3_000).map(|minute| {
            was.times.last_modification = Some(at(minute));
            was.clone()
        });
        entry.history = Some(history::history_of(earlier.collect()));
    });
    let versions = document.versions(&id, 100).expect("an entry");
    assert_eq!((versions.list.len(), versions.count), (100, 3_000));
    let numbers: Vec<_> = versions.list.iter().map(|it| it.number).collect();
    assert_eq!(numbers, (0..100).collect::<Vec<_>>());
    let last = document.version(&id, 2_999).expect("the oldest");
    assert_eq!(last.times.changed_at, Some(at(0).and_utc()));
    assert_eq!(document.version(&id, 3_000), None);
}

#[test]
fn a_time_is_shown_as_the_file_has_it_or_not_at_all() {
    let (mut document, id) = grown(&[|_| {}, |_| {}, |_| {}]);
    let future = at(60 * 24 * 365 * 400);
    assert_eq!(listed(&document, &id).changed_at, Some(at(3).and_utc()));
    edit(&mut document, &id, |entry| {
        let earlier = entry.history.take().expect("a history");
        let mut versions = earlier.get_entries().clone();
        versions[0].times.last_modification = None;
        versions[1].times.last_modification = Some(Times::epoch());
        versions[2].times.last_modification = Some(future);
        entry.times.last_modification = Some(Times::epoch());
        entry.history = Some(history::history_of(versions));
    });
    assert_eq!(listed(&document, &id).changed_at, None);
    let times: Vec<_> = listed(&document, &id)
        .list
        .iter()
        .map(|version| version.changed_at)
        .collect();
    assert_eq!(times, [Some(future.and_utc()), None, None]);
}

#[test]
fn a_version_is_read_like_the_entry_of_today() {
    let (mut document, id) = grown(&[|entry| {
        entry.set_unprotected(fields::TITLE, "Books");
        entry.set_unprotected("PIN", "1");
        entry.times.expires = Some(false);
    }]);
    let today = document.snapshot().find_entry(&id).expect("today").clone();
    let version = document.version(&id, 0).expect("the version");
    assert_eq!(version.entry.id, today.id);
    assert_eq!(version.entry.title, "Bookshop");
    assert_eq!(version.entry.group_path, today.group_path);
    assert!(!version.entry.in_recycle_bin && version.entry.has_otp);
    assert_eq!(version.times.expires_at, Some(at(90_000).and_utc()));
    assert_eq!(version.times.changed_at, Some(at(0).and_utc()));
    assert_eq!(
        (version.files.count, version.files.first),
        (1, vec!["receipt.txt".into()])
    );
    // What is covered in it has no value here either.
    let shown = format!("{:?}", version.entry);
    assert!(!shown.contains("pw-one") && !shown.contains("0815"));

    document.delete_entry(&id).expect("into the trash");
    let version = document.version(&id, 1).expect("the version");
    assert!(version.entry.in_recycle_bin);
}

#[test]
fn a_value_is_read_from_its_own_field_only() {
    let (document, id) = grown(&[|entry| entry.set_protected("PIN", "0816")]);
    let read = |part| {
        let value = document.version_secret(&id, 0, part);
        value.map(|value| value.to_string())
    };
    assert!(read(VersionPart::Field("PIN")).as_deref() == Some("0815"));
    assert!(read(VersionPart::User).as_deref() == Some("nora"));
    assert!(read(VersionPart::Address).as_deref() == Some("https://shop.example"));
    for (case, part) in [
        ("no such field", VersionPart::Field("Password of today")),
        ("no one field", VersionPart::OneTimeCode),
        ("no field at all", VersionPart::Files),
    ] {
        assert!(read(part).is_none(), "{case}");
    }
}

// ------------------------------------------------------ bringing back --

#[test]
fn everything_comes_back_and_the_entry_as_it_was_is_kept() {
    for (case, change, _) in changes() {
        let (mut document, id) = grown(&[change]);
        let (then, now) = (
            Held::of(&document, &id, Some(0)),
            Held::of(&document, &id, None),
        );
        let generation = document.generation();
        assert_eq!(
            bring_back(&mut document, &id, 0),
            BroughtBack::Done,
            "{case}"
        );
        assert!(same(&document, &id, None, &then), "{case}: it is back");
        assert!(
            same(&document, &id, Some(0), &now),
            "{case}: nothing is lost"
        );
        assert!(
            same(&document, &id, Some(1), &then),
            "{case}: the version stays"
        );
        assert_eq!(listed(&document, &id).count, 2, "{case}");
        assert!(document.generation() > generation, "{case}: it is a change");
        let snapshot = document.snapshot().clone();
        document.refresh_snapshot();
        assert_eq!(*document.snapshot(), snapshot, "{case}: and shown");

        // The same way leads back.
        assert_eq!(
            bring_back(&mut document, &id, 0),
            BroughtBack::Done,
            "{case}"
        );
        assert!(same(&document, &id, None, &now), "{case}: undone");
        assert!(same(&document, &id, Some(0), &then), "{case}");
    }
}

/// What the last sync compares by is newer than on every other Mac.
#[test]
fn it_is_the_newest_change_of_the_entry() {
    let (mut document, id) = grown(&[|entry| entry.set_protected(fields::PASSWORD, "pw-two")]);
    let ahead = Times::now() + chrono::TimeDelta::seconds(3);
    edit(&mut document, &id, |entry| {
        entry.times.last_modification = Some(ahead);
    });
    assert_eq!(bring_back(&mut document, &id, 0), BroughtBack::Done);
    let changed = document.entry_times()[&id].changed_at.expect("a time");
    assert!(changed > ahead.and_utc());
}

/// After an edit was given up, for one, an entry can be older than one of its
/// versions. With the time of that and all it holds, the entry would be the
/// same version once more. A time that nobody believes moves nothing.
#[test]
fn it_never_has_the_time_of_a_version() {
    let _clock = Clock::stop();
    let ahead = |seconds| clock::now() + chrono::TimeDelta::seconds(seconds);
    for (version, entry, expected) in [(0, -9, 1), (2, -9, 3), (90_000_000, 3, 4)] {
        let (mut document, id) = grown(&[|entry| entry.set_protected(fields::PASSWORD, "pw-two")]);
        edit(&mut document, &id, |it| {
            it.times.last_modification = Some(ahead(entry));
            let earlier = it.history.take().expect("a history");
            let mut then = earlier.get_entries()[0].clone();
            then.times.last_modification = Some(ahead(version));
            it.history = Some(history::history_of(vec![then]));
        });
        assert_eq!(bring_back(&mut document, &id, 0), BroughtBack::Done);
        let changed = document.entry_times()[&id].changed_at.expect("a time");
        assert_eq!(changed, ahead(expected).and_utc());
    }
}

/// A version knows the folder it was in, and that can be gone.
#[test]
fn the_entry_stays_in_its_folder() {
    let mut database = Database::new();
    let folders: Vec<GroupId> = ["Old", "New"]
        .map(|name| {
            let mut root = database.root_mut();
            let mut folder = root.add_group();
            folder.name = name.into();
            folder.id()
        })
        .to_vec();
    let mut old = database.group_mut(folders[0]).expect("the old folder");
    let mut entry = old.add_entry();
    full(&mut entry);
    let id = entry.id().uuid().to_string();
    history::append(&mut entry);
    entry.set_protected(fields::PASSWORD, "pw-two");
    entry.move_to(folders[1]).expect("moved");
    database
        .group_mut(folders[0])
        .expect("the old folder")
        .remove();
    let mut document = document(database);
    let then = Held::of(&document, &id, Some(0));
    let version = document.version(&id, 0).expect("the version");
    let path = version.entry.group_path.last().map(AsRef::as_ref);
    assert_eq!(path, Some("New"), "where the entry is found today");
    assert_eq!(bring_back(&mut document, &id, 0), BroughtBack::Done);
    let entry = document.database.entry(entry_id(&id)).expect("the entry");
    assert!(entry.parent().id() == folders[1]);
    assert!(same(&document, &id, None, &then));
    let shown = document.snapshot().find_entry(&id).expect("shown");
    assert_eq!(shown.group_path.last().map(AsRef::as_ref), Some("New"));
}

#[test]
fn nothing_is_written_once_the_entry_is_another_one() {
    let changes: [(&str, Change); 4] = [
        ("a new password", |entry| {
            history::append(entry);
            entry.set_protected(fields::PASSWORD, "pw-of-another-mac");
        }),
        ("a password without a new version", |entry| {
            entry.set_protected(fields::PASSWORD, "pw-of-another-mac");
        }),
        ("a version less", |entry| {
            let earlier = entry.history.take().expect("a history");
            let versions = earlier.get_entries()[1..].to_vec();
            entry.history = Some(history::history_of(versions));
        }),
        ("only another time", |entry| {
            entry.times.last_modification = Some(at(500));
        }),
    ];
    for (case, change) in changes {
        let (mut document, id) = grown(&[
            |entry| entry.set_protected(fields::PASSWORD, "pw-two"),
            |entry| entry.set_protected(fields::PASSWORD, "pw-three"),
        ]);
        let seen = listed(&document, &id).seen;
        edit(&mut document, &id, change);
        let (before, generation) = (document.database.clone(), document.generation());
        for number in 0..3 {
            let came = document.bring_back(&id, number, seen, true);
            assert_eq!(came.expect("there"), BroughtBack::Changed, "{case}");
        }
        assert!(*document.database == before, "{case}: nothing is written");
        assert_eq!(document.generation(), generation, "{case}");
    }
}

#[test]
fn a_change_of_another_entry_is_none_of_this_one() {
    let (mut document, id) = grown(&[|entry| entry.set_protected(fields::PASSWORD, "pw-two")]);
    let seen = listed(&document, &id).seen;
    let mut root = document.database.root_mut();
    root.add_entry().set_unprotected(fields::TITLE, "Another");
    document.refresh_snapshot();
    assert_eq!(listed(&document, &id).seen, seen);
    let came = document.bring_back(&id, 0, seen, false);
    assert_eq!(came.expect("there"), BroughtBack::Done);
}

#[test]
fn an_entry_in_the_trash_shows_its_versions_and_gets_none_back() {
    let (mut document, id) = grown(&[|entry| entry.set_protected(fields::PASSWORD, "pw-two")]);
    document.delete_entry(&id).expect("into the trash");
    let versions = listed(&document, &id);
    assert!(versions.count >= 1);
    let last = versions.count - 1;
    let read = document.version_secret(&id, last, VersionPart::Password);
    assert!(read.is_some_and(|value| *value == "pw-one"));
    let before = document.database.clone();
    let came = document.bring_back(&id, last, versions.seen, true);
    assert_eq!(came.expect("there"), BroughtBack::InTrash);
    assert!(*document.database == before);
}

#[test]
fn an_unknown_entry_is_an_error() {
    let (mut document, id) = grown(&[|_| {}]);
    let seen = listed(&document, &id).seen;
    let nobody = "00000000-0000-0000-0000-000000000001";
    let came = document.bring_back(nobody, 0, seen, true);
    assert!(matches!(came, Err(MutationError::EntryNotFound)));
    assert_eq!(document.versions(nobody, 1), None);
    assert_eq!(document.version(nobody, 0), None);
}

#[test]
fn a_vault_without_versions_asks_before_it_loses_the_entry_as_it_is() {
    let (mut document, id) = grown(&[
        |entry| entry.set_protected(fields::PASSWORD, "pw-two"),
        |entry| entry.set_protected(fields::PASSWORD, "pw-three"),
    ]);
    document.database.meta.history_max_items = Some(0);
    document.refresh_snapshot();
    let version = document.version(&id, 1).expect("the version");
    assert_eq!(
        version.costs,
        Costs {
            loses_now: true,
            older: 1
        }
    );
    let before = document.database.clone();
    assert_eq!(bring_back(&mut document, &id, 1), BroughtBack::WouldLoseNow);
    assert!(*document.database == before, "nothing is written");

    let then = Held::of(&document, &id, Some(1));
    let seen = listed(&document, &id).seen;
    let came = document.bring_back(&id, 1, seen, true);
    assert_eq!(came.expect("there"), BroughtBack::Done);
    assert!(same(&document, &id, None, &then));
    assert_eq!(listed(&document, &id).count, 0);
}

/// The version that comes back makes room in a list that is full, so that the
/// oldest one stays.
#[test]
fn a_full_list_loses_nothing() {
    let (mut document, id) = grown(&[
        |entry| entry.set_protected(fields::PASSWORD, "pw-two"),
        |entry| entry.set_protected(fields::PASSWORD, "pw-three"),
        |entry| entry.set_protected(fields::PASSWORD, "pw-four"),
    ]);
    document.database.meta.history_max_items = Some(3);
    let version = document.version(&id, 1).expect("the version");
    assert_eq!(version.costs, Costs::default());
    let there = passwords(&document, &id);
    assert_eq!(bring_back(&mut document, &id, 1), BroughtBack::Done);
    assert!(passwords(&document, &id) == there);
    assert_eq!(listed(&document, &id).count, 3);
}

fn passwords(document: &VaultDocument, id: &str) -> BTreeSet<String> {
    let entry = document.database.entry(entry_id(id)).expect("the entry");
    let earlier = (0..held(&entry)).filter_map(|number| nth(&entry, number));
    let earlier = earlier.map(|version| version.get_password().unwrap_or_default().to_string());
    earlier
        .chain(entry.get_password().map(ToString::to_string))
        .collect()
}

/// A mark is no change of the person: it says something about the entry of
/// today, such as that a notice about it is hidden.
#[test]
fn the_marks_of_ferrispass_stay_as_they_are() {
    let (mut document, id) = grown(&[|entry| {
        entry.set_protected(fields::PASSWORD, "pw-two");
        entry.custom_data.remove("FerrisPass.Then");
        entry.custom_data.insert("Plugin".into(), item("2"));
    }]);
    edit(&mut document, &id, |entry| {
        let earlier = entry.history.take().expect("a history");
        let mut versions = earlier.get_entries().clone();
        for version in &mut versions {
            version
                .custom_data
                .insert("FerrisPass.Then".into(), item("1"));
            version.custom_data.insert("Plugin".into(), item("1"));
        }
        entry.history = Some(history::history_of(versions));
        entry.custom_data.insert("FerrisPass.Now".into(), item("1"));
    });
    assert_eq!(bring_back(&mut document, &id, 0), BroughtBack::Done);
    let entry = document.database.entry(entry_id(&id)).expect("the entry");
    let mut keys: Vec<_> = entry.custom_data.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["FerrisPass.Now", "Plugin"]);
    assert!(entry.custom_data["Plugin"].value == item("1").value);
}

/// A list of a hundred versions holds up to three names for each, and a small
/// file can have names of a hundred million letters.
#[test]
fn a_name_that_goes_on_and_on_is_cut() {
    let endless = "ä".repeat(500_000);
    let (document, id) = grown(&[|entry| {
        entry.set_unprotected("ä".repeat(500_000), "1");
        entry.add_attachment("ä".repeat(500_000), Value::protected(vec![1]));
        history::append(entry);
    }]);
    let list = listed(&document, &id).list;
    let named = list.iter().flat_map(|version| &version.changed_after.parts);
    let lengths = named.filter_map(|part| match part {
        VersionPart::Field(name) => Some(name.len()),
        _ => None,
    });
    let files = document.version(&id, 0).expect("the version").files.first;
    let lengths: Vec<usize> = lengths.chain(files.iter().map(String::len)).collect();
    assert!(lengths.len() >= 2, "a field and a file");
    assert!(lengths.iter().all(|length| *length < endless.len() / 10));
}

/// Merges up to 0.9.5 could leave a version in the list twice. The second
/// copies go first, and nobody is asked about them.
#[test]
fn a_second_copy_is_no_loss() {
    let (mut document, id) = grown(&[|entry| put(entry, 1), |entry| put(entry, 2)]);
    edit(&mut document, &id, |entry| {
        let earlier = entry.history.take().expect("two versions");
        let twice = |version: &Entry| [version.clone(), version.clone()];
        let all = earlier.get_entries().iter().flat_map(twice).collect();
        entry.history = Some(history::history_of(all));
    });
    // Each of the two once, and what the entry holds now.
    document.database.meta.history_max_items = Some(3);
    document.refresh_snapshot();
    let held = |document: &VaultDocument| -> BTreeSet<[u8; 32]> {
        let entry = document.database.entry(entry_id(&id)).expect("the entry");
        history::digests(&entry).into_iter().collect()
    };
    let before = held(&document);
    let version = document.version(&id, 0).expect("the version");
    assert_eq!(version.costs, Costs::default());
    assert_eq!(bring_back(&mut document, &id, 0), BroughtBack::Done);
    assert!(held(&document).is_superset(&before));
}

/// Other copies of the version that comes back make room first, whenever they
/// were made: the entry holds the same from then on. So the oldest one stays,
/// and nobody is told of a loss.
#[test]
fn a_copy_of_what_comes_back_goes_before_any_other() {
    for (case, steps, cap, brings, expected) in [
        ("two of them", [2, 1, 1, 0], 2, 0, vec!["pw-0", "pw-2"]),
        ("the older one", [2, 1, 1, 0], 2, 1, vec!["pw-0", "pw-2"]),
        (
            "as many as have to",
            [2, 1, 1, 0],
            3,
            0,
            vec!["pw-0", "pw-1", "pw-2"],
        ),
        ("only the two", [1, 1, 1, 0], 1, 0, vec!["pw-0"]),
    ] {
        let (mut document, id) = grown(&[]);
        edit(&mut document, &id, |entry| {
            put(entry, steps[0]);
            for (minute, step) in (1..).zip(&steps[1..]) {
                history::append(entry);
                put(entry, *step);
                entry.times.last_modification = Some(at(minute));
            }
        });
        document.database.meta.history_max_items = Some(cap);
        document.refresh_snapshot();
        let version = document.version(&id, brings).expect("the version");
        assert_eq!(version.costs, Costs::default(), "{case}");
        assert_eq!(bring_back(&mut document, &id, brings), BroughtBack::Done);
        let entry = document.database.entry(entry_id(&id)).expect("the entry");
        let earlier = (0..held(&entry)).filter_map(|number| nth(&entry, number));
        let earlier = earlier.map(|it| it.get_password().unwrap_or_default().to_string());
        let earlier: Vec<String> = earlier.collect();
        assert!(earlier == expected, "{case}: {} stay", earlier.len());
    }
}

/// The first few by the alphabet, whatever order the file has them in, and how
/// many there are.
#[test]
fn only_the_first_files_are_named() {
    for files in [0, 1, 5, 6, 40] {
        let (document, id) = grown(&[|entry| {
            entry.remove_attachment_by_name("receipt.txt");
        }]);
        let mut document = document;
        edit(&mut document, &id, |entry| {
            for at in 0..files {
                // Not in the order of the alphabet.
                let name = format!("{:02}.pdf", at * 7 % 41);
                entry.add_attachment(name, Value::protected(vec![1]));
            }
        });
        let names = document.file_names(&id);
        let mut expected: Vec<_> = (0..files)
            .map(|at| format!("{:02}.pdf", at * 7 % 41))
            .collect();
        expected.sort();
        expected.truncate(FILES_NAMED);
        assert_eq!((names.count, names.first), (files, expected));
    }
}

/// The password that was still to be changed on a website is gone, and what
/// was known of its strength.
#[test]
fn a_step_that_waits_for_the_password_is_over() {
    for (case, change, over) in [
        (
            "a password",
            (|entry| entry.set_protected(fields::PASSWORD, "pw-two")) as Change,
            true,
        ),
        (
            "notes",
            |entry| entry.set_unprotected(fields::NOTES, "another note"),
            false,
        ),
    ] {
        let (mut document, id) = grown(&[change]);
        let password = document.password_for_entry(&id).expect("one");
        let step = OpenSince::new(document.generation(), &password);
        document.put_step(&id, Some(step));
        let held = entry_id(&id);
        let (stamp, password) = document.password_to_estimate(held).expect("one");
        document.keep_strength(held, stamp, password.strength());
        assert_eq!(bring_back(&mut document, &id, 0), BroughtBack::Done);
        assert_eq!(document.strengths_kept() == 0, over, "{case}");
        assert_eq!(document.step_of(&id).is_none(), over, "{case}");
    }
}

#[test]
fn it_is_in_the_file_as_well() {
    let folder = tempfile::TempDir::new().expect("a folder");
    let path = folder.path().join("vault.kdbx");
    let through_the_file = |document: &VaultDocument| {
        document.save_payload().save_to(&path).expect("saved");
        KeePassRepository::open(&path, "vault-pw", None).expect("read")
    };
    let all: Vec<Change> = changes().into_iter().map(|(_, change, _)| change).collect();
    let (mut document, id) = grown(&[|entry| entry.set_protected("PIN", "1")]);
    document.database.meta.history_max_items = Some(-1);
    edit(&mut document, &id, |entry| {
        for change in all {
            history::append(entry);
            change(entry);
        }
    });
    // A file says some things more than an entry that was just made.
    let mut document = through_the_file(&document);
    let count = listed(&document, &id).count;
    assert!(count > 25);
    for number in [count - 1, 7, 3] {
        let then = Held::of(&document, &id, Some(number));
        assert_eq!(bring_back(&mut document, &id, number), BroughtBack::Done);
        let of = |document: &VaultDocument| -> Vec<Held> {
            let earlier = listed(document, &id).count;
            let earlier = (0..earlier).map(|number| Held::of(document, &id, Some(number)));
            earlier.collect()
        };
        let read = through_the_file(&document);
        assert!(same(&read, &id, None, &then), "version {number}");
        assert!(of(&read) == of(&document), "the others after {number}");
    }
}

#[test]
fn nothing_prints_a_name_or_a_value() {
    let (document, id) = grown(&[|entry| {
        entry.set_unprotected("My own name", "secret");
        entry.add_attachment("My own file.pdf", Value::protected(vec![1]));
    }]);
    let whole = document.version(&id, 0).expect("the version");
    let printed = format!("{:?} {whole:?}", listed(&document, &id));
    for text in ["My own", "secret", "receipt"] {
        assert!(!printed.contains(text), "a text of the entry is printed");
    }
}

// ------------------------------------------------------------- random --

/// A change that puts one of a few passwords and notes into the entry, so
/// that some versions are the same as others.
fn put(entry: &mut EntryMut<'_>, what: u8) {
    entry.set_protected(fields::PASSWORD, format!("pw-{}", what % 4));
    entry.set_unprotected(fields::NOTES, format!("note {}", what / 4 % 2));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    /// Whatever the limit is and whichever version comes back: the entry holds
    /// it, what it held before is kept wherever anything is, and no more goes
    /// than somebody was told.
    #[test]
    fn no_more_is_lost_than_was_said(
        steps in proptest::collection::vec(0..8_u8, 1..9),
        cap in proptest::option::of(0..7_usize),
        numbers in proptest::collection::vec(0..9_usize, 1..5),
        yes in any::<bool>(),
    ) {
        let (mut document, id) = grown(&[]);
        edit(&mut document, &id, |entry| {
            for (minute, step) in (1..).zip(&steps) {
                history::append(entry);
                put(entry, *step);
                entry.times.last_modification = Some(at(minute));
            }
        });
        document.database.meta.history_max_items = Some(cap.map_or(-1, |cap| cap as _));
        document.refresh_snapshot();
        for number in numbers {
            let contents = |document: &VaultDocument| -> Vec<[u8; 32]> {
                let entry = document.database.entry(entry_id(&id)).expect("the entry");
                history::digests(&entry)
            };
            let versions = document.versions(&id, usize::MAX).expect("an entry");
            let Some(version) = document.version(&id, number) else {
                prop_assert!(number >= versions.count);
                let came = document.bring_back(&id, number, versions.seen, yes);
                prop_assert_eq!(came.expect("there"), BroughtBack::Changed);
                continue;
            };
            let (before, was) = (document.database.clone(), contents(&document));
            let (now, then) = (Held::of(&document, &id, None), Held::of(&document, &id, Some(number)));
            let came = document.bring_back(&id, number, versions.seen, yes).expect("there");
            if came != BroughtBack::Done {
                prop_assert!(*document.database == before, "nothing is written");
                match came {
                    BroughtBack::IsTheSame => prop_assert!(version.changes.is_empty()),
                    BroughtBack::WouldLoseNow => prop_assert!(version.costs.loses_now && !yes),
                    _ => prop_assert!(false, "neither changed nor in the trash"),
                }
                continue;
            }
            prop_assert!(!version.changes.is_empty());
            prop_assert!(Held::of(&document, &id, None) == then, "it is back");
            let is = contents(&document);
            let lost: BTreeSet<_> = was.iter().filter(|it| !is.contains(it)).collect();
            let loses_now = version.costs.loses_now;
            prop_assert_eq!(loses_now, cap == Some(0));
            // Nothing is gone that the page did not count, and it counts
            // nothing that is still there.
            prop_assert_eq!(lost.len(), version.costs.older + usize::from(loses_now));
            if !loses_now {
                prop_assert!(Held::of(&document, &id, Some(0)) == now, "what it was is kept");
            }
            if let Some(cap) = cap {
                prop_assert!(held(&document.database.entry(entry_id(&id)).expect("it")) <= cap.max(versions.count));
            }
        }
    }
}
