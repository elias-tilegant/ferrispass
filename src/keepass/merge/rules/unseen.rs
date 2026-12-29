//! What stays in the trash because the deletion had never heard of a password
//! below the version on top, and what goes all the same.

use base64::{Engine as _, engine::general_purpose::STANDARD};

use super::answered::seconds;
use super::deletions::{come_to_rest, delete_folder_for_good, notes_that_it_has_stayed};
use super::*;
use crate::keepass::damaged_files;
use crate::keepass::document::StoppedClock;
use crate::keepass::repository::KeePassRepository;

const SECRETS: [&str; 4] = [
    fields::PASSWORD,
    fields::OTP,
    "PIN",
    "KPEX_PASSKEY_PRIVATE_KEY_PEM",
];

fn hide(db: &mut Database, id: EntryId, minute: i64, field: &str, value: &str) {
    change(db, id, minute, |entry| entry.set_protected(field, value));
}

/// What the versions of an entry hold in this field, the one on top as well.
fn every(db: &Database, id: EntryId, field: &str) -> Vec<String> {
    let entry = db.entry(id).expect("the entry");
    let versions = super::super::common::line_of(&entry);
    let values = versions.iter().filter_map(|version| version.get(field));
    values.map(str::to_string).collect()
}

/// Two Macs set a value of their own, and the second one throws the entry away.
/// The first one takes that in: in the trash nobody is asked, and its own value
/// is among the earlier versions. Gives back both.
fn below_the_top(field: &str, limit: isize) -> ([Database; 2], EntryId) {
    let (mut base, id) = vault();
    base.meta.history_max_items = Some(limit);
    let (mut first, mut second) = (base.clone(), base);
    hide(&mut first, id, 5, field, "of the first");
    hide(&mut second, id, 7, field, "of the second");
    let bin = trash(&second);
    relocate(&mut second, id, 8, bin);
    let first = without_a_word(&first, &second, id);
    assert_eq!(value(&first, id, field), "of the second");
    assert!(every(&first, id, field).contains(&"of the first".into()));
    ([first, second], id)
}

/// The second Mac empties its trash before it has seen that. The entry stays in
/// the trash of the first one with both values, and nobody is asked. That goes
/// for whatever somebody would be asked about elsewhere, and for nothing else.
#[test]
fn a_secret_the_deletion_has_never_heard_of_stays_in_the_trash() {
    for field in SECRETS {
        let ([first, mut second], id) = below_the_top(field, 10);
        delete_for_good(&mut second, id, 15);
        let merged = without_a_word(&first, &second, id);
        let entry = merged.entry(id).expect(field);
        assert_eq!(entry.parent().id(), trash(&merged));
        assert!(every(&merged, id, field).contains(&"of the first".into()));
        let times = [at(15).and_utc().timestamp().to_string()];
        assert_eq!(notes_that_it_has_stayed(&merged, id), times);
    }
    let (base, id) = vault();
    let (mut first, mut second) = (base.clone(), base);
    set(&mut first, id, 5, fields::NOTES, "of the first");
    set(&mut second, id, 7, fields::NOTES, "of the second");
    let bin = trash(&second);
    relocate(&mut second, id, 8, bin);
    let first = without_a_word(&first, &second, id);
    delete_for_good(&mut second, id, 15);
    assert!(without_a_word(&first, &second, id).entry(id).is_none());
}

/// A field that is hidden now is one of them, also where it was not yet.
#[test]
fn a_field_that_was_hidden_later_is_a_secret_in_every_version() {
    let (base, id) = vault();
    let (mut first, mut second) = (base.clone(), base);
    set(&mut first, id, 5, "PIN", "1234");
    hide(&mut second, id, 7, "PIN", "5678");
    let bin = trash(&second);
    relocate(&mut second, id, 8, bin);
    let first = without_a_word(&first, &second, id);
    delete_for_good(&mut second, id, 15);
    let merged = without_a_word(&first, &second, id);
    assert!(every(&merged, id, "PIN").contains(&"1234".into()));
}

