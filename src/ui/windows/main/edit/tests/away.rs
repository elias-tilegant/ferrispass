//! What is in the editor survives a lock, whichever it is. The vault comes back
//! as if it was read from its file again.

use super::random::Dice;
use super::*;
use crate::app::VaultStatus;
use crate::app::actions::{self, DuplicateEntry, LockVault, MoveEntryToGroup, RestartToUpdate};
use crate::app::editor::{Addition, Draft, EditKind};
use crate::app::services::lock::{LockReason, lock_all};
use crate::app::services::save_file::system::panel;
use crate::app::unlock::failure::UnlockFailure;
use crate::app::unlock::held::{self, Unlocked};
use crate::app::{EditorState, with_shared_shell};
use crate::keepass::draft_key::tests::{keys_there, rolls_left};
use crate::keepass::repository::snapshot_from_database;
use crate::keepass::{EntryFile, SaveTrouble};
use crate::ui::ds::components::main_window::KindPick;
use crate::ui::ds::components::main_window::heard;
use crate::ui::vm::lock_waits::Stage;
use crate::ui::vm::main::Unsaved;
use crate::ui::vm::save;
use crate::ui::windows::main::tests::change_entry;
use crate::ui::windows::panel;
use crate::ui::windows::panel::tests::{keys as panel_keys, run_in_own_home};
use crate::{tp, tr};

const NAME: EntryField = EntryField::Title;
const PASSWORD: EntryField = EntryField::Password;

impl App {
    /// The vault as it would come from its file.
    pub(super) fn vault_on_the_disk(&self, cx: &mut TestAppContext) -> ::keepass::Database {
        self.state
            .update(cx, |state, _| state.document_for_test().database().clone())
    }

    /// Somebody unlocks the vault, and the window is ready for them.
    pub(super) fn unlock_again(&self, cx: &mut TestAppContext, database: ::keepass::Database) {
        self.unlock(cx, "Work", read(database));
        self.lock_screen_is_gone(cx);
    }

    /// The same, and `does` comes before anything else has happened.
    fn unlock_and_at_once(
        &self,
        cx: &mut TestAppContext,
        database: ::keepass::Database,
        does: impl FnOnce(&mut MainView, &mut Window, &mut Context<MainView>) + 'static,
    ) {
        self.window
            .update(cx, |_, window, cx| {
                self.state.update(cx, |state, cx| {
                    state.open_for_test(tests::path("Work"), read(database));
                    cx.notify();
                });
                let view = self.view.clone();
                window.defer(cx, move |window, cx| {
                    view.update(cx, |view, cx| does(view, window, cx));
                });
            })
            .expect("the window");
        cx.run_until_parked();
    }

    fn lock_and_unlock(&self, cx: &mut TestAppContext) {
        let database = self.vault_on_the_disk(cx);
        cx.update(|cx| lock_all(LockReason::Idle, cx));
        cx.run_until_parked();
        assert!(!self.is_open(cx) && !self.is_editing(cx));
        self.unlock_again(cx, database);
    }

    /// Everything the form holds.
    fn all_of_the_form(&self, cx: &mut TestAppContext) -> Vec<u8> {
        self.view.update(cx, |view, cx| {
            let editor = view.editor.as_mut().expect("the editor is open");
            editor.take_all_for_a_lock(cx);
            Draft::all_of(&editor.session, &editor.odd_date)
        })
    }

    /// Changes the window without giving anything else its turn.
    fn with_no_wait(
        &self,
        cx: &mut TestAppContext,
        change: impl FnOnce(&mut MainView, &mut Window, &mut Context<MainView>),
    ) {
        let changed = self.window.update(cx, |_, window, cx| {
            self.view.update(cx, |view, cx| change(view, window, cx));
        });
        changed.expect("the window");
    }

    /// What there is to say and to do after a lock during a save: how many
    /// entries wait for the vault, and what a notice says.
    fn after_the_save(
        &self,
        cx: &mut TestAppContext,
        saved: &Saved,
    ) -> (usize, Option<SharedString>) {
        let there = saved.there();
        let waiting = self.state.read_with(cx, |state, _| state.drafts_of(&there));
        (waiting, self.notice(cx))
    }

    /// Somebody unlocks the vault of `saved`, from its file or as it waits
    /// behind the lock.
    fn unlocks(&self, cx: &mut TestAppContext, saved: &Saved, unlocked: Unlocked) {
        let there = saved.there();
        self.state.update(cx, |state, cx| {
            state.unlock_unsaved_vault(cx);
            state.begin_open(there.clone(), cx);
            let unlocked = Ok::<_, UnlockFailure>(unlocked);
            assert!(state.finish_open_attempt(there, unlocked, cx));
        });
        self.lock_screen_is_gone(cx);
    }

    /// The same with a password that is really tried: on what waits behind the
    /// lock, and else on the file.
    fn unlocks_with(&self, cx: &mut TestAppContext, saved: &Saved, password: &str) {
        let there = saved.there();
        let held = (self.state).read_with(cx, |state, _| state.held_key(&there));
        let password = Zeroizing::new(password.to_string());
        let unlocked = held::open(&there, password, None, held);
        self.unlocks(cx, saved, unlocked.unwrap_or_else(|_| panic!("it opens")));
    }

    /// "Save an encrypted copy…" to a file with this name. Returns the titles
    /// in it.
    fn saves_a_copy(&self, cx: &mut TestAppContext, saved: &Saved, name: &str) -> Vec<String> {
        let place = saved.there().with_file_name(format!("{name}.kdbx"));
        let asked = cx.update(|cx| with_shared_shell(cx, |shell, cx| shell.save_a_copy(cx)));
        asked.expect("the shell");
        cx.run_until_parked();
        panel().expect("it asks where").answer(Some(place.clone()));
        cx.run_until_parked();
        let copy = KeePassRepository::open_with_password(place, "pw").expect("it opens");
        let mut titles: Vec<_> = (copy.database().iter_all_entries())
            .filter_map(|entry| entry.get_title().map(str::to_string))
            .collect();
        titles.sort();
        titles
    }

