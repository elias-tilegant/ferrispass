//! After a save that failed. What was saved is in the open vault and is tried
//! again, so only what was typed since is anybody's to lose.

use gpui::{point, px, size};

use super::after::failed;
use super::*;
use crate::app::EditorState;
use crate::app::editor::Addition;
use crate::app::settings::{TextSize, ThemeChoice};
use crate::i18n::{Language, shown_in};
use crate::keepass::{Deleted, EntryDraft, FieldQuestion, SaveTrouble};
use crate::ui::ds::{self, components::main_window::heard};
use crate::ui::windows::main::tests::change_folder;

const SAVED: [&str; 3] = ["Alarm", "MailboxX", "Savings"];

impl App {
    /// Whether the window says `words`, for VoiceOver as well.
    fn is_heard(&self, cx: &mut TestAppContext, words: &str) -> bool {
        let said = heard::again(&mut self.see(cx));
        said.iter().any(|it| it.name == words || it.value == words)
    }

    /// What the bar offers, from left to right.
    fn verbs(&self, cx: &mut TestAppContext) -> Vec<String> {
        const VERBS: [&str; 10] = [
            "Discard",
            "Keep editing",
            "Cancel",
            "Close",
            "Save",
            "Save again",
            "Choose…",
            "What to do",
            "Restore and save",
            "Save as a new entry",
        ];
        let said = heard::again(&mut self.see(cx));
        let names = said.into_iter().map(|it| it.name);
        names.filter(|it| VERBS.contains(&it.as_str())).collect()
    }

    fn fails_because(&self, cx: &mut TestAppContext, trouble: SaveTrouble) {
        self.state
            .update(cx, |state, cx| state.pretend_the_reason_is(trouble, cx));
        cx.run_until_parked();
        let state = self.form(cx, |form| form.state);
        assert_eq!(state, EditorState::NotSaved(trouble));
    }

    /// Presses the button at the end of the notice on the page, once it has
    /// stood there for a moment.
    fn presses_the_notice(&self, cx: &mut TestAppContext) {
        self.wait(cx, QUESTION_RESTS);
        let notice = self.at(cx, "fp-notice").expect("a notice");
        self.click(cx, point(notice.right() - px(16.), notice.top() + px(14.)));
    }

    fn opens_the_sheet(&self, cx: &mut TestAppContext) {
        self.presses_the_notice(cx);
        assert_eq!(self.overlay(cx), Overlay::NotSaved);
        assert!(self.at(cx, "not-saved").is_some());
    }

    fn press_in_the_sheet(&self, cx: &mut TestAppContext, name: &str) {
        let all = self
            .see(cx)
            .update(|window, _| gpui_base::test_support::snapshots(window));
        let button = all.iter().find(|node| node.label() == Some(name));
        self.click(cx, button.expect("the button").bounds().center());
    }

    fn types_on(&self, cx: &mut TestAppContext) {
        self.go(cx, EntryField::Title);
        self.typed(cx, "Y");
    }

    fn goes_to_alarm(&self, cx: &mut TestAppContext) -> EntryKey {
        let alarm = self.id(cx, "Alarm");
        self.with(cx, |view, window, cx| view.pick(&alarm, window, cx));
        assert!(self.asks_to_save(cx));
        alarm
    }

    /// FerrisPass tries the save once more by itself. It fails again.
    fn is_tried_again(&self, cx: &mut TestAppContext) {
        let vault = self.state.read_with(cx, |state, _| state.unsaved_vaults());
        let vault = vault.into_iter().next().expect("a vault that waits");
        self.state.update(cx, |state, cx| {
            state.save_unsaved_vault(vault, cx);
        });
        cx.run_until_parked();
        let now = self.state.read_with(cx, |state, _| state.unsaved_vaults());
        assert!(now.first().is_some_and(|now| *now != vault), "it was tried");
    }
}

