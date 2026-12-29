//! What a save and a sync have to ask: nothing opens, the questions wait with
//! their answers, and the last answer saves.

use std::cell::RefCell;

use super::*;
use crate::app::differences::{Answered, Other, Phase, Then};
use crate::app::{EntryInVault, OpenVaultId, PasswordChange};
use crate::keepass::merge::question::{Both, Setting, Thing};
use crate::keepass::merge::{Answers, Known, apply, compare};
use crate::sync::config::CloudPlace;

pub(super) fn about(entry: EntryId) -> Thing {
    Thing::Entry(entry.uuid())
}

const NOBODY: Both<bool> = Both {
    here: false,
    there: false,
};
pub(super) const THERE: Both<bool> = Both {
    here: false,
    there: true,
};
const HERE: Both<bool> = Both {
    here: true,
    there: false,
};

/// What a sync can leave behind that does not run any more.
fn had_ended() -> [SyncStatus; 4] {
    let (at, auto_merged) = (chrono::Local::now(), 0);
    [
        SyncStatus::Idle,
        SyncStatus::Synced { at, auto_merged },
        SyncStatus::Failed(SyncFailure::Offline.into()),
        SyncStatus::Question {
            about: SyncQuestion::OtherPassword,
            revision: "another".into(),
        },
    ]
}

/// The last sync has worked or has failed, and then a save meets the version of
/// another program. The row leads to the question then, and says neither that all is
/// well nor a reason that no other try could change. No sync goes on without the
/// answer.
#[gpui::test]
fn a_question_about_the_file_holds_the_sync(cx: &mut TestAppContext) {
    for before in had_ended() {
        let app = bench(cx);
        let file = app.open("vault.kdbx", cx);
        app.state.update(cx, |state, cx| {
            state.sync_for_test(&file.path, before.clone(), cx);
        });
        app.change_the_same_thing(&file, cx);
        app.save(cx);
        assert!(app.asks(cx), "{before:?}");
        app.state.update(cx, |state, cx| {
            let sync = state.unlocked_vault(&file.path).and_then(|it| it.sync);
            assert_eq!(sync.map(|it| it.stage), Some(SyncStage::Conflict));
            assert_eq!(state.sync_overview().trouble, Some(SyncTrouble::Waits));
            assert_eq!(state.sync_every_vault_now(cx), SyncNeeds::Window);
            assert!(!matches!(state.sync_status(), SyncStatus::Syncing));
        });
        cx.run_until_parked();
        assert!(app.asks(cx), "{before:?}");
    }
}

/// What the page would draw.
#[derive(Debug, PartialEq)]
pub(super) struct Page {
    pub(super) open: usize,
    answers: Vec<Option<Side>>,
    pub(super) other: Other,
    phase: Phase,
}

impl Bench {
    pub(super) fn vault(&self, cx: &mut TestAppContext) -> OpenVaultId {
        self.state.read_with(cx, |state, _| {
            OpenVaultId(state.active_vault_session_id.expect("an open vault"))
        })
    }

    fn questions_of(&self, vault: OpenVaultId, cx: &mut TestAppContext) -> Option<Page> {
        self.state.read_with(cx, |state, _| {
            assert_eq!(state.overlay(), &Overlay::None, "nothing opens by itself");
            let asked = state.differences(vault)?;
            let questions = asked.questions().iter();
            Some(Page {
                open: asked.open(),
                answers: questions.map(|one| asked.answer(&one.thing)).collect(),
                other: asked.other(),
                phase: asked.phase(),
            })
        })
    }

    pub(super) fn page(&self, cx: &mut TestAppContext) -> Option<Page> {
        let vault = self.vault(cx);
        self.questions_of(vault, cx)
    }

    fn stamp(&self, cx: &mut TestAppContext) -> u64 {
        let vault = self.vault(cx);
        self.state.read_with(cx, |state, _| {
            state.differences(vault).expect("questions").stamp()
        })
    }

    pub(super) fn again(&self, thing: &Thing, cx: &mut TestAppContext) -> Both<bool> {
        let vault = self.vault(cx);
        self.state.read_with(cx, |state, _| {
            state.differences(vault).expect("questions").again(thing)
        })
    }

    /// An answer to what is on the page now.
    pub(super) fn decide(&self, thing: &Thing, side: Side, cx: &mut TestAppContext) -> Answered {
        let (vault, stamp) = (self.vault(cx), self.stamp(cx));
        self.state.update(cx, |state, cx| {
            state.answer_difference(vault, thing, side, stamp, cx)
        })
    }

    fn settled(&self, cx: &mut TestAppContext) -> Vec<Thing> {
        let vault = self.vault(cx);
        self.state.update(cx, |state, _| state.take_settled(vault))
    }

    /// Changes a user name in the vault, in this very second and without a
    /// save, and comes back with the time that gives it.
    pub(super) fn change_here(
        &self,
        entry: EntryId,
        username: &str,
        cx: &mut TestAppContext,
    ) -> NaiveDateTime {
        self.state.update(cx, |state, _| {
            let document = state.document_for_test();
            document
                .change_entry(&entry.to_string(), |draft| draft.username = username.into())
                .expect("the entry is there");
            let entry = document.database().entry(entry).expect("the entry");
            entry.times.last_modification.expect("a time")
        })
    }

    /// When the open vault says that this entry was changed last.
    fn time_of(&self, entry: EntryId, cx: &mut TestAppContext) -> NaiveDateTime {
        self.state.update(cx, |state, _| {
            let database = state.document_for_test().database();
            let entry = database.entry(entry).expect("the entry");
            entry.times.last_modification.expect("a time")
        })
    }

    /// Two entries are changed here and in the other copy, each in the same
    /// second.
    pub(super) fn change_two(&self, file: &File, other: &File, cx: &mut TestAppContext) {
        let times =
            [file.bank, file.mail].map(|entry| (entry, self.change_here(entry, "ours", cx)));
        other.change(|theirs| {
            for (entry, at) in times {
                rename_user(theirs, entry, "theirs", at);
            }
        });
    }

    pub(super) fn sync_status(&self, cx: &mut TestAppContext) -> SyncStatus {
        self.state
            .read_with(cx, |state, _| state.sync_status.clone())
    }
}

impl File {
    /// What somebody makes of this file who has `other` as well, and takes one
    /// side of everything that is asked. `Local` is this file.
    pub(super) fn answered(&self, other: &Database, side: Side) -> Vec<u8> {
        let this = self.saved();
        let report = compare(&this, other, &Known::default());
        let mut answers = Answers::default();
        for question in report.questions() {
            answers.give(question.thing.clone(), side);
        }
        let merged = apply(&this, other, &answers, &report).expect("the merge");
        bytes_of(&merged, PASSWORD)
    }
}

fn earlier_users(database: &Database, entry: EntryId) -> Vec<String> {
    let entry = database.entry(entry).expect("the entry");
    let history = entry.history.as_ref().expect("a history");
    let users = history.get_entries().iter().map(|it| it.get_username());
    users.flatten().map(str::to_string).collect()
}

/// The save has failed, everything else goes on, and one answer saves what was
/// changed until then. What was not taken is an earlier version.
#[gpui::test]
fn a_question_about_the_file_waits_and_its_answer_saves(cx: &mut TestAppContext) {
    for side in [Side::Local, Side::Remote] {
        let app = bench(cx);
        let file = app.open("work.kdbx", cx);
        app.change_the_same_thing(&file, cx);
        let rounds = 2_000;
        file.change(|theirs| theirs.config.kdf_config = KdfConfig::Aes { rounds });
        app.save(cx);
        let asking = |open: usize| Page {
            open,
            answers: vec![None; open],
            other: Other::File,
            phase: Phase::Asking,
        };
        assert_eq!(app.page(cx), Some(asking(1)));
        assert_eq!(app.trouble(cx), Some(SaveTrouble::BothChanged));

        // Another entry is changed meanwhile. The question is the same one,
        // and what the page has read is still good.
        let stamp = app.stamp(cx);
        app.edit(file.mail, "since then", cx);
        assert_eq!(app.page(cx), Some(asking(1)));
        assert_eq!(app.stamp(cx), stamp);
        assert_eq!(
            username(&file.saved(), file.mail).as_deref(),
            Some("before")
        );

        let bank = about(file.bank);
        assert_eq!(app.decide(&bank, side, cx), Answered::Saves);
        let page = app.page(cx).expect("it is not in the file yet");
        assert_eq!((page.open, page.phase), (0, Phase::Saving));
        assert_eq!(app.settled(cx), []);
        cx.run_until_parked();

        app.is_saved(&file, cx);
        assert_eq!(app.page(cx), None);
        assert_eq!(app.settled(cx), [bank]);
        assert_eq!(app.settled(cx), [], "once");
        let saved = file.saved();
        let (taken, other) = match side {
            Side::Local => ("ours", "theirs"),
            Side::Remote => ("theirs", "ours"),
        };
        assert_eq!(username(&saved, file.bank).as_deref(), Some(taken));
        assert_eq!(username(&saved, file.mail).as_deref(), Some("since then"));
        assert!(earlier_users(&saved, file.bank).contains(&other.to_string()));
        assert_eq!(saved.config.kdf_config, KdfConfig::Aes { rounds });
        app.lock(cx);
    }
}

