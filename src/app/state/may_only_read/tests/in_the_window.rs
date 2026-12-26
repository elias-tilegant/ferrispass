//! The same with a question on the page "Differences", where it waits for as long as
//! somebody likes. Meanwhile the copy it is about can go, and the answer has to be
//! somewhere all the same.

use super::*;
use crate::app::state::differences::Answered;
use crate::keepass::SaveTrouble;
use crate::keepass::merge::question::{Question, Thing};

/// Entry 01 is another one here and there, from the same second. The page has it. So
/// can Entry 02 be.
struct Asked {
    all: All,
    /// The file there before anybody has changed it.
    old: Vec<u8>,
    may_write: bool,
}

impl Asked {
    fn new(may_write: bool, cx: &mut TestAppContext) -> Self {
        let asked = Self::about(&["Entry 01"], may_write, cx);
        asked.asks(cx);
        asked
    }

    fn about(titles: &[&str], may_write: bool, cx: &mut TestAppContext) -> Self {
        let all = All::new(3, cx);
        let old = all.onedrive.file.borrow().clone();
        let (reader, onedrive) = (&all.reader, &all.onedrive);
        onedrive.may_write.set(may_write);
        onedrive.go_offline(true);
        for title in titles {
            reader.edit(title, "mine", cx);
        }
        onedrive.go_offline(false);
        for title in titles {
            let at = reader.database(cx, |db| {
                let entry = db.entry(entry_called(db, title)).unwrap();
                entry.times.last_modification
            });
            all.others(|db| {
                let mut entry = db.entry_mut(entry_called(db, title)).unwrap();
                entry.set_unprotected(fields::USERNAME, "theirs");
                entry.times.last_modification = at;
            });
        }
        reader.interval(cx);
        Self {
            all,
            old,
            may_write,
        }
    }

    /// The page has the question, and the row leads there.
    fn asks(&self, cx: &TestAppContext) {
        assert_eq!(open_questions(&self.all.reader, cx), Some(1));
        assert_eq!(self.stage(cx), SyncStage::Conflict);
    }

    fn stage(&self, cx: &TestAppContext) -> SyncStage {
        self.all.reader.page(cx).stage
    }

    /// The question and the number an answer has to bring.
    fn question(&self, cx: &TestAppContext) -> (Thing, u64) {
        self.all.reader.state.read_with(cx, |state, _| {
            let asked = state.differences(vault_of(state)).expect("a question");
            (asked.questions()[0].thing.clone(), asked.stamp())
        })
    }

    fn answer(
        &self,
        (thing, stamp): &(Thing, u64),
        side: Side,
        cx: &mut TestAppContext,
    ) -> Answered {
        let mut answered = Answered::Stale;
        self.all.reader.act(cx, |state, cx| {
            answered = state.answer_difference(vault_of(state), thing, side, *stamp, cx);
        });
        answered
    }

    /// What the vault and its file have for the entry.
    fn here(&self, cx: &TestAppContext) -> [String; 2] {
        let reader = &self.all.reader;
        let file = fs::read(&reader.vault).expect("the file");
        let file = Database::parse(&file, key()).expect("it opens");
        [reader.username("Entry 01", cx), username(&file, "Entry 01")]
    }

    fn there(&self) -> String {
        self.all.there(|db| username(db, "Entry 01"))
    }
}

fn vault_of(state: &AppState) -> OpenVaultId {
    OpenVaultId(state.active_vault_session_id.expect("a vault"))
}

pub(super) fn open_questions(mac: &Mac, cx: &TestAppContext) -> Option<usize> {
    mac.state.read_with(cx, |state, _| {
        let asked = state.differences(vault_of(state));
        asked.map(|asked| asked.open())
    })
}

const SIDES: [(Side, &str); 2] = [(Side::Local, "mine"), (Side::Remote, "theirs")];