    /// The last sentence of the sheet about a vault that is not saved.
    fn comes_next(&self, cx: &mut TestAppContext) -> SharedString {
        let next = cx.update(|cx| {
            with_shared_shell(cx, |shell, cx| {
                let copy = shell.about_the_copy(cx);
                let state = self.state.read(cx);
                let sheet = save::sheet(state.save_advice().expect("it is not saved"), &copy);
                sheet.sentences.last().expect("a sentence").clone()
            })
        });
        next.expect("the shell")
    }

    /// Whether the line over the fields of the form ends in these words.
    fn form_says(&self, cx: &mut TestAppContext, words: &str) -> bool {
        let heard = heard::again(&mut self.see(cx));
        let mut said = heard.iter().flat_map(|it| [&it.name, &it.value]);
        self.is_editing(cx) && said.any(|it| it.ends_with(words))
    }

    fn lock_screen_says(&self, cx: &mut TestAppContext) -> SharedString {
        let waits = cx.update(|cx| with_shared_shell(cx, |shell, cx| shell.waiting_lock(cx)));
        match waits.flatten().expect("the lock waits").facts.stage() {
            Stage::Failed { why, .. } => why,
            other => panic!("{other:?}"),
        }
    }

    /// The question before the discard, asked and taken back.
    fn question_says(&self, cx: &mut TestAppContext) -> SharedString {
        let asks = |it, cx: &mut TestAppContext| {
            (self.state).update(cx, |state, cx| state.arm_discard_deferred(it, cx));
            cx.run_until_parked();
        };
        asks(true, cx);
        let waits = cx.update(|cx| with_shared_shell(cx, |shell, cx| shell.waiting_lock(cx)));
        asks(false, cx);
        match waits.flatten().expect("the lock waits").facts.stage() {
            Stage::Question { warns, .. } => warns,
            other => panic!("{other:?}"),
        }
    }

    pub(super) fn a_draft_waits(&self, cx: &mut TestAppContext) -> bool {
        self.state.read_with(cx, |state, _| state.a_draft_waits())
    }

    fn notice(&self, cx: &mut TestAppContext) -> Option<SharedString> {
        self.state.read_with(cx, |state, _| {
            state.notice().map(|(notice, _)| notice.text.clone())
        })
    }
}

fn read(database: ::keepass::Database) -> VaultDocument {
    read_with(database, "pw")
}

fn read_with(database: ::keepass::Database, password: &str) -> VaultDocument {
    let snapshot = snapshot_from_database(&database);
    VaultDocument::new(database, snapshot, password.into(), None)
}

/// Nobody is asked any more, whoever locks, and nothing that was typed is gone.
#[gpui::test]
fn every_lock_keeps_what_was_typed(cx: &mut TestAppContext) {
    type Way = fn(&App, &mut TestAppContext);
    let ways: [(&str, Way); 7] = [
        ("the idle time", |_, cx| {
            cx.update(|cx| lock_all(LockReason::Idle, cx));
        }),
        ("the lock screen of the Mac", |_, cx| {
            cx.update(|cx| lock_all(LockReason::Session, cx));
        }),
        ("the key", |app, cx| app.keys(cx, "cmd-l")),
        ("the lock in the sidebar", |app, cx| {
            app.with(cx, |view, window, cx| {
                let lock = view.host.lock.clone();
                window.defer(cx, move |window, cx| {
                    lock(&ClickEvent::default(), window, cx);
                });
            });
        }),
        ("the lock from the menu bar", |_, cx| {
            cx.update(crate::app::services::menubar::lock_all);
        }),
        ("closing the window", |app, cx| app.keys(cx, "cmd-w")),
        ("the key over a dialog", |app, cx| {
            let dialog = Overlay::VaultSwitcher;
            (app.state).update(cx, |state, cx| state.open_overlay(dialog, cx));
            cx.run_until_parked();
            app.keys(cx, "cmd-l");
        }),
    ];
    let app = open(cx, family());
    for (name, way) in ways {
        app.edit_entry(cx, "Mailbox");
        app.typed(cx, "X");
        app.go(cx, PASSWORD);
        app.typed(cx, "secret");
        let changes = app.form(cx, Editor::changes);
        let database = app.vault_on_the_disk(cx);
        assert_eq!(keys_there(), 1, "{name}");
        way(&app, cx);
        cx.run_until_parked();
        assert!(!app.is_open(cx) && !app.is_editing(cx), "{name} locks");
        assert_eq!(keys_there(), 0, "{name}");
        assert!(app.a_draft_waits(cx), "{name}");
        assert_eq!(app.notice(cx), None, "nothing is lost: {name}");

        app.unlock_again(cx, database);
        assert!(app.is_editing(cx), "{name}");
        assert!(!app.a_draft_waits(cx) && !app.asks_to_save(cx), "{name}");
        assert_eq!(app.value(cx, NAME), "MailboxX", "{name}");
        assert_eq!(app.value(cx, PASSWORD), "secret", "{name}");
        assert_eq!(app.form(cx, Editor::changes), changes, "{name}");
        // Hidden is hidden again, and the first change has the cursor.
        assert!(app.is_masked(cx, PASSWORD), "{name}");
        assert_eq!(app.input(cx, PASSWORD), "", "{name}");
        assert!(app.cursor_is_in(cx, NAME), "{name}");
        // It is about the entry it was about.
        app.answers(cx, "escape");
        assert!(app.asks_to_save(cx), "{name}");
        app.answers(cx, "cmd-backspace");
        assert_eq!(app.shown(cx), Some(app.id(cx, "Mailbox")), "{name}");
    }
}

