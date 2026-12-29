//! What stands in the record of a deletion besides the versions, and what a
//! damaged or a made-up one can do.

use super::*;

fn key(id: EntryId, minute: i64) -> String {
    let at = at(minute).and_utc().timestamp();
    format!("FerrisPass.Deleted.{}.{at}", id.uuid())
}

fn record(db: &Database, id: EntryId, minute: i64) -> String {
    match &db.meta.custom_data[&key(id, minute)].value {
        Some(CustomDataValue::String(text)) => text.clone(),
        _ => panic!("no text"),
    }
}

/// The same deletion with another record.
fn with_record(db: &Database, id: EntryId, minute: i64, text: String) -> Database {
    let mut db = db.clone();
    let item = db.meta.custom_data.get_mut(&key(id, minute));
    item.expect("the record").value = Some(CustomDataValue::String(text));
    db
}

fn second(minute: i64) -> i64 {
    at(minute).and_utc().timestamp()
}

/// In one second one Mac has set a password, and the other one has moved the
/// entry. Both have both versions, and the entry lies in the trash. Gives back
/// that and what is left after one of them has deleted it for good.
fn changed_and_moved_in_one_second() -> ([Database; 2], EntryId) {
    let (base, id) = vault();
    let (mut first, mut other) = (base.clone(), base);
    set(&mut first, id, 5, fields::PASSWORD, "of that second");
    set(&mut first, id, 8, fields::PASSWORD, "the last one");
    let root = other.root().id();
    relocate(&mut other, id, 5, root);
    let mut thrown = without_a_word(&first, &other, id);
    let bin = trash(&thrown);
    relocate(&mut thrown, id, 10, bin);
    let mut gone = thrown.clone();
    delete_for_good(&mut gone, id, 15);
    ([thrown, gone], id)
}

/// A record names seconds, and one in which the entry was moved is taken for
/// that. If it was changed in the same one, the record says that too. Without
/// the word the deletion would not know a version it had itself, and the entry
/// would come back out of every trash that is emptied.
#[test]
fn a_record_says_which_second_had_a_change_and_a_move() {
    let ([thrown, gone], id) = changed_and_moved_in_one_second();
    let text = record(&gone, id, 15);
    let word = format!(" both {}", second(5));
    assert!(text.contains(&word), "{text}");
    assert!(without_a_word(&thrown, &gone, id).entry(id).is_none());
    let without = with_record(&gone, id, 15, text.replace(&word, ""));
    assert!(without_a_word(&thrown, &without, id).entry(id).is_some());

    // Nothing says it where there is no such second.
    let (mut base, id) = vault();
    set(&mut base, id, 5, fields::PASSWORD, "second");
    let bin = trash(&base);
    relocate(&mut base, id, 6, bin);
    delete_for_good(&mut base, id, 7);
    assert!(!record(&base, id, 7).contains("both"));
}

/// Whoever does not know the word leaves it out with its times, and takes the
/// rest as it is, also what comes after it.
#[test]
fn a_reader_that_does_not_know_a_word_takes_the_rest() {
    let (base, id) = vault();
    let bin = trash(&base);
    let mut thrown = base;
    set(&mut thrown, id, 5, fields::PASSWORD, "second");
    relocate(&mut thrown, id, 6, bin);
    let mut gone = thrown.clone();
    delete_for_good(&mut gone, id, 15);
    let [zero, five, six] = [0, 5, 6].map(second);
    let start = format!("version {six} moved {six} knew {five} {zero} places {zero}");
    assert_eq!(record(&gone, id, 15), format!("{start} trash"));

    let mut unheard_of = thrown.clone();
    set(&mut unheard_of, id, 9, fields::PASSWORD, "third");
    // By a program that does not date a move.
    let mut taken_out = thrown.clone();
    let root = taken_out.root().id();
    let mut entry = taken_out.entry_mut(id).expect("the entry");
    entry.move_to(root).expect("the top folder");
    for word in ["", " both", " a-later-word"] {
        let word = match word {
            "" => String::new(),
            word => format!("{word} {five} {six}"),
        };
        let gone = with_record(&gone, id, 15, format!("{start}{word} trash"));
        assert!(without_a_word(&thrown, &gone, id).entry(id).is_none());
        let stays = without_a_word(&unheard_of, &gone, id);
        assert_eq!(value(&stays, id, fields::PASSWORD), "third");
        // That it was in the trash stands after the word.
        let question = asked(&taken_out, &gone, &NOBODY_KNOWS());
        assert!(question.deleted.is_some_and(|deletion| deletion.is_moved));
    }
}

