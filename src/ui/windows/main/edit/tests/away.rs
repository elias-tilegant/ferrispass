//! What is in the editor survives a lock, whichever it is. The vault comes back
//! as if it was read from its file again.

use super::random::Dice;
use super::*;
use crate::app::actions::{self, DuplicateEntry, MoveEntryToGroup, RestartToUpdate};
use crate::app::editor::{Addition, Draft};
use crate::app::services::lock::{LockReason, lock_all};
use crate::keepass::EntryFile;
use crate::keepass::draft_key::tests::keys_there;
use crate::keepass::repository::snapshot_from_database;
use crate::ui::ds::components::main_window::KindPick;
use crate::ui::windows::main::tests::change_entry;
use crate::{tp, tr};

const NAME: EntryField = EntryField::Title;
const PASSWORD: EntryField = EntryField::Password;

impl App {
    /// The vault as it would come from its file.
    fn vault_on_the_disk(&self, cx: &mut TestAppContext) -> ::keepass::Database {
        self.state
            .update(cx, |state, _| state.document_for_test().database().clone())
    }

    /// Somebody unlocks the vault, and the window is ready for them.
    fn unlock_again(&self, cx: &mut TestAppContext, database: ::keepass::Database) {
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

    fn a_draft_waits(&self, cx: &mut TestAppContext) -> bool {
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