/// Nobody gets to the file any more, or it is not there. The page keeps the
/// question, the row says why nothing syncs, and both are as before once the file is
/// back.
#[gpui::test]
fn a_question_stays_while_nobody_gets_to_the_file(cx: &mut TestAppContext) {
    at_home!("a_question_stays_while_nobody_gets_to_the_file");
    for (may_write, is_gone) in [(false, false), (false, true), (true, false), (true, true)] {
        let case = format!("{may_write} {is_gone}");
        let asked = Asked::new(may_write, cx);
        let (reader, onedrive) = (&asked.all.reader, &asked.all.onedrive);
        let (is_there, why) = match is_gone {
            true => (&onedrive.is_there, SyncFailure::FileGone),
            false => (&onedrive.may_read, SyncFailure::NoAccess),
        };
        is_there.set(false);
        for _ in 0..3 {
            reader.interval(cx);
            assert_eq!(open_questions(reader, cx), Some(1), "{case}");
        }
        assert_eq!(asked.stage(cx), SyncStage::Failed(why), "{case}");
        is_there.set(true);
        onedrive.done();
        for _ in 0..2 {
            reader.interval(cx);
            assert_eq!(onedrive.done(), [Done::Looked], "{case}");
            asked.asks(cx);
        }
        end(reader);
    }
}

/// A sync that failed says why, also while a question is open: that is what somebody
/// has to do something about. Once a look works again, the question is what is left.
#[gpui::test]
fn the_row_says_why_it_failed_until_a_look_works(cx: &mut TestAppContext) {
    at_home!("the_row_says_why_it_failed_until_a_look_works");
    let asked = Asked::new(true, cx);
    let (reader, onedrive) = (&asked.all.reader, &asked.all.onedrive);
    onedrive.go_offline(true);
    reader.sync_now(cx);
    let offline = SyncStage::Failed(SyncFailure::Offline);
    for _ in 0..2 {
        assert_eq!(asked.stage(cx), offline);
        assert_eq!(open_questions(reader, cx), Some(1));
        reader.interval(cx);
    }
    onedrive.go_offline(false);
    onedrive.done();
    reader.interval(cx);
    assert_eq!(onedrive.done(), [Done::Looked]);
    asked.asks(cx);
    end(reader);
}

/// An answer goes into the vault and its file, also if nobody takes it there. The row
/// says that it is only here, and it goes up as soon as it can.
#[gpui::test]
fn an_answer_nobody_takes_stays_on_this_mac(cx: &mut TestAppContext) {
    at_home!("an_answer_nobody_takes_stays_on_this_mac");
    for (side, taken) in SIDES {
        for why in [
            SyncFailure::MayNotChange,
            SyncFailure::NoAccess,
            SyncFailure::FileGone,
        ] {
            let case = format!("{side:?} {why:?}");
            let asked = Asked::new(why != SyncFailure::MayNotChange, cx);
            let (reader, onedrive) = (&asked.all.reader, &asked.all.onedrive);
            onedrive.may_read.set(why != SyncFailure::NoAccess);
            onedrive.is_there.set(why != SyncFailure::FileGone);
            let question = asked.question(cx);
            let answered = asked.answer(&question, side, cx);
            assert_eq!(answered, Answered::Saves, "{case}");
            assert_eq!(asked.here(cx), [taken; 2], "{case}");
            for _ in 0..3 {
                assert_eq!(open_questions(reader, cx), None, "{case}");
                assert_eq!(asked.stage(cx), SyncStage::Failed(why), "{case}");
                assert!(reader.page(cx).ahead, "{case}");
                reader.interval(cx);
            }
            assert_eq!(asked.there(), "theirs", "{case}");

            onedrive.may_read.set(true);
            onedrive.is_there.set(true);
            onedrive.may_write.set(true);
            match why {
                SyncFailure::MayNotChange => reader.sync_now(cx),
                _ => {
                    reader.interval(cx);
                    reader.interval(cx);
                }
            }
            assert!(reader.is_up_to_date(cx), "{case}");
            assert_eq!(open_questions(reader, cx), None, "{case}");
            assert_eq!(asked.there(), taken, "{case}");
            end(reader);
        }
    }
}