/// The file is deleted while somebody edits an entry. Its page leads to the
/// sheet that can make the file again, and the entry stays open with what was
/// saved in it. "Save again" in the sheet is still only that, for Return too.
#[gpui::test]
fn a_file_that_is_gone_is_made_again_from_the_page(cx: &mut TestAppContext) {
    let saved = Saved::with_a_file(cx);
    let app = &saved.app;
    let key = app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    std::fs::remove_file(saved.there()).expect("the file goes");
    app.keys(cx, "cmd-s");
    let state = app.form(cx, |form| form.state);
    assert_eq!(state, EditorState::NotSaved(SaveTrouble::Missing));
    app.answers(cx, "escape");
    assert!(!app.is_editing(cx));

    let (again, help) = (tr!("save.again"), tr!("save.what_to_do"));
    assert_eq!(app.shown(cx).as_ref(), Some(&key));
    assert!(app.is_heard(cx, &help) && !app.is_heard(cx, &again));
    app.opens_the_sheet(cx);
    app.tap(cx, "enter");
    assert_eq!(app.overlay(cx), Overlay::None);
    assert!(!saved.there().exists(), "Return only saves again");
    assert_eq!(app.unsaved(cx), 1);

    app.opens_the_sheet(cx);
    app.press_in_the_sheet(cx, &tr!("save.create_again"));
    assert_eq!(app.overlay(cx), Overlay::None);
    assert_eq!(app.unsaved(cx), 0);
    assert_eq!(app.at(cx, "fp-notice"), None, "the trouble is gone");
    assert_eq!(saved.titles(), ["Alarm", "MailboxX", "Savings!"]);
    assert_eq!(app.shown(cx).as_ref(), Some(&key), "it is still open");
    assert_eq!(app.titles(cx), ["Alarm", "MailboxX", "Savings!"]);
    let listens = app.with(cx, |view, window, _| view.list_focus.is_focused(window));
    assert!(listens, "the keyboard is back");
    app.keys(cx, "cmd-e");
    assert!(app.is_editing(cx));
}

/// The form says that the file is gone, so the way to the sheet that makes it
/// again is right there, by the button and by the shortcut. What was typed since
/// goes into the vault first and is in the new file. Then the form has nothing
/// left to save and closes.
#[gpui::test]
fn a_file_that_is_gone_is_made_again_from_the_form(cx: &mut TestAppContext) {
    let saved = Saved::with_a_file(cx);
    let app = &saved.app;
    let key = app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    std::fs::remove_file(saved.there()).expect("the file goes");
    app.keys(cx, "cmd-s");
    let help = ["Discard", "Close", "What to do"];
    assert_eq!(app.verbs(cx), help);
    assert!(app.focus_of(cx, |focus| &focus.save));

    app.types_on(cx);
    assert_eq!(app.verbs(cx), ["Discard", "Close", "Save"]);
    app.answers(cx, "cmd-s");
    assert!(app.is_editing(cx) && app.overlay(cx) == Overlay::None);
    assert!(!saved.there().exists(), "no save makes the file by itself");
    assert_eq!(app.verbs(cx), help);

    for key in ["enter", "cmd-s"] {
        app.wait(cx, QUESTION_RESTS);
        app.tap(cx, key);
        assert_eq!(app.overlay(cx), Overlay::NotSaved, "{key}");
        app.tap(cx, "escape");
        assert!(app.is_editing(cx) && app.overlay(cx) == Overlay::None);
        app.with(cx, |view, window, cx| {
            let editor = view.editor.as_ref().expect("open");
            editor.focus_the_next_step(window, cx);
        });
    }
    app.wait(cx, QUESTION_RESTS);
    app.tap(cx, "enter");
    app.press_in_the_sheet(cx, &tr!("save.create_again"));
    assert_eq!(app.overlay(cx), Overlay::None);
    assert!(!app.is_editing(cx), "the file has all of it");
    assert_eq!(app.unsaved(cx), 0);
    assert_eq!(app.shown(cx).as_ref(), Some(&key));
    assert_eq!(app.titles(cx), saved.titles());
    assert_eq!(saved.titles().len(), 3);
}

/// Somebody closes the form after such a save and opens the entry again. The
/// new form knows it from the start.
#[gpui::test]
fn a_form_that_opens_later_leads_there_too(cx: &mut TestAppContext) {
    let saved = Saved::with_a_file(cx);
    let app = &saved.app;
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    std::fs::remove_file(saved.there()).expect("the file goes");
    app.keys(cx, "cmd-s");
    app.answers(cx, "escape");
    assert!(!app.is_editing(cx));
    app.keys(cx, "cmd-e");
    assert!(app.is_editing(cx));
    assert_eq!(app.verbs(cx), ["Discard", "Close", "What to do"]);
}

/// Without the folder nothing can be made there, and the form keeps "Save
/// again". Once the disk is back that is all it takes.
#[gpui::test]
fn the_form_saves_again_where_the_file_cannot_be_made(cx: &mut TestAppContext) {
    let saved = Saved::with_a_file(cx);
    let app = &saved.app;
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    saved.disk_works(false);
    app.keys(cx, "cmd-s");
    assert_eq!(app.verbs(cx), ["Discard", "Close", "Save again"]);
    saved.disk_works(true);
    app.answers(cx, "cmd-s");
    assert!(!app.is_editing(cx));
    assert_eq!(app.unsaved(cx), 0);
    assert_eq!(saved.titles(), ["Alarm", "MailboxX", "Savings!"]);
}