/// And one that is hidden only in a version before the twenty a record names. A
/// value of it that the deletion has never seen is a secret all the same.
#[test]
fn a_field_that_was_hidden_long_ago_is_still_a_secret() {
    for is_hidden_once in [true, false] {
        let (mut base, id) = vault();
        base.meta.history_max_items = Some(-1);
        if is_hidden_once {
            hide(&mut base, id, 1, "PIN", "1234");
        }
        set(&mut base, id, 2, "PIN", "5678");
        for minute in 3..=30 {
            set(&mut base, id, minute, fields::NOTES, &format!("{minute}"));
        }
        let (mut first, mut second) = (base.clone(), base);
        set(&mut first, id, 40, "PIN", "never sent");
        set(&mut second, id, 41, "PIN", "9012");
        let bin = trash(&second);
        relocate(&mut second, id, 42, bin);
        let first = without_a_word(&first, &second, id);
        delete_for_good(&mut second, id, 50);
        let is_there = without_a_word(&first, &second, id).entry(id).is_some();
        assert_eq!(is_there, is_hidden_once);
    }
}

/// Both have thrown it away in one second. The time on top is the one the
/// deletion names, and what is below it is not.
#[test]
fn a_password_below_a_top_of_the_same_second_stays_in_the_trash() {
    let (base, id) = vault();
    let bin = trash(&base);
    let (mut first, mut second) = (base.clone(), base);
    hide(&mut first, id, 5, fields::PASSWORD, "of the first");
    hide(&mut second, id, 6, fields::PASSWORD, "of the second");
    for db in [&mut first, &mut second] {
        relocate(db, id, 8, bin);
    }
    delete_for_good(&mut second, id, 15);
    let merged = without_a_word(&first, &second, id);
    assert_eq!(value(&merged, id, fields::PASSWORD), "of the first");
}

/// Both have thrown away the folder it is in, and one deletes that with
/// everything in it. The entry stays in the trash.
#[test]
fn it_stays_if_its_folder_was_deleted_as_well() {
    let (base, id) = vault();
    let work = folder(&base, "Work");
    let bin = trash(&base);
    let (mut first, mut second) = (base.clone(), base);
    hide(&mut first, id, 5, fields::PASSWORD, "of the first");
    hide(&mut second, id, 7, fields::PASSWORD, "of the second");
    for db in [&mut first, &mut second] {
        relocate_folder(db, work, 8, bin);
    }
    let first = without_a_word(&first, &second, id);
    delete_folder_for_good(&mut second, work, 15);
    let merged = without_a_word(&first, &second, id);
    let above = merged.entry(id).expect("the entry").parent().id();
    assert!(deleted::is_in_trash(&merged, above));
    let every = every(&merged, id, fields::PASSWORD);
    assert!(every.contains(&"of the first".into()));
}

/// Whoever deletes it once more has seen everything. It goes everywhere, from
/// the Mac it has stayed on as from the other one, and does not come back.
#[test]
fn what_has_stayed_for_a_password_goes_with_the_next_deletion() {
    for limit in [-1, 10, 2] {
        for knows_together in [false, true] {
            let ([first, second], id) = below_the_top(fields::PASSWORD, limit);
            // A third one has the entry in its trash and has heard of nothing.
            let third = second.clone();
            let mut emptied = second;
            delete_for_good(&mut emptied, id, 15);
            let macs = [first, emptied.clone(), third];
            let rest = come_to_rest(emptied, macs, knows_together);
            let entry = rest.entry(id).expect("it stays");
            assert_eq!(entry.parent().id(), trash(&rest));

            let mut emptied = rest.clone();
            delete_for_good(&mut emptied, id, 2_000);
            for empties in 0..3 {
                let mut macs = [rest.clone(), rest.clone(), rest.clone()];
                macs[empties] = emptied.clone();
                for file in [&rest, &emptied] {
                    let rest = come_to_rest(file.clone(), macs.clone(), knows_together);
                    assert!(rest.entry(id).is_none(), "{limit}, {empties}");
                }
            }
        }
    }
}

