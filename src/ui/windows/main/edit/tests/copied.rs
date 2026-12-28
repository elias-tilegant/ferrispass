//! What the form gives away before it is saved. A new password has to be on the
//! website first: until it is there, the vault has the one that counts.

use std::time::Duration;

use gpui::{EntityInputHandler as _, point, px};

use super::*;
use crate::app::EditorState;
use crate::app::editor::EditKind;
use crate::app::kinds::{KEY_CVV, KEY_NUMBER, KEY_PIN};
use crate::app::services::settings::change_in_memory;
use crate::ui::ds::components::main_window::heard;
use crate::ui::vm::main::FieldId;
use crate::ui::windows::main::copy::Face;
use crate::ui::windows::main::list::Says;
use crate::ui::windows::main::tests::consultant;

const PASSWORD: EntryField = EntryField::Password;

fn extra(name: &str) -> Key {
    EntryField::Extra(name.into()).into()
}

impl App {
    /// Goes to the button at a field with the keyboard and presses it.
    fn press_copy(&self, cx: &mut TestAppContext, key: impl Into<Key>) {
        let key = key.into();
        let button = self.form(cx, |form| {
            form.at(&key).expect("the field").ends.copy.clone()
        });
        self.with(cx, |_, window, cx| window.focus(&button, cx));
        self.tap(cx, "space");
    }

    /// Whether the button at a field has a check.
    fn has_a_check(&self, cx: &mut TestAppContext, key: impl Into<Key>) -> bool {
        let key = key.into();
        self.view.read_with(cx, |view, _| {
            let editor = view.editor.as_ref().expect("the editor is open");
            view.has_copied(editor, &key)
        })
    }

    fn the_head_says_it(&self, cx: &mut TestAppContext) -> bool {
        self.view.read_with(cx, |view, cx| {
            matches!(view.says(cx), Some(Says::Copied(..)))
        })
    }

    fn can_copy(&self, cx: &mut TestAppContext, key: impl Into<Key>) -> bool {
        let key = key.into();
        self.form(cx, |form| form.copies(&key))
    }
}

impl App {
    /// Whether these words are on the screen for VoiceOver.
    fn has_words(&self, cx: &mut TestAppContext, words: &str) -> bool {
        let heard = heard::again(&mut self.see(cx));
        let mut texts = heard.iter().flat_map(|node| node.texts());
        texts.any(|text| text.contains(words))
    }

    /// After a save that failed the bar says what "Discard" would take away.
    fn warns_of_discard(&self, cx: &mut TestAppContext) -> bool {
        assert!(self.is_editing(cx) && !self.asks_to_save(cx));
        let says = self.at(cx, "fp-edit-knowing").is_some();
        let words = "You copied the new password. If it is already in use, do not discard it.";
        assert_eq!(self.has_words(cx, words), says);
        says
    }

    /// The question on leaving says that the new password may count already.
    fn asks_about_the_copy(&self, cx: &mut TestAppContext) -> bool {
        self.wait(cx, QUESTION_RESTS);
        self.keys(cx, "escape");
        assert!(self.asks_to_save(cx));
        let says = self.at(cx, "fp-edit-knowing").is_some();
        let words = "? You copied the new password. If it is already in use, save it here.";
        assert_eq!(
            self.has_words(cx, words),
            says,
            "in one go with the question"
        );
        self.with(cx, |view, window, cx| view.keep_editing(window, cx));
        says
    }
}

/// The button copies what is in the field at that moment, hidden or not, long
/// before the vault has it, and the copy is cleared like every other.
#[gpui::test]
fn a_new_password_is_copied_before_it_is_saved(cx: &mut TestAppContext) {
    let app = open(cx, family());
    cx.update(|cx| {
        change_in_memory(cx, |settings| settings.clipboard_clear_secs = Some(12));
    });
    app.edit_entry(cx, "Mailbox");
    app.press_copy(cx, PASSWORD);
    assert_eq!(app.copied().as_deref(), Some("pw-mail"), "the one it has");
    assert!(app.form(cx, |form| !form.shows(&PASSWORD.into())), "hidden");

    app.with(cx, |view, window, cx| view.roll(window, cx));
    assert!(!app.has_a_check(cx, PASSWORD), "that was the other one");
    let rolled = app.value(cx, PASSWORD);
    app.press_copy(cx, PASSWORD);
    assert!(app.copied().as_ref() == Some(&rolled) && rolled != "pw-mail");
    assert!(app.has_a_check(cx, PASSWORD) && app.the_head_says_it(cx));
    assert!(app.is_editing(cx) && !app.asks_to_save(cx));

    app.wait(cx, Duration::from_secs(13));
    assert_eq!(app.copied(), None, "after the time of the settings");
    assert!(!app.has_a_check(cx, PASSWORD));
}