/// The first half of a letter is not in the form yet, and a date nobody can
/// read never gets there.
#[gpui::test]
fn what_no_form_has_comes_back_too(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.with(cx, |view, window, cx| {
        view.add_field(Addition::ValidUntil, window, cx);
    });
    app.go(cx, EntryField::Expires);
    app.typed(cx, "31.2.");
    let judged = |cx: &mut TestAppContext| {
        app.form(cx, |form| {
            let judged = form.judged.contains(&EntryField::Expires.into());
            (form.odd_date.clone(), judged)
        })
    };
    app.go(cx, EntryField::Notes);
    let (odd, wrong) = judged(cx);
    assert!(odd.is_some() && wrong);
    app.go(cx, NAME);
    app.compose(cx, NAME, |state, window, cx| {
        state.replace_and_mark_text_in_range(None, "^", None, window, cx);
    });
    app.lock_and_unlock(cx);
    assert_eq!(app.value(cx, NAME), "Mailbox^");
    assert_eq!(app.input(cx, EntryField::Expires), "31.2.");
    assert_eq!(judged(cx), (odd, wrong));
}

/// The cursor goes to the first change, wherever that is.
#[gpui::test]
fn the_first_change_has_the_cursor(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.go(cx, EntryField::Notes);
    app.typed(cx, "X");
    app.lock_and_unlock(cx);
    assert!(app.cursor_is_in(cx, EntryField::Notes));
}

/// Somebody changes the master password in the settings while an entry is
/// edited here. What seals the entry goes by the new one then.
#[gpui::test]
fn a_new_master_password_in_between_loses_nothing(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.state.update(cx, |state, cx| {
        let document = state.document_for_test();
        let key = document.new_key("another");
        document.take_key(key, false);
        cx.notify();
    });
    cx.run_until_parked();
    let database = app.vault_on_the_disk(cx);
    cx.update(|cx| lock_all(LockReason::Idle, cx));
    cx.run_until_parked();
    assert_eq!(app.notice(cx), None);
    app.unlock(cx, "Work", read_with(database, "another"));
    app.lock_screen_is_gone(cx);
    assert_eq!(app.value(cx, NAME), "MailboxX");
}

/// The lid and the screen can lock in one go, before the window has heard of the
/// first one. The entry is kept once, and nothing is called lost.
#[gpui::test]
fn two_locks_at_once_keep_it_once(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    let database = app.vault_on_the_disk(cx);
    cx.update(|cx| {
        lock_all(LockReason::Idle, cx);
        lock_all(LockReason::Session, cx);
    });
    cx.run_until_parked();
    assert_eq!(app.notice(cx), None);
    app.unlock_again(cx, database);
    assert_eq!(app.value(cx, NAME), "MailboxX");
    assert!(!app.a_draft_waits(cx));
}

/// Another folder is a change like any other, and nobody types for it.
#[gpui::test]
fn another_folder_alone_is_kept(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.pick(cx, "Mailbox");
    app.dispatch(cx, &MoveEntryToGroup);
    app.keys(cx, "down enter");
    let folder = |cx: &mut TestAppContext| app.form(cx, |form| form.session.folder().to_string());
    let there = folder(cx);
    app.lock_and_unlock(cx);
    assert_eq!(folder(cx), there);
}

/// A form with nothing to lose is not kept: whoever only looked finds the page.
#[gpui::test]
fn a_form_without_changes_is_not_kept(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.keys(cx, "backspace");
    app.lock_and_unlock(cx);
    assert!(!app.is_editing(cx) && !app.a_draft_waits(cx));
}

/// The lock comes before the key for drafts is made. What was typed is lost
/// then, as it always was, and somebody is told.
#[gpui::test]
fn a_lock_in_the_first_moment_says_what_is_lost(cx: &mut TestAppContext) {
    let app = open(cx, family());
    let database = app.vault_on_the_disk(cx);
    let key = app.pick(cx, "Mailbox");
    app.wait(cx, QUESTION_RESTS);
    app.window
        .update(cx, |_, window, cx| {
            app.view.update(cx, |view, cx| {
                assert_eq!(view.shown(), Some(&key));
                view.edit_shown(Begin::Name, window, cx);
                view.type_the_name("X", window, cx);
            });
        })
        .expect("the window");
    cx.update(|cx| lock_all(LockReason::Session, cx));
    cx.run_until_parked();
    assert_eq!(app.notice(cx), Some(tr!("notice.lost_draft")));
    app.unlock_again(cx, database);
    assert!(!app.is_editing(cx));
    // Ferris is glad to see nobody who reads that.
    let ferris = |cx: &mut TestAppContext| app.at(cx, "fp-ferris").is_some();
    assert!(!ferris(cx) && app.at(cx, "fp-blank-title").is_some());
    app.state.update(cx, |state, cx| {
        let (notice, _) = state.notice().expect("it is still there");
        state.close_notice(notice.number, cx);
    });
    cx.run_until_parked();
    assert!(ferris(cx));
}

/// Another Mac has deleted the entry meanwhile, or changed it. The form is as it
/// was, and says what the form says in such a case.
#[gpui::test]
fn the_entry_can_be_another_one_by_then(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    let mut database = app.vault_on_the_disk(cx);
    app.lock(cx);
    change_entry(&mut database, "Mailbox", |mut entry| {
        entry.set_unprotected(::keepass::db::fields::TITLE, "Elsewhere");
    });
    app.unlock_again(cx, database);
    assert_eq!(app.value(cx, NAME), "MailboxX");
    app.keys(cx, "cmd-s");
    assert!(app.is_editing(cx), "the form asks which one it is to be");
    assert!(app.form(cx, |form| !form.questions.is_empty()));
    assert_eq!(app.titles(cx), ["Alarm", "Elsewhere", "Savings"]);
    app.leave_the_editor(cx);

    app.edit_entry(cx, "Alarm");
    app.typed(cx, "Y");
    let mut database = app.vault_on_the_disk(cx);
    app.lock(cx);
    change_entry(&mut database, "Alarm", |entry| entry.remove());
    app.unlock_again(cx, database);
    assert_eq!(app.value(cx, NAME), "AlarmY");
    app.keys(cx, "cmd-s");
    assert!(app.is_editing(cx), "the form says that it is gone");
    assert_eq!(app.titles(cx), ["Elsewhere", "Savings"]);
}