/// One answer for two of them, and it stays on this Mac as well. Another question that
/// is still open holds both back, and they go with its answer.
#[gpui::test]
fn one_answer_for_all_stays_on_this_mac(cx: &mut TestAppContext) {
    at_home!("one_answer_for_all_stays_on_this_mac");
    let titles = ["Entry 00", "Entry 01", "Entry 02"];
    for (side, taken) in SIDES {
        for count in [2, 3] {
            let case = format!("{side:?} {count}");
            let asked = Asked::about(&titles[..count], false, cx);
            let (reader, onedrive) = (&asked.all.reader, &asked.all.onedrive);
            let stays_here = |cx: &TestAppContext| {
                (reader.state).read_with(cx, |state, _| state.stays_on_this_mac(&reader.vault))
            };
            assert_eq!(open_questions(reader, cx), Some(count), "{case}");
            assert!(stays_here(cx), "{case}");
            let mut answered = 0;
            reader.act(cx, |state, cx| {
                let vault = vault_of(state);
                let all = state.differences(vault).expect("questions");
                let (questions, stamp) = (all.questions().iter(), all.stamp());
                let both = questions.filter(|it| titles[..2].contains(&&*it.name));
                let both: Vec<Thing> = both.map(|it| it.thing.clone()).collect();
                answered = state.answer_differences(vault, &both, side, stamp, cx);
            });
            assert_eq!(answered, 2, "{case}");
            if count == 3 {
                for _ in 0..2 {
                    reader.interval(cx);
                    assert_eq!(open_questions(reader, cx), Some(1), "{case}");
                    assert_eq!(asked.stage(cx), SyncStage::Conflict, "{case}");
                }
                assert_eq!(asked.here(cx), ["mine"; 2], "{case}");
                let last = reader.state.read_with(cx, |state, _| {
                    let all = state.differences(vault_of(state)).expect("a question");
                    let mut open = all.questions().iter();
                    let last = open.find(|it| all.answer(&it.thing).is_none());
                    (last.expect("the last one").thing.clone(), all.stamp())
                });
                let answered = asked.answer(&last, side, cx);
                assert_eq!(answered, Answered::Saves, "{case}");
            }
            let file = || Database::parse(&fs::read(&reader.vault).unwrap(), key()).unwrap();
            for _ in 0..3 {
                assert_eq!(open_questions(reader, cx), None, "{case}");
                assert!(reader.keeps_something(cx), "{case}");
                assert!(reader.page(cx).ahead, "{case}");
                for title in &titles[..count] {
                    assert_eq!(reader.username(title, cx), taken, "{case}");
                    assert_eq!(username(&file(), title), taken, "{case}");
                    let there = asked.all.there(|db| username(db, title));
                    assert_eq!(there, "theirs", "{case}");
                }
                reader.interval(cx);
            }

            onedrive.may_write.set(true);
            reader.sync_now(cx);
            assert!(reader.is_up_to_date(cx) && !stays_here(cx), "{case}");
            for title in &titles[..count] {
                assert_eq!(asked.all.there(|db| username(db, title)), taken, "{case}");
            }
            end(reader);
        }
    }
}

/// The copy that comes next cannot be opened. There is nothing to compare any more,
/// so the page goes, and the row says what is wrong. An answer to what stood there
/// does nothing. With a good copy it is asked again.
#[gpui::test]
fn a_question_goes_with_a_damaged_copy(cx: &mut TestAppContext) {
    at_home!("a_question_goes_with_a_damaged_copy");
    for may_write in [false, true] {
        let asked = Asked::new(may_write, cx);
        let (reader, onedrive) = (&asked.all.reader, &asked.all.onedrive);
        let good = onedrive.file.borrow().clone();
        let question = asked.question(cx);
        onedrive.put(b"no vault".to_vec());
        for _ in 0..2 {
            reader.interval(cx);
            assert_eq!(open_questions(reader, cx), None, "{may_write}");
            let why = SyncStage::Failed(SyncFailure::CopyUnreadable);
            assert_eq!(asked.stage(cx), why, "{may_write}");
        }
        let answered = asked.answer(&question, Side::Remote, cx);
        assert_eq!(answered, Answered::Stale, "{may_write}");
        assert_eq!(asked.here(cx), ["mine"; 2], "{may_write}");
        onedrive.put(good);
        reader.interval(cx);
        asked.asks(cx);
        let question = asked.question(cx);
        let answered = asked.answer(&question, Side::Remote, cx);
        assert_eq!(answered, Answered::Saves, "{may_write}");
        assert_eq!(asked.here(cx), ["theirs"; 2], "{may_write}");
        end(reader);
    }
}