/// ⇧⌘C does the same from anywhere in the form, also from the field itself and
/// under the list of the rules.
#[gpui::test]
fn the_key_copies_the_password_of_the_form(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.keys(cx, "cmd-shift-c");
    assert_eq!(app.copied().as_deref(), Some("pw-mail"));
    app.go(cx, PASSWORD);
    app.typed(cx, "typed-1");
    app.keys(cx, "cmd-shift-c");
    assert_eq!(app.copied().as_deref(), Some("typed-1"));
    assert!(app.cursor_is_in(cx, PASSWORD), "somebody goes on there");
    app.typed(cx, "2");
    assert!(!app.has_a_check(cx, PASSWORD));

    app.with(cx, |view, window, cx| view.open_rule(Some(0), window, cx));
    app.with(cx, |view, window, cx| view.roll(window, cx));
    app.keys(cx, "cmd-shift-c");
    let rolled = app.value(cx, PASSWORD);
    assert!(app.copied().as_ref() == Some(&rolled));

    // There is nothing to copy, and the clipboard keeps what it has.
    app.leave_the_editor(cx);
    app.keys(cx, "cmd-n");
    app.keys(cx, "cmd-shift-c");
    assert!(app.copied().as_ref() == Some(&rolled));
    assert!(app.says(cx).is_some(), "it says so");
    app.go(cx, PASSWORD);
    app.typed(cx, "first");
    app.keys(cx, "cmd-shift-c");
    assert_eq!(app.copied().as_deref(), Some("first"), "of no entry yet");
}

/// Every secret has the button but the key for one-time codes, which the page of
/// an entry does not give away either.
#[gpui::test]
fn every_secret_but_the_key_for_codes_can_be_copied(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Savings");
    let own = app.form(cx, |form| {
        let hidden = form.own.iter().find(|own| own.name == "Phone PIN");
        Key::OwnValue(hidden.expect("the field").number)
    });
    let open_one = app.form(cx, |form| {
        let shown = form.own.iter().find(|own| own.name == "Branch");
        Key::OwnValue(shown.expect("the field").number)
    });
    assert!(app.can_copy(cx, PASSWORD) && app.can_copy(cx, own.clone()));
    for key in [
        EntryField::OneTimeCode.into(),
        EntryField::Username.into(),
        open_one,
    ] {
        assert!(!app.can_copy(cx, key));
    }
    app.press_copy(cx, own.clone());
    assert_eq!(app.copied().as_deref(), Some("0000"));
    assert!(app.has_a_check(cx, own));
}

/// The numbers of a card have the button too, and the key means the one that it
/// means on its page.
#[gpui::test]
fn the_numbers_of_a_card_can_be_copied(cx: &mut TestAppContext) {
    let card = vault(|root| {
        new("Bank card")
            .field(KEY_NUMBER, "0000111122223333")
            .secret(KEY_PIN, "0815")
            .secret(KEY_CVV, "123")
            .add(root);
    });
    let app = open(cx, card);
    app.edit_entry(cx, "Bank card");
    for (name, value) in [
        (KEY_NUMBER, "0000111122223333"),
        (KEY_PIN, "0815"),
        (KEY_CVV, "123"),
    ] {
        app.press_copy(cx, extra(name));
        assert_eq!(app.copied().as_deref(), Some(value));
    }
    app.keys(cx, "cmd-shift-c");
    assert_eq!(app.copied().as_deref(), Some("0815"), "as on its page");
}

/// A value of the form may never get into the vault, so the page of the entry
/// does not say that its own was copied.
#[gpui::test]
fn the_page_says_nothing_of_a_copy_from_the_form(cx: &mut TestAppContext) {
    let app = open(cx, family());
    let key = app.edit_entry(cx, "Mailbox");
    app.with(cx, |view, window, cx| view.roll(window, cx));
    app.keys(cx, "cmd-shift-c");
    assert!(app.the_head_says_it(cx));
    app.leave_the_editor(cx);
    assert_eq!(app.shown(cx).as_ref(), Some(&key));
    let at_the_field = app.view.read_with(cx, |view, _| {
        view.copy_at(&key, &FieldId::Password, None).0 != Face::Nothing
    });
    assert!(!at_the_field, "the page has another password");
    assert!(app.the_head_says_it(cx), "the clipboard still has it");
}