/// One Mac, and the file as it has sent it before it emptied the trash. The
/// deletion knows every password there ever was. A record names the latest twenty
/// versions, and an entry can have more: the ones before them count as known, or
/// it would never go. That goes by the list and not by the times.
#[test]
fn what_one_mac_has_deleted_goes_whatever_it_has_held() {
    // Each change leaves a version, and so does the way into the trash.
    let sizes = [(10, 3), (10, 14), (2, 5), (0, 3)];
    let unlimited = [19, 20, 21, 45].map(|changes| (-1, changes));
    for (limit, changes) in sizes.into_iter().chain(unlimited) {
        // As it should be, by a clock that was behind, and in the second of the
        // change before.
        for last_but_one in [changes - 1, -30, changes - 2] {
            let (mut db, id) = vault();
            db.meta.history_max_items = Some(limit);
            let bin = trash(&db);
            for change in 1..=changes {
                let field = SECRETS[change as usize % 2];
                let is_it = change == changes - 1;
                let minute = if is_it { last_but_one } else { change };
                hide(&mut db, id, minute, field, &format!("value {change}"));
            }
            relocate(&mut db, id, 50, bin);
            let file = db.clone();
            delete_for_good(&mut db, id, 60);
            let rest = without_a_word(&file, &db, id);
            let is_gone = rest.entry(id).is_none();
            assert!(is_gone, "{limit}, {changes}, {last_but_one}");
        }
    }
}

/// A record also stops at twenty places. Where each version was somewhere else,
/// and two of them are of one second, it names twenty places and fewer versions.
/// The ones before them count as known all the same.
#[test]
fn it_goes_if_the_places_have_filled_the_record() {
    let (mut db, id) = vault();
    db.meta.history_max_items = Some(-1);
    let (bin, work) = (trash(&db), folder(&db, "Work"));
    hide(&mut db, id, 1, fields::PASSWORD, "the oldest");
    hide(&mut db, id, 2, fields::PASSWORD, "the next one");
    for minute in 3..=40 {
        let to = if minute % 2 == 0 { bin } else { work };
        relocate(&mut db, id, minute, to);
    }
    let mut entry = db.entry_mut(id).expect("the entry");
    let versions = entry.history.take().expect("the versions");
    let mut versions = versions.get_entries().clone();
    let latest = versions.len() - 5;
    versions[latest].times.last_modification = versions[latest + 1].times.last_modification;
    entry.history = Some(history::history_of(versions));
    let file = db.clone();
    delete_for_good(&mut db, id, 60);
    assert!(without_a_word(&file, &db, id).entry(id).is_none());
}

/// The same record, and the other Mac lacks a version of which only the place
/// tells that. Its list is not the one the record was made from, so nothing in
/// it counts as known by the order.
#[test]
fn a_password_stays_if_a_place_of_the_record_is_missing() {
    for is_one_missing in [true, false] {
        let (mut base, id) = vault();
        base.meta.history_max_items = Some(-1);
        let bin = trash(&base);
        relocate(&mut base, id, 60, bin);
        let mut first = base.entry_mut(id).expect("the entry");
        let versions = first.history.take().expect("the versions");
        let version = |made, placed| {
            let mut one = versions.get_entries()[0].clone();
            one.times.last_modification = Some(at(made));
            one.times.location_changed = Some(at(placed));
            one
        };
        let named = [version(2, 2)].into_iter();
        let named: Vec<_> = named
            .chain((2..=20).map(|it| version(it, it + 1)))
            .collect();
        let mut never_sent = version(1, 1);
        never_sent.set_protected(fields::PASSWORD, "never sent");
        let there = named.iter().skip(usize::from(is_one_missing)).cloned();
        let there = [never_sent].into_iter().chain(there).collect();
        first.history = Some(history::history_of(there));
        let mut gone = base.clone();
        let mut second = gone.entry_mut(id).expect("the entry");
        second.history = Some(history::history_of(named));
        delete_for_good(&mut gone, id, 80);
        let is_there = without_a_word(&base, &gone, id).entry(id).is_some();
        assert_eq!(is_there, is_one_missing);
    }
}