/// Nothing is written before the last answer, an answer can be changed until
/// then, and one that was given to an older page does nothing.
#[gpui::test]
fn the_last_of_three_answers_saves_them_all(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    app.change_three_things(&file, cx);
    app.save(cx);
    let vault = app.vault(cx);
    let theirs = file.read();
    let things: Vec<Thing> = app.state.read_with(cx, |state, _| {
        let questions = state.differences(vault).expect("questions").questions();
        questions.iter().map(|one| one.thing.clone()).collect()
    });
    assert_eq!(things.len(), 3);

    let old = app.stamp(cx);
    let marked = |open| Answered::Marked { open };
    assert_eq!(app.decide(&things[0], Side::Local, cx), marked(2));
    let stale = app.state.update(cx, |state, cx| {
        state.answer_difference(vault, &things[1], Side::Local, old, cx)
    });
    assert_eq!(stale, Answered::Stale);
    let unknown = about(file.papers);
    assert_eq!(app.decide(&unknown, Side::Local, cx), Answered::Stale);
    assert_eq!(app.page(cx).expect("questions").open, 2);

    assert_eq!(app.decide(&things[1], Side::Remote, cx), marked(1));
    assert_eq!(app.decide(&things[1], Side::Local, cx), marked(1));
    app.state.update(cx, |state, cx| {
        state.take_back_answer(vault, &things[0], cx)
    });
    assert_eq!(app.page(cx).expect("questions").open, 2);
    assert_eq!(app.decide(&things[0], Side::Remote, cx), marked(1));
    cx.run_until_parked();
    assert!(
        file.read() == theirs,
        "it was written before the last answer"
    );

    assert_eq!(app.decide(&things[2], Side::Remote, cx), Answered::Saves);
    cx.run_until_parked();
    app.is_saved(&file, cx);
    assert_eq!(app.settled(cx).len(), 3);
    let saved = file.saved();
    let is = |thing: &Thing| match thing {
        Thing::Entry(_) => username(&saved, file.bank),
        Thing::Folder(_) => saved.group(file.old_folder).map(|it| it.name.clone()),
        Thing::Setting(_) => saved.meta.database_name.clone(),
    };
    let taken = things.iter().map(|thing| is(thing).expect("a name"));
    assert_eq!(taken.collect::<Vec<_>>(), ["theirs", "ours", "theirs"]);
}

/// One answer for several is only about those it can take nothing away from.
/// A folder has no earlier versions, so it is asked about by itself.
#[gpui::test]
fn one_answer_for_all_leaves_what_would_be_gone(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    app.change_three_things(&file, cx);
    app.save(cx);
    let vault = app.vault(cx);
    let (things, stamp) = app.state.read_with(cx, |state, _| {
        let asked = state.differences(vault).expect("questions");
        let things = asked.questions().iter().map(|one| one.thing.clone());
        (things.collect::<Vec<_>>(), asked.stamp())
    });
    let answer = |things: &[Thing], stamp, cx: &mut TestAppContext| {
        app.state.update(cx, |state, cx| {
            state.answer_differences(vault, things, Side::Remote, stamp, cx)
        })
    };
    assert_eq!(answer(&things, stamp + 1, cx), 0, "of another page");
    assert_eq!(answer(&[about(file.mail)], stamp, cx), 0, "nobody asks");
    assert_eq!(answer(&things, stamp, cx), 1);
    let page = app.page(cx).expect("questions");
    assert_eq!(page.open, 2);
    let is_answered: Vec<_> = things.iter().zip(&page.answers).collect();
    let bank = about(file.bank);
    assert!(is_answered.contains(&(&bank, &Some(Side::Remote))));

    // What has its answer keeps it.
    let stamp = app.stamp(cx);
    assert_eq!(answer(&things, stamp, cx), 0);
}

/// Everything at once is the last answer as well.
#[gpui::test]
fn one_answer_for_the_rest_saves(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    app.change_two(&file, &file, cx);
    app.save(cx);
    let (vault, stamp) = (app.vault(cx), app.stamp(cx));
    let things = [file.bank, file.mail].map(about);
    let count = app.state.update(cx, |state, cx| {
        state.answer_differences(vault, &things, Side::Remote, stamp, cx)
    });
    assert_eq!(count, 2);
    cx.run_until_parked();
    app.is_saved(&file, cx);
    let saved = file.saved();
    for entry in [file.bank, file.mail] {
        assert_eq!(username(&saved, entry).as_deref(), Some("theirs"));
    }
}

/// The other program writes again while somebody decides. An answer stays if
/// it was about what is still there, and is asked for again otherwise.
#[gpui::test]
fn an_answer_counts_only_for_what_was_there(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    app.change_two(&file, &file, cx);
    app.save(cx);
    let [bank, mail] = [file.bank, file.mail].map(about);
    let marked = |open| Answered::Marked { open };
    assert_eq!(app.decide(&bank, Side::Remote, cx), marked(1));

    // Something else of theirs is new.
    file.change(|theirs| {
        add_entry(theirs, "New elsewhere");
    });
    app.save(cx);
    assert_eq!(app.page(cx).expect("questions").open, 1);
    assert_eq!(app.again(&bank, cx), NOBODY);

    // What was taken is another one now.
    let stamp = app.stamp(cx);
    file.change(|theirs| {
        let at = theirs.entry(file.bank).expect("it").times.last_modification;
        rename_user(theirs, file.bank, "theirs again", at.expect("a time"));
    });
    app.save(cx);
    assert_eq!(app.page(cx).expect("questions").open, 2);
    assert_ne!(app.stamp(cx), stamp);
    assert_eq!(app.again(&bank, cx), THERE);
    assert_eq!(app.again(&mail, cx), NOBODY);

    // It says so until it has its answer.
    app.save(cx);
    assert_eq!(app.again(&bank, cx), THERE);
    assert_eq!(app.decide(&bank, Side::Remote, cx), marked(1));
    assert_eq!(app.again(&bank, cx), NOBODY);
    assert_eq!(app.decide(&mail, Side::Local, cx), Answered::Saves);
    cx.run_until_parked();
    app.is_saved(&file, cx);
    let saved = file.saved();
    let users = [file.bank, file.mail].map(|entry| username(&saved, entry));
    assert_eq!(users.map(Option::unwrap), ["theirs again", "ours"]);
    assert!(titles(&saved).contains("New elsewhere"));
}

/// The vault has changed since the questions were put, and no save has said
/// so yet. The last answer finds out.
#[gpui::test]
fn the_last_answer_looks_at_the_vault_once_more(cx: &mut TestAppContext) {
    for is_about_it in [true, false] {
        let app = bench(cx);
        let file = app.open("work.kdbx", cx);
        app.change_two(&file, &file, cx);
        app.save(cx);
        let [bank, mail] = [file.bank, file.mail].map(about);
        app.decide(&bank, Side::Local, cx);
        let changed = if is_about_it { file.bank } else { file.papers };
        app.change_here(changed, "since then", cx);
        let last = app.decide(&mail, Side::Remote, cx);
        if is_about_it {
            assert_eq!(last, Answered::Marked { open: 1 });
            assert_eq!(app.again(&bank, cx), HERE);
            assert_eq!(app.decide(&bank, Side::Local, cx), Answered::Saves);
        } else {
            assert_eq!(last, Answered::Saves);
        }
        cx.run_until_parked();
        app.is_saved(&file, cx);
        let saved = file.saved();
        let user = username(&saved, changed);
        assert_eq!(user.as_deref(), Some("since then"));
        assert_eq!(username(&saved, file.mail).as_deref(), Some("theirs"));
        app.lock(cx);
    }
}

/// The answers are in the vault and not in the file: that is said, and another
/// try saves them.
#[cfg(unix)]
#[gpui::test]
fn answers_that_are_not_saved_say_so(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    app.change_the_same_thing(&file, cx);
    app.save(cx);
    let vault = app.vault(cx);
    let away = file.path.with_extension("away");
    let bank = about(file.bank);
    assert_eq!(app.decide(&bank, Side::Remote, cx), Answered::Saves);
    fs::rename(&file.path, &away).expect("the file moves");
    cx.run_until_parked();
    let phase = app.page(cx).expect("it is not in the file").phase;
    assert_eq!(phase, Phase::Failed(SaveTrouble::Missing));
    assert_eq!(app.decide(&bank, Side::Local, cx), Answered::Stale);
    app.state.update(cx, |state, cx| {
        state.take_back_answer(vault, &bank, cx);
        state.look_at_differences(vault, cx);
    });
    let page = app.page(cx).expect("it is not in the file");
    assert_eq!(
        (page.phase, page.answers),
        (phase, vec![Some(Side::Remote)])
    );
    assert_eq!(app.settled(cx), []);

    fs::rename(&away, &file.path).expect("the file comes back");
    app.state
        .update(cx, |state, cx| state.retry_differences(vault, cx));
    cx.run_until_parked();
    app.is_saved(&file, cx);
    assert_eq!(app.page(cx), None);
    assert_eq!(app.settled(cx), [bank]);

    // Pressed once more on a page that has just ended: nothing is written.
    app.state.update(cx, |state, cx| {
        state.retry_differences(vault, cx);
        assert!(state.saves_in_flight.is_empty(), "the file has them");
    });
    assert_eq!(
        username(&file.saved(), file.bank).as_deref(),
        Some("theirs")
    );
}