/// The order that locks nobody out: the form says to copy the new one, to change
/// it there and to save it here last, and the page asks once it is saved.
#[gpui::test]
fn the_form_and_the_page_have_one_order(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    app.edit_entry(cx, "Mailbox");
    app.with(cx, |view, window, cx| view.roll(window, cx));
    assert!(app.has_words(
        cx,
        "Copy the new one and change it on the website. Save it here after that."
    ));
    app.keys(cx, "cmd-s");
    app.wait(cx, Duration::from_secs(1));
    assert!(!app.is_editing(cx));
    assert!(app.has_words(cx, "Did you change it on the website too?"));
}

/// An accent that waits for its letter counts for a copy as it does for a save.
/// Otherwise the website gets another password than the vault.
#[gpui::test]
fn a_copy_has_what_a_save_takes(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    for (by_key, typed) in [(true, "test"), (false, "more")] {
        let key = app.edit_entry(cx, "Mailbox");
        app.go(cx, PASSWORD);
        app.typed(cx, typed);
        app.compose(cx, PASSWORD, |state, window, cx| {
            state.replace_and_mark_text_in_range(None, "^", None, window, cx);
        });
        app.with(cx, |view, window, cx| match by_key {
            true => view.copy_in_form_by_key(window, cx),
            false => view.copy_in_form(&PASSWORD.into(), window, cx),
        });
        let copied = app.copied().expect("the new one");
        assert_eq!(copied, format!("{typed}^"));
        assert!(app.has_a_check(cx, PASSWORD), "it is the one in the field");
        app.keys(cx, "cmd-s");
        app.wait(cx, Duration::from_secs(1));
        assert!(!app.is_editing(cx));
        let file = saved.in_file();
        let now = file.password_for_entry(key.as_str()).expect("a password");
        assert!(*now == copied, "one text in both places");
    }
}

/// Somebody has made another kind of a login. Its password stays in the form and
/// has a field there, so the key never copies what nobody sees.
#[gpui::test]
fn the_key_copies_what_a_field_shows(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    for kind in EditKind::ALL {
        app.with(cx, |view, window, cx| {
            let editor = view.editor.as_mut().expect("the editor is open");
            editor.session.set_kind(kind);
            view.form_changed(window, cx);
            view.roll(window, cx);
        });
        assert!(app.at(cx, "fp-edit-line").is_some());
        assert!(
            app.form(cx, |form| form.is_shown(&PASSWORD.into())),
            "{kind:?}"
        );
        app.keys(cx, "cmd-shift-c");
        assert_eq!(app.copied(), Some(app.value(cx, PASSWORD)), "{kind:?}");
    }
}

/// Whoever has copied the new password may have it on the website already, and
/// "Discard" would leave it nowhere. The question on leaving says so, also once
/// the clipboard is empty, and only for a password that would go.
#[gpui::test]
fn the_question_knows_of_a_copied_password(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    cx.update(|cx| {
        change_in_memory(cx, |settings| settings.clipboard_clear_secs = Some(12));
    });
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "!");
    app.keys(cx, "cmd-shift-c");
    assert!(!app.asks_about_the_copy(cx), "that one is in the vault");
    app.with(cx, |view, window, cx| view.roll(window, cx));
    assert!(!app.asks_about_the_copy(cx), "nobody has it yet");
    app.keys(cx, "cmd-shift-c");
    assert!(app.asks_about_the_copy(cx));
    app.wait(cx, Duration::from_secs(13));
    assert_eq!(app.copied(), None);
    assert!(app.asks_about_the_copy(cx), "it can be on the website");

    // Another one has its place, and then it is back.
    app.with(cx, |view, window, cx| view.roll(window, cx));
    assert!(!app.asks_about_the_copy(cx));
    app.keys(cx, "cmd-shift-c");
    assert!(app.asks_about_the_copy(cx));

    // The vault has it after a save, whether the file does or not. To somebody
    // who leaves "Discard" is only about what was typed since.
    saved.disk_works(false);
    app.keys(cx, "cmd-s");
    app.wait(cx, Duration::from_secs(1));
    assert!(app.is_editing(cx), "it did not get into the file");
    app.go(cx, EntryField::Title);
    app.typed(cx, "?");
    app.wait(cx, QUESTION_RESTS);
    app.keys(cx, "escape");
    assert!(app.asks_to_save(cx));
    assert!(app.at(cx, "fp-edit-knowing").is_none(), "it stays there");
    saved.disk_works(true);
}