/// Somebody puts the copy back that was there before. It has nothing against the
/// change here, so nobody is asked any more, and the change counts.
#[gpui::test]
fn a_question_goes_with_an_older_copy(cx: &mut TestAppContext) {
    at_home!("a_question_goes_with_an_older_copy");
    for may_write in [false, true] {
        let asked = Asked::new(may_write, cx);
        let (reader, onedrive) = (&asked.all.reader, &asked.all.onedrive);
        let question = asked.question(cx);
        onedrive.put(asked.old.clone());
        for _ in 0..2 {
            reader.interval(cx);
            assert_eq!(open_questions(reader, cx), None, "{may_write}");
            assert_eq!(reader.is_up_to_date(cx), asked.may_write);
            assert_eq!(reader.keeps_something(cx), !asked.may_write);
        }
        let answered = asked.answer(&question, Side::Remote, cx);
        assert_eq!(answered, Answered::Stale, "{may_write}");
        assert_eq!(asked.here(cx), ["mine"; 2], "{may_write}");
        assert_eq!(asked.there() == "mine", may_write);
        end(reader);
    }
}

/// The question has gone with an older copy. Later somebody changes the entry who has
/// the version from here, and their program keeps no earlier one. Then the later user
/// name counts, whatever was asked before.
#[gpui::test]
fn a_question_that_has_gone_does_not_come_back(cx: &mut TestAppContext) {
    at_home!("a_question_that_has_gone_does_not_come_back");
    let asked = Asked::new(false, cx);
    let (reader, onedrive) = (&asked.all.reader, &asked.all.onedrive);
    onedrive.put(asked.old.clone());
    reader.interval(cx);
    assert_eq!(open_questions(reader, cx), None);
    assert!(reader.keeps_something(cx));
    onedrive.file.replace(fs::read(&reader.vault).unwrap());
    asked.all.others(|db| {
        let mut entry = db.entry_mut(entry_called(db, "Entry 01")).unwrap();
        entry.history = None;
        entry.set_unprotected(fields::USERNAME, "theirs, later");
        let at = entry.times.last_modification.unwrap();
        entry.times.last_modification = Some(at + TimeDelta::seconds(1));
    });
    reader.interval(cx);
    assert_eq!(open_questions(reader, cx), None);
    assert_eq!(asked.here(cx), ["theirs, later"; 2]);
}

/// A sync that waits for a save asks nobody anything. So nothing leads to a page
/// with nothing on it.
#[gpui::test]
fn a_save_that_failed_is_no_question(cx: &mut TestAppContext) {
    at_home!("a_save_that_failed_is_no_question");
    let all = All::new(3, cx);
    let reader = &all.reader;
    reader.act(cx, |state, cx| {
        let vault = state.active_vault_session_id.expect("a vault");
        state.sync_status = SyncStatus::Syncing;
        let trouble = SaveTrouble::Other;
        state.save_failed(&reader.vault, vault, trouble, true, cx);
        assert!(matches!(state.sync_status, SyncStatus::Waiting));
        assert!(!state.has_to_decide(&reader.vault));
        assert!(!state.show_differences(&reader.vault, cx));
    });
    assert_eq!(reader.page(cx).stage, SyncStage::Waiting);
    assert_eq!(open_questions(reader, cx), None);
    end(reader);
}