/// Damaged or made up, it does not make a deletion know more: a second counts
/// only if the record names it as one of its versions. The one thing it can say
/// is what it is there for, that a version of a move was a change as well.
#[test]
fn a_made_up_word_lets_no_password_go() {
    let (base, id) = vault();
    let bin = trash(&base);
    let (mut first, mut gone) = (base.clone(), base.clone());
    set(&mut first, id, 5, fields::PASSWORD, "of the first");
    set(&mut gone, id, 7, fields::PASSWORD, "of the second");
    relocate(&mut gone, id, 8, bin);
    let first = without_a_word(&first, &gone, id);
    delete_for_good(&mut gone, id, 15);
    let text = record(&gone, id, 15);
    let many: Vec<String> = (0..1_000).map(|at| (second(5) - at).to_string()).collect();
    let alone = second(5).to_string();
    for times in [
        &alone,
        "",
        "-5 0 never 99999999999999999999",
        &format!("{} {}", i64::MIN, i64::MAX),
        &many.join(" "),
    ] {
        // Before the rest, it can push that out of what is read.
        for text in [
            format!("{text} both {times}"),
            format!("both {times} {text}"),
        ] {
            let made_up = with_record(&gone, id, 15, text);
            let merged = without_a_word(&first, &made_up, id);
            let before = passwords_before(&merged, id);
            assert!(before.contains(&"of the first".into()), "{times}");
        }
    }

    // It was changed here and moved there in one second. That is the version
    // the record names, so the word says that the deletion knew it.
    let (mut ours, mut gone) = (base.clone(), base);
    set(&mut ours, id, 5, fields::PASSWORD, "of that second");
    relocate(&mut ours, id, 6, bin);
    let root = gone.root().id();
    relocate(&mut gone, id, 5, root);
    delete_for_good(&mut gone, id, 15);
    let text = record(&gone, id, 15);
    let other = format!("{text} both {}", second(4));
    let that = format!("{text} both {}", second(5));
    for (text, goes) in [(text, false), (other, false), (that, true)] {
        let gone = with_record(&gone, id, 15, text);
        let merged = without_a_word(&ours, &gone, id);
        assert_eq!(merged.entry(id).is_none(), goes);
    }
}

/// A merge hands a record on as it stands. Where two Macs have deleted an entry
/// in one second, there are two under one key, and one of them stands as a
/// whole. The word of one never gets into the other.
#[test]
fn a_merge_hands_a_record_on_with_every_word() {
    let ([thrown, gone], id) = changed_and_moved_in_one_second();
    let text = record(&gone, id, 15);
    let merged = without_a_word(&thrown, &gone, id);
    assert_eq!(record(&merged, id, 15), text);
    let twice = without_a_word(&merged, &thrown, id);
    assert_eq!(record(&twice, id, 15), text);

    let less = format!("version {0} moved {0} trash", second(10));
    let other = with_record(&gone, id, 15, less.clone());
    for (ours, theirs) in [(&gone, &other), (&other, &gone)] {
        let report = diff(ours, theirs);
        let merged = apply(ours, theirs, &Answers::default(), &report).expect("the merge");
        assert!([&text, &less].contains(&&record(&merged, id, 15)));
    }
}

/// This app leaves two hundred records in a file. If somebody makes up more for
/// one entry, the oldest ones do not count. The one of the deletion itself always
/// does, or the entry would go as if another program had deleted it.
#[test]
fn no_more_records_are_read_than_this_app_writes() {
    let (mut base, id) = vault();
    let bin = trash(&base);
    relocate(&mut base, id, 5, bin);
    let mut known = base.clone();
    delete_for_good(&mut known, id, 15);
    let mut gone = base.clone();
    delete_for_good(&mut gone, id, 400);
    let text = |text: String| CustomDataItem {
        value: Some(CustomDataValue::String(text)),
        last_modification_time: None,
    };
    let first = text(record(&known, id, 15));
    gone.meta.custom_data.insert(key(id, 15), first);
    for (from, made_up, stays) in [(100, 198, false), (100, 199, true), (401, 200, true)] {
        let mut gone = with_record(&gone, id, 400, "version 1 moved 1".into());
        for minute in from..from + made_up {
            let one = text("version 1 moved 1".into());
            gone.meta.custom_data.insert(key(id, minute), one);
        }
        let is_there = without_a_word(&base, &gone, id).entry(id).is_some();
        assert_eq!(is_there, stays, "{made_up} from {from}");
    }
}

