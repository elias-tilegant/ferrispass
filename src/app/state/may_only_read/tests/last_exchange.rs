//! When the vault and the file there were last the same, for an account that may only
//! read. The page "Differences" asks. The others work with a program that keeps no
//! earlier version, so only that time can say who has changed a password since.

use super::what_was_sent::settings;
use super::*;
use crate::keepass::StoppedClock;
use crate::sync::config::LastExchange;

/// The clock stands still, an hour ago.
fn an_hour_ago() -> StoppedClock {
    let clock = StoppedClock::stop();
    clock.goes_on(-3_600);
    clock
}

fn has_password(mac: &Mac, title: &str, password: &str, cx: &TestAppContext) -> bool {
    mac.database(cx, |db| {
        let entry = db.entry(entry_called(db, title)).unwrap();
        entry.get(fields::PASSWORD) == Some(password)
    })
}

fn change_password(mac: &Mac, title: &str, cx: &mut TestAppContext) {
    mac.change(
        title,
        |draft| draft.password = String::from("mine").into(),
        cx,
    );
}

/// Somebody else does the same there, some minutes later.
fn others_change_password(all: &All, title: &str) {
    all.others(|db| {
        let mut entry = db.entry_mut(entry_called(db, title)).unwrap();
        entry.history = None;
        entry.set_protected(fields::PASSWORD, "theirs");
        entry.times.last_modification = Some(keepass::db::Times::now() - TimeDelta::minutes(30));
    });
}

/// The vault holds everything that is there, and something of its own. That is no time
/// at which both were the same: a change from before it would count as one the others
/// have, and theirs would take its place without a question.
#[gpui::test]
fn what_the_others_have_never_seen_is_asked_about(cx: &mut TestAppContext) {
    at_home!("what_the_others_have_never_seen_is_asked_about");
    let clock = an_hour_ago();
    let all = All::new(3, cx);
    let (reader, onedrive) = (&all.reader, &all.onedrive);
    reader.act(cx, |state, _| state.ask_in_the_window());
    for title in ["Entry 01", "Entry 02"] {
        change_password(reader, title, cx);
        clock.goes_on(60);
    }
    assert!(onedrive.done().ends_with(&[Done::Refused, Done::Fetched]));
    assert!(reader.keeps_something(cx));
    let known = settings(reader);
    assert_eq!(known.uploaded_local_revision.as_deref(), Some(""));
    assert_eq!(known.last_exchange, LastExchange::default());

    others_change_password(&all, "Entry 01");
    reader.interval(cx);
    assert_eq!(in_the_window::open_questions(reader, cx), Some(1));
    assert!(has_password(reader, "Entry 01", "mine", cx));
}

/// Somebody is asked about the very copy that was there before, and then the file here
/// is as it was. The settings do not say any more that something is open.
#[gpui::test]
fn what_is_settled_without_an_answer_is_not_open(cx: &mut TestAppContext) {
    at_home!("what_is_settled_without_an_answer_is_not_open");
    let _clock = an_hour_ago();
    let all = All::new(3, cx);
    let reader = &all.reader;
    reader.act(cx, |state, _| state.ask_in_the_window());
    reader.lock(cx);
    others_change_password(&all, "Entry 01");
    fs::write(&reader.vault, &*all.onedrive.file.borrow()).unwrap();
    reader.unlock(cx);
    reader.edit("Entry 02", "mine", cx);
    let before = settings(reader);
    assert_eq!(before.uploaded_local_revision.as_deref(), Some(""));

    // A program that keeps no earlier version.
    reader.lock(cx);
    let as_it_was = fs::read(&reader.vault).unwrap();
    let mut here = Database::parse(&as_it_was, key()).unwrap();
    let mut entry = here.entry_mut(entry_called(&here, "Entry 01")).unwrap();
    entry.history = None;
    entry.set_protected(fields::PASSWORD, "mine");
    entry.times.last_modification = Some(keepass::db::Times::now());
    fs::write(&reader.vault, bytes_of(&here)).unwrap();
    reader.unlock(cx);
    reader.sync_now(cx);
    assert_eq!(in_the_window::open_questions(reader, cx), Some(1));
    let asked = settings(reader);
    assert_eq!(asked.last_etag, before.last_etag);
    assert_eq!(asked.last_exchange.in_question.len(), 1);

    reader.lock(cx);
    fs::write(&reader.vault, as_it_was).unwrap();
    reader.unlock(cx);
    reader.sync_now(cx);
    assert_eq!(in_the_window::open_questions(reader, cx), None);
    assert!(reader.keeps_something(cx));
    let settled = settings(reader);
    assert_eq!(settled.last_etag, before.last_etag);
    assert_eq!(settled.last_exchange, LastExchange::default());
}

/// The file here is another one with the same in it. Whoever has changed nothing since
/// is asked nothing, and whoever has is.
#[gpui::test]
fn a_file_with_the_same_in_it_is_an_exchange(cx: &mut TestAppContext) {
    at_home!("a_file_with_the_same_in_it_is_an_exchange");
    for has_changed_it in [false, true] {
        let clock = an_hour_ago();
        let all = All::new(3, cx);
        let (reader, onedrive) = (&all.reader, &all.onedrive);
        reader.act(cx, |state, _| state.ask_in_the_window());
        let mut another = settings(reader);
        another.uploaded_local_revision = Some("something else".into());
        config::save(&another).unwrap();
        reader.lock(cx);
        reader.unlock(cx);
        reader.interval(cx);
        assert_eq!(onedrive.done(), [Done::Refused, Done::Fetched]);
        assert!(reader.is_up_to_date(cx));
        assert!(settings(reader).last_exchange.at.is_some());

        clock.goes_on(60);
        if has_changed_it {
            onedrive.go_offline(true);
            change_password(reader, "Entry 01", cx);
            onedrive.go_offline(false);
        }
        others_change_password(&all, "Entry 01");
        reader.interval(cx);
        let (asked, password) = match has_changed_it {
            true => (Some(1), "mine"),
            false => (None, "theirs"),
        };
        let open = in_the_window::open_questions(reader, cx);
        assert_eq!(open, asked, "{has_changed_it}");
        let has_it = has_password(reader, "Entry 01", password, cx);
        assert!(has_it, "{has_changed_it}");
        end(reader);
    }
}