/// Two questions, and one of them has its answer. That one waits for the other,
/// whatever happens to the copy meanwhile: it stays, gets into the vault once nothing
/// is asked any more, or is asked again.
#[gpui::test]
fn an_answer_that_waits_does_not_get_lost(cx: &mut TestAppContext) {
    at_home!("an_answer_that_waits_does_not_get_lost");
    let cases = ["no access", "gone", "settled", "damaged", "older"];
    let cases = cases
        .into_iter()
        .flat_map(|what| SIDES.map(|side| (what, side)));
    for (what, (side, taken)) in cases {
        for may_write in [true, false] {
            let case = format!("{what} {side:?} {may_write}");
            let asked = Asked::about(&["Entry 01", "Entry 02"], may_write, cx);
            let (reader, onedrive) = (&asked.all.reader, &asked.all.onedrive);
            let good = onedrive.file.borrow().clone();
            let (thing, stamp) = reader.state.read_with(cx, |state, _| {
                let asked = state.differences(vault_of(state)).expect("two questions");
                let second = |it: &&Question| it.name == "Entry 02";
                let second = asked.questions().iter().find(second).unwrap();
                (second.thing.clone(), asked.stamp())
            });
            let answered = asked.answer(&(thing, stamp), side, cx);
            assert_eq!(answered, Answered::Marked { open: 1 }, "{case}");
            match what {
                "gone" => onedrive.is_there.set(false),
                "damaged" => onedrive.put(b"no vault".to_vec()),
                "older" => onedrive.put(asked.old.clone()),
                _ => onedrive.may_read.set(false),
            }
            reader.interval(cx);
            reader.interval(cx);
            onedrive.is_there.set(true);
            onedrive.may_read.set(true);
            match what {
                "damaged" => onedrive.put(good),
                // The first one is there as it was before anybody changed it.
                "settled" => asked.all.others(|db| {
                    let old = Database::parse(&asked.old, key()).unwrap();
                    let old = old.entry(entry_called(&old, "Entry 01")).unwrap();
                    let mut entry = db.entry_mut(old.id()).unwrap();
                    entry.fields.clone_from(&old.fields);
                    entry.times.clone_from(&old.times);
                }),
                _ => {}
            }
            let open = match (what, side) {
                ("damaged", _) => Some(2),
                // Nobody has the version any more that was taken.
                ("older", Side::Remote) => Some(1),
                ("older" | "settled", _) => None,
                _ => Some(1),
            };
            for _ in 0..2 {
                reader.interval(cx);
                assert_eq!(open_questions(reader, cx), open, "{case}");
                let leads_there = asked.stage(cx) == SyncStage::Conflict;
                assert_eq!(leads_there, open.is_some(), "{case}");
            }
            if open.is_none() {
                assert_eq!(asked.here(cx), ["mine"; 2], "{case}");
                assert_eq!(reader.username("Entry 02", cx), taken, "{case}");
                assert_eq!(reader.is_up_to_date(cx), may_write, "{case}");
                assert_eq!(reader.keeps_something(cx), !may_write, "{case}");
                let there = asked.all.there(|db| username(db, "Entry 02"));
                assert_eq!(
                    there == taken,
                    may_write || taken == "theirs" && what == "settled"
                );
            }
            end(reader);
        }
    }
}

/// A look was on its way when a save met another program's version. What it finds
/// changes nothing then, as no look begins before the answer.
#[gpui::test]
fn a_look_does_not_count_beside_a_question_about_the_file(cx: &mut TestAppContext) {
    at_home!("a_look_does_not_count_beside_a_question_about_the_file");
    for is_another_there in [false, true] {
        let all = All::new(3, cx);
        let (reader, onedrive) = (&all.reader, &all.onedrive);
        reader.edit("Entry 02", "mine", cx);
        assert!(reader.keeps_something(cx));
        onedrive.put(fs::read(&reader.vault).unwrap());
        reader.interval(cx);
        assert!(reader.is_up_to_date(cx));

        let mut file = Database::parse(&fs::read(&reader.vault).unwrap(), key()).unwrap();
        let mut entry = file.entry_mut(entry_called(&file, "Entry 01")).unwrap();
        entry.history = None;
        entry.set_protected(fields::PASSWORD, "theirs");
        entry.times.last_modification = Some(keepass::db::Times::now());
        fs::write(&reader.vault, bytes_of(&file)).unwrap();
        reader.change(
            "Entry 01",
            |mine| mine.password = "mine".to_string().into(),
            cx,
        );
        assert_eq!(open_questions(reader, cx), Some(1));
        if is_another_there {
            let mut bytes = Vec::new();
            let another = DatabaseKey::new().with_password("another");
            file.save(&mut bytes, another).unwrap();
            onedrive.put(bytes);
        }
        onedrive.done();
        reader.act(cx, |state, cx| {
            let session = state.sync_session_for(&reader.vault).unwrap();
            state.look_there(&reader.vault, session, Look::IfItChanged, cx);
        });
        let found = match is_another_there {
            true => vec![Done::Looked, Done::Fetched],
            false => vec![Done::Looked],
        };
        assert_eq!(onedrive.done(), found);
        assert_eq!(open_questions(reader, cx), Some(1));
        assert_eq!(reader.page(cx).stage, SyncStage::Conflict);
        reader.state.read_with(cx, |state, _| {
            let status = state.sync_status();
            assert!(matches!(status, SyncStatus::Synced { .. }), "{status:?}");
        });
        end(reader);
    }
}

