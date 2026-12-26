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
        for (case, status) in [0, 403, 429, 503].into_iter().enumerate() {
            onedrive.list.replace((status, String::new()));
            mac.interval(cx);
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
    mac.act(cx, |state, cx| {
        state.ask_who_gets_to_it(&mac.vault, cx);
        let session = state.sync_session_for(&mac.vault).unwrap();
        state.sees_who_gets_to_it(&mac.vault, session, true, cx);
    });
    assert_eq!(onedrive.asked_who(), ALL_OF_IT);
    assert!(mac.is_shared(cx));
    mac.lock(cx);
    mac.unlock(cx);
    mac.act(cx, |state, cx| {
        state.ask_who_gets_to_it(&mac.vault, cx);
        let _ = state.lock_vault(cx);
    });
    assert_eq!(onedrive.asked_who(), ALL_OF_IT);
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

/// The marks of somebody else can come in before Microsoft says that there is
/// somebody else. For the owner they hide nothing all the same.
#[gpui::test]
fn only_the_marks_of_the_owner_are_taken_over(cx: &mut TestAppContext) {
    at_home!("only_the_marks_of_the_owner_are_taken_over");
    let mark = |all: &All, title: &str| {
        all.others(|db| {
            let entry = entry_called(db, title);
            let mut entry = db.entry_mut(entry).unwrap();
            // As every program does it: what was there before is an earlier version.
            let mut before = (*entry).clone();
            before.history = None;
            let at = before.times.last_modification.unwrap();
            entry.history.get_or_insert_default().add_entry(before);
            entry.quality_check = Some(false);
            entry.times.last_modification = Some(at + TimeDelta::seconds(1));
        });
    };
    // It was shared while it was locked: a folder above it, or the file. Or since the
    // last look, with a sync before the next one.
    for case in ["folder", "file", "open"] {
        let all = All::private(cx);
        let (mac, onedrive) = (&all.reader, &all.onedrive);
        mac.interval(cx);
        mac.hide("Entry 00", true, cx);
        // Another Mac of the owner.
        mac.add("Mine", cx);
        mark(&all, "Mine");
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
        mark(&all, "Entry 01");
        mark(&all, "Seen");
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
        end(mac);
    }
}