/// Neither has a page yet that the form could be about.
#[gpui::test]
fn a_new_entry_and_a_copy_come_back(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.keys(cx, "cmd-n");
    app.typed(cx, "Mine");
    app.with(cx, |view, window, cx| {
        view.pick_kind(KindPick::Kind(4), window, cx);
        view.add_field(Addition::OwnField, window, cx);
    });
    let kind = app.form(cx, |form| form.session.kind());
    app.lock_and_unlock(cx);
    app.form(cx, |form| {
        assert!(form.session.is_new());
        assert_eq!(form.session.kind(), kind);
        assert_eq!(form.own.len(), 1, "the empty row");
    });
    assert_eq!(app.value(cx, NAME), "Mine");
    app.leave_the_editor(cx);

    app.pick(cx, "Savings");
    app.dispatch(cx, &DuplicateEntry);
    app.typed(cx, "!");
    app.lock_and_unlock(cx);
    assert!(app.form(cx, |form| form.session.is_new_copy()));
    assert_eq!(app.value(cx, NAME), "!");
}

/// It waits for somebody who edits another entry by then, or who has a dialog
/// open, and is there afterwards.
#[gpui::test]
fn it_waits_until_there_is_room(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    let database = app.vault_on_the_disk(cx);
    app.lock(cx);
    // Before the draft is open, somebody presses "New".
    app.unlock_and_at_once(cx, database, |view, window, cx| {
        view.edit_new("", None, window, cx);
    });
    assert!(app.form(cx, |form| form.session.is_new()));
    assert!(app.a_draft_waits(cx));
    app.wait(cx, QUESTION_RESTS);
    app.typed(cx, "Other");
    assert_eq!(app.value(cx, NAME), "Other");
    app.wait(cx, QUESTION_RESTS);
    app.with(cx, |view, window, cx| {
        view.answer(Answer::Discard, None, window, cx);
    });
    assert_eq!(app.value(cx, NAME), "MailboxX", "the other one makes room");
    assert!(!app.a_draft_waits(cx) && !app.asks_to_save(cx));

    // The same under a dialog.
    let database = app.vault_on_the_disk(cx);
    app.lock(cx);
    app.unlock_and_at_once(cx, database, |view, _, cx| {
        let dialog = Overlay::VaultSwitcher;
        (view.state).update(cx, |state, cx| state.open_overlay(dialog, cx));
    });
    app.lock_screen_is_gone(cx);
    assert!(!app.is_editing(cx) && app.a_draft_waits(cx));
    assert_eq!(app.overlay(cx), Overlay::VaultSwitcher);
    app.close_dialog(cx);
    assert_eq!(app.value(cx, NAME), "MailboxX");
}

/// Somebody who unlocks and searches at once goes on writing into the search.
#[gpui::test]
fn it_takes_no_keyboard_from_the_search(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    let database = app.vault_on_the_disk(cx);
    app.lock(cx);
    app.unlock_and_at_once(cx, database, MainView::focus_search);
    assert!(app.is_editing(cx));
    app.typed(cx, "bank");
    assert_eq!(app.value(cx, NAME), "MailboxX");
    assert_eq!(
        app.view
            .read_with(cx, |view, cx| view.typed_into_the_search(cx)),
        "bank"
    );
}

/// Quitting takes what waits, so it is said once. Whoever quits again means it.
#[gpui::test]
fn quitting_behind_the_lock_warns_once(cx: &mut TestAppContext) {
    type Way = fn(&mut gpui::App);
    let ways: [(&str, Way); 2] = [
        ("Quit", |cx| assert!(!actions::quit_from_anywhere(cx))),
        ("the restart for an update", |cx| {
            cx.dispatch_action(&RestartToUpdate);
        }),
    ];
    for (name, way) in ways {
        let cx = &mut cx.new_app();
        let app = open(cx, family());
        app.edit_entry(cx, "Mailbox");
        app.typed(cx, "X");
        app.lock(cx);
        cx.update(way);
        cx.run_until_parked();
        let said = crate::ui::windows::main::tests::window_says(cx);
        let says = tp!("save.quit_loses_a_draft", 1);
        assert!(said.contains(&Some(says)), "{name}: {said:?}");
        assert!(app.a_draft_waits(cx), "{name}");
        assert!(cx.update(actions::quit_from_anywhere), "{name}: once");
    }
}

/// Two entries wait, and the warning speaks of both.
#[gpui::test]
fn quitting_counts_what_waits(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    let database = app.vault_on_the_disk(cx);
    app.lock(cx);
    app.unlock_and_at_once(cx, database, |view, window, cx| {
        view.edit_new("", None, window, cx);
    });
    app.wait(cx, QUESTION_RESTS);
    app.typed(cx, "Other");
    app.lock(cx);
    assert!(!cx.update(actions::quit_from_anywhere));
    cx.run_until_parked();
    let [said, _] = crate::ui::windows::main::tests::window_says(cx);
    assert_eq!(said, Some(tp!("save.quit_loses_a_draft", 2)));
    assert!(said.is_some_and(|said| said.contains("the 2 entries")));
}

/// The vault waits with changes that are not in its file, and an entry with what
/// came after them. Each is said once, and then whoever quits may go. If one of
/// them changes, that is said again.
#[gpui::test]
fn each_warning_before_quitting_is_said_once(cx: &mut TestAppContext) {
    let app = after::failed(cx);
    app.go(cx, NAME);
    app.typed(cx, "Y");
    app.keys(cx, "cmd-l");
    assert!(!app.is_open(cx) && app.a_draft_waits(cx));
    let quits = |cx: &mut TestAppContext| {
        let quits = cx.update(actions::quit_from_anywhere);
        cx.run_until_parked();
        let [said, _] = crate::ui::windows::main::tests::window_says(cx);
        (quits, said.unwrap_or_default().to_string())
    };
    let (gone, said) = quits(cx);
    assert!(!gone && said.contains("not in its file yet"), "{said}");
    let (gone, said) = quits(cx);
    assert!(!gone && said.contains("still waiting here"), "{said}");
    assert!(quits(cx).0, "both are said");
}

