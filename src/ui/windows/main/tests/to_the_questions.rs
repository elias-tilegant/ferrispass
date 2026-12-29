//! The file of the vault has another version of something. Nothing comes up by
//! itself: the window says that nothing is saved, and every place that says so
//! leads to "Differences".

use uuid::Uuid;

use super::asked::both_changed;
use super::decide::A_MOMENT;
use super::list::Says;
use super::*;
use crate::app::actions::{MainToggleStar, OpenWhatsNew};
use crate::app::differences::Other;
use crate::app::differences::made_up::MadeUp;
use crate::app::{SaveStatus, SyncStatus};
use crate::keepass::SaveTrouble;
use crate::keepass::merge::question::{Question, Thing};
use crate::ui::vm::main::Apart;
use crate::ui::vm::main::tests::differences as asked_about;

/// The file has another version of the entry, and the save has met it.
fn not_saved(cx: &mut TestAppContext) -> (App, tempfile::TempDir) {
    let (app, folder) = both_changed(cx);
    app.lock_screen_is_gone(cx);
    app.meets_the_other_change(cx);
    app.wait(cx, A_MOMENT);
    (app, folder)
}

impl App {
    fn is_at_the_questions(&self, cx: &mut TestAppContext) -> bool {
        matches!(self.apart(cx), Some(Apart::Differences(_)))
    }

    /// The line above the list says that nothing is saved. That is not the
    /// only thing it can say.
    fn list_says_not_saved(&self, cx: &mut TestAppContext) -> bool {
        self.view.read_with(cx, |view, cx| {
            matches!(
                view.says(cx),
                Some(Says::NotSaved(SaveTrouble::BothChanged))
            )
        })
    }

    /// The button at the end of that line.
    fn press_the_line_above_the_list(&self, cx: &mut TestAppContext) {
        assert!(self.list_says_not_saved(cx));
        let line = self.at(cx, "fp-list-voice").expect("the line");
        self.click(cx, point(line.right() - px(16.), line.center().y));
    }

    /// The verb of the notice at the top of the page.
    fn press_the_notice(&self, cx: &mut TestAppContext) {
        let notice = self.at(cx, "fp-notice").expect("it says what is wrong");
        self.click(cx, point(notice.right() - px(8.), notice.top() + px(14.)));
    }

    /// The save has met a question that comes from no file.
    fn has_to_decide_about_the_file(&self, cx: &mut TestAppContext, question: Question) {
        let all = MadeUp {
            other: Other::File,
            ..MadeUp::new(vec![question])
        };
        self.has_to_decide(cx, all);
        self.state.update(cx, |state, cx| {
            state.fail_save_for_test(SaveTrouble::BothChanged);
            cx.notify();
        });
        cx.run_until_parked();
    }
}

/// The vault goes on showing. The line above the list leads to the page, and
/// there it is gone: the page says the same.
#[gpui::test]
fn nothing_comes_up_by_itself(cx: &mut TestAppContext) {
    let (app, _folder) = not_saved(cx);
    app.state.read_with(cx, |state, _| {
        assert_eq!(state.save_trouble(), Some(SaveTrouble::BothChanged));
    });
    assert_eq!((app.overlay(cx), app.apart(cx)), (Overlay::None, None));
    assert!(app.at(cx, "fp-main-window").is_some());
    app.press_the_line_above_the_list(cx);
    assert!(app.is_at_the_questions(cx));
    assert_eq!(app.overlay(cx), Overlay::None);
    assert!(!app.list_says_not_saved(cx));
    assert!(
        app.at(cx, "fp-sync-line").is_some(),
        "the foot still says it"
    );
}

/// "What's new" stands in the place of the list, so the foot says it.
#[gpui::test]
fn the_foot_leads_to_the_questions(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.lock_screen_is_gone(cx);
    app.has_to_decide_about_the_file(cx, asked_about::settings(false));
    assert!(app.at(cx, "fp-sync-line").is_none(), "the list says it");
    app.dispatch(cx, &OpenWhatsNew);
    app.wait(cx, A_MOMENT);
    app.click_on(cx, "fp-sync-line");
    assert!(app.is_at_the_questions(cx));
    assert!(app.at(cx, "fp-answers").is_some(), "the news are gone");
}

/// The same line while the sync waits for the answers. From an entry that is
/// asked about itself it leads to that question, and not to the first one.
#[gpui::test]
fn a_sync_that_waits_for_the_answers_leads_there(cx: &mut TestAppContext) {
    let (vault, questions) = asked_about::one_of_each();
    let app = open(cx, vault);
    app.lock_screen_is_gone(cx);
    app.has_to_decide(cx, MadeUp::new(questions));
    app.state.update(cx, |state, cx| {
        state.set_status_for_test(SaveStatus::Saved, SyncStatus::Waiting);
        cx.notify();
    });
    cx.run_until_parked();
    let asks_about = |cx: &mut TestAppContext| {
        app.view.read_with(cx, |view, _| {
            view.vm.difference().expect("a question").name.clone()
        })
    };
    app.wait(cx, A_MOMENT);
    app.click_on(cx, "fp-sync-line");
    assert!(app.is_at_the_questions(cx));
    assert_ne!(asks_about(cx), "Mail", "the first one");

    app.keys(cx, "escape");
    app.pick(cx, "Mail");
    app.wait(cx, A_MOMENT);
    app.click_on(cx, "fp-sync-line");
    assert!(app.is_at_the_questions(cx));
    assert_eq!(asks_about(cx), "Mail");
}