/// Whether the file can be made again can come out a while after the failure.
/// The button gets another word then, and the verbs beside it move. A press that
/// began before was not meant for what is there now.
#[gpui::test]
fn no_press_is_taken_for_a_verb_that_has_just_come(cx: &mut TestAppContext) {
    let saved = Saved::with_a_file(cx);
    let app = &saved.app;
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    std::fs::remove_file(saved.there()).expect("the file goes");
    saved.disk_works(false);
    app.keys(cx, "cmd-s");
    app.wait(cx, QUESTION_RESTS);
    assert_eq!(app.verbs(cx), ["Discard", "Close", "Save again"]);
    let tries = |cx: &mut TestAppContext| {
        app.state
            .read_with(cx, |state, _| state.unsaved_vaults()[0])
    };
    let before = tries(cx);

    // The disk is back without the file.
    saved.disk_works(true);
    (app.state).update(cx, |state, cx| state.look_for_the_old_place(cx));
    cx.run_until_parked();
    assert_eq!(app.verbs(cx), ["Discard", "Close", "What to do"]);
    for key in ["enter", "cmd-s", "escape", "cmd-backspace"] {
        app.tap(cx, key);
        assert!(app.is_editing(cx), "{key}");
        assert_eq!(app.overlay(cx), Overlay::None, "{key}");
    }
    assert!(
        tries(cx).is_the_same_failure(&before),
        "and nothing was saved"
    );
    assert_eq!(app.unsaved(cx), 1, "or given up");
    app.wait(cx, QUESTION_RESTS);
    app.tap(cx, "enter");
    assert_eq!(app.overlay(cx), Overlay::NotSaved);
}

/// The same while the bar shows nothing of it: it asks whether to save first,
/// or it is narrow and says "Save" for both. Then a press is meant for what
/// stands there, and it counts.
#[gpui::test]
fn a_press_counts_while_the_bar_asks(cx: &mut TestAppContext) {
    a_press_counts_where_the_verbs_stay(false, cx);
}

#[gpui::test]
fn a_press_counts_in_a_narrow_bar(cx: &mut TestAppContext) {
    a_press_counts_where_the_verbs_stay(true, cx);
}

fn a_press_counts_where_the_verbs_stay(is_narrow: bool, cx: &mut TestAppContext) {
    let saved = Saved::with_a_file(cx);
    let app = &saved.app;
    if is_narrow {
        cx.update(|cx| ds::apply_choice(ThemeChoice::Light, TextSize::Large, None, cx));
        app.see(cx).simulate_resize(size(px(900.), px(600.)));
    }
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    std::fs::remove_file(saved.there()).expect("the file goes");
    saved.disk_works(false);
    app.keys(cx, "cmd-s");
    app.types_on(cx);
    if !is_narrow {
        app.goes_to_alarm(cx);
    }
    app.wait(cx, QUESTION_RESTS);
    app.with(cx, |view, _, _| {
        let editor = view.editor.as_ref().expect("open");
        assert_eq!(editor.narrow, Some(is_narrow));
        assert_eq!(editor.asks.is_some(), !is_narrow);
    });

    // The disk is back without the file.
    saved.disk_works(true);
    (app.state).update(cx, |state, cx| state.look_for_the_old_place(cx));
    cx.run_until_parked();
    app.with(cx, |view, _, _| {
        let editor = view.editor.as_ref().expect("open");
        assert!(editor.can_make_the_file_again);
    });
    app.tap(cx, if is_narrow { "cmd-s" } else { "escape" });
    app.with(cx, |view, _, _| {
        let editor = view.editor.as_ref().expect("open");
        assert!(editor.asks.is_none(), "the question is answered");
        assert_eq!(editor.touched, !is_narrow, "or the vault has it all");
    });
}

/// Without the folder nothing but the file coming back helps, so the page keeps
/// "Save again".
#[gpui::test]
fn the_page_saves_again_where_the_file_cannot_be_made(cx: &mut TestAppContext) {
    let saved = Saved::with_a_file(cx);
    let app = &saved.app;
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    saved.disk_works(false);
    app.keys(cx, "cmd-s");
    app.answers(cx, "escape");
    let (again, help) = (tr!("save.again"), tr!("save.what_to_do"));
    assert!(app.is_heard(cx, &again) && !app.is_heard(cx, &help));
    saved.disk_works(true);
    app.presses_the_notice(cx);
    assert_eq!(app.overlay(cx), Overlay::None);
    assert_eq!(app.unsaved(cx), 0);
    assert_eq!(saved.titles(), ["Alarm", "MailboxX", "Savings!"]);
}

