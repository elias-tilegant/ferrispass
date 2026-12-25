//! What the questions cost. What becomes of them is in
//! `changed_file/tests/in_the_window.rs`, with real files.

use std::time::{Duration, Instant};

use gpui::TestAppContext;
use keepass::db::fields;

use super::*;
use crate::domain::VaultGroup;

/// Two versions of one entry, asked about `count` times under other ids.
fn questions(count: usize) -> ConflictReport {
    let mut ours = Database::new();
    let id = ours.root_mut().add_entry().id();
    let mut theirs = ours.clone();
    for (side, password) in [(&mut ours, "ours"), (&mut theirs, "theirs")] {
        let mut entry = side.entry_mut(id).expect("the entry");
        entry.set_protected(fields::PASSWORD, password);
    }
    let mut report = compare(&ours, &theirs, &Known::default());
    let [question] = &report.questions[..] else {
        panic!("one question");
    };
    let question = question.clone();
    let others = (0..count).map(|_| {
        let mut other = question.clone();
        other.thing = Thing::Entry(Uuid::new_v4());
        other
    });
    report.questions = others.collect();
    report
}

/// An open vault with these questions about a copy in the cloud.
fn asked_about(
    state: &mut AppState,
    report: ConflictReport,
    cx: &mut Context<AppState>,
) -> OpenVaultId {
    let snapshot = VaultSnapshot::new(VaultGroup::default());
    let document = VaultDocument::new(Database::new(), snapshot, "pw".to_string(), None);
    let generation = document.generation();
    state.open_for_test(PathBuf::from("/nowhere/work.kdbx"), document);
    let vault = state.active_vault_session_id.expect("an open vault");
    let theirs = Theirs::Cloud {
        database: Box::new(Database::new()),
        revision: "1".to_string(),
        provider: SyncProvider::SharePoint,
        session: SyncSession { vault, binding: 0 },
    };
    let asked = Asked::new(report, Known::default(), generation);
    state.hold(vault, Rc::new(theirs), asked, cx);
    OpenVaultId(vault)
}

/// The shortest of many runs of a hundred answers.
fn a_hundred_answers(count: usize, cx: &mut TestAppContext) -> Duration {
    let state = cx.new(|_| AppState::default());
    state.update(cx, |state, cx| {
        let vault = asked_about(state, questions(count), cx);
        let runs = (0..30).map(|_| {
            let start = Instant::now();
            for at in 0..100 {
                let asked = state.differences(vault).expect("questions");
                let thing = asked.questions()[at].thing.clone();
                assert!(asked.question(&thing).is_some());
                let stamp = asked.stamp();
                let answered = state.answer_difference(vault, &thing, Side::Local, stamp, cx);
                assert!(matches!(answered, Answered::Marked { .. }));
                state.take_back_answer(vault, &thing, cx);
            }
            start.elapsed()
        });
        runs.min().expect("a run")
    })
}

/// An answer costs the same however many are open. Ten times the questions
/// would take ten times as long if anything looked at all of them.
#[gpui::test]
fn an_answer_does_not_look_at_every_question(cx: &mut TestAppContext) {
    let few = a_hundred_answers(500, cx);
    let many = a_hundred_answers(5_000, cx);
    assert!(many < few * 4, "{few:?} with 500, {many:?} with 5,000");
}

/// Everything is answered, and the two cannot be put together all the same.
/// The vault is what it was, and the page can say so.
#[gpui::test]
fn a_merge_that_cannot_be_made_changes_nothing(cx: &mut TestAppContext) {
    let state = cx.new(|_| AppState::default());
    state.update(cx, |state, cx| {
        // Each new vault has a root of its own.
        let vault = asked_about(state, questions(1), cx);
        let before = state.document_for_test().database().clone();
        let asked = state.differences(vault).expect("a question");
        let (thing, stamp) = (asked.questions()[0].thing.clone(), asked.stamp());
        for try_again in [false, true] {
            if try_again {
                state.retry_differences(vault, cx);
            } else {
                state.answer_difference(vault, &thing, Side::Remote, stamp, cx);
            }
            let asked = state.differences(vault).expect("it is not decided");
            let trouble = SaveTrouble::ChangedElsewhere;
            assert_eq!(asked.phase(), Phase::Failed(trouble));
            assert_eq!(asked.answer(&thing), Some(Side::Remote));
        }
        assert!(*state.document_for_test().database() == before);
        assert!(state.take_settled(vault).is_empty());
    });
}

/// The other copy is a whole vault, open in memory. It goes when its vault is
/// closed. A lock does the same, see `a_lock_forgets_the_answers`.
#[gpui::test]
fn what_is_held_goes_with_its_vault(cx: &mut TestAppContext) {
    let state = cx.new(|_| AppState::default());
    state.update(cx, |state, cx| {
        asked_about(state, questions(2), cx);
        assert_eq!(state.decisions.held.len(), 1);
        let words = format!("{:?}", state.decisions);
        assert!(!words.contains("theirs"), "{words}");
        state.close_vault(Path::new("/nowhere/work.kdbx"));
        assert!(state.decisions.held.is_empty());
    });
}