/// No sync goes on before the answers are in the file. If they cannot get there,
/// the first "Sync now" brings up the window that says so.
#[cfg(unix)]
#[gpui::test]
fn answers_that_are_not_saved_hold_the_sync(cx: &mut TestAppContext) {
    for before in had_ended() {
        let app = bench(cx);
        let file = app.open("work.kdbx", cx);
        app.state.update(cx, |state, cx| {
            state.sync_for_test(&file.path, before.clone(), cx);
        });
        app.change_the_same_thing(&file, cx);
        app.save(cx);
        let trouble = |cx: &mut TestAppContext| {
            (app.state).read_with(cx, |state, _| state.sync_overview().trouble)
        };
        let bank = about(file.bank);
        assert_eq!(app.decide(&bank, Side::Remote, cx), Answered::Saves);
        assert_ne!(trouble(cx), Some(SyncTrouble::Waits), "it is being saved");
        fs::rename(&file.path, file.path.with_extension("away")).expect("the file moves");
        cx.run_until_parked();
        let phase = app.page(cx).expect("it is not in the file").phase;
        assert_eq!(phase, Phase::Failed(SaveTrouble::Missing));
        assert_eq!(trouble(cx), Some(SyncTrouble::Waits), "{before:?}");
        app.state.update(cx, |state, cx| {
            assert_eq!(state.sync_every_vault_now(cx), SyncNeeds::Window);
        });
    }
}

/// Whoever wants to edit an entry in question decides first, and can edit it
/// once that is in the file. Another entry has nothing to wait for.
#[gpui::test]
fn an_edit_waits_for_the_answer(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    let vault = app.vault(cx);
    let entry = |id: EntryId| EntryInVault {
        vault,
        id: id.to_string().into(),
    };
    let decide_first = |id, then, cx: &mut TestAppContext| {
        app.state
            .update(cx, |state, cx| state.decide_first(&entry(id), then, cx))
    };
    let ready = |cx: &mut TestAppContext| app.state.update(cx, |state, _| state.take_ready(vault));
    assert!(!decide_first(file.bank, Then::Edit, cx));

    app.change_two(&file, &file, cx);
    app.save(cx);
    assert!(!decide_first(file.papers, Then::Edit, cx));
    assert!(decide_first(file.mail, Then::ChangePassword, cx));
    assert!(decide_first(file.bank, Then::Edit, cx));
    let [bank, mail] = [file.bank, file.mail].map(about);
    app.state.read_with(cx, |state, _| {
        let asked = state.differences(vault).expect("questions");
        assert_eq!(asked.then(), Some((&bank, Then::Edit)), "the last wish");
    });
    app.decide(&bank, Side::Local, cx);
    assert_eq!(ready(cx), None);
    app.decide(&mail, Side::Local, cx);
    app.state.read_with(cx, |state, _| {
        assert!(!state.is_in_question(&entry(file.bank)), "it is decided");
    });
    assert_eq!(ready(cx), None, "nobody knows whether the file gets it");
    cx.run_until_parked();
    assert_eq!(ready(cx), Some((bank, Then::Edit)));
    assert_eq!(ready(cx), None, "once");
}

/// "Later" takes the wish back, and so does somebody who edits another entry
/// in the meantime.
#[gpui::test]
fn a_wish_can_be_taken_back(cx: &mut TestAppContext) {
    let app = bench(cx);
    for is_later in [true, false] {
        let file = app.open(&format!("{is_later}.kdbx"), cx);
        app.change_the_same_thing(&file, cx);
        app.save(cx);
        let vault = app.vault(cx);
        app.state.update(cx, |state, cx| {
            let entry = |id: EntryId| EntryInVault {
                vault,
                id: id.to_string().into(),
            };
            assert!(state.decide_first(&entry(file.bank), Then::Edit, cx));
            if is_later {
                state.forget_then(vault);
            } else {
                assert!(!state.decide_first(&entry(file.papers), Then::Edit, cx));
            }
            assert_eq!(state.differences(vault).expect("a question").then(), None);
        });
        app.decide(&about(file.bank), Side::Local, cx);
        cx.run_until_parked();
        app.is_saved(&file, cx);
        let ready = app.state.update(cx, |state, _| state.take_ready(vault));
        assert_eq!(ready, None);
    }
}

/// Their answers get into the file while they look at another vault, and the
/// next question comes before they are back. It comes before the editor too.
#[gpui::test]
fn a_wish_that_waits_ends_with_the_next_question(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    let vault = app.vault(cx);
    let bank = EntryInVault {
        vault,
        id: file.bank.to_string().into(),
    };
    app.change_the_same_thing(&file, cx);
    app.save(cx);
    let waits = app
        .state
        .update(cx, |state, cx| state.decide_first(&bank, Then::Edit, cx));
    assert!(waits);
    app.decide(&about(file.bank), Side::Local, cx);
    cx.run_until_parked();
    app.is_saved(&file, cx);

    app.change_the_same_thing(&file, cx);
    app.save(cx);
    assert_eq!(app.page(cx).expect("the next question").open, 1);
    let ready = app.state.update(cx, |state, _| state.take_ready(vault));
    assert_eq!(ready, None);
}

/// The other program has taken over one of the two changes and goes on from
/// there. Nobody has to decide about that entry any more, so no editor opens
/// for it with the answer to something else. Whoever wants to edit it gets to
/// it at once.
#[gpui::test]
fn a_wish_goes_with_the_question_it_waits_for(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    let vault = app.vault(cx);
    app.change_two(&file, &file, cx);
    app.save(cx);
    let bank = about(file.bank);
    let entry = EntryInVault {
        vault,
        id: file.mail.to_string().into(),
    };
    let waits = |cx: &mut TestAppContext| {
        app.state
            .update(cx, |state, cx| state.decide_first(&entry, Then::Edit, cx))
    };
    assert!(waits(cx));

    let bank_of_theirs = file.saved();
    let ours = app.state.update(cx, |state, _| {
        let ours = state.document_for_test().database();
        ours.entry(file.mail).expect("the entry").times.clone()
    });
    let at = ours.last_modification.expect("a time");
    file.write(&bytes_of(&bank_of_theirs, PASSWORD));
    file.change(|theirs| {
        rename_user(theirs, file.mail, "ours", at);
        let next = at + Duration::seconds(1);
        rename_user(theirs, file.mail, "from there", next);
    });
    app.save(cx);
    assert_eq!(app.page(cx).expect("the other question").answers, [None]);
    app.decide(&bank, Side::Local, cx);
    cx.run_until_parked();
    app.is_saved(&file, cx);
    let ready = app.state.update(cx, |state, _| state.take_ready(vault));
    assert_eq!(ready, None);
    assert!(!waits(cx));
    let saved = file.saved();
    assert_eq!(username(&saved, file.mail).as_deref(), Some("from there"));
}

/// Mail is decided here, and on another Mac in the same way. So nobody is asked
/// about it any more, and the edit it was decided for still begins.
#[gpui::test]
fn a_wish_stays_when_another_mac_decides_the_same(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    let vault = app.vault(cx);
    app.change_two(&file, &file, cx);
    app.save(cx);
    let [bank, mail] = [file.bank, file.mail].map(about);
    let entry = EntryInVault {
        vault,
        id: file.mail.to_string().into(),
    };
    let waits = app
        .state
        .update(cx, |state, cx| state.decide_first(&entry, Then::Edit, cx));
    assert!(waits);
    app.decide(&mail, Side::Local, cx);
    let at = app.time_of(file.mail, cx);
    file.change(|theirs| rename_user(theirs, file.mail, "ours", at));
    app.save(cx);
    assert_eq!(app.page(cx).expect("the other question").answers, [None]);
    app.decide(&bank, Side::Local, cx);
    cx.run_until_parked();
    app.is_saved(&file, cx);
    let ready = app.state.update(cx, |state, _| state.take_ready(vault));
    assert_eq!(ready, Some((mail, Then::Edit)));
}

/// Something here has settled the question since it was put, and nobody has
/// looked at it again. The edit begins at once then: a page would have nothing
/// to ask.
#[gpui::test]
fn an_edit_does_not_wait_for_a_question_that_is_over(cx: &mut TestAppContext) {
    let app = bench(cx);
    for has_another_one in [false, true] {
        let file = app.open(&format!("{has_another_one}.kdbx"), cx);
        if has_another_one {
            app.change_two(&file, &file, cx);
        } else {
            app.change_the_same_thing(&file, cx);
        }
        app.save(cx);
        let vault = app.vault(cx);
        let entry = EntryInVault {
            vault,
            id: file.bank.to_string().into(),
        };
        app.change_here(file.bank, "theirs", cx);
        let waits = app
            .state
            .update(cx, |state, cx| state.decide_first(&entry, Then::Edit, cx));
        assert!(!waits, "{has_another_one}");
        app.state.read_with(cx, |state, _| {
            assert!(!state.is_in_question(&entry));
        });
        cx.run_until_parked();
        if has_another_one {
            app.state.read_with(cx, |state, _| {
                let left = state.differences(vault).expect("one is left");
                assert_eq!(left.then(), None);
            });
            assert_eq!(app.page(cx).expect("one is left").open, 1);
        } else {
            app.is_saved(&file, cx);
        }
        let ready = app.state.update(cx, |state, _| state.take_ready(vault));
        assert_eq!(ready, None);
    }
}

/// Somebody has answered the same question on another Mac, the other way
/// round, and that gets into the file before the answer from here. Both hold
/// what they held. Still nobody's answer goes over the other one without a
/// word.
#[gpui::test]
fn two_people_who_answer_are_asked_once_more(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    let ours = app.state.update(cx, |state, _| {
        let document = state.document_for_test();
        document
            .change_entry(&file.bank.to_string(), |draft| {
                draft.password = zeroize::Zeroizing::new("ours".into());
            })
            .expect("the entry is there");
        document.database().clone()
    });
    file.change(|theirs| {
        let mut entry = theirs.entry_mut(file.bank).expect("the entry");
        crate::keepass::archive(&mut entry);
        entry.set_protected(fields::PASSWORD, "theirs");
        entry.times.last_modification = Some(an_hour_ago());
    });
    let elsewhere = file.answered(&ours, Side::Local);
    app.save(cx);
    let bank = about(file.bank);
    assert_eq!(app.decide(&bank, Side::Local, cx), Answered::Saves);
    file.write(&elsewhere);
    cx.run_until_parked();

    let page = app.page(cx).expect("the question again");
    assert_eq!((page.open, page.phase), (1, Phase::Asking));
    assert_eq!(app.again(&bank, cx), THERE);
    assert!(file.read() == elsewhere, "somebody has decided that");
    // This answer knows the other one.
    app.decide(&bank, Side::Local, cx);
    cx.run_until_parked();
    app.is_saved(&file, cx);
    let saved = file.saved();
    let entry = saved.entry(file.bank).expect("the entry");
    assert_eq!(entry.get_password(), Some("ours"));
}