/// A save runs while somebody goes on typing, locks, and locks once more before
/// it has ended. Whenever that is, the entry waits once and with the last text,
/// nothing is called lost, and nothing makes a new key behind the lock. The save
/// can also fail.
#[gpui::test]
fn a_lock_during_a_save_keeps_it_once(cx: &mut TestAppContext) {
    for works in [true, false] {
        for (first, second) in [(0, 0), (0, 1), (1, 1), (2, 3), (5, 2), (0, 1_000)] {
            let name = format!("{works} {first} {second}");
            let cx = &mut cx.new_app();
            let saved = Saved::open(cx, family());
            let app = &saved.app;
            app.edit_entry(cx, "Mailbox");
            app.typed(cx, "X");
            if !works {
                saved.disk_works(false);
            }
            app.begins_to_save(cx);
            app.with_no_wait(cx, |view, window, cx| {
                view.type_the_name("Y", window, cx);
            });
            let ticks = |cx: &mut TestAppContext, count| {
                for _ in 0..count {
                    if !cx.executor().tick() {
                        break;
                    }
                }
            };
            ticks(cx, first);
            for _ in 0..2 {
                app.with_no_wait(cx, |_, window, cx| {
                    window.dispatch_action(Box::new(LockVault), cx);
                });
                ticks(cx, second);
                assert_eq!(keys_there(), 0, "{name}: a new key behind the lock");
            }
            cx.run_until_parked();
            assert!(!app.is_open(cx) && !app.is_editing(cx), "{name}");
            assert_eq!(app.after_the_save(cx, &saved), (1, None), "{name}");
            assert_eq!(app.unsaved(cx), usize::from(!works), "{name}");
            let unlocked = if works {
                Unlocked::from(saved.in_file())
            } else {
                saved.disk_works(true);
                Unlocked::Held
            };
            app.unlocks(cx, &saved, unlocked);
            assert!(app.is_editing(cx), "{name}");
            assert_eq!(app.value(cx, NAME), "MailboxXY", "{name}");
            assert_eq!(app.after_the_save(cx, &saved), (0, None), "{name}");
            assert_eq!(app.titles(cx), ["Alarm", "MailboxX", "Savings"], "{name}");
        }
    }
}

/// The Mac had no memory for the key that seals the entry. Somebody types on and
/// does nothing else, and by the next lock the key is there. Once the editor is
/// closed nobody tries for one.
#[gpui::test]
fn typing_on_is_enough_for_another_try(cx: &mut TestAppContext) {
    for is_closed in [false, true] {
        let cx = &mut cx.new_app();
        let app = open(cx, family());
        rolls_left(0);
        app.edit_entry(cx, "Mailbox");
        cx.run_until_parked();
        rolls_left(usize::MAX);
        if is_closed {
            app.keys(cx, "escape");
            assert!(!app.is_editing(cx));
        }
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(30));
        cx.run_until_parked();
        assert_eq!(keys_there(), usize::from(!is_closed));
        if !is_closed {
            app.typed(cx, "X");
            app.lock_and_unlock(cx);
            assert_eq!(app.value(cx, NAME), "MailboxX");
            assert_eq!(app.notice(cx), None);
        }
    }
}

/// The same, and all that was typed is in the save. If that one works nothing is
/// left to keep.
#[gpui::test]
fn a_lock_during_the_save_of_it_all_keeps_nothing(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.begins_to_save(cx);
    for _ in 0..2 {
        cx.update(|cx| lock_all(LockReason::Menu, cx));
    }
    cx.run_until_parked();
    assert_eq!(app.after_the_save(cx, &saved), (0, None));
    assert_eq!(saved.titles(), ["Alarm", "MailboxX", "Savings"]);
    app.unlock_again(cx, saved.in_file().database().clone());
    assert!(!app.is_editing(cx));
}

/// A vault waits behind the lock with changes that no save gets into its file,
/// and an entry with what was typed after them. "Discard changes" is about the
/// vault. The entry comes back to the vault as its file has it, with everything
/// that stood in the form. If the file has another master password by now, or is
/// another vault, there is no way back, and a notice says why.
#[gpui::test]
fn discarding_behind_the_lock_is_about_the_vault(cx: &mut TestAppContext) {
    let gone = [
        ("as it was", None),
        ("another password", Some(tr!("notice.draft_not_opened"))),
        ("another vault", Some(tr!("notice.draft_of_another_vault"))),
    ];
    for (file, says) in gone {
        let cx = &mut cx.new_app();
        let saved = Saved::open(cx, family());
        let app = &saved.app;
        let was = app.vault_on_the_disk(cx);
        app.edit_entry(cx, "Mailbox");
        app.typed(cx, "X");
        saved.disk_works(false);
        app.keys(cx, "cmd-s");
        app.go(cx, NAME);
        app.typed(cx, "Y");
        app.lock(cx);
        assert_eq!(app.unsaved(cx), 1);
        app.state.update(cx, |state, cx| {
            // Not for this reason: the entry comes back by itself.
            assert_eq!(state.drafts_a_discard_takes(), 0);
            assert!(state.can_discard_deferred_saves());
            state.discard_deferred_saves_and_lock(cx);
        });
        cx.run_until_parked();
        assert_eq!(app.unsaved(cx), 0);
        assert_eq!(app.after_the_save(cx, &saved), (1, None), "{file}");

        saved.disk_works(true);
        let unlocked = match file {
            "as it was" => read(was),
            "another password" => read_with(was, "another"),
            _ => family(),
        };
        app.unlocks(cx, &saved, unlocked.into());
        assert_eq!(app.titles(cx), ["Alarm", "Mailbox", "Savings"]);
        assert_eq!(app.after_the_save(cx, &saved), (0, says.clone()), "{file}");
        assert_eq!(app.is_editing(cx), says.is_none(), "{file}");
        if says.is_none() {
            assert_eq!(app.value(cx, NAME), "MailboxXY");
            app.keys(cx, "cmd-s");
            assert_eq!(app.titles(cx), ["Alarm", "MailboxXY", "Savings"]);
        }
    }
}