/// The bar promises only what can happen. Where the same save never works
/// there is no button for it, and the keyboard is on "Close". Two versions of
/// an entry have to be chosen from first, and where only a copy helps the bar
/// leads to it.
#[gpui::test]
fn no_save_is_offered_where_none_can_work(cx: &mut TestAppContext) {
    use SaveTrouble::*;
    let app = failed(cx);
    let again = ["Discard", "Close", "Save again"];
    assert_eq!(app.verbs(cx), again);
    let hopeless = [CostQuestion, TooLarge, TooMuch];
    for trouble in hopeless {
        app.fails_because(cx, trouble);
        assert_eq!(app.verbs(cx), ["Discard", "Close"], "{trouble:?}");
        assert!(app.focus_of(cx, |focus| &focus.close), "{trouble:?}");
        assert!(app.at(cx, "fp-save-button").is_none(), "{trouble:?}");
        // The next reason is one that passes, and the button is back.
        app.fails_because(cx, NoRoom);
        assert_eq!(app.verbs(cx), again);
        assert!(app.focus_of(cx, |focus| &focus.save), "{trouble:?}");
    }
    for (trouble, leads_on) in [
        (BothChanged, "Choose…"),
        (ChangedElsewhere, "What to do"),
        (OtherKey, "What to do"),
    ] {
        app.fails_because(cx, trouble);
        assert_eq!(app.verbs(cx), ["Discard", "Close", leads_on]);
        assert!(app.focus_of(cx, |focus| &focus.save));
    }
}

/// Nobody has to note a password down: the form leads to the sheet with the
/// encrypted copy, by its button and by the shortcut, and stays open below it.
/// What was typed on goes into the vault first, or no copy would have it. Once
/// there is a copy the line over the fields says what comes next.
#[gpui::test]
fn the_form_leads_to_the_copy(cx: &mut TestAppContext) {
    let app = failed(cx);
    app.fails_because(cx, SaveTrouble::ChangedElsewhere);
    let hears = |words: SharedString, cx: &mut TestAppContext| {
        let said = heard::again(&mut app.see(cx));
        let mut said = said.iter().map(|it| format!("{} {}", it.name, it.value));
        said.any(|it| it.contains(&*words))
    };
    assert!(hears(tr!("save.next.changed_elsewhere"), cx));
    for key in ["enter", "cmd-s"] {
        app.wait(cx, QUESTION_RESTS);
        app.tap(cx, key);
        assert_eq!(app.overlay(cx), Overlay::NotSaved, "{key}");
        app.tap(cx, "escape");
        assert!(app.is_editing(cx) && app.overlay(cx) == Overlay::None);
        app.with(cx, |view, window, cx| {
            let editor = view.editor.as_ref().expect("open");
            editor.focus_the_next_step(window, cx);
        });
    }
    app.types_on(cx);
    assert_eq!(app.verbs(cx), ["Discard", "Close", "Save"]);

    app.state.update(cx, |state, cx| {
        state.pretend_a_copy_is_there("/nonexistent/Haushalt Kopie.kdbx", cx);
    });
    cx.run_until_parked();
    assert!(hears(tr!("save.next.copied"), cx));
    assert!(!hears(tr!("save.next.changed_elsewhere"), cx));
    // What is typed there since is in no copy, and the line says so as long as
    // it is there.
    let left_out = || tr!("save.copy.without_the_form");
    assert!(hears(left_out(), cx));
    app.tap(cx, "backspace");
    assert!(hears(tr!("save.next.copied"), cx) && !hears(left_out(), cx));
}

/// Two answers need a save whatever the file does: the one on leaving, and the
/// one to a field that was changed elsewhere as well. A vault that is too full
/// can have room again after a change in this form.
#[gpui::test]
fn what_is_asked_can_be_answered_after_any_failure(cx: &mut TestAppContext) {
    let app = failed(cx);
    app.fails_because(cx, SaveTrouble::TooLarge);
    app.types_on(cx);
    assert_eq!(app.verbs(cx), ["Discard", "Close", "Save again"]);
    app.fails_because(cx, SaveTrouble::CostQuestion);
    assert_eq!(app.verbs(cx), ["Discard", "Close"]);
    app.goes_to_alarm(cx);
    assert_eq!(app.verbs(cx), ["Discard", "Keep editing", "Save"]);
    app.answers(cx, "escape");
    app.with(cx, |view, window, cx| {
        let editor = view.editor.as_mut().expect("open");
        editor.questions = vec![asked_about(EntryField::Notes)];
        view.form_changed(window, cx);
    });
    assert_eq!(app.verbs(cx), ["Discard", "Close", "Save"]);
}