/// The same while another question is still open here, about names nothing
/// else can settle.
#[gpui::test]
fn an_answer_that_waits_does_not_go_over_another_one(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    app.change_three_things(&file, cx);
    let ours = app
        .state
        .update(cx, |state, _| state.document_for_test().database().clone());
    app.save(cx);
    let names = [
        Thing::Folder(file.old_folder.uuid()),
        Thing::Setting(Setting::Name),
    ];
    for name in &names {
        app.decide(name, Side::Local, cx);
    }
    assert_eq!(app.page(cx).expect("one is left").open, 1);
    let elsewhere = file.write(&file.answered(&ours, Side::Local));
    app.save(cx);
    let page = app.page(cx).expect("two questions");
    assert_eq!(page.answers, [None, None]);
    for name in &names {
        assert_eq!(app.again(name, cx), THERE);
    }
    assert!(file.read() == elsewhere, "somebody has decided that");
}

/// The same for what the versions would settle. Bank is answered here, Mail is
/// not, and both are decided on another Mac. That counts for Mail.
#[gpui::test]
fn an_answer_about_an_entry_does_not_go_over_one_that_waits(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    app.change_two(&file, &file, cx);
    let ours = app
        .state
        .update(cx, |state, _| state.document_for_test().database().clone());
    app.save(cx);
    let bank = about(file.bank);
    app.decide(&bank, Side::Local, cx);
    let elsewhere = file.write(&file.answered(&ours, Side::Local));
    app.save(cx);
    let page = app.page(cx).expect("the question again");
    assert_eq!(page.answers, [None]);
    assert_eq!(app.again(&bank, cx), THERE);
    assert!(file.read() == elsewhere, "somebody has decided that");

    app.decide(&bank, Side::Local, cx);
    cx.run_until_parked();
    app.is_saved(&file, cx);
    let saved = file.saved();
    assert_eq!(username(&saved, file.bank).as_deref(), Some("ours"));
    assert_eq!(username(&saved, file.mail).as_deref(), Some("theirs"));
}

/// The question has come back, and before anybody answers it something else is
/// changed here. That does not settle it.
#[gpui::test]
fn a_question_that_has_come_back_stays_when_something_else_is_changed(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    app.change_two(&file, &file, cx);
    let ours = app
        .state
        .update(cx, |state, _| state.document_for_test().database().clone());
    app.save(cx);
    let bank = about(file.bank);
    app.decide(&bank, Side::Local, cx);
    let elsewhere = file.write(&file.answered(&ours, Side::Local));
    app.save(cx);
    for name in ["one", "two"] {
        app.change_here(file.papers, name, cx);
        app.save(cx);
        assert_eq!(app.page(cx).expect("the question").answers, [None]);
        assert_eq!(app.again(&bank, cx), THERE);
        assert!(file.read() == elsewhere, "somebody has decided that");
    }
}

/// Bank is decided here, and somebody takes that back. By then another Mac has
/// decided about everything, and that counts.
#[gpui::test]
fn an_answer_that_was_taken_back_does_not_wait(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    let vault = app.vault(cx);
    app.change_two(&file, &file, cx);
    let ours = app
        .state
        .update(cx, |state, _| state.document_for_test().database().clone());
    app.save(cx);
    let bank = about(file.bank);
    app.decide(&bank, Side::Local, cx);
    app.change_here(file.papers, "one", cx);
    app.save(cx);
    app.state.update(cx, |state, cx| {
        state.take_back_answer(vault, &bank, cx);
    });
    file.write(&file.answered(&ours, Side::Local));
    app.save(cx);
    assert_eq!(app.page(cx), None);
    app.is_saved(&file, cx);
    let saved = file.saved();
    assert_eq!(username(&saved, file.bank).as_deref(), Some("theirs"));
}

fn with_a_trash(database: &mut Database) -> GroupId {
    let mut root = database.root_mut();
    let bin = root.add_group().id();
    database.meta.recyclebin_uuid = Some(bin.uuid());
    database.meta.recyclebin_enabled = Some(true);
    database.meta.recyclebin_changed = Some(Times::now());
    bin
}

/// Bank and Mail are decided here one after the other, and Bank is in the trash
/// there by now. Nobody is asked any more, and the answer is still not in the
/// vault: it gets there before anything is written, so it stays if that fails.
#[cfg(unix)]
#[gpui::test]
fn an_answer_goes_into_the_vault_also_if_nothing_is_asked_any_more(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;

    let app = bench(cx);
    let folder = |mode| {
        fs::set_permissions(app.folder.path(), fs::Permissions::from_mode(mode)).expect("chmod");
    };
    let file = app.open("work.kdbx", cx);
    app.change_two(&file, &file, cx);
    let ours = app
        .state
        .update(cx, |state, _| state.document_for_test().database().clone());
    app.save(cx);
    let bank = about(file.bank);
    app.decide(&bank, Side::Local, cx);
    file.write(&file.answered(&ours, Side::Local));
    file.change(|theirs| {
        let bin = with_a_trash(theirs);
        let mut entry = theirs.entry_mut(file.bank).expect("the entry");
        entry.move_to(bin).expect("the trash");
        entry.times.location_changed = entry.times.last_modification;
    });
    let vault = app.vault(cx);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let _watch = cx.update(|cx| {
        let seen = Rc::clone(&seen);
        cx.observe(&app.state, move |state, cx| {
            let state = state.read(cx);
            let is_asking = state.differences(vault).is_some();
            let is_saving = state.saves_the_answers(vault);
            seen.borrow_mut()
                .push((is_asking, is_saving, state.save_trouble()));
        })
    });
    folder(0o500);
    app.save(cx);
    cx.run_until_parked();
    assert!(app.trouble(cx).is_some());
    assert_eq!(app.page(cx), None);
    // On the way there, the save that met the question still counts as failed.
    let on_the_way = |is_saving| (false, is_saving, Some(SaveTrouble::BothChanged));
    assert!(seen.borrow().contains(&on_the_way(true)), "{seen:?}");
    assert!(!seen.borrow().contains(&on_the_way(false)), "{seen:?}");
    assert!(
        !app.state
            .update(cx, |state, _| state.saves_the_answers(vault))
    );
    let here = app.state.update(cx, |state, _| {
        username(state.document_for_test().database(), file.bank)
    });
    assert_eq!(here.as_deref(), Some("ours"));

    folder(0o700);
    app.save(cx);
    cx.run_until_parked();
    app.is_saved(&file, cx);
    let saved = file.saved();
    assert_eq!(username(&saved, file.bank).as_deref(), Some("ours"));
    assert_eq!(username(&saved, file.mail).as_deref(), Some("theirs"));
}

/// Somebody wants to edit Mail and has decided about it and about Bank. The
/// save meets another answer about Bank, so that one is open once more. Mail
/// is decided, and its editor opens when all of it is in the file. Something
/// else that is changed here meanwhile does not take that away.
#[gpui::test]
fn a_wish_stays_when_its_entry_is_decided(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    let vault = app.vault(cx);
    let mut other = file.saved();
    app.change_two(&file, &file, cx);
    rename_user(&mut other, file.bank, "ours", app.time_of(file.bank, cx));
    app.save(cx);
    let [bank, mail] = [file.bank, file.mail].map(about);
    let entry = EntryInVault {
        vault,
        id: file.mail.to_string().into(),
    };
    let waits = app
        .state
        .update(cx, |state, cx| state.decide_first(&entry, Then::Edit, cx));
    assert!(waits);
    app.decide(&mail, Side::Local, cx);
    assert_eq!(app.decide(&bank, Side::Local, cx), Answered::Saves);
    file.write(&file.answered(&other, Side::Local));
    // Both answers are from the same second, whatever the clock says by now.
    // The later one would count without a question.
    let at = app.time_of(file.bank, cx);
    file.change(|theirs| {
        let mut bank = theirs.entry_mut(file.bank).expect("the entry");
        bank.times.last_modification = Some(at);
    });
    cx.run_until_parked();

    assert_eq!(app.page(cx).expect("the question again").answers, [None]);
    assert_eq!(app.again(&bank, cx), THERE);
    app.change_here(file.papers, "changed meanwhile", cx);
    app.decide(&bank, Side::Local, cx);
    cx.run_until_parked();
    app.is_saved(&file, cx);
    let ready = app.state.update(cx, |state, _| state.take_ready(vault));
    assert_eq!(ready, Some((mail, Then::Edit)));
}

/// An automatic merge has settled it, and is still on its way into the file.
/// The page goes at once: whatever somebody presses there does nothing.
#[gpui::test]
fn the_end_of_a_question_is_told_at_once(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    let at = app.change_the_same_thing(&file, cx);
    app.save(cx);
    let vault = app.vault(cx);
    file.change(|theirs| {
        rename_user(theirs, file.bank, "ours", at);
        let next = at + Duration::seconds(1);
        rename_user(theirs, file.bank, "from there", next);
    });
    let seen = Rc::new(RefCell::new(Vec::new()));
    let _watch = cx.update(|cx| {
        let seen = Rc::clone(&seen);
        cx.observe(&app.state, move |state, cx| {
            let state = state.read(cx);
            let is_asking = state.differences(vault).is_some();
            let is_saving = state.save_status() == &SaveStatus::Saving;
            seen.borrow_mut().push((is_asking, is_saving));
        })
    });
    app.save(cx);
    app.is_saved(&file, cx);
    assert!(seen.borrow().contains(&(false, true)), "{seen:?}");
}