/// The vault's file has another master password by now, and an entry has changes
/// that are in no copy yet. What the sheet says is done in its order: save the
/// entry, then another copy. The lock screen says it too, for whoever locked
/// before that, and the old password still leads there. The file stays as it is
/// all the time, and once the changes are discarded nothing is lost.
#[gpui::test]
fn an_entry_leaves_a_vault_with_another_key_in_a_copy(cx: &mut TestAppContext) {
    let saved = Saved::with_a_file(cx);
    let app = &saved.app;
    let theirs = saved.gets_another_password("another");
    let is_untouched = || assert!(std::fs::read(saved.there()).unwrap() == theirs);
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.keys(cx, "cmd-s");
    let other_key = EditorState::NotSaved(SaveTrouble::OtherKey);
    assert_eq!(app.form(cx, |form| form.state), other_key);
    let first = app.saves_a_copy(cx, &saved, "first");
    assert_eq!(first, ["Alarm", "MailboxX", "Savings!"]);
    let [entry_first, discard] = [
        tr!("save.next.save_the_entry_first"),
        tr!("save.next.copied_other_key"),
    ];
    assert_eq!(app.comes_next(cx), discard);
    assert!(app.form_says(cx, &discard));

    app.go(cx, NAME);
    app.typed(cx, "Y");
    assert_eq!(app.comes_next(cx), entry_first);
    assert!(app.form_says(cx, &entry_first));
    app.lock(cx);
    let says = app.lock_screen_says(cx);
    assert!(
        says.ends_with(&*tp!("save.next.unlock_to_save_the_entry", 1)),
        "{says}"
    );
    // Also while the entry is not back in its editor yet.
    app.see(cx).deactivate_window();
    app.unlocks_with(cx, &saved, "pw");
    assert!(app.a_draft_waits(cx) && !app.is_editing(cx));
    assert_eq!(app.comes_next(cx), entry_first);
    let page = (app.view).read_with(cx, |view, _| view.vm.unsaved().map(Unsaved::in_full));
    let left_out = tr!("save.copy.without_the_form");
    let says = format!("{left_out} {entry_first}");
    assert!(page.is_some_and(|page| page.ends_with(&says)));
    app.with(cx, |_, window, _| window.activate_window());
    assert_eq!(app.value(cx, NAME), "MailboxXY");
    assert_eq!(app.comes_next(cx), entry_first);

    app.answers(cx, "cmd-s");
    assert_eq!(app.titles(cx), ["Alarm", "MailboxXY", "Savings!"]);
    assert_eq!(app.form(cx, |form| form.state), other_key);
    is_untouched();
    let second = app.saves_a_copy(cx, &saved, "second");
    assert_eq!(second, ["Alarm", "MailboxXY", "Savings!"]);
    assert_eq!(app.comes_next(cx), discard);
    app.lock(cx);
    let says = app.lock_screen_says(cx);
    assert!(
        says.ends_with(&*tp!("save.next.discard_copied_other_key", 1)),
        "{says}"
    );
    app.state
        .update(cx, |state, cx| state.discard_deferred_saves_and_lock(cx));
    cx.run_until_parked();
    is_untouched();
    app.unlocks_with(cx, &saved, "another");
    assert_eq!(app.titles(cx), ["Alarm", "Mailbox", "Savings!"]);
    assert_eq!(app.after_the_save(cx, &saved), (0, None));
}

/// What is discarded behind the lock are the changes of the vault. The entry
/// that waits beside them comes back, unless the file has another key by now or
/// is another vault. Each time the lock screen and its question are held against
/// what really becomes of the entry.
#[gpui::test]
fn the_question_names_an_entry_that_does_not_come_back(cx: &mut TestAppContext) {
    let there = [
        ("another password", "another", true),
        ("another vault", "pw", true),
        ("two versions", "pw", false),
        ("not to be merged", "pw", false),
        ("no disk", "pw", false),
    ];
    for (what, password, goes) in there {
        for is_copied in [false, true] {
            let name = format!("{what}, copied: {is_copied}");
            let cx = &mut cx.new_app();
            let saved = Saved::with_a_file(cx);
            let app = &saved.app;
            if what == "two versions" {
                saved.both_name_it(cx);
                cx.run_until_parked();
            } else {
                app.edit_entry(cx, "Mailbox");
                app.typed(cx, "X");
                match what {
                    "another password" => drop(saved.gets_another_password("another")),
                    "another vault" => saved.gets_another_vault(),
                    _ => saved.disk_works(false),
                }
                app.keys(cx, "cmd-s");
            }
            if what == "not to be merged" {
                app.state.update(cx, |state, cx| {
                    state.pretend_the_reason_is(SaveTrouble::ChangedElsewhere, cx);
                });
                cx.run_until_parked();
            }
            let only_a_copy_helps = what.starts_with("another") || what == "not to be merged";
            if is_copied {
                app.state.update(cx, |state, cx| {
                    state.pretend_a_copy_is_there("/copies/Work copy.kdbx", cx);
                });
                cx.run_until_parked();
            }
            app.go(cx, NAME);
            app.typed(cx, "Y");
            if is_copied && only_a_copy_helps {
                let entry_first = tr!("save.next.save_the_entry_first");
                assert_eq!(app.comes_next(cx) == entry_first, goes, "{name}");
                assert_eq!(app.form_says(cx, &entry_first), goes, "{name}");
            }

            app.lock(cx);
            let entries = app
                .state
                .read_with(cx, |state, _| state.drafts_a_discard_takes());
            assert_eq!(entries, usize::from(goes), "{name}");
            let says = app.lock_screen_says(cx);
            let warnings = [
                tp!("save.next.discarding_takes_the_entry", 1),
                tp!("save.next.unlock_to_save_the_entry", 1),
            ];
            let warns = warnings.map(|warning| says.ends_with(&*warning));
            assert_eq!(warns, [goes && !is_copied, goes && is_copied], "{says}");
            let (changes, entry) = match is_copied {
                true => (
                    tp!("lock.waiting.copied", 1, file = "Work copy.kdbx"),
                    tp!("lock.waiting.not_in_the_copy", 1),
                ),
                false => (
                    tp!("lock.waiting.lost", 1),
                    tp!("lock.waiting.the_entry_too", 1),
                ),
            };
            let expected = match goes {
                true => format!("{changes} {entry}"),
                false => changes.to_string(),
            };
            assert_eq!(app.question_says(cx), expected, "{name}");

            app.state
                .update(cx, |state, cx| state.discard_deferred_saves_and_lock(cx));
            cx.run_until_parked();
            assert_eq!(app.after_the_save(cx, &saved), (1, None), "it still waits");
            if !saved.there().exists() {
                saved.disk_works(true);
            }
            app.unlocks_with(cx, &saved, password);
            assert_eq!(app.is_editing(cx), !goes, "{name}");
            let (waiting, notice) = app.after_the_save(cx, &saved);
            assert_eq!((waiting, notice.is_some()), (0, goes), "{name}");
            if !goes {
                assert_eq!(app.value(cx, NAME), "MailboxXY", "{name}");
            }
        }
    }
}