/// Whoever leaves an entry that was deleted elsewhere is told what a save does
/// there: it takes the entry out of the trash, or makes a new one.
#[gpui::test]
fn the_question_says_what_a_save_does_to_a_deleted_entry(cx: &mut TestAppContext) {
    let app = open(cx, family());
    let key = app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.state.update(cx, |state, cx| {
        state.delete_entry(key.as_str(), cx).expect("it is deleted");
    });
    cx.run_until_parked();
    app.keys(cx, "cmd-s");
    let save = "Restore and save";
    assert_eq!(app.verbs(cx), ["Cancel", save]);
    app.goes_to_alarm(cx);
    assert_eq!(app.verbs(cx), ["Discard", "Keep editing", save]);
    app.with(cx, |view, _, cx| {
        let editor = view.editor.as_mut().expect("open");
        editor.deleted = Some(Deleted::ForGood);
        cx.notify();
    });
    let save = "Save as a new entry";
    assert_eq!(app.verbs(cx), ["Discard", "Keep editing", save]);
}

fn asked_about(field: EntryField) -> FieldQuestion {
    FieldQuestion {
        field,
        theirs: None,
        removed_here: false,
        secret: false,
    }
}

/// "Save" does not wait for an answer to each field: it keeps what is in the
/// form. The line over the fields says so.
#[gpui::test]
fn several_changes_from_elsewhere_do_not_hold_a_save_up(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.with(cx, |view, window, cx| {
        let editor = view.editor.as_mut().expect("open");
        editor.questions = vec![
            asked_about(EntryField::Notes),
            asked_about(EntryField::Username),
        ];
        view.form_changed(window, cx);
    });
    let words = "2 fields were changed elsewhere too. If you save, your values are kept.";
    assert!(app.is_heard(cx, words));
}

/// Whoever types on and leaves is asked about that alone, and "Discard" takes
/// nothing else away. The bar that says that the save failed is about all of
/// it, and so is its "Discard".
#[gpui::test]
fn discard_on_the_way_out_keeps_what_was_saved(cx: &mut TestAppContext) {
    let app = failed(cx);
    app.types_on(cx);
    let alarm = app.goes_to_alarm(cx);
    assert!(app.is_heard(cx, "Save the new changes too?"));
    app.answers(cx, "cmd-backspace");
    assert!(!app.is_editing(cx));
    assert_eq!(app.shown(cx), Some(alarm));
    assert_eq!(app.titles(cx), SAVED);
    assert_eq!(app.unsaved(cx), 1, "it is tried again");

    app.edit_entry(cx, "MailboxX");
    app.leave_the_editor(cx);
    assert_eq!(app.titles(cx), ["Alarm", "Mailbox", "Savings"]);
    assert_eq!(app.unsaved(cx), 0);
}

/// It is the longest question the bar has. In German, with the largest text and
/// in the smallest window it is one line, and its answers are one row.
#[gpui::test]
fn the_question_about_the_rest_fits_the_smallest_window(cx: &mut TestAppContext) {
    let app = failed(cx);
    cx.update(|cx| ds::apply_choice(ThemeChoice::Light, TextSize::Large, None, cx));
    app.see(cx).simulate_resize(size(px(900.), px(600.)));
    shown_in::with(Language::German, || {
        app.types_on(cx);
        app.goes_to_alarm(cx);
        app.wait(cx, QUESTION_RESTS);
        assert!(app.is_heard(cx, "Auch die neuen Änderungen sichern?"));
        let mut at = |name| app.at(cx, name).expect(name);
        let (zone, question) = (at("fp-entry-zone"), at("fp-edit-question"));
        let (verbs, save) = (at("fp-edit-verbs"), at("fp-save-button"));
        for part in [question, verbs, save, at("fp-quiet-verb")] {
            assert!(part.left() >= zone.left() && part.right() <= zone.right());
            assert!(part.bottom() <= zone.bottom(), "{part:?} in {zone:?}");
        }
        assert!(!question.intersects(&verbs));
        assert!(question.size.height < save.size.height, "{question:?}");
        assert!(verbs.size.height < save.size.height * 2., "{verbs:?}");
    });
}

/// The same with an entry that the file has never had, and a lock. The vault
/// waits with what was saved into it, and the entry with what came after that.
#[gpui::test]
fn a_new_entry_waits_behind_the_lock(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.keys(cx, "cmd-n");
    app.typed(cx, "Dentist");
    app.keys(cx, "cmd-s");
    app.types_on(cx);
    app.keys(cx, "cmd-l");
    assert!(!app.is_open(cx) && !app.is_editing(cx));
    assert_eq!(app.unsaved(cx), 1);
    assert!(app.state.read_with(cx, |state, _| state.a_draft_waits()));
}