/// The other program takes its change back, or it has gone on from ours. There
/// is nothing to decide any more, and the next save is an ordinary one. Whoever
/// wanted to edit the entry has decided nothing, so no editor opens by itself.
#[gpui::test]
fn a_question_can_go_by_itself(cx: &mut TestAppContext) {
    let app = bench(cx);
    for has_gone_on in [false, true] {
        let file = app.open(&format!("{has_gone_on}.kdbx"), cx);
        let before = file.read();
        let at = app.change_the_same_thing(&file, cx);
        app.save(cx);
        let vault = app.vault(cx);
        let entry = EntryInVault {
            vault,
            id: file.bank.to_string().into(),
        };
        let waits = app
            .state
            .update(cx, |state, cx| state.decide_first(&entry, Then::Edit, cx));
        assert!(waits);
        file.write(&before);
        let expected = if has_gone_on {
            file.change(|theirs| {
                rename_user(theirs, file.bank, "ours", at);
                let next = at + Duration::seconds(1);
                rename_user(theirs, file.bank, "from there", next);
            });
            "from there"
        } else {
            "ours"
        };
        app.save(cx);
        app.is_saved(&file, cx);
        assert_eq!(
            username(&file.saved(), file.bank).as_deref(),
            Some(expected)
        );
        assert_eq!(app.page(cx), None);
        app.state.update(cx, |state, cx| {
            assert_eq!(state.take_ready(vault), None);
            assert!(!state.decide_first(&entry, Then::Edit, cx));
        });
        assert_eq!(app.settled(cx), [], "nobody has decided it");
    }
}

/// The same with the copy in the cloud. Either it is the one of the last sync
/// again, or it has something else that comes in without a question. That is
/// settled then, also if this Mac cannot save it yet.
#[cfg(target_os = "macos")]
#[gpui::test]
fn a_question_about_the_cloud_can_go_by_itself(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "a_question_about_the_cloud_can_go_by_itself",
    ) {
        return;
    }
    for has_something_new in [false, true] {
        let app = bench(cx);
        let drive = tempfile::tempdir().expect("a folder for the cloud");
        let file = app.open("work.kdbx", cx);
        let cloud = app.connect(&file, drive.path(), cx);
        let before = cloud.read();
        app.change_two(&file, &cloud, cx);
        app.save(cx);
        assert_eq!(app.page(cx).expect("questions").open, 2);
        cloud.write(&before);
        if has_something_new {
            cloud.change(|theirs| {
                add_entry(theirs, "New elsewhere");
            });
            let away = file.path.with_extension("away");
            fs::rename(&file.path, &away).expect("the file moves");
            app.state.update(cx, |state, cx| state.auto_sync_all(cx));
            cx.run_until_parked();
            assert_eq!(app.page(cx), None);
            fs::rename(&away, &file.path).expect("the file comes back");
        }
        app.edit(file.papers, "since then", cx);
        app.is_saved(&file, cx);
        assert_eq!(app.page(cx), None);
        assert_eq!(app.settled(cx), [], "nobody has decided it");
        assert!(matches!(app.sync_status(cx), SyncStatus::Synced { .. }));
        let saved = cloud.saved();
        assert_eq!(username(&saved, file.bank).as_deref(), Some("ours"));
        assert_eq!(titles(&saved).contains("New elsewhere"), has_something_new);
        app.lock(cx);
    }
}

/// A save is on its way when the last answer comes, and has the vault as it
/// was before. It says nothing about the answer. The page stays until that is
/// in the file as well.
#[cfg(target_os = "macos")]
#[gpui::test]
fn the_page_stays_until_its_answer_is_saved(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "the_page_stays_until_its_answer_is_saved") {
        return;
    }
    let app = bench(cx);
    let mut met = 0;
    for step in 0..STEPS {
        let drive = tempfile::tempdir().expect("a folder for the cloud");
        let file = app.open(&format!("{step}.kdbx"), cx);
        let cloud = app.connect(&file, drive.path(), cx);
        let here = app.change_here(file.bank, "ours", cx);
        cloud.change(|theirs| rename_user(theirs, file.bank, "theirs", here));
        app.save(cx);
        assert_eq!(app.page(cx).expect("a question").open, 1);
        app.start_edit(file.mail, "since then", cx);
        for _ in 0..step {
            cx.executor().tick();
        }
        met += app
            .state
            .read_with(cx, |state, _| state.saves_in_flight.len());
        assert_eq!(
            app.decide(&about(file.bank), Side::Remote, cx),
            Answered::Saves
        );
        while cx.executor().tick() {
            if app.page(cx).is_none() {
                let user = username(&file.saved(), file.bank);
                assert_eq!(user.as_deref(), Some("theirs"), "step {step}");
            }
        }
        assert_eq!(app.page(cx), None, "step {step}");
        app.is_saved(&file, cx);
        assert_eq!(app.settled(cx), [about(file.bank)]);
        assert_eq!(
            username(&cloud.saved(), file.mail).as_deref(),
            Some("since then")
        );
    }
    assert!(met > 0, "no save was on its way");
}

/// Changed here and deleted for good there. Somebody is asked, and what they
/// delete goes into the Trash.
#[gpui::test]
fn a_deletion_elsewhere_is_a_question(cx: &mut TestAppContext) {
    for side in [Side::Local, Side::Remote] {
        let app = bench(cx);
        let file = app.open("work.kdbx", cx);
        app.change_here(file.mail, "ours", cx);
        file.change(|theirs| {
            theirs.entry_mut(file.mail).expect("the entry").remove();
            let at = Some(an_hour_ago());
            theirs.deleted_objects.insert(file.mail.uuid(), at);
        });
        app.save(cx);
        let page = app.page(cx).expect("a question");
        assert_eq!(page.open, 1);
        assert_eq!(app.decide(&about(file.mail), side, cx), Answered::Saves);
        cx.run_until_parked();
        app.is_saved(&file, cx);
        let saved = file.saved();
        assert_eq!(username(&saved, file.mail).as_deref(), Some("ours"));
        let is_in_trash = saved.meta.recyclebin_uuid.is_some_and(|bin| {
            let mail = saved.entry(file.mail).expect("the entry");
            mail.parent().id().uuid() == bin
        });
        assert_eq!(is_in_trash, side == Side::Remote);
        app.lock(cx);
    }
}

/// Another vault lies in the place of the file, and both have got a name in
/// the same second. The two can never be put together, so nobody has to say
/// first which name it is.
#[gpui::test]
fn nobody_is_asked_for_a_merge_that_cannot_be_made(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    let at = app.change_here(file.bank, "ours", cx);
    let mut other = Database::new();
    other.meta.database_name = Some("another".into());
    other.meta.database_name_changed = Some(at);
    app.state.update(cx, |state, _| {
        let document = state.document_for_test();
        let mut ours = document.database().clone();
        ours.meta.database_name = Some("ours".into());
        ours.meta.database_name_changed = Some(at);
        let ours = DecodedDatabase::new(ours, document.known_icons());
        document.replace_database(ours);
    });
    let there = file.write(&bytes_of(&other, PASSWORD));
    app.save(cx);
    assert_eq!(app.page(cx), None);
    assert_eq!(app.trouble(cx), Some(SaveTrouble::ChangedElsewhere));
    app.state.read_with(cx, |state, _| {
        let why = state.save_advice().expect("it is not saved");
        assert!(
            why.a_discard_takes_the_entry(),
            "nor does an entry fit there"
        );
    });
    assert!(file.read() == there);
}

/// Questions and answers go with the lock, and nothing of them is in the file.
/// The changes stay behind it, as always, and so do the questions about them.
#[gpui::test]
fn a_lock_forgets_the_answers(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "a_lock_forgets_the_answers") {
        return;
    }
    for is_asked_before in [true, false] {
        let app = bench(cx);
        let file = app.open("work.kdbx", cx);
        app.change_two(&file, &file, cx);
        let vault = app.vault(cx);
        if is_asked_before {
            app.save(cx);
            app.decide(&about(file.bank), Side::Remote, cx);
        } else {
            // The save meets the other version behind the lock.
            app.state.update(cx, |state, cx| state.save_async(cx));
        }
        let theirs = file.read();
        app.lock(cx);
        assert_eq!(app.questions_of(vault, cx), None);
        assert_eq!(app.trouble(cx), Some(SaveTrouble::BothChanged));
        assert!(file.read() == theirs);

        app.state
            .update(cx, |state, cx| state.unlock_unsaved_vault(cx));
        assert!(app.unlock(PASSWORD, cx));
        let page = app.page(cx).expect("they are asked again");
        assert_eq!(page.answers, [None, None]);
        app.decide(&about(file.bank), Side::Local, cx);
        app.decide(&about(file.mail), Side::Local, cx);
        cx.run_until_parked();
        app.is_saved(&file, cx);
        app.lock(cx);
    }
}

