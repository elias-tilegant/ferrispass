//! What a save and a sync have to ask, where the main window has a page for
//! it: nothing opens, the questions wait with their answers, and the last
//! answer saves.

use super::*;
use crate::app::differences::{Answered, Other, Phase, Then};
use crate::app::{EntryInVault, OpenVaultId, PasswordChange};
use crate::keepass::merge::question::{Both, Thing};
use crate::sync::config::SyncProvider;

fn about(entry: EntryId) -> Thing {
    Thing::Entry(entry.uuid())
}

const NOBODY: Both<bool> = Both {
    here: false,
    there: false,
};
const THERE: Both<bool> = Both {
    here: false,
    there: true,
};
const HERE: Both<bool> = Both {
    here: true,
    there: false,
};

/// Like the bench of the other tests, with the new main window.
fn window(cx: &mut TestAppContext) -> Bench {
    let app = bench(cx);
    app.state.update(cx, |state, _| state.ask_in_the_window());
    app
}

/// What the page would draw.
#[derive(Debug, PartialEq)]
struct Page {
    open: usize,
    answers: Vec<Option<Side>>,
    other: Other,
    phase: Phase,
}

impl Bench {
    fn vault(&self, cx: &mut TestAppContext) -> OpenVaultId {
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

    fn page(&self, cx: &mut TestAppContext) -> Option<Page> {
        let vault = self.vault(cx);
        self.questions_of(vault, cx)
    }

    fn stamp(&self, cx: &mut TestAppContext) -> u64 {
        let vault = self.vault(cx);
        self.state.read_with(cx, |state, _| {
            state.differences(vault).expect("questions").stamp()
        })
    }

    fn again(&self, thing: &Thing, cx: &mut TestAppContext) -> Both<bool> {
        let vault = self.vault(cx);
        self.state.read_with(cx, |state, _| {
            state.differences(vault).expect("questions").again(thing)
        })
    }

    /// An answer to what is on the page now.
    fn decide(&self, thing: &Thing, side: Side, cx: &mut TestAppContext) -> Answered {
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
    fn change_here(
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

    /// Two entries are changed here and in the other copy, each in the same
    /// second.
    fn change_two(&self, file: &File, other: &File, cx: &mut TestAppContext) {
        let times =
            [file.bank, file.mail].map(|entry| (entry, self.change_here(entry, "ours", cx)));
        other.change(|theirs| {
            for (entry, at) in times {
                rename_user(theirs, entry, "theirs", at);
            }
        });
    }

    fn sync_status(&self, cx: &mut TestAppContext) -> SyncStatus {
        self.state
            .read_with(cx, |state, _| state.sync_status.clone())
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
        let app = window(cx);
        let file = app.open("work.kdbx", cx);
        app.change_the_same_thing(&file, cx);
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
        app.lock(cx);
    }
}

/// Nothing is written before the last answer, an answer can be changed until
/// then, and one that was given to an older page does nothing.
#[gpui::test]
fn the_last_of_three_answers_saves_them_all(cx: &mut TestAppContext) {
    let app = window(cx);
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
    let app = window(cx);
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
    let app = window(cx);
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
    let app = window(cx);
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
        let app = window(cx);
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
    let app = window(cx);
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
    assert_eq!(app.settled(cx), []);

    fs::rename(&away, &file.path).expect("the file comes back");
    app.state
        .update(cx, |state, cx| state.retry_differences(vault, cx));
    cx.run_until_parked();
    app.is_saved(&file, cx);
    assert_eq!(app.page(cx), None);
    assert_eq!(app.settled(cx), [bank]);
    assert_eq!(
        username(&file.saved(), file.bank).as_deref(),
        Some("theirs")
    );
}

/// Whoever wants to edit an entry in question decides first, and can edit it
/// once that is in the file. Another entry has nothing to wait for.
#[gpui::test]
fn an_edit_waits_for_the_answer(cx: &mut TestAppContext) {
    let app = window(cx);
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
    assert!(!decide_first(file.mail, Then::Edit, cx), "it is decided");
    assert_eq!(ready(cx), None, "nobody knows whether the file gets it");
    cx.run_until_parked();
    assert_eq!(ready(cx), Some((bank, Then::Edit)));
    assert_eq!(ready(cx), None, "once");

    // "Later" takes the wish back.
    app.change_the_same_thing(&file, cx);
    app.save(cx);
    assert!(decide_first(file.bank, Then::Edit, cx));
    app.state.update(cx, |state, _| state.forget_then(vault));
    app.decide(&about(file.bank), Side::Local, cx);
    cx.run_until_parked();
    app.is_saved(&file, cx);
    assert_eq!(ready(cx), None);
}

/// The other program takes its change back, so there is nothing to decide any
/// more. The next save is an ordinary one.
#[gpui::test]
fn a_question_can_go_by_itself(cx: &mut TestAppContext) {
    let app = window(cx);
    let file = app.open("work.kdbx", cx);
    let before = file.read();
    app.change_the_same_thing(&file, cx);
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
    app.save(cx);
    app.is_saved(&file, cx);
    assert_eq!(app.page(cx), None);
    assert_eq!(app.settled(cx), [], "nobody has decided it");
    let ready = app.state.update(cx, |state, _| state.take_ready(vault));
    assert_eq!(ready, Some((about(file.bank), Then::Edit)));
}

/// Changed here and deleted for good there. The old screen keeps it without a
/// word. Here somebody is asked, and what they delete goes into the Trash.
#[gpui::test]
fn a_deletion_elsewhere_is_a_question(cx: &mut TestAppContext) {
    for side in [Side::Local, Side::Remote] {
        let app = window(cx);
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
    let app = window(cx);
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
        let app = window(cx);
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
    let app = window(cx);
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
    let app = window(cx);
    let file = app.open("work.kdbx", cx);
    app.change_the_same_thing(&file, cx);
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
    let app = window(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    let file = app.open("work.kdbx", cx);
    let cloud = app.connect(&file, drive.path(), cx);
    app.change_two(&file, &cloud, cx);
    app.save(cx);
    let [bank, mail] = [file.bank, file.mail].map(about);
    let page = app.page(cx).expect("questions");
    assert_eq!(page.open, 2);
    assert_eq!(page.other, Other::Cloud(SyncProvider::ICloudDrive));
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
    let app = window(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    let file = app.open("work.kdbx", cx);
    let cloud = app.connect(&file, drive.path(), cx);
    let here = app.change_here(file.mail, "ours", cx);
    cloud.change(|theirs| rename_user(theirs, file.mail, "another Mac", here));
    app.save(cx);
    let other = |cx: &mut TestAppContext| app.page(cx).map(|page| page.other);
    let in_the_cloud = Some(Other::Cloud(SyncProvider::ICloudDrive));
    assert_eq!(other(cx), in_the_cloud);

    app.change_the_same_thing(&file, cx);
    app.save(cx);
    assert_eq!(other(cx), Some(Other::File));
    app.state.update(cx, |state, cx| state.auto_sync_all(cx));
    cx.run_until_parked();
    app.state.update(cx, |state, cx| {
        let session = state.sync_session_for(&file.path).expect("it is synced");
        let etag = "of the other Mac".to_string();
        state.handle_remote_conflict_for(&file.path, session, cloud.read(), etag, true, cx);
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

/// Without the connection nobody has a question about the cloud any more, and
/// the vault is what it was.
#[cfg(target_os = "macos")]
#[gpui::test]
fn a_disconnected_vault_has_nothing_to_decide(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "a_disconnected_vault_has_nothing_to_decide") {
        return;
    }
    let app = window(cx);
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

/// The save has met another version of the entry somebody has just edited.
/// They give the edit up, so nothing is left to decide, and the vault gets
/// what the file has.
#[gpui::test]
fn a_given_up_edit_takes_its_question_along(cx: &mut TestAppContext) {
    let app = window(cx);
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

/// The page comes up after more was changed. It shows what is there now, and
/// a look at the same thing twice changes nothing.
#[gpui::test]
fn the_page_shows_what_is_there_now(cx: &mut TestAppContext) {
    let app = window(cx);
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

/// Without a page for questions the old screen has them, and only those it
/// can show. Nobody hears of a deletion elsewhere, and the entry stays.
#[gpui::test]
fn without_a_page_everything_is_as_before(cx: &mut TestAppContext) {
    let app = bench(cx);
    let file = app.open("work.kdbx", cx);
    let vault = app.vault(cx);
    app.change_here(file.mail, "ours", cx);
    file.change(|theirs| {
        theirs.entry_mut(file.mail).expect("the entry").remove();
        let at = Some(an_hour_ago());
        theirs.deleted_objects.insert(file.mail.uuid(), at);
    });
    app.save(cx);
    app.is_saved(&file, cx);
    assert_eq!(username(&file.saved(), file.mail).as_deref(), Some("ours"));

    app.change_the_same_thing(&file, cx);
    app.save(cx);
    assert!(app.asks(cx));
    app.state.update(cx, |state, cx| {
        assert_eq!(state.overlay(), &Overlay::FileConflict);
        assert!(state.differences(vault).is_none());
        let entry = EntryInVault {
            vault,
            id: file.bank.to_string().into(),
        };
        assert!(!state.decide_first(&entry, Then::Edit, cx));
    });
}
