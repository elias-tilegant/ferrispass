//! What the questions cost. What becomes of them is in
//! `changed_file/tests/in_the_window.rs`, with real files.

use std::time::{Duration, Instant};

use gpui::TestAppContext;
use keepass::db::fields;

use super::super::park_tests::fake_binding_for;
use super::*;
use crate::domain::VaultGroup;
use crate::keepass::KeePassRepository;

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
    let path = PathBuf::from("/nowhere/work.kdbx");
    asked_about_this(state, path, document, report, cx)
}

fn asked_about_this(
    state: &mut AppState,
    path: PathBuf,
    document: VaultDocument,
    report: ConflictReport,
    cx: &mut Context<AppState>,
) -> OpenVaultId {
    let generation = document.generation();
    state.open_for_test(path, document);
    let vault = state.active_vault_session_id.expect("an open vault");
    let theirs = Theirs::Cloud {
        database: Box::new(Database::new()),
        revision: "1".to_string(),
        place: CloudPlace::SharePoint,
        session: SyncSession { vault, binding: 0 },
    };
    let asked = Asked::new(report, Known::default(), generation);
    state.hold(vault, Rc::new(theirs), asked, cx);
    OpenVaultId(vault)
}

impl AppState {
    /// The same side for everything that is open about the vault in front, one
    /// after the other as somebody would. Returns how many answers it took.
    pub(crate) fn answer_all_for_test(&mut self, side: Side, cx: &mut Context<Self>) -> usize {
        let vault = OpenVaultId(self.active_vault_session_id.expect("an open vault"));
        let mut count = 0;
        loop {
            let asked = self.differences(vault);
            let Some(asked) = asked.filter(|asked| asked.phase() == Phase::Asking) else {
                return count;
            };
            let mut things = asked.questions().iter().map(|one| &one.thing);
            let open = things.find(|thing| asked.answer(thing).is_none());
            let (thing, stamp) = (open.expect("an open question").clone(), asked.stamp());
            self.answer_difference(vault, &thing, side, stamp, cx);
            count += 1;
            assert!(count < 100, "it asks for ever");
        }
    }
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
/// The vault is what it was, and nobody is asked any more: the save or the
/// sync has failed, and goes on as after any other failure. It is the same if
/// the vault has changed since the page was drawn, and both are compared again.
#[gpui::test]
fn a_merge_that_cannot_be_made_changes_nothing(cx: &mut TestAppContext) {
    for (is_cloud, has_changed) in [(true, false), (false, false), (true, true), (false, true)] {
        let state = cx.new(|_| AppState::default());
        let folder = tempfile::tempdir().expect("a folder");
        state.update(cx, |state, cx| {
            // Each new vault has a root of its own.
            let vault = if is_cloud {
                asked_about(state, questions(1), cx)
            } else {
                let path = folder.path().join("work.kdbx");
                let write = || {
                    let mut bytes = Vec::new();
                    let key = keepass::DatabaseKey::new().with_password("pw");
                    Database::new().save(&mut bytes, key).expect("the bytes");
                    std::fs::write(&path, bytes).expect("the file");
                };
                write();
                let document = KeePassRepository::open_with_password(&path, "pw");
                let document = document.expect("it opens");
                write();
                let abort = crate::keepass::SaveAbortHandle::default();
                let file = document.changed_file_reader(&path, &abort)();
                let file = file.unwrap_or_else(|why| panic!("{}", why.message));
                let vault = asked_about_this(state, path, document, questions(1), cx);
                let held = state.decisions.held.get_mut(&vault.0).expect("a question");
                held.theirs = Rc::new(Theirs::File(Box::new(file)));
                state.mark_vault_session_unpersisted(vault.0);
                vault
            };
            let before = state.document_for_test().database().clone();
            let asked = state.differences(vault).expect("a question");
            let (thing, stamp) = (asked.questions()[0].thing.clone(), asked.stamp());
            let held = state.decisions.held.get_mut(&vault.0).expect("a question");
            held.wish = Some((thing.clone(), Then::Edit));
            if has_changed {
                let document = state.document_for_test();
                let same = document.database().clone();
                let same = DecodedDatabase::new(same, document.known_icons());
                document.replace_database(same);
            }
            let answered = state.answer_difference(vault, &thing, Side::Remote, stamp, cx);
            assert_eq!(answered, Answered::Stale);
            assert!(state.differences(vault).is_none());
            assert_eq!(state.take_ready(vault), None);
            assert!(state.take_settled(vault).is_empty());
            assert!(*state.document_for_test().database() == before);
            match is_cloud {
                true => assert!(matches!(&state.sync_status, SyncStatus::Failed(_))),
                false => {
                    assert_eq!(state.save_trouble(), Some(SaveTrouble::ChangedElsewhere));
                    let why = state.save_advice().expect("it is not saved");
                    assert!(!why.a_discard_takes_the_entry(), "it is the same vault");
                }
            }
        });
    }
}

/// The other copy is a whole vault, open in memory. It goes when its vault is
/// closed, in front or behind another one. A lock does the same, see
/// `a_lock_forgets_the_answers`.
#[gpui::test]
fn what_is_held_goes_with_its_vault(cx: &mut TestAppContext) {
    let state = cx.new(|_| AppState::default());
    state.update(cx, |state, cx| {
        for is_in_front in [true, false] {
            let vault = asked_about(state, questions(2), cx);
            assert_eq!(state.decisions.held.len(), 1);
            let words = format!("{:?}", state.decisions);
            assert!(!words.contains("theirs"), "{words}");
            if !is_in_front {
                state.park_active();
                let snapshot = VaultSnapshot::new(VaultGroup::default());
                let other = VaultDocument::new(Database::new(), snapshot, "pw".to_string(), None);
                state.open_for_test(PathBuf::from("/nowhere/private.kdbx"), other);
            }
            state.decisions.wanted = Some(vault.0);
            state.close_vault(Path::new("/nowhere/work.kdbx"));
            assert!(state.decisions.held.is_empty() && state.decisions.wanted.is_none());
        }
    });
}

/// Everything about the cloud is answered, and a question about the file has
/// come before the save. A save that began before the answers does not close
/// them, and the next one does.
#[gpui::test]
fn a_save_from_before_the_answers_does_not_have_them(cx: &mut TestAppContext) {
    let state = cx.new(|_| AppState::default());
    state.update(cx, |state, cx| {
        let vault = asked_about(state, questions(1), cx).0;
        let decisions = &mut state.decisions;
        decisions.cloud_is_answered.insert(vault, 5);
        assert!(!decisions.has_the_cloud(vault, 4));
        assert!(decisions.has_the_cloud(vault, 6));
        assert!(!decisions.has_the_cloud(vault, 6), "it is closed once");
    });
}

/// The page calls the place what people call it, and it does not have to read
/// how the vault syncs for that.
#[gpui::test]
fn the_other_copy_is_where_its_address_says(cx: &mut TestAppContext) {
    let state = cx.new(|_| AppState::default());
    for (address, place) in [
        (
            "https://example-my.sharepoint.com/personal/anna/Documents/Privat.kdbx",
            CloudPlace::OneDrive,
        ),
        (
            "https://example.sharepoint.com/sites/Familie/Dokumente/Haushalt.kdbx",
            CloudPlace::SharePoint,
        ),
    ] {
        state.update(cx, |state, cx| {
            let path = PathBuf::from("/nowhere/work.kdbx");
            let theirs = Database::new();
            let snapshot = VaultSnapshot::new(VaultGroup::default());
            let ours = VaultDocument::new(theirs.clone(), snapshot, "pw".to_string(), None);
            state.open_for_test(path.clone(), ours);
            let mut binding = fake_binding_for("anna@example.invalid", path.clone(), "item");
            binding.config.remote_url = address.to_string();
            state.sync = Some(binding);
            let session = state.sync_session_for(&path).expect("it syncs");
            let theirs = (theirs, "2".to_string());
            state.ask_about_the_cloud(&path, session, theirs, questions(1), Known::default(), cx);
            let asked = state.differences(OpenVaultId(session.vault));
            assert_eq!(asked.expect("a question").other(), Other::Cloud(place));
        });
    }
}

/// A vault behind the one that is shown says that somebody has to decide, and
/// another window can lead to its questions once it is in front.
#[gpui::test]
fn another_window_leads_to_the_questions(cx: &mut TestAppContext) {
    let (work, private) = (
        Path::new("/nowhere/work.kdbx"),
        Path::new("/nowhere/private.kdbx"),
    );
    let state = cx.new(|_| AppState::default());
    state.update(cx, |state, cx| {
        let vault = asked_about(state, questions(1), cx);
        let decides = |state: &AppState| {
            let known = state.known_vaults().into_iter();
            let paths = known.filter(|vault| vault.decides).map(|vault| vault.path);
            paths.collect::<Vec<_>>()
        };
        assert!(state.has_to_decide(work) && decides(state) == [work]);
        assert!(state.show_differences(work, cx));
        assert!(state.take_wanted_differences());
        assert!(!state.take_wanted_differences(), "once");

        state.park_active();
        let snapshot = VaultSnapshot::new(VaultGroup::default());
        let other = VaultDocument::new(Database::new(), snapshot, "pw".to_string(), None);
        state.open_for_test(private.to_path_buf(), other);
        assert_eq!(decides(state), [work]);
        assert!(!state.show_differences(private, cx));
        assert!(!state.take_wanted_differences(), "nothing is asked there");
        assert!(state.show_differences(work, cx));
        assert!(!state.take_wanted_differences(), "another vault is shown");
        assert!(state.switch_to_unlocked(work, cx));
        assert!(!state.take_wanted_differences(), "that was before");

        let thing = state.differences(vault).expect("one").questions()[0]
            .thing
            .clone();
        let stamp = state.differences(vault).expect("one").stamp();
        state.answer_for_test(vault, &[thing], Side::Local, stamp);
        assert!(!state.has_to_decide(work) && decides(state).is_empty());
        // The page is there until the file has the answers. If that fails, it
        // is where somebody can try again.
        state.fail_save_for_test(SaveTrouble::Other);
        assert!(state.show_differences(work, cx));
        assert!(state.take_wanted_differences());

        // A dialog is over the window, and meanwhile the questions go.
        assert!(state.show_differences(work, cx));
        state.made_up_is_saved(vault);
        assert!(!state.take_wanted_differences(), "nothing is left to show");
        assert!(!state.show_differences(work, cx));
        state.decisions.wanted = Some(vault.0);
        state.decisions.forget();
        assert!(state.decisions.wanted.is_none(), "it went with the lock");
    });
}
