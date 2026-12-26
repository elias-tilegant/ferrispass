//! Whether anybody else gets to the file. The Mac is the one of the reader, who may
//! write here, and most of the time it is the OneDrive of that account.

use super::*;

const NOBODY: [&str; 0] = [];
const ALL_OF_IT: [&str; 2] = ["the drive", "the list"];

/// The list of a file that these get to.
fn list(who: &[&str]) -> (u16, String) {
    let one = |who: &&str| format!(r#"{{"grantedToV2": {{"user": {{"id": "{who}"}}}}}}"#);
    let all: Vec<_> = who.iter().map(one).collect();
    (200, format!(r#"{{"value": [{}]}}"#, all.join(", ")))
}

impl All {
    /// A private vault. Its settings are from a version that did not ask.
    fn private(cx: &mut TestAppContext) -> Self {
        let all = Self::new(2, cx);
        all.onedrive.may_write.set(true);
        all.onedrive.whose.set(READER);
        all.onedrive.list.replace(list(&[READER]));
        all
    }
}

impl OneDrive {
    fn asked_who(&self) -> Vec<&'static str> {
        self.asked_who.take()
    }
}

impl Mac {
    fn is_shared(&self, cx: &TestAppContext) -> bool {
        (self.state).read_with(cx, |state, _| state.is_shared(&self.vault))
    }

    fn settings(&self) -> SyncConfig {
        config::load(&self.vault).unwrap().unwrap()
    }

    fn hide(&self, title: &str, hidden: bool, cx: &mut TestAppContext) {
        let count = self.database(cx, titles).len();
        self.act(cx, |state, cx| {
            let health = state.vault_health().unwrap();
            let at = (0..count).find(|at| health.entry(*at).title == title);
            let entry = health.key(at.unwrap());
            state.hide_notice(&entry, hidden, cx).unwrap();
        });
    }

    /// The entries whose notices are hidden.
    fn hidden(&self, cx: &TestAppContext) -> Vec<String> {
        let count = self.database(cx, titles).len();
        self.state.read_with(cx, |state, _| {
            let health = state.vault_health().unwrap();
            let hidden = (0..count).filter(|at| health.is_hidden(*at));
            hidden
                .map(|at| health.entry(at).title.to_string())
                .collect()
        })
    }
}

/// The entries that are marked in the file.
fn marked(db: &Database) -> Vec<String> {
    let all = db.iter_all_entries();
    let marked = all.filter(|entry| entry.quality_check == Some(false));
    marked
        .map(|entry| entry.get(fields::TITLE).unwrap().to_owned())
        .collect()
}

/// It is asked once for each unlock, and what was said last counts until then.
#[gpui::test]
fn a_private_vault_is_not_shared(cx: &mut TestAppContext) {
    at_home!("a_private_vault_is_not_shared");
    let all = All::private(cx);
    let (mac, onedrive) = (&all.reader, &all.onedrive);
    assert!(mac.is_shared(cx), "nobody has asked yet");
    for round in 0..3 {
        if round > 0 {
            assert!(!mac.is_shared(cx), "{round}");
        }
        assert_eq!(onedrive.asked_who(), NOBODY, "{round}");
        mac.interval(cx);
        assert_eq!(onedrive.asked_who(), ALL_OF_IT, "{round}");
        assert!(!mac.is_shared(cx) && mac.settings().only_mine, "{round}");
        mac.interval(cx);
        mac.add("Mine", cx);
        mac.sync_now(cx);
        assert_eq!(onedrive.asked_who(), NOBODY, "{round}");
        assert!(mac.is_up_to_date(cx) && mac.settings().only_mine, "{round}");
        mac.lock(cx);
        assert!(!mac.is_shared(cx), "{round}");
        mac.unlock(cx);
    }
}

/// Nobody needs the list for a file in the drive of somebody else.
#[gpui::test]
fn a_vault_of_somebody_else_is_shared(cx: &mut TestAppContext) {
    at_home!("a_vault_of_somebody_else_is_shared");
    let all = All::private(cx);
    let (mac, onedrive) = (&all.reader, &all.onedrive);
    onedrive.whose.set(OTHER);
    for _ in 0..2 {
        mac.interval(cx);
        assert_eq!(onedrive.asked_who(), ["the drive"]);
        mac.interval(cx);
        assert_eq!(onedrive.asked_who(), NOBODY);
        assert!(mac.is_shared(cx) && !mac.settings().only_mine);
        mac.lock(cx);
        mac.unlock(cx);
    }
}

/// Without an answer the vault counts as what it was, and nothing goes into it that
/// one person has decided. The sync does not hear of it.
#[gpui::test]
fn without_an_answer_nothing_is_decided_for_others(cx: &mut TestAppContext) {
    at_home!("without_an_answer_nothing_is_decided_for_others");
    let all = All::private(cx);
    let (mac, onedrive) = (&all.reader, &all.onedrive);
    let is_private = onedrive.list.borrow().clone();
    for was_private in [false, true] {
        for (case, status) in [0, 429, 503, 403].into_iter().enumerate() {
            onedrive.list.replace((status, String::new()));
            // Also if Microsoft wanted us to wait the last time.
            mac.sync_now(cx);
            assert_eq!(onedrive.asked_who(), ALL_OF_IT, "{case}");
            assert!(mac.is_up_to_date(cx), "{case}");
            assert_eq!(mac.is_shared(cx), !was_private, "{case}");
        }
        onedrive.done();
        mac.hide("Entry 00", true, cx);
        assert_eq!(mac.hidden(cx), ["Entry 00"]);
        assert_eq!(mac.database(cx, marked), NOBODY);
        assert_eq!(onedrive.done(), [], "nothing was saved");
        mac.hide("Entry 00", false, cx);
        assert_eq!(mac.hidden(cx), NOBODY);

        // The next look asks once more.
        onedrive.list.replace(is_private.clone());
        mac.interval(cx);
        assert_eq!(onedrive.asked_who(), ALL_OF_IT);
        assert!(!mac.is_shared(cx));
        mac.lock(cx);
        mac.unlock(cx);
    }
}

/// The cheap look says it at the next interval, in both directions.
#[gpui::test]
fn somebody_shares_it_and_stops(cx: &mut TestAppContext) {
    at_home!("somebody_shares_it_and_stops");
    let all = All::private(cx);
    let (mac, onedrive) = (&all.reader, &all.onedrive);
    mac.interval(cx);
    onedrive.asked_who();
    onedrive.done();
    for round in 0..2 {
        onedrive.is_shared.set(true);
        onedrive.list.replace(list(&[READER, OTHER]));
        for _ in 0..2 {
            mac.interval(cx);
            assert!(mac.is_shared(cx) && !mac.settings().only_mine, "{round}");
        }
        assert_eq!(onedrive.asked_who(), NOBODY, "{round}");
        // Not for the file any more, but for a folder above it.
        onedrive.is_shared.set(false);
        mac.interval(cx);
        assert_eq!(onedrive.asked_who(), ALL_OF_IT, "{round}");
        assert!(mac.is_shared(cx), "{round}");
        onedrive.is_shared.set(true);
        mac.interval(cx);
        onedrive.is_shared.set(false);
        onedrive.list.replace(list(&[READER]));
        mac.interval(cx);
        assert_eq!(onedrive.asked_who(), ALL_OF_IT, "{round}");
        assert!(!mac.is_shared(cx) && mac.settings().only_mine, "{round}");
    }
    let all_done = onedrive.done();
    assert!(all_done.iter().all(|done| *done == Done::Looked));
}

/// The list was read before somebody shared the file, or for a vault that has been
/// locked since.
#[gpui::test]
fn an_answer_that_comes_late_counts_for_nothing(cx: &mut TestAppContext) {
    at_home!("an_answer_that_comes_late_counts_for_nothing");
    let all = All::private(cx);
    let (mac, onedrive) = (&all.reader, &all.onedrive);
    // Microsoft has answered, and the vault has not heard of it yet.
    let is_answered = |cx: &mut TestAppContext| {
        (mac.state).update(cx, |state, cx| state.ask_who_gets_to_it(&mac.vault, cx));
        while onedrive.asked_who.borrow().len() < ALL_OF_IT.len() {
            assert!(cx.executor().tick(), "nobody is asked");
        }
        onedrive.asked_who();
    };
    is_answered(cx);
    mac.act(cx, |state, cx| {
        let session = state.sync_session_for(&mac.vault).unwrap();
        state.sees_who_gets_to_it(&mac.vault, session, true, cx);
    });
    assert!(mac.is_shared(cx));
    mac.lock(cx);
    mac.unlock(cx);
    is_answered(cx);
    mac.lock(cx);
    assert!(mac.is_shared(cx) && !mac.settings().only_mine);
    mac.unlock(cx);
    mac.interval(cx);
    assert!(!mac.is_shared(cx));
}

/// What somebody hid while the vault was private is in it. Once it is shared nobody
/// else misses a notice for that, and for its owner it stays hidden.
#[gpui::test]
fn what_was_hidden_in_a_private_vault_is_shown_in_a_shared_one(cx: &mut TestAppContext) {
    at_home!("what_was_hidden_in_a_private_vault_is_shown_in_a_shared_one");
    let all = All::private(cx);
    let (mac, onedrive) = (&all.reader, &all.onedrive);
    mac.interval(cx);
    mac.hide("Entry 00", true, cx);
    assert_eq!(mac.hidden(cx), ["Entry 00"]);
    assert_eq!(
        all.there(marked),
        ["Entry 00"],
        "for the other Mac of its owner"
    );

    onedrive.is_shared.set(true);
    onedrive.list.replace(list(&[READER, OTHER]));
    let there = onedrive.file.borrow().clone();
    let other = Mac::new(OTHER, all.folder.path(), &there, cx);
    for _ in 0..2 {
        assert_eq!(other.database(cx, marked), ["Entry 00"]);
        assert_eq!(other.hidden(cx), NOBODY);
        other.interval(cx);
    }
    mac.interval(cx);
    assert!(mac.is_shared(cx));
    assert_eq!(mac.hidden(cx), ["Entry 00"]);
    // From now on that is a matter of this Mac.
    onedrive.done();
    mac.hide("Entry 00", false, cx);
    assert_eq!(mac.hidden(cx), NOBODY);
    mac.hide("Entry 01", true, cx);
    assert_eq!(mac.hidden(cx), ["Entry 01"]);
    assert_eq!(onedrive.done(), []);
    // What somebody marks in it later is no longer for the owner either.
    all.others(|db| {
        let mut top = db.root_mut();
        let mut theirs = top.add_entry();
        theirs.set_unprotected(fields::TITLE, "Theirs");
        theirs.quality_check = Some(false);
    });
    for _ in 0..2 {
        mac.interval(cx);
        assert_eq!(mac.database(cx, marked).len(), 2);
        assert_eq!(mac.hidden(cx), ["Entry 01"]);
    }
    other.interval(cx);
    assert_eq!(other.hidden(cx), NOBODY);
}

/// Marks an entry in the file there, or takes the mark away. As every program does
/// it: what was there before is an earlier version.
fn mark(all: &All, title: &str, is_marked: bool) {
    all.others(|db| change_mark(db, title, is_marked));
}

fn change_mark(db: &mut Database, title: &str, is_marked: bool) {
    let entry = entry_called(db, title);
    let mut entry = db.entry_mut(entry).unwrap();
    let mut before = (*entry).clone();
    before.history = None;
    let at = before.times.last_modification.unwrap();
    entry.history.get_or_insert_default().add_entry(before);
    entry.quality_check = Some(!is_marked);
    entry.times.last_modification = Some(at + TimeDelta::seconds(1));
}

/// The marks of somebody else can come in before Microsoft says that there is
/// somebody else. For the owner they hide nothing all the same.
#[gpui::test]
fn only_the_marks_of_the_owner_are_taken_over(cx: &mut TestAppContext) {
    at_home!("only_the_marks_of_the_owner_are_taken_over");
    // It was shared while it was locked: a folder above it, or the file. Or since the
    // last look, with a sync before the next one.
    for case in ["folder", "file", "open"] {
        let all = All::private(cx);
        let (mac, onedrive) = (&all.reader, &all.onedrive);
        mac.interval(cx);
        mac.hide("Entry 00", true, cx);
        // Another Mac of the owner.
        mac.add("Mine", cx);
        mark(&all, "Mine", true);
        mac.interval(cx);
        mac.interval(cx);
        assert_eq!(mac.hidden(cx).len(), 2, "{case}");
        // Marked once more by somebody else, after the owner wants to see it again.
        mac.add("Seen", cx);
        mac.hide("Seen", true, cx);
        mac.hide("Seen", false, cx);
        if case != "open" {
            mac.lock(cx);
        }
        onedrive.list.replace(list(&[READER, OTHER]));
        onedrive.is_shared.set(case != "folder");
        mark(&all, "Entry 01", true);
        mark(&all, "Seen", true);
        if case != "open" {
            mac.unlock(cx);
        }
        if case == "folder" {
            mac.interval(cx);
        } else {
            mac.sync_now(cx);
        }
        assert_eq!(mac.database(cx, marked).len(), 4, "{case}");
        mac.interval(cx);
        assert!(mac.is_shared(cx), "{case}");
        let mut hidden = mac.hidden(cx);
        hidden.sort();
        assert_eq!(hidden, ["Entry 00", "Mine"], "{case}");
        let kept = crate::app::health::notes::load(&mac.vault).expect("notes");
        assert!(kept.own_marks.is_empty(), "{case}");
        end(mac);
    }
}

/// The vault is locked after a merge and before Microsoft has answered. Nobody can
/// say then whose a new mark is, also after the next unlock, and its notice is shown.
/// Those of the owner hide theirs, and the vault does not look like a shared one.
#[gpui::test]
fn a_mark_counts_only_after_a_later_answer(cx: &mut TestAppContext) {
    at_home!("a_mark_counts_only_after_a_later_answer");
    for is_shared in [false, true] {
        let all = All::private(cx);
        let (mac, onedrive) = (&all.reader, &all.onedrive);
        mac.interval(cx);
        onedrive.asked_who();
        onedrive.list.replace((0, String::new()));
        // Whose these are is no question.
        mac.hide("Entry 00", true, cx);
        mac.hide("Entry 01", true, cx);
        mac.hide("Entry 01", false, cx);
        let kept = crate::app::health::notes::load(&mac.vault).expect("notes");
        assert_eq!(kept.own_marks.len(), 1, "{is_shared}");
        assert_eq!(onedrive.asked_who(), NOBODY, "{is_shared}");
        // A folder above it, which a look does not see.
        let list = list(if is_shared {
            &[READER, OTHER]
        } else {
            &[READER]
        });
        mark(&all, "Entry 01", true);
        mac.interval(cx);
        for round in 0..3 {
            assert_eq!(mac.database(cx, marked).len(), 2, "{is_shared}, {round}");
            assert_eq!(mac.hidden(cx), ["Entry 00"], "{is_shared}, {round}");
            assert!(!mac.is_shared(cx), "{is_shared}, {round}");
            if round < 2 {
                mac.lock(cx);
                mac.unlock(cx);
                assert_eq!(onedrive.asked_who(), ALL_OF_IT, "{is_shared}, {round}");
                assert_eq!(mac.hidden(cx), ["Entry 00"], "{is_shared}, {round}");
                mac.interval(cx);
            }
        }
        onedrive.asked_who();
        onedrive.list.replace(list);
        mac.interval(cx);
        assert_eq!(onedrive.asked_who(), ALL_OF_IT, "{is_shared}");
        assert_eq!(mac.is_shared(cx), is_shared);
        let expected: &[&str] = match is_shared {
            true => &["Entry 00"],
            false => &["Entry 00", "Entry 01"],
        };
        for _ in 0..2 {
            assert_eq!(mac.hidden(cx), expected, "{is_shared}");
            mac.interval(cx);
            assert_eq!(onedrive.asked_who(), NOBODY, "{is_shared}");
            mac.lock(cx);
            mac.unlock(cx);
            assert_eq!(mac.hidden(cx), expected, "{is_shared}");
            mac.interval(cx);
            assert_eq!(onedrive.asked_who(), ALL_OF_IT, "{is_shared}");
        }
        end(mac);
    }
}

/// The owner wants to see a notice again and says so on another Mac. If somebody else
/// hides it after that, it is not a mark of the owner because it was one before.
#[gpui::test]
fn a_mark_that_was_taken_away_is_nobodys(cx: &mut TestAppContext) {
    at_home!("a_mark_that_was_taken_away_is_nobodys");
    for comes_back in [true, false] {
        let all = All::private(cx);
        let (mac, onedrive) = (&all.reader, &all.onedrive);
        mac.interval(cx);
        mac.hide("Entry 00", true, cx);
        mark(&all, "Entry 00", false);
        mac.interval(cx);
        assert_eq!(mac.hidden(cx), NOBODY, "{comes_back}");
        onedrive.list.replace((0, String::new()));
        if comes_back {
            mark(&all, "Entry 00", true);
            mac.interval(cx);
            assert_eq!(mac.database(cx, marked), ["Entry 00"]);
        }
        assert_eq!(mac.hidden(cx), NOBODY, "{comes_back}");
        onedrive.is_shared.set(true);
        mac.interval(cx);
        assert!(mac.is_shared(cx), "{comes_back}");
        assert_eq!(mac.hidden(cx), NOBODY, "{comes_back}");
        end(mac);
    }
}

/// A mark of the owner is gone, and another program puts one into the file here. That
/// can be from somebody else, whichever way the first one went.
#[gpui::test]
fn a_mark_that_comes_back_through_the_file_is_nobodys(cx: &mut TestAppContext) {
    at_home!("a_mark_that_comes_back_through_the_file_is_nobodys");
    let ways = ["there", "there, before a lock", "with an earlier version"];
    for (case, is_shared) in ways.into_iter().flat_map(|way| [(way, true), (way, false)]) {
        let all = All::private(cx);
        let (mac, onedrive) = (&all.reader, &all.onedrive);
        mac.interval(cx);
        mac.hide("Entry 00", true, cx);
        // The next answer is about a vault that has the mark.
        mac.lock(cx);
        mac.unlock(cx);
        mac.interval(cx);
        assert_eq!(mac.hidden(cx), ["Entry 00"], "{case}");
        if case == "with an earlier version" {
            mac.act(cx, |state, cx| {
                let database = state.document_for_test().database();
                let entry = entry_called(database, "Entry 00").to_string();
                let vault = state.open_vault().expect("open");
                let seen = vault.versions(&entry, 1).expect("it has one").seen;
                let came = state.bring_back_version(&entry, 0, seen, false, cx);
                assert_eq!(came.unwrap(), crate::keepass::BroughtBack::Done);
            });
        } else {
            mark(&all, "Entry 00", false);
            mac.interval(cx);
        }
        assert_eq!(mac.database(cx, marked), NOBODY, "{case}");
        // Nothing is compared with the cloud from here on.
        onedrive.go_offline(true);
        let is_locked = case == "there, before a lock";
        if is_locked {
            mac.lock(cx);
        }
        let mut db = Database::parse(&fs::read(&mac.vault).unwrap(), key()).unwrap();
        change_mark(&mut db, "Entry 00", true);
        fs::write(&mac.vault, bytes_of(&db)).unwrap();
        if is_locked {
            mac.unlock(cx);
        } else {
            mac.edit("Entry 01", "mine", cx);
        }
        assert_eq!(mac.database(cx, marked), ["Entry 00"], "{case}");
        assert_eq!(mac.hidden(cx), NOBODY, "{case}");
        if is_shared {
            onedrive.list.replace(list(&[READER, OTHER]));
        }
        onedrive.go_offline(false);
        if is_locked {
            mac.act(cx, AppState::retry_sync_restore);
        }
        mac.interval(cx);
        assert_eq!(mac.is_shared(cx), is_shared, "{case}");
        // If nobody else gets to the file, only the owner can have set it.
        let hidden: &[&str] = if is_shared { &[] } else { &["Entry 00"] };
        assert_eq!(mac.hidden(cx), hidden, "{case}, {is_shared}");
        end(mac);
    }
}

/// The same if the vault is closed before the file changes, by a lock or with
/// FerrisPass. Nothing is merged then that could show that the mark was gone.
#[gpui::test]
fn a_mark_that_was_gone_before_the_vault_was_closed_is_nobodys(cx: &mut TestAppContext) {
    at_home!("a_mark_that_was_gone_before_the_vault_was_closed_is_nobodys");
    for (is_deleted, quits) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut all = All::private(cx);
        all.reader.interval(cx);
        all.reader.hide("Entry 00", true, cx);
        assert_eq!(all.reader.hidden(cx), ["Entry 00"]);
        let with_a_mark = fs::read(&all.reader.vault).unwrap();
        all.onedrive.go_offline(true);
        all.reader.act(cx, |state, cx| {
            let database = state.document_for_test().database();
            let entry = entry_called(database, "Entry 00").to_string();
            if is_deleted {
                state.delete_entry_permanent(&entry, cx).unwrap();
                return;
            }
            let vault = state.open_vault().expect("open");
            let seen = vault.versions(&entry, 1).expect("it has one").seen;
            let came = state.bring_back_version(&entry, 0, seen, false, cx);
            assert_eq!(came.unwrap(), crate::keepass::BroughtBack::Done);
        });
        assert_eq!(all.reader.database(cx, marked), NOBODY);
        if quits {
            all.reader.state = cx.new(|_| AppState::default());
        } else {
            all.reader.lock(cx);
        }
        fs::write(&all.reader.vault, with_a_mark).unwrap();
        all.reader.unlock(cx);
        assert_eq!(all.reader.database(cx, marked), ["Entry 00"]);
        let hidden = all.reader.hidden(cx);
        assert_eq!(hidden, NOBODY, "{is_deleted}, {quits}");
        end(&all.reader);
    }
}

/// A save ends after the mark has gone, and has written it. What came after that can
/// be discarded, so the mark stays the owner's until the file is without it.
#[gpui::test]
fn a_save_from_before_takes_no_mark_away(cx: &mut TestAppContext) {
    at_home!("a_save_from_before_takes_no_mark_away");
    let all = All::private(cx);
    let mac = &all.reader;
    mac.interval(cx);
    mac.hide("Entry 00", true, cx);
    let own_marks = || {
        let kept = crate::app::health::notes::load(&mac.vault).expect("notes");
        kept.own_marks.len()
    };
    assert_eq!(own_marks(), 1);
    mac.act(cx, |state, cx| {
        let vault = state.active_vault_session_id.expect("a vault");
        let written = state.document_generation_for_session(&mac.vault, vault);
        let database = state.document_for_test().database();
        let entry = entry_called(database, "Entry 00").to_string();
        state.delete_entry_permanent(&entry, cx).unwrap();
        state.note_in_file(&mac.vault, vault, written);
        assert_eq!(own_marks(), 1);
    });
    assert_eq!(own_marks(), 0);
    end(mac);
}

/// Nobody can keep whose marks they are. That is no reason to ask at every interval.
#[gpui::test]
fn notes_nobody_can_read_are_no_question(cx: &mut TestAppContext) {
    at_home!("notes_nobody_can_read_are_no_question");
    for has_a_mark in [false, true] {
        let all = All::private(cx);
        let (mac, onedrive) = (&all.reader, &all.onedrive);
        mac.lock(cx);
        let name = config::config_path_for(&mac.vault).unwrap();
        let folder = config::app_support_dir().unwrap().join("security");
        // A folder in the place of the file.
        fs::create_dir_all(folder.join(name.file_name().unwrap())).unwrap();
        if has_a_mark {
            mark(&all, "Entry 00", true);
        }
        mac.unlock(cx);
        mac.interval(cx);
        onedrive.asked_who();
        for _ in 0..2 {
            mac.interval(cx);
            mac.edit("Entry 01", "mine", cx);
            assert_eq!(onedrive.asked_who(), NOBODY, "{has_a_mark}");
        }
        assert!(!mac.is_shared(cx));
        // One that has come since is asked about, once.
        mark(&all, "Entry 01", true);
        mac.interval(cx);
        assert_eq!(onedrive.asked_who(), ALL_OF_IT, "{has_a_mark}");
        mac.interval(cx);
        assert_eq!(onedrive.asked_who(), NOBODY, "{has_a_mark}");
        assert_eq!(mac.hidden(cx), NOBODY, "if in doubt it is shown");
        end(mac);
    }
}

/// The question can be what Microsoft wants us to wait with.
#[gpui::test]
fn a_question_that_was_put_off_waits(cx: &mut TestAppContext) {
    at_home!("a_question_that_was_put_off_waits");
    let all = All::private(cx);
    let (mac, onedrive) = (&all.reader, &all.onedrive);
    let answer = onedrive.list.replace((429, String::new()));
    mac.interval(cx);
    assert_eq!(onedrive.asked_who(), ALL_OF_IT);
    onedrive.done();
    for _ in 0..2 {
        mac.interval(cx);
        assert_eq!((onedrive.done(), onedrive.asked_who()), (vec![], vec![]));
        assert!(mac.is_up_to_date(cx));
    }
    onedrive.list.replace(answer);
    mac.sync_now(cx);
    assert!(!mac.is_shared(cx), "somebody wants to know it now");
}

/// The page "Security" is open, and the vault was private before.
#[gpui::test]
fn the_page_hears_of_the_answer(cx: &mut TestAppContext) {
    at_home!("the_page_hears_of_the_answer");
    let all = All::private(cx);
    let (mac, onedrive) = (&all.reader, &all.onedrive);
    mac.interval(cx);
    let answer = onedrive.list.replace((0, String::new()));
    mark(&all, "Entry 00", true);
    mac.interval(cx);
    assert_eq!(mac.hidden(cx), NOBODY);
    onedrive.list.replace(answer);
    let heard = Rc::new(Cell::new(0));
    let hears = heard.clone();
    let page = cx.update(|cx| {
        cx.observe(&mac.state, move |_, _| {
            hears.set(hears.get() + 1);
        })
    });
    mac.act(cx, |state, cx| state.ask_who_gets_to_it(&mac.vault, cx));
    assert_eq!(mac.hidden(cx), ["Entry 00"]);
    assert_eq!(heard.get(), 1);
    drop(page);
}

/// The command line has synced since the window has read the settings. Theirs are the
/// newer ones, and only the answer goes into them.
#[gpui::test]
fn an_answer_does_not_replace_newer_settings(cx: &mut TestAppContext) {
    at_home!("an_answer_does_not_replace_newer_settings");
    let all = All::private(cx);
    let mac = &all.reader;
    let newer = SyncConfig {
        last_etag: "of the command line".into(),
        uploaded_local_revision: Some(local_revision(b"another file")),
        last_exchange: config::LastExchange {
            at: Some(1_700_000_000),
            in_question: vec!["entry:c:1".into()],
        },
        ..mac.settings()
    };
    config::save(&newer).unwrap();
    mac.interval(cx);
    assert!(!mac.is_shared(cx));
    let only_mine = true;
    let expected = SyncConfig { only_mine, ..newer };
    assert!(mac.settings() == expected, "another sync is noted");
}

/// The vault is disconnected while the question is on its way. The answer can also be
/// that Microsoft wants us to wait, and the next connection does not have to.
#[gpui::test]
fn an_answer_for_a_connection_that_is_gone_keeps_nothing(cx: &mut TestAppContext) {
    at_home!("an_answer_for_a_connection_that_is_gone_keeps_nothing");
    for is_put_off in [false, true] {
        let all = All::private(cx);
        let (mac, onedrive) = (&all.reader, &all.onedrive);
        let answer = onedrive.list.replace((0, String::new()));
        mark(&all, "Entry 00", true);
        mac.interval(cx);
        onedrive.list.replace(match is_put_off {
            true => (429, String::new()),
            false => answer,
        });
        onedrive.asked_who();
        mac.act(cx, |state, cx| {
            state.ask_who_gets_to_it(&mac.vault, cx);
            state.unbind(&mac.vault);
        });
        assert_eq!(onedrive.asked_who(), ALL_OF_IT, "it was on its way");
        let kept = crate::app::health::notes::load(&mac.vault).expect("notes");
        assert!(kept.own_marks.is_empty());
        let waits = |state: &AppState| state.sync_is_backing_off(&mac.vault);
        assert!(!mac.state.read_with(cx, |state, _| waits(state)));
        end(mac);
    }
}

/// Microsoft was asked before the mark came in, and answers after it.
#[gpui::test]
fn an_answer_is_about_the_marks_from_before(cx: &mut TestAppContext) {
    at_home!("an_answer_is_about_the_marks_from_before");
    let all = All::private(cx);
    let (mac, onedrive) = (&all.reader, &all.onedrive);
    let marks = |state: &mut AppState, title: &str, is_marked| {
        let document = state.document_for_test();
        let entry = entry_called(document.database(), title).to_string();
        document.set_left_out(&entry, is_marked).unwrap();
    };
    mac.act(cx, |state, cx| {
        marks(state, "Entry 00", true);
        state.ask_who_gets_to_it(&mac.vault, cx);
        marks(state, "Entry 01", true);
    });
    assert_eq!(onedrive.asked_who(), ALL_OF_IT);
    assert!(!mac.is_shared(cx));
    assert_eq!(mac.hidden(cx), ["Entry 00"]);
    // It is asked again for the other one. Meanwhile the first mark goes, and
    // somebody else sets it once more.
    mac.act(cx, |state, cx| {
        let vault = state.active_vault_session_id.unwrap();
        state.ask_who_gets_to_it(&mac.vault, cx);
        marks(state, "Entry 00", false);
        state.forget_lost_marks(&mac.vault, vault);
        marks(state, "Entry 00", true);
    });
    assert_eq!(onedrive.asked_who(), ALL_OF_IT);
    assert_eq!(mac.hidden(cx), ["Entry 01"]);
}

/// What the owner decides while nobody can say whose a mark is holds afterwards too.
#[gpui::test]
fn a_decision_about_a_mark_in_doubt_holds(cx: &mut TestAppContext) {
    at_home!("a_decision_about_a_mark_in_doubt_holds");
    // Microsoft has said once that it is private, or has never said anything.
    for was_private in [true, false] {
        let all = All::private(cx);
        let (mac, onedrive) = (&all.reader, &all.onedrive);
        let is_private = onedrive.list.borrow().clone();
        if was_private {
            mac.interval(cx);
        }
        onedrive.list.replace((0, String::new()));
        mark(&all, "Entry 00", true);
        mark(&all, "Entry 01", true);
        mac.interval(cx);
        assert_eq!(mac.is_shared(cx), !was_private);
        assert_eq!(mac.hidden(cx), NOBODY, "{was_private}");
        for hidden in [true, false] {
            mac.hide("Entry 00", hidden, cx);
            let expected: &[&str] = if hidden { &["Entry 00"] } else { &[] };
            assert_eq!(mac.hidden(cx), expected, "{was_private}");
        }
        onedrive.list.replace(is_private);
        for _ in 0..2 {
            mac.interval(cx);
            assert_eq!(mac.hidden(cx), ["Entry 01"], "{was_private}");
        }
        end(mac);
    }
}

/// The owner on two Macs, and from some day on somebody else, in any order. Whatever
/// Microsoft says and when, the owner never misses a notice that they have not hidden
/// themselves, and in the end what they have hidden on this Mac is hidden.
#[gpui::test]
fn nobody_else_hides_a_notice_for_the_owner(cx: &mut TestAppContext) {
    at_home!("nobody_else_hides_a_notice_for_the_owner");
    const ENTRIES: usize = 6;
    for seed in 0..8 {
        let all = All::new(ENTRIES, cx);
        all.onedrive.may_write.set(true);
        all.onedrive.whose.set(READER);
        all.onedrive.list.replace(list(&[READER]));
        let (mac, onedrive) = (&all.reader, all.onedrive.clone());
        let mut dice = super::story::Dice(seed);
        let mut story = vec![format!("seed {seed}")];
        let mut answers = list(&[READER]);
        let mut is_shared = false;
        // Hidden on this Mac, and marked on the other one of the owner.
        let (mut here, mut there) = (BTreeSet::new(), BTreeSet::new());
        // Shown again on the other one, and this Mac has not heard of it yet.
        let mut was_there = BTreeSet::new();
        // Shown again elsewhere, which can be later than what was decided here.
        let mut undone = BTreeSet::new();
        // A look that says the vault is shared takes over what is marked, and what the
        // other Mac has done comes in after that.
        let hears_of_it =
            |there: &mut BTreeSet<_>, was_there: &mut BTreeSet<_>, is_shared| match is_shared {
                true => there.append(was_there),
                false => was_there.clear(),
            };
        for _ in 0..40 {
            let entry = format!("Entry {:02}", dice.roll(ENTRIES));
            let what = dice.roll(10);
            story.push(format!("{what} {entry}"));
            if !mac.is_open(cx) {
                mac.unlock(cx);
            }
            let is_marked = all.there(marked).contains(&entry);
            match what {
                0 | 1 => {
                    let hides = !mac.hidden(cx).contains(&entry);
                    // Otherwise the mark of the other Mac is still on its way.
                    let has_the_mark = mac.database(cx, marked).contains(&entry);
                    mac.hide(&entry, hides, cx);
                    match hides {
                        true => here.insert(entry.clone()),
                        false => here.remove(&entry),
                    };
                    if !hides && has_the_mark {
                        there.remove(&entry);
                    }
                }
                2 if !is_shared && !is_marked => {
                    mark(&all, &entry, true);
                    there.insert(entry);
                }
                // Only one that this Mac has not hidden as well.
                3 if !is_shared && is_marked && !here.contains(&entry) => {
                    mark(&all, &entry, false);
                    there.remove(&entry);
                    undone.insert(entry.clone());
                    was_there.insert(entry);
                }
                4 | 5 if is_shared => {
                    mark(&all, &entry, !is_marked);
                    if is_marked {
                        undone.insert(entry.clone());
                    }
                    // For this Mac it has been there all the time.
                    if was_there.remove(&entry) {
                        there.insert(entry);
                    }
                }
                6 => {
                    mac.sync_now(cx);
                    hears_of_it(&mut there, &mut was_there, is_shared);
                }
                7 => mac.lock(cx),
                8 => {
                    let is_silent = onedrive.list.borrow().0 == 0;
                    let answer = if is_silent {
                        answers.clone()
                    } else {
                        (0, String::new())
                    };
                    onedrive.list.replace(answer);
                }
                9 if !is_shared && story.len() > 20 => {
                    is_shared = true;
                    answers = list(&[READER, OTHER]);
                    if onedrive.list.borrow().0 != 0 {
                        onedrive.list.replace(answers.clone());
                    }
                    onedrive.is_shared.set(dice.roll(2) == 0);
                }
                _ => {
                    mac.interval(cx);
                    hears_of_it(&mut there, &mut was_there, is_shared);
                }
            }
            if mac.is_open(cx) {
                let mut hidden: BTreeSet<_> = mac.hidden(cx).into_iter().collect();
                hidden.retain(|entry| {
                    ![&here, &there, &was_there]
                        .iter()
                        .any(|own| own.contains(entry))
                });
                assert_eq!(hidden, BTreeSet::new(), "{}", story.join("\n"));
            }
        }
        // Without a mark that is new nobody hears of a folder before the next unlock.
        onedrive.list.replace(answers);
        if mac.is_open(cx) {
            mac.lock(cx);
        }
        mac.unlock(cx);
        for _ in 0..3 {
            mac.interval(cx);
        }
        assert_eq!(mac.is_shared(cx), is_shared, "{}", story.join("\n"));
        let hidden = mac.hidden(cx);
        here.retain(|entry| !undone.contains(entry) && !hidden.contains(entry));
        assert_eq!(here, BTreeSet::new(), "{}", story.join("\n"));
        end(mac);
        all.onedrive.done();
    }
}