/// What a sync has put over the save is in the form alone, so all of it is
/// asked about. "Discard" leaves the vault as the sync has made it.
#[gpui::test]
fn discard_leaves_what_a_sync_has_brought(cx: &mut TestAppContext) {
    let app = failed(cx);
    app.a_sync_names_it_post(cx);
    app.goes_to_alarm(cx);
    assert!(app.is_heard(cx, "Save first?"));
    app.answers(cx, "cmd-backspace");
    assert!(!app.is_editing(cx));
    assert_eq!(app.titles(cx), ["Alarm", "Post", "Savings"]);
}

impl App {
    fn a_sync_names_it_post(&self, cx: &mut TestAppContext) {
        let mailbox = self.edited(cx).expect("the entry");
        self.state.update(cx, |state, cx| {
            let theirs = |fields: &mut EntryDraft| fields.title = "Post".into();
            state.pretend_a_sync_came(mailbox.as_str(), theirs, cx);
        });
        cx.run_until_parked();
        let state = self.form(cx, |form| form.state);
        assert_eq!(state, EditorState::Replaced { is_gone: false });
    }
}

/// The question goes when a sync comes, and the keyboard was on it. The next
/// step is "Save".
#[gpui::test]
fn a_sync_under_the_question_keeps_the_keyboard(cx: &mut TestAppContext) {
    let app = failed(cx);
    app.types_on(cx);
    app.goes_to_alarm(cx);
    assert!(app.focus_of(cx, |focus| &focus.keep));
    app.a_sync_names_it_post(cx);
    assert!(!app.asks_to_save(cx));
    assert_eq!(app.value(cx, EntryField::Title), "MailboxXY");
    assert!(app.focus_of(cx, |focus| &focus.save));
}

/// FerrisPass tries again by itself every few minutes. While that fails for
/// the reason that is there already, nobody is taken from their field, and a
/// question stays until somebody answers it.
#[gpui::test]
fn a_try_that_fails_again_disturbs_nobody(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.see(cx).simulate_resize(size(px(900.), px(600.)));
    app.edit_entry(cx, "NHQ 100");
    app.typed(cx, "X");
    app.keys(cx, "cmd-s");
    app.go(cx, EntryField::Notes);
    app.with(cx, |view, _, _| {
        let editor = view.editor.as_ref().expect("open");
        let end = -editor.scroll.max_offset().y;
        editor.scroll.set_offset(point(px(0.), end));
    });
    let offset = |cx: &mut TestAppContext| app.form(cx, |form| form.scroll.offset().y);
    let far_down = offset(cx);
    assert!(far_down < px(0.));
    // Nothing was typed yet, and then something was.
    for (at, typed) in ["", "a"].into_iter().enumerate() {
        app.typed(cx, typed);
        app.is_tried_again(cx);
        assert!(app.cursor_is_in(cx, EntryField::Notes), "number {at}");
        assert_eq!(offset(cx), far_down, "number {at}");
    }
    app.wants_another_vault(cx);
    assert!(app.asks_to_save(cx));
    app.is_tried_again(cx);
    assert!(app.asks_to_save(cx) && app.focus_of(cx, |focus| &focus.keep));
    // Whoever asks for the save hears that it failed, for the same reason too.
    app.answers(cx, "cmd-s");
    assert!(!app.chooses_a_vault(cx) && !app.asks_to_save(cx));
    assert!(app.focus_of(cx, |focus| &focus.save));
    assert_eq!(offset(cx), px(0.));
}

/// The same in a form that was opened after the save had failed: what is wrong
/// stands there from the start.
#[gpui::test]
fn a_try_that_fails_again_is_no_news_to_who_came_back(cx: &mut TestAppContext) {
    let app = failed(cx);
    app.answers(cx, "escape");
    assert!(!app.is_editing(cx));
    app.edit_entry(cx, "MailboxX");
    assert!(app.form(cx, |form| form.failure(None)).is_some());
    assert!(app.cursor_is_in(cx, EntryField::Title));
    app.is_tried_again(cx);
    assert!(app.cursor_is_in(cx, EntryField::Title));
}

/// Somebody types on and answers "Discard" while such a try runs, and waits
/// for it on the way elsewhere. It fails as before, and they are told.
#[gpui::test]
fn whoever_waits_for_a_try_hears_that_it_failed(cx: &mut TestAppContext) {
    let app = failed(cx);
    app.types_on(cx);
    let (mailbox, alarm) = (app.shown(cx), app.id(cx, "Alarm"));
    app.with(cx, |view, window, cx| {
        view.state.update(cx, |state, cx| state.save_on_request(cx));
        view.look_at_the_save(window, cx);
        view.pick(&alarm, window, cx);
        view.discard_changes(window, cx);
        assert!(view.is_editing() && !view.asks_to_save());
        window.focus(&view.list_focus, cx);
    });
    assert_eq!(app.shown(cx), mailbox);
    assert_eq!(app.value(cx, EntryField::Title), "MailboxX");
    assert!(
        app.form(cx, |form| form.then.is_none()),
        "nobody goes later"
    );
    assert!(app.focus_of(cx, |focus| &focus.save));
}