/// Another vault lies there now. An entry of it is one of this vault, or there is
/// nothing to ask anybody about. The two cannot be put together, and that is what the
/// row says, not what the last upload said.
#[gpui::test]
fn another_vault_there_is_not_a_missing_permission(cx: &mut TestAppContext) {
    at_home!("another_vault_there_is_not_a_missing_permission");
    for would_ask in [true, false] {
        let all = All::new(3, cx);
        let (reader, onedrive) = (&all.reader, &all.onedrive);
        reader.edit("Entry 01", "mine", cx);
        assert!(reader.keeps_something(cx));
        let (id, at, meta) = reader.database(cx, |db| {
            let entry = db.entry(entry_called(db, "Entry 01")).unwrap();
            (entry.id(), entry.times.last_modification, db.meta.clone())
        });
        let mut another = Database::parse(&made_yesterday(1), key()).unwrap();
        another.meta = meta;
        if would_ask {
            let mut top = another.root_mut();
            let mut entry = top.add_entry_with_id(id);
            entry.set_unprotected(fields::TITLE, "Entry 01");
            entry.set_unprotected(fields::USERNAME, "theirs");
            entry.times.last_modification = at;
        }
        onedrive.put(bytes_of(&another));
        for _ in 0..2 {
            reader.interval(cx);
            assert_eq!(open_questions(reader, cx), None);
            let why = SyncStage::Failed(SyncFailure::CannotMerge);
            assert_eq!(reader.page(cx).stage, why, "{would_ask}");
        }
        assert_eq!(reader.username("Entry 01", cx), "mine");
        end(reader);
    }
}

/// The same once everything is answered: the vault here is another one by then.
#[gpui::test]
fn answers_nobody_can_take_are_not_a_missing_permission(cx: &mut TestAppContext) {
    at_home!("answers_nobody_can_take_are_not_a_missing_permission");
    let asked = Asked::new(false, cx);
    let (reader, onedrive) = (&asked.all.reader, &asked.all.onedrive);
    onedrive.may_read.set(false);
    reader.interval(cx);
    let no_access = SyncStage::Failed(SyncFailure::NoAccess);
    assert_eq!(asked.stage(cx), no_access);
    reader.act(cx, |state, _| {
        let another = Database::parse(&made_yesterday(1), key()).unwrap();
        let document = state.document_for_test();
        let another = DecodedDatabase::of_known(another, document.known_icons());
        document.replace_database(another);
    });
    // It is asked about something else first.
    let mut answered = Answered::Marked { open: 1 };
    while let Answered::Marked { .. } = answered {
        let question = asked.question(cx);
        answered = asked.answer(&question, Side::Local, cx);
    }
    assert_eq!(answered, Answered::Stale);
    assert_eq!(asked.stage(cx), SyncStage::Failed(SyncFailure::CannotMerge));
    end(reader);
}