/// The question is about one vault. Another one in front of it changes
/// nothing, and it is answered from there as well.
#[gpui::test]
fn a_vault_behind_another_one_keeps_its_questions(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    app.change_the_same_thing(&file, cx);
    app.save(cx);
    let vault = app.vault(cx);
    let stamp = app.stamp(cx);
    app.state.update(cx, |state, _| state.park_active());
    let other = app.open("private.kdbx", cx);
    app.edit(other.bank, "private", cx);
    assert_eq!(app.page(cx), None);
    assert_eq!(app.questions_of(vault, cx).expect("the question").open, 1);

    let answered = app.state.update(cx, |state, cx| {
        state.answer_difference(vault, &about(file.bank), Side::Remote, stamp, cx)
    });
    assert_eq!(answered, Answered::Saves);
    cx.run_until_parked();
    assert_eq!(app.questions_of(vault, cx), None);
    assert_eq!(
        username(&file.saved(), file.bank).as_deref(),
        Some("theirs")
    );
    assert_eq!(
        username(&other.saved(), other.bank).as_deref(),
        Some("private")
    );
}

/// A new master password does not wait for an answer. That change has failed,
/// the vault keeps the old one, and the question stays.
#[gpui::test]
fn a_new_password_does_not_wait_with_the_question(cx: &mut TestAppContext) {
    let app = bench(cx);
    for is_asked_before in [false, true] {
        let file = app.open(&format!("{is_asked_before}.kdbx"), cx);
        app.change_the_same_thing(&file, cx);
        if is_asked_before {
            app.save(cx);
        }
        let new = zeroize::Zeroizing::new("new".to_string());
        let judge = |_: &str, _: &[&str]| Ok::<_, ()>(());
        let begins = app.state.update(cx, |state, cx| {
            state.change_master_password(&file.path, PASSWORD, new, &[], judge, cx)
        });
        begins.expect("it begins");
        cx.run_until_parked();
        app.state.read_with(cx, |state, _| {
            assert!(state.key_changes.is_empty());
            let change = state.password_change(&file.path);
            let trouble = SaveTrouble::BothChanged;
            assert_eq!(change, Some(PasswordChange::Failed(trouble)));
        });
        assert_eq!(app.page(cx).expect("a question").open, 1);
        app.decide(&about(file.bank), Side::Local, cx);
        cx.run_until_parked();
        app.is_saved(&file, cx);
        assert_eq!(username(&file.saved(), file.bank).as_deref(), Some("ours"));
    }
}

/// What the cloud has differs. The vault is saved as always, only the sync
/// waits, and nobody fetches the same copy again. A newer one is looked at.
/// The answer goes to the cloud.
#[cfg(target_os = "macos")]
#[gpui::test]
fn a_question_about_the_cloud_waits_and_its_answer_syncs(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "a_question_about_the_cloud_waits_and_its_answer_syncs",
    ) {
        return;
    }
    let app = bench(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    let file = app.open("work.kdbx", cx);
    let cloud = app.connect(&file, drive.path(), cx);
    app.change_two(&file, &cloud, cx);
    app.save(cx);
    let [bank, mail] = [file.bank, file.mail].map(about);
    let page = app.page(cx).expect("questions");
    assert_eq!(page.open, 2);
    assert_eq!(page.other, Other::Cloud(CloudPlace::ICloudDrive));
    assert!(matches!(app.sync_status(cx), SyncStatus::Waiting));
    app.is_saved(&file, cx);
    assert_eq!(
        app.decide(&bank, Side::Remote, cx),
        Answered::Marked { open: 1 }
    );

    let stamp = app.stamp(cx);
    let tick = |cx: &mut TestAppContext| {
        app.state.update(cx, |state, cx| state.auto_sync_all(cx));
        cx.run_until_parked();
    };
    tick(cx);
    assert_eq!(app.stamp(cx), stamp);
    assert!(matches!(app.sync_status(cx), SyncStatus::Waiting));

    // An edit is saved, and its sync meets the same questions.
    app.edit(file.papers, "since then", cx);
    app.is_saved(&file, cx);
    assert_eq!(app.stamp(cx), stamp, "the same questions");
    assert!(matches!(app.sync_status(cx), SyncStatus::Waiting));

    // The cloud would refuse that edit until somebody has answered, so the
    // timer does not send it.
    app.state.update(cx, |state, cx| {
        state.auto_sync_all(cx);
        assert!(state.syncs_in_flight.is_empty());
    });
    cx.run_until_parked();

    cloud.change(|theirs| {
        let at = theirs.entry(file.bank).expect("it").times.last_modification;
        rename_user(theirs, file.bank, "theirs again", at.expect("a time"));
    });
    tick(cx);
    assert_eq!(app.again(&bank, cx), THERE);
    assert_eq!(app.page(cx).expect("questions").open, 2);

    app.decide(&bank, Side::Remote, cx);
    assert_eq!(app.decide(&mail, Side::Local, cx), Answered::Saves);
    cx.run_until_parked();
    app.is_saved(&file, cx);
    assert!(matches!(app.sync_status(cx), SyncStatus::Synced { .. }));
    assert_eq!(app.page(cx), None);
    assert_eq!(app.settled(cx).len(), 2);
    for copy in [&file, &cloud] {
        let saved = copy.saved();
        let users = [file.bank, file.mail, file.papers].map(|entry| username(&saved, entry));
        let users = users.map(Option::unwrap);
        assert_eq!(users, ["theirs again", "ours", "since then"]);
    }
}

/// Both copies have another version. The file is asked about first, also if
/// the cloud was asked about before. The save after the answer brings that
/// question again.
#[cfg(target_os = "macos")]
#[gpui::test]
fn the_file_is_asked_about_before_the_cloud(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "the_file_is_asked_about_before_the_cloud") {
        return;
    }
    let app = bench(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    let file = app.open("work.kdbx", cx);
    let cloud = app.connect(&file, drive.path(), cx);
    let here = app.change_here(file.mail, "ours", cx);
    cloud.change(|theirs| rename_user(theirs, file.mail, "another Mac", here));
    app.save(cx);
    let other = |cx: &mut TestAppContext| app.page(cx).map(|page| page.other);
    let in_the_cloud = Some(Other::Cloud(CloudPlace::ICloudDrive));
    assert_eq!(other(cx), in_the_cloud);

    app.change_the_same_thing(&file, cx);
    app.save(cx);
    assert_eq!(other(cx), Some(Other::File));
    app.state.update(cx, |state, cx| {
        state.auto_sync_all(cx);
        assert!(state.auto_sync_in_flight.is_empty(), "it can wait");
    });
    cx.run_until_parked();
    app.state.update(cx, |state, cx| state.sync_now(cx));
    cx.run_until_parked();
    assert!(matches!(app.sync_status(cx), SyncStatus::Waiting));
    app.state.update(cx, |state, cx| {
        let session = state.sync_session_for(&file.path).expect("it is synced");
        let etag = "of the other Mac".to_string();
        state.handle_remote_conflict_for(&file.path, session, cloud.read(), etag, cx);
    });
    cx.run_until_parked();
    assert_eq!(other(cx), Some(Other::File), "the cloud waits");

    app.decide(&about(file.bank), Side::Local, cx);
    cx.run_until_parked();
    app.is_saved(&file, cx);
    assert_eq!(app.settled(cx), [about(file.bank)]);
    assert_eq!(other(cx), in_the_cloud);
    app.decide(&about(file.mail), Side::Remote, cx);
    cx.run_until_parked();
    assert!(matches!(app.sync_status(cx), SyncStatus::Synced { .. }));
    for copy in [&file, &cloud] {
        let saved = copy.saved();
        let users = [file.bank, file.mail].map(|entry| username(&saved, entry));
        assert_eq!(users.map(Option::unwrap), ["ours", "another Mac"]);
    }
}

/// The timer sends nothing before that either, and the question stays, whether
/// the file is still there or not.
#[gpui::test]
fn the_timer_waits_for_an_answer_about_the_file(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "the_timer_waits_for_an_answer_about_the_file",
    ) {
        return;
    }
    let app = bench(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    let file = app.open("work.kdbx", cx);
    let cloud = app.connect(&file, drive.path(), cx);
    let there = fs::read(&cloud.path).expect("the copy");
    app.change_the_same_thing(&file, cx);
    app.save(cx);
    let away = file.path.with_extension("away");
    for is_there in [true, false] {
        if !is_there {
            fs::rename(&file.path, &away).expect("the file moves");
        }
        app.state.update(cx, |state, cx| state.auto_sync_all(cx));
        cx.run_until_parked();
        assert_eq!(app.page(cx).expect("the question").open, 1);
        assert!(fs::read(&cloud.path).expect("the copy") == there);
    }
    fs::rename(&away, &file.path).expect("the file comes back");
    app.decide(&about(file.bank), Side::Local, cx);
    cx.run_until_parked();
    app.is_saved(&file, cx);
    assert!(fs::read(&cloud.path).expect("the copy") != there);
    assert!(matches!(app.sync_status(cx), SyncStatus::Synced { .. }));
}