/// Twenty versions and more on both, and one of them has a password nobody has
/// sent. If it stands after the first one the record names, the entry stays, and
/// if one of those it names is missing here. Before them nobody can tell, and it
/// goes. What has stayed goes with the next deletion.
#[test]
fn a_password_among_the_twenty_latest_versions_is_never_taken_for_known() {
    for (at_version, is_one_missing, stays) in [
        (30, false, true),
        (15, false, true),
        (5, false, false),
        (5, true, true),
    ] {
        let (mut base, id) = vault();
        base.meta.history_max_items = Some(-1);
        let bin = trash(&base);
        for change in 1..=30 {
            set(
                &mut base,
                id,
                2 * change,
                fields::NOTES,
                &format!("{change}"),
            );
        }
        relocate(&mut base, id, 70, bin);
        let mut gone = base.clone();
        delete_for_good(&mut gone, id, 80);
        let mut entry = base.entry_mut(id).expect("the entry");
        let versions = entry.history.take().expect("the versions");
        let mut versions = versions.get_entries().clone();
        let mut one = versions[at_version].clone();
        one.set_protected(fields::PASSWORD, "never sent");
        let time = &mut one.times.last_modification;
        *time = time.map(|time| time + TimeDelta::minutes(1));
        versions.insert(at_version + 1, one);
        if is_one_missing {
            versions.remove(20);
        }
        entry.history = Some(history::history_of(versions));
        let merged = without_a_word(&base, &gone, id);
        let is_there = merged.entry(id).is_some();
        assert_eq!(is_there, stays, "{at_version}, {is_one_missing}");
        if stays {
            let mut gone = merged.clone();
            delete_for_good(&mut gone, id, 90);
            assert!(without_a_word(&merged, &gone, id).entry(id).is_none());
        }
    }
}

/// What a file can hold in place of the times of a version, and what tells
/// nothing about when it was made.
const NO_TIMES: [&str; 6] = [
    "",
    "<Times/>",
    "<Times><CreationTime>2026-01-01T00:01:00Z</CreationTime></Times>",
    "<Times><LastModificationTime/></Times>",
    "<Times><LastModificationTime>some day</LastModificationTime></Times>",
    "<Times><LastModificationTime>0001-01-01T00:00:00Z</LastModificationTime></Times>",
];

/// A file with an entry in its trash, and what it holds for the times of one of
/// its earlier versions. That one is not in it for `None`.
fn file_of_another_program(times: Option<&str>) -> (Vec<u8>, EntryId) {
    let [root, bin, id] = [1, 2, 3].map(uuid::Uuid::from_u128);
    let entry = |times: &str, password: &str, earlier: &str| {
        let uuid = STANDARD.encode(id.as_bytes());
        format!(
            "<Entry><UUID>{uuid}</UUID>{times}<String><Key>Password</Key>\
             <Value Protected=\"True\">{}</Value></String>{earlier}</Entry>",
            STANDARD.encode(password)
        )
    };
    let made = |minute: u8| {
        let time = format!("2026-01-01T00:0{minute}:00Z");
        format!(
            "<Times><LastModificationTime>{time}</LastModificationTime>\
             <LocationChanged>{time}</LocationChanged></Times>"
        )
    };
    let between = times.map(|times| entry(times, "without a time", ""));
    let earlier = [
        entry(&made(0), "first", ""),
        between.unwrap_or_default(),
        entry(&made(2), "last", ""),
    ];
    let earlier = format!("<History>{}</History>", earlier.concat());
    let group = |id: uuid::Uuid, name: &str, inside: &str| {
        let (uuid, times) = (STANDARD.encode(id.as_bytes()), made(0));
        format!("<Group><UUID>{uuid}</UUID><Name>{name}</Name>{times}{inside}</Group>")
    };
    let thrown = group(bin, "Trash", &entry(&made(3), "last", &earlier));
    let xml = format!(
        "<KeePassFile><Meta><RecycleBinEnabled>True</RecycleBinEnabled>\
         <RecycleBinUUID>{}</RecycleBinUUID></Meta>\
         <Root>{}<DeletedObjects/></Root></KeePassFile>",
        STANDARD.encode(bin.as_bytes()),
        group(root, "Root", &thrown)
    );
    (damaged_files::file_with_xml(xml), EntryId::from_uuid(id))
}