/// Somebody unlocks two vaults in quick access and goes on from the one to the
/// other. The entry that still waits is in no editor, so it holds up nobody, and
/// it stays with its vault. Once it is back, quick access leaves that vault in
/// front as with any entry that is not saved.
#[gpui::test]
fn quick_access_goes_past_an_entry_that_waits(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "quick_access_goes_past_an_entry_that_waits") {
        return;
    }
    let goes_on = |cx: &mut TestAppContext| {
        cx.update(panel::open);
        cx.run_until_parked();
        let (window, finds) = cx.update(|cx| panel::for_test(cx));
        let (window, finds) = (window.expect("the panel"), finds.expect("its model"));
        if finds.read_with(cx, |vm, _| vm.query().is_empty()) {
            panel_keys(cx, window, "z z z");
        }
        panel_keys(cx, window, "enter");
        cx.update(panel::close);
        cx.run_until_parked();
    };
    let is_shown = |app: &App, cx: &mut TestAppContext, name| {
        (app.state).read_with(cx, |state, _| {
            let status = state.vault_status();
            matches!(status, VaultStatus::Open { path, .. } if *path == tests::path(name))
        })
    };
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    let database = app.vault_on_the_disk(cx);
    app.lock(cx);
    app.see(cx).deactivate_window();
    cx.run_until_parked();
    app.unlock(cx, "Home", consultant());
    app.state.update(cx, |state, _| state.park_for_test());
    app.unlock_again(cx, database);
    assert!(is_shown(&app, cx, "Work") && app.a_draft_waits(cx));

    goes_on(cx);
    assert!(is_shown(&app, cx, "Home") && app.a_draft_waits(cx));
    app.with(cx, |_, window, _| window.activate_window());
    assert!(!app.is_editing(cx) && app.a_draft_waits(cx));
    app.state.update(cx, |state, cx| {
        assert!(state.switch_to_unlocked(&tests::path("Work"), cx));
    });
    cx.run_until_parked();
    assert_eq!(app.value(cx, NAME), "MailboxX");

    goes_on(cx);
    assert!(is_shown(&app, cx, "Work"), "it is in an editor now");
    assert_eq!(app.value(cx, NAME), "MailboxX");
    assert_eq!(app.notice(cx), None);
}

/// What was wrong in the form when the vault was locked is said again: a month
/// that is none, on a card, just like a date nobody can read. The line for it is
/// not always there, and gets the cursor all the same.
#[gpui::test]
fn what_is_wrong_is_said_again(cx: &mut TestAppContext) {
    for (kind, text) in [(EditKind::Card, "99/99"), (EditKind::Login, "31.2.")] {
        let cx = &mut cx.new_app();
        let app = open(cx, family());
        app.edit_entry(cx, "Mailbox");
        app.with(cx, move |view, window, cx| {
            if kind == EditKind::Card {
                let editor = view.editor.as_ref().expect("open");
                let (kinds, _) = editor.kinds();
                let at = kinds.iter().position(|it| *it == kind).expect("it");
                view.pick_kind(KindPick::Kind(at), window, cx);
            } else {
                view.add_field(Addition::ValidUntil, window, cx);
            }
        });
        app.go(cx, EntryField::Expires);
        app.typed(cx, text);
        app.go(cx, EntryField::Notes);
        let key = Key::from(EntryField::Expires);
        let is_said = |cx: &mut TestAppContext| app.form(cx, |form| form.judged.contains(&key));
        assert!(is_said(cx), "{text}");
        app.lock_and_unlock(cx);
        assert_eq!(app.input(cx, EntryField::Expires), text);
        assert!(is_said(cx), "{text} after the unlock");
        if kind == EditKind::Login {
            assert!(app.cursor_is_in(cx, EntryField::Expires), "{text}");
        }
    }
    // A value whose field has no name is in no change at all.
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.with(cx, |view, window, cx| {
        view.add_field(Addition::OwnField, window, cx);
    });
    let own = |cx: &mut TestAppContext| app.form(cx, |form| form.own[0].number);
    let number = own(cx);
    app.go(cx, Key::OwnValue(number));
    app.typed(cx, "4711");
    app.go(cx, EntryField::Notes);
    app.lock_and_unlock(cx);
    let name = Key::OwnName(own(cx));
    assert!(app.form(cx, |form| form.judged.contains(&name)));
}

/// It waits beside an editor of another entry when the vault gets another master
/// password. No window asks for it then, and the next lock keeps both.
#[gpui::test]
fn it_follows_the_vault_beside_another_editor(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    let database = app.vault_on_the_disk(cx);
    app.lock(cx);
    app.unlock_and_at_once(cx, database, |view, window, cx| {
        view.edit_new("", None, window, cx);
    });
    app.wait(cx, QUESTION_RESTS);
    app.typed(cx, "Other");
    app.state.update(cx, |state, cx| {
        let document = state.document_for_test();
        let key = document.new_key("another");
        document.take_key(key, false);
        cx.notify();
    });
    cx.run_until_parked();
    let database = app.vault_on_the_disk(cx);
    app.lock(cx);
    app.unlock(cx, "Work", read_with(database, "another"));
    app.lock_screen_is_gone(cx);
    assert_eq!(app.value(cx, NAME), "Other");
    app.wait(cx, QUESTION_RESTS);
    app.with(cx, |view, window, cx| {
        view.answer(Answer::Discard, None, window, cx);
    });
    assert_eq!(app.value(cx, NAME), "MailboxX");
    assert_eq!(app.notice(cx), None);
}