/// After a save that failed "Discard" goes back to the file, which never got the
/// new password. The bar says so for one that was copied, before the save or after
/// it, and also while FerrisPass tries again: the fields below would jump.
#[gpui::test]
fn a_failed_save_says_what_discard_takes(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    app.edit_entry(cx, "Mailbox");
    app.with(cx, |view, window, cx| view.roll(window, cx));
    saved.disk_works(false);
    app.keys(cx, "cmd-s");
    assert!(!app.warns_of_discard(cx), "nobody has it yet");
    app.keys(cx, "cmd-shift-c");
    assert!(app.warns_of_discard(cx), "only the open vault has it");

    let vault = app.state.read_with(cx, |state, _| state.unsaved_vaults());
    let vault = vault.into_iter().next().expect("a vault that waits");
    app.state.update(cx, |state, cx| {
        state.save_unsaved_vault(vault, cx);
    });
    assert_eq!(app.form(cx, |form| form.state), EditorState::OnItsWay);
    assert!(app.at(cx, "fp-edit-knowing").is_some(), "it stays there");
    cx.run_until_parked();
    assert!(app.warns_of_discard(cx));

    // Another one is typed over it. "Discard" takes away both.
    app.go(cx, PASSWORD);
    app.typed(cx, "other");
    assert!(app.warns_of_discard(cx));
    assert!(
        !app.asks_about_the_copy(cx),
        "the vault keeps the copied one"
    );
    app.keys(cx, "cmd-shift-c");
    assert!(app.asks_about_the_copy(cx), "and this one is only here");
    saved.disk_works(true);
}

/// The password of the file is no new one, whatever was saved over it and never
/// got there.
#[gpui::test]
fn the_password_of_the_file_is_not_new(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    app.edit_entry(cx, "Mailbox");
    app.with(cx, |view, window, cx| view.roll(window, cx));
    saved.disk_works(false);
    app.keys(cx, "cmd-s");
    app.go(cx, PASSWORD);
    app.typed(cx, "pw-mail");
    app.keys(cx, "cmd-shift-c");
    assert_eq!(app.copied().as_deref(), Some("pw-mail"));
    assert!(!app.warns_of_discard(cx));
    assert!(!app.asks_about_the_copy(cx));
    saved.disk_works(true);
}

/// Somebody copies the new password, saves it and types on. They discard that
/// while the save is on its way, and it fails: the copied one is still only here.
#[gpui::test]
fn discarding_the_rest_forgets_no_copy(cx: &mut TestAppContext) {
    let saved = Saved::open(cx, family());
    let app = &saved.app;
    app.edit_entry(cx, "Mailbox");
    app.with(cx, |view, window, cx| view.roll(window, cx));
    app.keys(cx, "cmd-shift-c");
    let alarm = app.id(cx, "Alarm");
    saved.disk_works(false);
    app.with(cx, |view, window, cx| {
        view.answer(Answer::Save, None, window, cx);
        view.type_the_name("Y", window, cx);
        view.pick(&alarm, window, cx);
        assert!(view.asks_to_save());
        view.discard_changes(window, cx);
        assert!(!view.asks_to_save());
    });
    assert!(app.warns_of_discard(cx));
    saved.disk_works(true);
}

/// What the window keeps of a copy can be compared by the form that made it and by
/// no other one, so nothing that is left after it says anything about a password.
#[gpui::test]
fn a_copy_says_nothing_to_another_form(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.keys(cx, "cmd-shift-c");
    assert!(app.has_a_check(cx, PASSWORD));
    app.leave_the_editor(cx);
    app.edit_entry(cx, "Mailbox");
    assert_eq!(app.copied(), Some(app.value(cx, PASSWORD)));
    assert!(!app.has_a_check(cx, PASSWORD) && app.the_head_says_it(cx));
}