/// A value in an own field without a name is in no save, so the vault cannot
/// have it.
#[gpui::test]
fn a_value_without_a_name_is_asked_about_as_well(cx: &mut TestAppContext) {
    let app = failed(cx);
    app.add(cx, Addition::OwnField);
    let number = app.form(cx, |form| form.own.last().expect("the field").number);
    app.go(cx, Key::OwnValue(number));
    app.typed(cx, "4711");
    app.goes_to_alarm(cx);
    app.answers(cx, "escape");
    assert_eq!(app.input(cx, Key::OwnValue(number)), "4711");
}

impl App {
    /// Somebody answers "Discard" on the way elsewhere while FerrisPass tries
    /// the save again. That fails as before.
    fn discards_during_a_try(&self, cx: &mut TestAppContext) {
        let alarm = self.id(cx, "Alarm");
        self.with(cx, |view, window, cx| {
            view.state.update(cx, |state, cx| state.save_on_request(cx));
            view.look_at_the_save(window, cx);
            view.pick(&alarm, window, cx);
            assert!(view.asks_to_save());
            view.discard_changes(window, cx);
            assert!(view.is_editing() && !view.asks_to_save());
        });
        assert_eq!(self.value(cx, EntryField::Title), "MailboxX");
    }
}

/// The folder an entry was in went while a save of its move could not be
/// written. Giving up says where the entry stays, and no mark in the name of
/// that folder turns the sentence around.
#[gpui::test]
fn giving_up_says_where_the_entry_stays(cx: &mut TestAppContext) {
    let home = vault(|root| {
        folder(root, "Bank", |bank| {
            new("Savings").add(bank);
        });
        folder(root, "Har\u{202e}bor", |_| {});
    });
    let saved = Saved::open(cx, home);
    let app = &saved.app;
    app.edit_entry(cx, "Savings");
    let harbor = app.state.read_with(cx, |state, _| {
        let vault = state.open_vault().expect("open");
        vault.snapshot().root.groups[1].id.clone()
    });
    app.with(cx, |view, window, cx| {
        let editor = view.editor.as_mut().expect("open");
        editor.session.set_folder(&harbor);
        view.form_changed(window, cx);
    });
    saved.disk_works(false);
    app.keys(cx, "cmd-s");
    assert!(app.is_editing(cx));
    app.the_sync_does(cx, |database| {
        change_folder(database, "Bank", |bank| bank.remove());
    });
    app.leave_the_editor(cx);
    let words = tr!("editor.discard.folder_gone", folder = "Harbor");
    assert_eq!(app.says(cx), Some(words));
}

/// A password is rolled, and that save fails. By the time one works, nothing
/// is left that has a button on the page. The keyboard is not on it.
#[gpui::test]
fn the_keyboard_is_on_no_button_that_is_not_there(cx: &mut TestAppContext) {
    let safe = vault(|root| {
        new("Safe")
            .login("", "pw-safe")
            .notes("Behind the shelf")
            .add(root);
    });
    let saved = Saved::open(cx, safe);
    let app = &saved.app;
    app.edit_entry(cx, "Safe");
    app.with(cx, |view, window, cx| view.roll(window, cx));
    saved.disk_works(false);
    app.keys(cx, "cmd-s");
    assert!(app.is_editing(cx));
    app.with(cx, |view, window, cx| {
        let editor = view.editor.as_mut().expect("open");
        editor.session.set_text(EntryField::Password, "");
        view.form_changed(window, cx);
    });
    saved.disk_works(true);
    app.wait(cx, QUESTION_RESTS);
    app.keys(cx, "cmd-s");
    assert!(!app.is_editing(cx));
    assert!(app.at(cx, "fp-main-action").is_none());
    assert!(app.keyboard_is_on_something(cx));
}

/// The vault refuses a folder that is gone. Once that is given up, the line says
/// again why the save before it is not in the file.
#[gpui::test]
fn a_refusal_goes_with_what_was_refused(cx: &mut TestAppContext) {
    let app = failed(cx);
    let failure = app.form(cx, |form| form.failure(None)).expect("the reason");
    app.with(cx, |view, window, cx| {
        let editor = view.editor.as_mut().expect("open");
        editor.session.set_folder("no folder");
        view.form_changed(window, cx);
    });
    app.answers(cx, "cmd-s");
    let refusal = app
        .form(cx, |form| form.failure(None))
        .expect("the refusal");
    assert_ne!(refusal, failure);
    app.discards_during_a_try(cx);
    assert_eq!(app.form(cx, |form| form.failure(None)), Some(failure));
}