/// Microsoft has asked to wait. Until then no interval sends anything, also while a
/// question waits, and the row stays as it is. "Sync now" is somebody who wants it.
#[gpui::test]
fn nothing_is_sent_while_microsoft_wants_us_to_wait(cx: &mut TestAppContext) {
    at_home!("nothing_is_sent_while_microsoft_wants_us_to_wait");
    for has_a_question in [true, false] {
        for by_hand in [true, false] {
            let case = format!("{has_a_question} {by_hand}");
            let titles: &[&str] = if has_a_question { &["Entry 01"] } else { &[] };
            let asked = Asked::about(titles, true, cx);
            let (reader, onedrive) = (&asked.all.reader, &asked.all.onedrive);
            onedrive.done();
            onedrive.is_busy.set(true);
            match by_hand {
                true => reader.sync_now(cx),
                false => reader.interval(cx),
            }
            assert_eq!(onedrive.done(), [Done::PutOff], "{case}");
            onedrive.is_busy.set(false);
            let stage = asked.stage(cx);
            for _ in 0..3 {
                reader.interval(cx);
                assert_eq!(onedrive.done(), [], "{case}");
                assert_eq!(asked.stage(cx), stage, "{case}");
                assert_eq!(open_questions(reader, cx).is_some(), has_a_question);
            }
            // The time is over.
            let mut backoff = None;
            reader.act(cx, |state, _| {
                backoff = state.sync_backoff.get(&reader.vault).copied();
                let wait = state.sync_backoff.get_mut(&reader.vault).expect("a wait");
                wait.until = std::time::SystemTime::now();
            });
            reader.interval(cx);
            assert_eq!(onedrive.done(), [Done::Looked], "{case}");
            let expected = match has_a_question {
                true => SyncStage::Conflict,
                false => SyncStage::UpToDate,
            };
            assert_eq!(asked.stage(cx), expected, "{case}");
            // And within it somebody can still ask for it.
            reader.act(cx, |state, _| {
                (state.sync_backoff).insert(reader.vault.clone(), backoff.expect("a wait"));
            });
            reader.sync_now(cx);
            assert!(!onedrive.done().is_empty(), "{case}");
            end(reader);
        }
    }
}

/// Somebody presses "Sync now" within that time, and the account may only read. The
/// upload is refused, which is no word about waiting, and what is there comes in.
#[gpui::test]
fn sync_now_brings_what_is_there_within_the_wait(cx: &mut TestAppContext) {
    at_home!("sync_now_brings_what_is_there_within_the_wait");
    let all = All::new(3, cx);
    let (reader, onedrive) = (&all.reader, &all.onedrive);
    reader.edit("Entry 01", "mine", cx);
    assert!(reader.keeps_something(cx));
    all.others_add("Theirs");
    onedrive.is_busy.set(true);
    reader.interval(cx);
    onedrive.is_busy.set(false);
    onedrive.done();
    reader.interval(cx);
    assert_eq!(onedrive.done(), []);
    assert!(!reader.has("Theirs", cx));
    reader.sync_now(cx);
    assert!(reader.has("Theirs", cx));
    assert_eq!(reader.username("Entry 01", cx), "mine");
    assert!(reader.keeps_something(cx));
}

/// A look is on its way when somebody syncs, and Microsoft wants them to wait. What
/// the look finds changes nothing about that.
#[gpui::test]
fn a_look_from_before_does_not_end_the_wait(cx: &mut TestAppContext) {
    at_home!("a_look_from_before_does_not_end_the_wait");
    let asked = Asked::new(true, cx);
    let (reader, onedrive) = (&asked.all.reader, &asked.all.onedrive);
    reader.act(cx, |state, cx| {
        state.auto_sync_all(cx);
        let session = state.sync_session_for(&reader.vault).unwrap();
        let throttled = GraphError::Throttled { retry_after: None };
        let status = state.note_sync_failure(&reader.vault, ServiceError::Graph(throttled));
        state.apply_sync_status_for_session(&reader.vault, session, status, cx);
    });
    let failed = SyncStage::Failed(SyncFailure::Paused);
    assert_eq!(asked.stage(cx), failed);
    onedrive.done();
    reader.interval(cx);
    assert_eq!(onedrive.done(), []);
    assert_eq!(asked.stage(cx), failed);
    end(reader);
}