/// The cloud has moved as well, and nobody asks it for anything before that. It
/// would be fetched and decrypted, and wait all the same. While the file is
/// away, or is again what was sent last, only the question itself says so.
#[gpui::test]
fn the_cloud_is_asked_for_nothing_before_the_file_is_decided(cx: &mut TestAppContext) {
    use crate::sync::config::{SyncConfig, local_revision};
    use crate::sync::test_cloud::TestCloud;

    if !run_in_own_home(
        module_path!(),
        "the_cloud_is_asked_for_nothing_before_the_file_is_decided",
    ) {
        return;
    }
    for look in ["as they left it", "away", "as it was sent"] {
        let app = bench(cx);
        let file = app.open("work.kdbx", cx);
        let sent = file.read();
        let cloud = TestCloud::with(sent.clone());
        let mut config = SyncConfig::new_icloud(
            file.path.clone(),
            "/nowhere/personal.kdbx".into(),
            "not a bookmark".into(),
            local_revision(&sent),
        );
        config.uploaded_local_revision = Some(local_revision(&sent));
        app.state.update(cx, |state, _| {
            state.sync = Some(SyncBinding {
                config,
                access_token: AccessToken::provider_placeholder(),
            });
            state.sync_status = SyncStatus::Idle;
        });
        let mut there = file.saved();
        rename_user(&mut there, file.mail, "another Mac", Times::now());
        app.change_the_same_thing(&file, cx);
        app.save(cx);
        assert_eq!(app.page(cx).expect("the question").other, Other::File);
        cloud.put(bytes_of(&there, PASSWORD));

        let theirs = file.read();
        match look {
            "away" => fs::remove_file(&file.path).expect("the file goes"),
            "as it was sent" => fs::write(&file.path, &sent).expect("the file"),
            _ => {}
        }
        let tick = |cx: &mut TestAppContext| {
            app.state.update(cx, |state, cx| state.auto_sync_all(cx));
            cx.run_until_parked();
        };
        let before = cloud.asked();
        for _ in 0..3 {
            tick(cx);
        }
        assert_eq!(cloud.asked(), before, "{look}");
        assert_eq!(app.page(cx).expect("the question").open, 1, "{look}");

        fs::write(&file.path, &theirs).expect("the file");
        app.decide(&about(file.bank), Side::Local, cx);
        cx.run_until_parked();
        app.is_saved(&file, cx);
        let users = |copy: &Database| [file.bank, file.mail].map(|entry| username(copy, entry));
        let both = ["ours", "another Mac"].map(|user| Some(user.to_string()));
        assert_eq!(users(&file.saved()), both, "{look}");
        let sent = Database::parse(&cloud.copy(), key(PASSWORD)).expect("the copy");
        assert_eq!(users(&sent), both, "{look}");
        let before = cloud.asked();
        tick(cx);
        assert!(cloud.asked() > before, "the timer asks again");
        app.lock(cx);
    }
}

/// Without the connection nobody has a question about the cloud any more, and
/// the vault is what it was.
#[cfg(target_os = "macos")]
#[gpui::test]
fn a_disconnected_vault_has_nothing_to_decide(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "a_disconnected_vault_has_nothing_to_decide") {
        return;
    }
    let app = bench(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    let file = app.open("work.kdbx", cx);
    let cloud = app.connect(&file, drive.path(), cx);
    app.change_two(&file, &cloud, cx);
    app.save(cx);
    app.decide(&about(file.bank), Side::Remote, cx);
    app.state
        .update(cx, |state, _| state.forget_sync_relationship(&file.path));
    assert_eq!(app.page(cx), None);
    app.is_saved(&file, cx);
    assert_eq!(username(&file.saved(), file.bank).as_deref(), Some("ours"));

    // One about the file is none about the cloud.
    let at = app.change_here(file.bank, "ours again", cx);
    file.change(|theirs| rename_user(theirs, file.bank, "theirs", at));
    app.save(cx);
    app.state
        .update(cx, |state, _| state.forget_sync_relationship(&file.path));
    assert_eq!(app.page(cx).expect("the question").other, Other::File);
}

/// The vault has the answers, its file not yet, and somebody disconnects it.
/// What the vault has stays, and the copy from the cloud goes.
#[cfg(target_os = "macos")]
#[gpui::test]
fn a_disconnected_vault_keeps_its_answers(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "a_disconnected_vault_keeps_its_answers") {
        return;
    }
    let app = bench(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    let file = app.open("work.kdbx", cx);
    let cloud = app.connect(&file, drive.path(), cx);
    app.change_two(&file, &cloud, cx);
    app.save(cx);
    let away = file.path.with_extension("away");
    fs::rename(&file.path, &away).expect("the file moves");
    for entry in [file.bank, file.mail] {
        app.decide(&about(entry), Side::Remote, cx);
    }
    cx.run_until_parked();
    assert!(app.page(cx).is_some(), "it is not in the file");
    app.state
        .update(cx, |state, _| state.forget_sync_relationship(&file.path));
    assert_eq!(app.page(cx), None);

    fs::rename(&away, &file.path).expect("the file comes back");
    app.save(cx);
    app.is_saved(&file, cx);
    let saved = file.saved();
    for entry in [file.bank, file.mail] {
        assert_eq!(username(&saved, entry).as_deref(), Some("theirs"));
    }
}

/// The save has met another version of the entry somebody has just edited.
/// They give the edit up, so nothing is left to decide, and the vault gets
/// what the file has.
#[gpui::test]
fn a_given_up_edit_takes_its_question_along(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    let bank = file.bank.to_string();
    let mut editor = app
        .state
        .update(cx, |state, _| state.open_editor(&bank).expect("the entry"));
    editor.set_text(EntryField::Username, "ours");
    app.state.update(cx, |state, cx| {
        let saved = state.save_editor(&mut editor, None, cx);
        saved.expect("no field is wrong");
        let document = state.document_for_test();
        let entry = document.database().entry(file.bank).expect("the entry");
        let at = entry.times.last_modification.expect("a time");
        file.change(|theirs| rename_user(theirs, file.bank, "theirs", at));
    });
    cx.run_until_parked();
    assert_eq!(app.page(cx).expect("a question").open, 1);

    let discarded = app
        .state
        .update(cx, |state, cx| state.discard_editor(&mut editor, cx));
    assert!(matches!(discarded, Ok(EditorDiscard::Done)));
    cx.run_until_parked();
    assert_eq!(app.page(cx), None);
    app.is_saved(&file, cx);
    let saved = file.saved();
    assert_eq!(username(&saved, file.bank).as_deref(), Some("theirs"));
}

/// The answer is in the vault, and somebody gives up the edit it was about:
/// at once, or after the save has failed. The answer counts, and once the file
/// has it nothing is left to decide.
#[cfg(unix)]
#[gpui::test]
fn an_edit_given_up_after_the_answer(cx: &mut TestAppContext) {
    let app = bench(cx);
    for side in [Side::Local, Side::Remote] {
        for has_failed in [false, true] {
            let what = format!("{side:?}, failed: {has_failed}");
            let file = app.open(&format!("{side:?} {has_failed}.kdbx"), cx);
            let bank = file.bank.to_string();
            let mut editor = app
                .state
                .update(cx, |state, _| state.open_editor(&bank).expect("the entry"));
            editor.set_text(EntryField::Username, "ours");
            app.state.update(cx, |state, cx| {
                let saved = state.save_editor(&mut editor, None, cx);
                saved.expect("no field is wrong");
                let document = state.document_for_test();
                let entry = document.database().entry(file.bank).expect("the entry");
                let at = entry.times.last_modification.expect("a time");
                file.change(|theirs| rename_user(theirs, file.bank, "theirs", at));
            });
            cx.run_until_parked();
            let away = file.path.with_extension("away");
            if has_failed {
                fs::rename(&file.path, &away).expect("the file moves");
            }
            let answered = app.decide(&about(file.bank), side, cx);
            assert_eq!(answered, Answered::Saves, "{what}");
            if has_failed {
                cx.run_until_parked();
                assert_eq!(app.trouble(cx), Some(SaveTrouble::Missing), "{what}");
            }
            let given_up = app
                .state
                .update(cx, |state, cx| state.discard_editor(&mut editor, cx));
            // Of an edit that has lost nothing is on its way.
            let expected = match (side, has_failed) {
                (Side::Local, false) => EditorDiscard::StillSaving,
                _ => EditorDiscard::Done,
            };
            assert!(matches!(given_up, Ok(it) if it == expected), "{what}");
            cx.run_until_parked();
            if has_failed {
                fs::rename(&away, &file.path).expect("the file comes back");
                app.save(cx);
            }
            assert_eq!(app.page(cx), None, "{what}");
            app.is_saved(&file, cx);
            let is = match (side, has_failed) {
                (Side::Local, false) => "ours",
                _ => "theirs",
            };
            let saved = file.saved();
            assert_eq!(username(&saved, file.bank).as_deref(), Some(is), "{what}");
        }
    }
}

/// The same with the cloud, where the answers are in the vault twice: once as
/// they were given, and once with what the save has decoded. Another edit is
/// given up after the save has failed.
#[cfg(target_os = "macos")]
#[gpui::test]
fn an_edit_given_up_after_the_answer_about_the_cloud(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "an_edit_given_up_after_the_answer_about_the_cloud",
    ) {
        return;
    }
    for is_before in [true, false] {
        let app = bench(cx);
        let drive = tempfile::tempdir().expect("a folder for the cloud");
        let file = app.open("work.kdbx", cx);
        let cloud = app.connect(&file, drive.path(), cx);
        let here = app.change_here(file.bank, "ours", cx);
        cloud.change(|theirs| rename_user(theirs, file.bank, "theirs", here));
        app.save(cx);
        assert_eq!(app.page(cx).expect("a question").open, 1);

        let away = file.path.with_extension("away");
        fs::rename(&file.path, &away).expect("the file moves");
        if !is_before {
            app.decide(&about(file.bank), Side::Remote, cx);
            cx.run_until_parked();
        }
        let mail = file.mail.to_string();
        let mut editor = app
            .state
            .update(cx, |state, _| state.open_editor(&mail).expect("the entry"));
        editor.set_text(EntryField::Username, "typed");
        app.state.update(cx, |state, cx| {
            let saved = state.save_editor(&mut editor, None, cx);
            saved.expect("no field is wrong");
        });
        cx.run_until_parked();
        if is_before {
            app.decide(&about(file.bank), Side::Remote, cx);
            cx.run_until_parked();
        }
        assert_eq!(app.trouble(cx), Some(SaveTrouble::Missing));
        let given_up = app
            .state
            .update(cx, |state, cx| state.discard_editor(&mut editor, cx));
        assert!(matches!(given_up, Ok(EditorDiscard::Done)));
        fs::rename(&away, &file.path).expect("the file comes back");
        app.save(cx);
        assert_eq!(app.page(cx), None, "{is_before}");
        app.is_saved(&file, cx);
        assert!(matches!(app.sync_status(cx), SyncStatus::Synced { .. }));
        for copy in [&file, &cloud] {
            let saved = copy.saved();
            let users = [file.bank, file.mail].map(|entry| username(&saved, entry));
            assert_eq!(users.map(Option::unwrap), ["theirs", "before"]);
        }
        app.lock(cx);
    }
}