/// The answers are the ones of every question, and one is enough.
#[gpui::test]
fn a_copied_password_can_be_discarded(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.edit_entry(cx, "Mailbox");
    app.with(cx, |view, window, cx| view.roll(window, cx));
    app.keys(cx, "cmd-shift-c");
    assert!(app.asks_about_the_copy(cx));
    app.wait(cx, QUESTION_RESTS);
    app.keys(cx, "escape");
    app.answers(cx, "cmd-backspace");
    assert!(!app.is_editing(cx) && !app.asks_to_save(cx));
}

/// The hint under a new password leads to where it has to be changed: to the
/// address in the form, which the vault may not have yet. The form stays.
#[gpui::test]
fn the_hint_opens_the_website(cx: &mut TestAppContext) {
    let app = open(cx, family());
    let word = tr!("main.action.open_website");
    let key = app.edit_entry(cx, "Mailbox");
    assert!(!app.has_words(cx, &word), "there is no new password yet");
    app.go(cx, EntryField::Url);
    app.keys(cx, "cmd-a");
    app.typed(cx, "https://new.example/me");
    app.with(cx, |view, window, cx| view.roll(window, cx));
    let rolled = app.value(cx, PASSWORD);
    assert!(app.has_words(cx, &word));
    let offers = app.at(cx, "fp-edit-offers").expect("the button");
    app.click(cx, point(offers.left() + px(24.), offers.bottom() - px(8.)));
    assert_eq!(cx.opened_url().as_deref(), Some("https://new.example/me"));
    assert!(app.is_editing(cx) && !app.asks_to_save(cx));
    assert_eq!(app.edited(cx), Some(key));
    assert!(app.value(cx, PASSWORD) == rolled);
    assert_eq!(app.value(cx, EntryField::Url), "https://new.example/me");

    // The list of the rule is there instead, and nothing moves under it.
    let below = app.at(cx, "fp-edit-offers").expect("the room").size;
    app.with(cx, |view, window, cx| view.open_rule(Some(0), window, cx));
    assert!(!app.has_words(cx, &word));
    assert_eq!(app.at(cx, "fp-edit-offers").expect("the room").size, below);
    app.with(cx, |view, window, cx| view.open_rule(None, window, cx));

    // An address that the app does not open has no button.
    app.go(cx, EntryField::Url);
    app.keys(cx, "cmd-a");
    app.typed(cx, "smb://files.example");
    assert!(!app.has_words(cx, &word));

    // A new entry asks whether there is an account already.
    app.leave_the_editor(cx);
    app.keys(cx, "cmd-n");
    app.with(cx, |view, window, cx| view.roll(window, cx));
    assert!(!app.has_words(cx, &word), "it has no address");
    app.go(cx, EntryField::Url);
    app.typed(cx, "shop.example");
    assert!(app.has_words(cx, &word));
}

/// A vault that keeps no earlier versions leads there as well. In that one the old
/// password is gone after saving, so it matters most.
#[gpui::test]
fn the_hint_opens_the_website_without_versions(cx: &mut TestAppContext) {
    let app = open(cx, family());
    app.the_sync_does(cx, |database| database.meta.history_max_items = Some(0));
    let word = tr!("main.action.open_website");
    app.edit_entry(cx, "Mailbox");
    app.with(cx, |view, window, cx| view.roll(window, cx));
    let lost = "because this vault does not keep the old one.";
    assert!(app.has_words(cx, lost) && app.has_words(cx, &word));
    let offers = app.at(cx, "fp-edit-offers").expect("the button");
    app.click(cx, point(offers.left() + px(40.), offers.bottom() - px(8.)));
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://mail.example.org/")
    );
    assert!(app.is_editing(cx) && !app.asks_to_save(cx));

    // Under the open list of the rule nobody can press it.
    app.with(cx, |view, window, cx| view.open_rule(Some(0), window, cx));
    assert!(!app.has_words(cx, &word));
    assert_eq!(
        app.at(cx, "fp-edit-offers").map(|at| at.size),
        Some(offers.size)
    );
}

/// Quick Access signs in to a system with the password that is saved, so its form
/// does not lead there.
#[gpui::test]
fn the_hint_of_a_system_opens_nothing(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.edit_entry(cx, "NHP 100");
    app.with(cx, |view, window, cx| view.roll(window, cx));
    assert!(app.has_words(cx, "Copy the new one and change it in NHP 100."));
    assert!(!app.has_words(cx, &tr!("main.action.open_website")));
    assert!(app.at(cx, "fp-edit-offers").is_none());
}