/// A record that is full by its places names the versions that were there too.
/// One that does not is damaged, and by its order nothing counts as known.
#[test]
fn places_without_their_versions_cut_nothing_off() {
    let times = |minutes: std::ops::RangeInclusive<i64>| {
        let times: Vec<_> = minutes.map(|minute| second(minute).to_string()).collect();
        times.join(" ")
    };
    let of_twenty = (2, Some(101));
    let without_a_place = (3, None);
    for (case, second_one, knew, places, stays) in [
        (1, of_twenty, times(2..=21), times(101..=120), false),
        (2, of_twenty, times(21..=21), times(101..=120), true),
        (3, without_a_place, times(3..=21), times(102..=120), true),
        (
            4,
            without_a_place,
            times(3..=21),
            format!("0 {}", times(102..=120)),
            true,
        ),
    ] {
        let (mut base, id) = vault();
        base.meta.history_max_items = Some(-1);
        let bin = trash(&base);
        relocate(&mut base, id, 130, bin);
        let mut entry = base.entry_mut(id).expect("the entry");
        let versions = entry.history.take().expect("the versions");
        let version = |(made, placed): (i64, Option<i64>)| {
            let mut one = versions.get_entries()[0].clone();
            one.times.last_modification = Some(at(made));
            one.times.location_changed = placed.map(at);
            one
        };
        let mut never_sent = version((1, Some(1)));
        never_sent.set_protected(fields::PASSWORD, "never sent");
        let rest = (3..=21).map(|minute| version((minute, Some(minute + 99))));
        let every = [never_sent, version(second_one)].into_iter().chain(rest);
        entry.history = Some(history::history_of(every.collect()));
        let mut gone = base.clone();
        delete_for_good(&mut gone, id, 180);
        let top = second(130);
        let text = format!("version {top} moved {top} knew {knew} places {places}");
        let gone = with_record(&gone, id, 180, text);
        let is_there = without_a_word(&base, &gone, id).entry(id).is_some();
        assert_eq!(is_there, stays, "case {case}");
    }
}

/// Somebody has deleted a lot while the clock of a Mac was ahead. What is deleted
/// after that still leaves its record.
#[test]
fn a_clock_ahead_does_not_push_out_a_new_record() {
    let (mut db, id) = vault();
    delete_for_good(&mut db, id, 15);
    let old = db
        .meta
        .custom_data
        .remove(&key(id, 15))
        .expect("the record");
    for minute in 0..200 {
        let ahead = key(id, FAR_AHEAD + minute);
        db.meta.custom_data.insert(ahead, old.clone());
    }
    let (before, id) = vault();
    let record = deleted::Record::of_entry(&before.entry(id).expect("the entry"), at(20));
    deleted::note(&mut db, [(id.uuid(), record)]);
    let records = db.meta.custom_data.keys();
    let records = records.filter(|key| key.starts_with("FerrisPass.Deleted."));
    assert_eq!(records.count(), 200);
    assert!(db.meta.custom_data.contains_key(&key(id, 20)));
}

/// On a Mac whose clock is behind, what the others have just deleted is ahead. It
/// still is the latest, and one of the old ones goes.
#[test]
fn a_clock_behind_does_not_throw_out_the_latest_record() {
    let (mut db, id) = vault();
    delete_for_good(&mut db, id, 15);
    let old = db.meta.custom_data.remove(&key(id, 15));
    let some = old.expect("the record");
    let now = now().and_utc().timestamp();
    let hours = |hours: i64| format!("FerrisPass.Deleted.{}.{}", id.uuid(), now + hours * 3600);
    for ago in 1..=200 {
        db.meta.custom_data.insert(hours(-ago), some.clone());
    }
    db.meta.custom_data.insert(hours(23), some.clone());
    db.meta.custom_data.insert(hours(25), some);
    deleted::keep_the_latest(&mut db);
    let is_there = |hour| db.meta.custom_data.contains_key(&hours(hour));
    let (latest, far_ahead) = (is_there(23), is_there(25));
    assert!(latest && !far_ahead, "{latest} {far_ahead}");
    assert!(is_there(-199) && !is_there(-200));
}