/// An entry nobody asks about says as well that nothing is saved. Its button
/// saves nothing, because that can't work.
#[gpui::test]
fn the_page_of_another_entry_leads_to_the_questions(cx: &mut TestAppContext) {
    let (vault, questions) = asked_about::one_of_each();
    let app = open(cx, vault);
    app.lock_screen_is_gone(cx);
    app.has_to_decide_about_the_file(cx, questions[0].clone());
    app.pick(cx, "Mail");
    app.wait(cx, A_MOMENT);
    assert!(!app.list_says_not_saved(cx), "the page says it");
    app.press_the_notice(cx);
    assert!(app.is_at_the_questions(cx));
}

/// That notice comes up by itself. A click that was on its way is not for it,
/// and the second half of a double click presses nothing on the page behind it.
#[gpui::test]
fn a_notice_that_comes_takes_no_press(cx: &mut TestAppContext) {
    let (vault, questions) = asked_about::one_of_each();
    let app = open(cx, vault);
    app.lock_screen_is_gone(cx);
    let mail = Uuid::parse_str(app.id(cx, "Mail").as_str()).expect("an id");
    let mut questions = questions.into_iter();
    let about_mail = questions.find(|question| question.thing == Thing::Entry(mail));
    let shop = app.pick(cx, "Buchladen");
    app.wait(cx, A_MOMENT);
    app.has_to_decide_about_the_file(cx, about_mail.expect("a question"));
    app.press_the_notice(cx);
    assert_eq!(app.apart(cx), None);
    app.wait(cx, A_MOMENT);
    app.press_the_notice(cx);
    assert!(app.is_at_the_questions(cx));

    let later = app.at(cx, "fp-quiet-verb").expect("“Later”").center();
    app.wait(cx, Duration::from_millis(200));
    app.click(cx, later);
    assert!(app.is_at_the_questions(cx));
    app.wait(cx, A_MOMENT);
    app.click(cx, later);
    assert_eq!((app.apart(cx), app.shown(cx)), (None, Some(shop)));
}

/// Another window leads there with the vault in front.
#[gpui::test]
fn another_window_leads_to_the_questions(cx: &mut TestAppContext) {
    let (app, folder) = not_saved(cx);
    let work = folder.path().join("Work.kdbx");
    app.unlock_as_well(cx, "Home", consultant());
    let shows = |cx: &mut TestAppContext| {
        app.state.update(cx, |state, cx| {
            state.request_password(work.clone(), cx);
            assert!(state.show_differences(&work, cx));
        });
        cx.run_until_parked();
    };
    shows(cx);
    assert_eq!(app.vault_shown(cx), Some(work.clone()));
    assert!(app.is_at_the_questions(cx));

    // Under a dialog it waits until that is closed.
    app.wait(cx, A_MOMENT);
    app.keys(cx, "escape");
    app.open_dialog(cx);
    app.state.update(cx, |state, cx| {
        assert!(state.show_differences(&work, cx));
    });
    cx.run_until_parked();
    assert!(!app.is_at_the_questions(cx));
    app.close_dialog(cx);
    assert!(app.is_at_the_questions(cx));

    // It does not come over a form without a word.
    app.wait(cx, A_MOMENT);
    app.keys(cx, "escape");
    app.keys(cx, "cmd-n");
    app.keys(cx, "a b c");
    shows(cx);
    assert!(app.asks_to_save(cx) && app.is_editing(cx));
}

/// The switcher makes the page wait, and another vault has none of it. Back in
/// the first one everything is still to be decided.
#[gpui::test]
fn the_questions_wait_in_their_vault(cx: &mut TestAppContext) {
    let (app, folder) = not_saved(cx);
    let work = folder.path().join("Work.kdbx");
    let changed = app.id(cx, "Mailbox");
    app.state.update(cx, |state, _| {
        state.remember_for_test(work.clone());
        state.remember_for_test(path("Home"));
    });
    app.press_the_line_above_the_list(cx);
    app.keys(cx, "cmd-o");
    assert_eq!(app.overlay(cx), Overlay::VaultSwitcher);
    app.keys(cx, "escape");
    assert_eq!(app.overlay(cx), Overlay::None);
    assert!(app.is_at_the_questions(cx));

    app.keys(cx, "cmd-o enter");
    app.unlock(cx, "Home", consultant());
    assert_eq!(app.apart(cx), None);
    assert!(!app.list_says_not_saved(cx));
    app.keys(cx, "cmd-o enter");
    assert_eq!(app.vault_shown(cx), Some(work));
    app.state.read_with(cx, |state, _| {
        assert_eq!(state.save_trouble(), Some(SaveTrouble::BothChanged));
        let entry = changed.in_vault().and_then(|key| state.entry_in(&key));
        assert_eq!(entry.expect("the entry").username, "ours");
    });
    app.wait(cx, A_MOMENT);
    app.press_the_line_above_the_list(cx);
    assert!(app.is_at_the_questions(cx));
}

/// Which of two versions stays has nothing to do with the star or the Trash.
/// Both just happen, and the question stays where it is.
#[gpui::test]
fn the_star_and_the_trash_ask_nothing(cx: &mut TestAppContext) {
    let (app, _folder) = not_saved(cx);
    let entry = app.pick(cx, "Mailbox");
    app.wait(cx, A_MOMENT);
    let star = |cx: &mut TestAppContext| {
        app.state.read_with(cx, |state, _| {
            let entry = entry.in_vault().and_then(|key| state.entry_in(&key));
            entry.expect("the entry").starred
        })
    };
    let before = star(cx);
    app.dispatch(cx, &MainToggleStar);
    assert_ne!(star(cx), before);
    assert_eq!(app.apart(cx), None);
    assert_eq!(app.shown(cx).as_ref(), Some(&entry));
    app.wait(cx, A_MOMENT);
    app.keys(cx, "cmd-backspace");
    assert_eq!(app.in_trash(cx, &entry), Some(true));
    assert_eq!(app.apart(cx), None);
}