/// The page comes up after more was changed. It shows what is there now, and
/// a look at the same thing twice changes nothing.
#[gpui::test]
fn the_page_shows_what_is_there_now(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    app.change_the_same_thing(&file, cx);
    app.save(cx);
    let vault = app.vault(cx);
    let look = |cx: &mut TestAppContext| {
        app.state
            .update(cx, |state, cx| state.look_at_differences(vault, cx));
        app.stamp(cx)
    };
    let stamp = app.stamp(cx);
    assert_eq!(look(cx), stamp);
    app.change_here(file.papers, "nobody asks", cx);
    assert_eq!(look(cx), stamp, "another entry");
    app.change_here(file.bank, "ours again", cx);
    let new = look(cx);
    assert_ne!(new, stamp);
    assert_eq!(look(cx), new);
}

/// Both copies hold the same other version. What was answered about one of
/// them says nothing about the other one, and nobody has seen that one before.
#[cfg(target_os = "macos")]
#[gpui::test]
fn an_answer_is_about_one_copy(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "an_answer_is_about_one_copy") {
        return;
    }
    let app = bench(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    let file = app.open("work.kdbx", cx);
    let cloud = app.connect(&file, drive.path(), cx);
    let before = file.read();
    app.change_two(&file, &cloud, cx);
    app.save(cx);
    let bank = about(file.bank);
    let answered = app.decide(&bank, Side::Remote, cx);
    assert_eq!(answered, Answered::Marked { open: 1 });

    let there = cloud.saved();
    let there = there.entry(file.bank).expect("the entry").times.clone();
    let at = there.last_modification.expect("a time");
    file.write(&before);
    let written = file.change(|theirs| rename_user(theirs, file.bank, "theirs", at));
    app.save(cx);
    let page = app.page(cx).expect("a question");
    assert_eq!((page.other, page.answers), (Other::File, vec![None]));
    assert_eq!(app.again(&bank, cx), NOBODY);
    assert!(file.read() == written, "nobody has decided that yet");
}

/// The answer is in the vault, and the file has another version by the time it
/// is saved. Only there something has changed: that the vault has what was
/// taken is no change here.
#[cfg(unix)]
#[gpui::test]
fn an_answer_is_no_change_of_the_vault(cx: &mut TestAppContext) {
    for side in [Side::Local, Side::Remote] {
        let app = bench(cx);
        let file = app.open("work.kdbx", cx);
        app.change_three_things(&file, cx);
        app.save(cx);
        let away = file.path.with_extension("away");
        fs::rename(&file.path, &away).expect("the file moves");
        let folder = Thing::Folder(file.old_folder.uuid());
        let name = Thing::Setting(Setting::Name);
        for thing in [&folder, &name, &about(file.bank)] {
            app.decide(thing, side, cx);
        }
        cx.run_until_parked();
        assert_eq!(app.trouble(cx), Some(SaveTrouble::Missing));

        fs::rename(&away, &file.path).expect("the file comes back");
        let at = app.state.update(cx, |state, _| {
            let vault = state.document_for_test().database();
            let folder = vault.group(file.old_folder).expect("the folder");
            folder.times.last_modification
        });
        file.change(|theirs| {
            let mut folder = theirs.group_mut(file.old_folder).expect("the folder");
            folder.name = "theirs again".to_string();
            folder.times.last_modification = at;
        });
        app.save(cx);
        let page = app.page(cx).expect("the folder is asked about again");
        assert_eq!(page.open, 1, "{side:?}");
        assert_eq!(app.again(&folder, cx), THERE, "{side:?}");
        app.lock(cx);
    }
}

/// Somebody wants to edit an entry that is in question in the cloud, and then
/// the file has a question about something else. The editor must not open while
/// they look at that one, and not after it either: the first question is back.
#[cfg(target_os = "macos")]
#[gpui::test]
fn a_wish_goes_when_another_copy_has_a_question(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "a_wish_goes_when_another_copy_has_a_question",
    ) {
        return;
    }
    let app = bench(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    let file = app.open("work.kdbx", cx);
    let cloud = app.connect(&file, drive.path(), cx);
    let vault = app.vault(cx);
    let here = app.change_here(file.mail, "ours", cx);
    cloud.change(|theirs| rename_user(theirs, file.mail, "another Mac", here));
    app.save(cx);
    let mail = EntryInVault {
        vault,
        id: file.mail.to_string().into(),
    };
    let waits = app
        .state
        .update(cx, |state, cx| state.decide_first(&mail, Then::Edit, cx));
    assert!(waits);
    let ready = |cx: &mut TestAppContext| app.state.update(cx, |state, _| state.take_ready(vault));

    app.change_the_same_thing(&file, cx);
    app.save(cx);
    assert_eq!(app.page(cx).expect("a question").other, Other::File);
    assert_eq!(ready(cx), None, "the file asks about another entry");
    app.decide(&about(file.bank), Side::Local, cx);
    cx.run_until_parked();
    let page = app.page(cx).expect("the first question again");
    assert_eq!(page.other, Other::Cloud(CloudPlace::ICloudDrive));
    assert_eq!(ready(cx), None);
    app.state.read_with(cx, |state, _| {
        let asked = state.differences(vault).expect("a question");
        assert_eq!(asked.then(), None);
    });
}

/// What can lie in the place of the copy somebody is asked about.
#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug)]
enum Instead {
    /// Nothing can be merged with it. There would be something to ask about.
    AnotherVault,
    /// The same, and nothing would be in question.
    AnotherVaultWithoutAQuestion,
    AnotherPassword,
    Damaged,
}

#[cfg(target_os = "macos")]
impl Instead {
    fn bytes(self, before: &Database, at: NaiveDateTime) -> Vec<u8> {
        let mut other = Database::new();
        other.meta.database_name = Some("another".into());
        match self {
            Self::AnotherVault => other.meta.database_name_changed = Some(at),
            Self::AnotherVaultWithoutAQuestion => {
                other.meta.database_name_changed = Some(long_ago());
            }
            Self::AnotherPassword => return bytes_of(before, "another password"),
            Self::Damaged => {
                let mut bytes = bytes_of(before, PASSWORD);
                bytes.truncate(bytes.len() / 2);
                return bytes;
            }
        }
        bytes_of(&other, PASSWORD)
    }
}

/// While somebody decides, something else takes the place of the copy they are
/// asked about. Their answers would be about a copy that is not there any
/// more, so the questions go, and it is said why.
#[cfg(target_os = "macos")]
#[gpui::test]
fn questions_go_with_the_copy_they_were_about(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "questions_go_with_the_copy_they_were_about") {
        return;
    }
    for instead in [
        Instead::AnotherVault,
        Instead::AnotherVaultWithoutAQuestion,
        Instead::AnotherPassword,
        Instead::Damaged,
    ] {
        for is_cloud in [true, false] {
            let what = format!("cloud: {is_cloud}, {instead:?}");
            let app = bench(cx);
            let drive = tempfile::tempdir().expect("a folder for the cloud");
            let file = app.open("work.kdbx", cx);
            let other = match is_cloud {
                true => app.connect(&file, drive.path(), cx),
                false => File {
                    path: file.path.clone(),
                    ..file
                },
            };
            let at = app.state.update(cx, |state, _| {
                let document = state.document_for_test();
                let mut ours = document.database().clone();
                let at = Times::now();
                ours.meta.database_name = Some("ours".into());
                ours.meta.database_name_changed = Some(at);
                let ours = DecodedDatabase::new(ours, document.known_icons());
                document.replace_database(ours);
                at
            });
            app.change_two(&file, &other, cx);
            app.save(cx);
            assert!(app.page(cx).is_some(), "{what}");
            let mail = EntryInVault {
                vault: app.vault(cx),
                id: file.mail.to_string().into(),
            };
            app.state
                .update(cx, |state, cx| state.decide_first(&mail, Then::Edit, cx));

            let there = other.write(&instead.bytes(&other.saved(), at));
            if is_cloud {
                app.state.update(cx, |state, cx| state.auto_sync_all(cx));
                cx.run_until_parked();
                let status = app.sync_status(cx);
                let says_why = match instead {
                    Instead::AnotherPassword => matches!(status, SyncStatus::Question { .. }),
                    _ => matches!(status, SyncStatus::Failed(_)),
                };
                assert!(says_why, "{what}: {status:?}");
            } else {
                app.save(cx);
                let trouble = app.trouble(cx).expect("the save says why");
                assert_ne!(trouble, SaveTrouble::BothChanged, "{what}");
            }
            assert_eq!(app.page(cx), None, "{what}");
            let ready = app
                .state
                .update(cx, |state, _| state.take_ready(mail.vault));
            assert_eq!(ready, None, "{what}");
            assert!(other.read() == there, "{what}");
            app.lock(cx);
        }
    }
}