/// A program can write an earlier version without a time, and it has none each
/// time the file is read. The record says that there was one, so the entry goes
/// from everywhere. A deletion that has never seen one does not know what it
/// holds.
#[test]
fn a_password_in_a_version_without_a_time_goes_if_the_deletion_had_one() {
    let open = |file: &[u8]| {
        let vault = KeePassRepository::open_bytes(file, damaged_files::PASSWORD, None);
        vault.expect("a vault")
    };
    let saved = |db: &Database| {
        let mut file = Vec::new();
        let key = keepass::DatabaseKey::new().with_password(damaged_files::PASSWORD);
        db.save(&mut file, key).expect("the file");
        file
    };
    // Two deletions of one second are one deletion.
    let clock = StoppedClock::stop();
    let (unknown, id) = file_of_another_program(None);
    let deleted = |file: &[u8]| {
        let mut vault = open(file);
        vault
            .delete_entry_permanent(&id.uuid().to_string())
            .expect("the entry");
        open(&saved(vault.database()))
    };
    for times in NO_TIMES {
        let (file, _) = file_of_another_program(Some(times));
        let here = open(&file);
        let entry = here.database().entry(id).expect("the entry");
        let mut versions = history::oldest_first(&entry).into_iter();
        let version = versions.find(|it| it.get(fields::PASSWORD) == Some("without a time"));
        let time = version.expect("the version").times.last_modification;
        assert_eq!(seconds(time), 0, "{times}");
        let gone = deleted(&file);
        let merged = without_a_word(here.database(), gone.database(), id);
        assert!(merged.entry(id).is_none(), "{times}");

        let gone = deleted(&unknown);
        clock.goes_on(1);
        let stays = without_a_word(here.database(), gone.database(), id);
        let file = saved(&stays);
        let here = open(&file);
        let trash = trash(here.database());
        let entry = here.database().entry(id).expect(times);
        assert_eq!(entry.parent().id(), trash);
        assert!(every(here.database(), id, fields::PASSWORD).contains(&"without a time".into()));
        let gone = deleted(&file);
        let merged = without_a_word(here.database(), gone.database(), id);
        assert!(merged.entry(id).is_none(), "{times}");
    }
}

/// The two versions are not the same, and what is hidden in them is.
#[test]
fn a_password_the_deletion_knew_from_another_version_goes() {
    let (mut base, id) = vault();
    hide(&mut base, id, 1, fields::PASSWORD, "of both");
    let (mut first, mut second) = (base.clone(), base);
    hide(&mut first, id, 4, fields::PASSWORD, "in between");
    hide(&mut first, id, 5, fields::PASSWORD, "of both");
    hide(&mut second, id, 7, fields::PASSWORD, "in between");
    hide(&mut second, id, 9, fields::PASSWORD, "of the second");
    let bin = trash(&second);
    relocate(&mut second, id, 10, bin);
    let first = without_a_word(&first, &second, id);
    delete_for_good(&mut second, id, 15);
    assert!(without_a_word(&first, &second, id).entry(id).is_none());
}

/// KeePassXC does not write down what it knew. What was changed after the last
/// exchange stays. For the rest its deletion is the later of the two, and the
/// entry goes with every version it has, the password below as well.
#[test]
fn what_another_program_empties_goes_by_the_last_exchange() {
    let ([first, mut second], id) = below_the_top(fields::PASSWORD, 10);
    delete_elsewhere(&mut second, id, 15);
    for (exchanged, stays) in [(Some(3), true), (Some(10), false), (None, false)] {
        let known = Known::new(exchanged.map(at), []);
        let report = compare(&first, &second, &known);
        assert_eq!(report.questions(), []);
        let merged = apply(&first, &second, &Answers::default(), &report);
        let merged = merged.expect("the merge");
        assert_eq!(merged.entry(id).is_some(), stays, "{exchanged:?}");
    }
}

/// A vault that keeps no versions has nothing below the one on top. So the two
/// passwords are asked about in the trash as well, and what somebody has
/// decided against does not keep the entry.
#[test]
fn without_earlier_versions_it_was_asked_about_before() {
    let (mut base, id) = vault();
    base.meta.history_max_items = Some(0);
    let (mut first, mut second) = (base.clone(), base);
    hide(&mut first, id, 5, fields::PASSWORD, "of the first");
    hide(&mut second, id, 7, fields::PASSWORD, "of the second");
    let bin = trash(&second);
    relocate(&mut second, id, 8, bin);
    for db in [&mut first, &mut second] {
        db.entry_mut(id).expect("it").history = None;
    }
    let question = asked(&first, &second, &NOBODY_KNOWS());
    assert_eq!(whats(&question), [What::Password]);
    for side in [Side::Local, Side::Remote] {
        let decided = answered(&first, &second, &NOBODY_KNOWS(), side);
        let mut gone = decided.clone();
        delete_for_good(&mut gone, id, 5_000);
        assert!(without_a_word(&decided, &gone, id).entry(id).is_none());
    }
}