/// The vault was unlocked in quick access, and nobody is in the main window. The
/// entry stays sealed until somebody comes there, and goes on with the vault if
/// that gets another master password meanwhile.
#[gpui::test]
fn it_comes_back_once_somebody_is_in_the_window(cx: &mut TestAppContext) {
    for changes in [false, true] {
        let cx = &mut cx.new_app();
        let app = open(cx, family());
        app.edit_entry(cx, "Mailbox");
        app.typed(cx, "X");
        let database = app.vault_on_the_disk(cx);
        app.lock(cx);
        app.see(cx).deactivate_window();
        cx.run_until_parked();
        app.unlock_again(cx, database);
        assert!(app.is_open(cx) && !app.is_editing(cx));
        if changes {
            app.state.update(cx, |state, cx| {
                let document = state.document_for_test();
                let key = document.new_key("another");
                document.take_key(key, false);
                cx.notify();
            });
            cx.run_until_parked();
            let database = app.vault_on_the_disk(cx);
            app.lock(cx);
            app.unlock(cx, "Work", read_with(database, "another"));
            app.lock_screen_is_gone(cx);
        }
        assert!(app.a_draft_waits(cx) && !app.is_editing(cx));
        app.with(cx, |_, window, _| window.activate_window());
        assert_eq!(app.value(cx, NAME), "MailboxX", "{changes}");
        assert!(!app.a_draft_waits(cx));
        assert_eq!(app.notice(cx), None);
    }
}

/// With a vault of another name on the screen nothing comes back, and nothing
/// is lost.
#[gpui::test]
fn another_vault_leaves_it_where_it_is(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    let database = app.vault_on_the_disk(cx);
    app.lock(cx);
    app.unlock(cx, "Home", consultant());
    app.lock_screen_is_gone(cx);
    assert!(!app.is_editing(cx) && app.a_draft_waits(cx));
    app.state.update(cx, |state, _| state.park_for_test());
    app.unlock_again(cx, database);
    assert_eq!(app.value(cx, NAME), "MailboxX");
}

/// Anything somebody can do in the form, and then a lock. What comes back is
/// the same, to the last byte.
#[gpui::test]
fn any_form_survives_a_lock(cx: &mut TestAppContext) {
    let app = open(cx, family());
    let (mut kept, mut left) = (0, 0);
    for run in 0..40 {
        let mut dice = Dice(run);
        let mut done = vec![format!("run {run}")];
        if dice.below(3) == 0 {
            app.wait(cx, QUESTION_RESTS);
            app.keys(cx, "cmd-n");
        } else {
            let title = dice.of(&["Mailbox", "Savings", "Alarm"]);
            app.edit_entry(cx, title);
        }
        for _ in 0..dice.below(12) {
            let step = dice.below(11);
            done.push(step.to_string());
            match step {
                0 | 1 => app.typed(cx, "b"),
                2 => app.keys(cx, "tab"),
                3 => app.keys(cx, "shift-tab"),
                4 => app.keys(cx, "cmd-a backspace"),
                5 => {
                    let pick = KindPick::Kind(dice.below(5));
                    app.with(cx, |view, window, cx| view.pick_kind(pick, window, cx));
                }
                6 | 7 => {
                    let what = dice.of(&[
                        Addition::OneTimeCode,
                        Addition::ValidUntil,
                        Addition::OwnField,
                    ]);
                    app.with(cx, |view, window, cx| view.add_field(what, window, cx));
                }
                8 => {
                    let has_one = app.form(cx, |form| form.at(&PASSWORD.into()).is_some());
                    if has_one {
                        app.with(cx, |view, window, cx| view.roll(window, cx));
                    }
                }
                9 => {
                    let keys = app.form(cx, |form| {
                        let keys = form.boxes.iter().map(|field| field.key.clone());
                        keys.filter(|key| *key != Editor::name())
                            .collect::<Vec<_>>()
                    });
                    if !keys.is_empty() {
                        let key = dice.of(&keys);
                        app.with(cx, |view, window, cx| view.remove_field(&key, window, cx));
                    }
                }
                _ => {
                    let bytes = Zeroizing::new(vec![9; 100]);
                    let file = EntryFile::new("a.pdf", bytes).expect("a small file");
                    app.with(cx, |view, window, cx| {
                        let editor = view.editor.as_mut().expect("the form");
                        editor.session.add_file(file);
                        editor.touched = true;
                        view.lay_out_form(window, cx);
                    });
                }
            }
        }
        let loses = app
            .view
            .read_with(cx, |view, cx| view.has_unsaved_entry(cx));
        let before = app.all_of_the_form(cx);
        let changes = app.form(cx, Editor::changes);
        let lines = |cx: &mut TestAppContext| {
            app.form(cx, |form| {
                let boxes = form.boxes.iter();
                boxes.map(|field| field.key.clone()).collect::<Vec<_>>()
            })
        };
        let shown = lines(cx);
        app.lock_and_unlock(cx);
        assert_eq!(app.is_editing(cx), loses, "{done:?}");
        if !loses {
            left += 1;
            continue;
        }
        kept += 1;
        assert!(app.all_of_the_form(cx) == before, "{done:?}");
        assert_eq!(app.form(cx, Editor::changes), changes, "{done:?}");
        assert_eq!(lines(cx).len(), shown.len(), "{done:?}");
        assert!(app.keyboard_is_on_something(cx), "{done:?}");
        app.leave_the_editor(cx);
    }
    assert!(kept > 20 && left > 2, "{kept} kept, {left} left");
}