/// So does everything else that is only about what was typed.
#[gpui::test]
fn nothing_is_left_of_what_was_given_up(cx: &mut TestAppContext) {
    let app = failed(cx);
    app.types_on(cx);
    let password = EntryField::Password;
    app.with(cx, |view, _, _| {
        let editor = view.editor.as_mut().expect("open");
        let old = || "old".to_string().into();
        editor.odd_date = Some(old());
        editor.refused = Some("old".into());
        editor.before_roll = Some(old());
        editor.rolled_last = true;
        editor.replaced = Some((password.clone().into(), old()));
        editor.questions = vec![FieldQuestion {
            field: password.clone(),
            theirs: None,
            removed_here: false,
            secret: true,
        }];
        editor.deleted = Some(Deleted::ForGood);
        editor.judged = vec![Editor::name()];
        editor.shown = Some(password.clone().into());
        editor.other_shown = Some(password);
        editor.made_in_the_list = true;
    });
    app.discards_during_a_try(cx);
    let left = app.form(cx, |form| {
        [
            ("touched", form.touched),
            ("odd_date", form.odd_date.is_some()),
            ("judged", !form.judged.is_empty()),
            ("refused", form.refused.is_some()),
            ("questions", !form.questions.is_empty()),
            ("deleted", form.deleted.is_some()),
            ("replaced", form.replaced.is_some()),
            ("before_roll", form.before_roll.is_some()),
            ("rolled_last", form.rolled_last),
            ("shown", form.shown.is_some()),
            ("other_shown", form.other_shown.is_some()),
            ("made_in_the_list", form.made_in_the_list),
        ]
    });
    let left = left.into_iter().filter(|(_, is_left)| *is_left);
    assert_eq!(left.map(|(name, _)| name).collect::<Vec<_>>(), [""; 0]);
}

/// An entry without an address, which a name could come from.
fn mailbox(cx: &mut TestAppContext) -> App {
    let mailbox = vault(|root| {
        new("Mailbox").login("nora@example.org", "pw").add(root);
    });
    open(cx, mailbox)
}

impl App {
    fn empties_the_name(&self, cx: &mut TestAppContext) {
        self.go(cx, EntryField::Title);
        self.keys(cx, "cmd-a backspace");
        assert_eq!(self.value(cx, EntryField::Title), "");
    }
}

/// Without a name nothing is saved, and what is asked waits for its own
/// answer.
#[gpui::test]
fn a_missing_name_answers_no_question(cx: &mut TestAppContext) {
    let app = mailbox(cx);
    let key = app.edit_entry(cx, "Mailbox");
    app.typed(cx, "1");
    app.go(cx, EntryField::Username);
    app.typed(cx, "1");
    app.edit(cx, &key, |mine| {
        mine.title = "Post".into();
        mine.username = "elsewhere".into();
    });
    app.keys(cx, "cmd-s");
    let asked = |cx: &mut TestAppContext| app.form(cx, |form| form.questions.len());
    assert_eq!(asked(cx), 2);
    app.empties_the_name(cx);
    app.answers(cx, "cmd-s");
    assert_eq!(asked(cx), 2);
    assert_eq!(app.titles(cx), ["Post"]);
    // The other name fills the empty one.
    app.wait(cx, QUESTION_RESTS);
    app.with(cx, |view, window, cx| {
        let other = Answer::TakeOther(EntryField::Title);
        view.answer(other, None, window, cx);
    });
    assert_eq!(app.value(cx, EntryField::Title), "Post");
    app.answers(cx, "cmd-s");
    assert_eq!(asked(cx), 0);
}

/// Nor does one that was deleted come back without a name.
#[gpui::test]
fn a_missing_name_brings_nothing_back(cx: &mut TestAppContext) {
    let app = mailbox(cx);
    let key = app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app.state.update(cx, |state, cx| {
        state.delete_entry(key.as_str(), cx).expect("it is deleted");
    });
    cx.run_until_parked();
    app.keys(cx, "cmd-s");
    let is_asked = |cx: &mut TestAppContext| app.form(cx, |form| form.deleted.is_some());
    assert!(is_asked(cx));
    app.empties_the_name(cx);
    app.answers(cx, "cmd-s");
    assert!(is_asked(cx) && app.in_trash(cx, &key) == Some(true));
    app.typed(cx, "Mine");
    app.answers(cx, "cmd-s");
    assert!(!is_asked(cx));
    assert_eq!(app.in_trash(cx, &key), Some(false));
    assert_eq!(app.titles(cx), ["Mine"]);
}
