//! The lock screen of a file that was there before: what a lock and another
//! file take away, where the caret is, and what goes with the password.

use super::*;
use crate::app::services::settings::{SettingsStore, keep_in_memory};
use crate::app::unlock::failure::UnlockFailure;
use crate::keepass::create::create_vault;
use crate::keepass::damaged_files::{PASSWORD, file_with_an_unreadable_color};
use crate::keepass::limits::{Argon2Variant, KdfCost};
use crate::platform::open_panel::fake as open_panel;

/// More than FerrisPass accepts without asking.
const COST: KdfCost = KdfCost {
    variant: Argon2Variant::Argon2id,
    memory: 1024 * 1024 * 1024,
    iterations: 40,
    parallelism: 4,
};

impl Start {
    /// Opens `file` in the Finder.
    fn opens(&self, cx: &mut TestAppContext, file: &Path) {
        cx.update(|cx| incoming::open(file.to_path_buf(), cx));
        cx.run_until_parked();
        self.on(cx, Step::Unlock);
    }

    fn pending(&self, cx: &mut TestAppContext) -> (Option<PathBuf>, Option<PathBuf>) {
        let file = |state: &AppState, _: &App| state.pending_unlock_path();
        (self.state.read_with(cx, file), self.key_file(cx))
    }

    fn sends(&self, cx: &mut TestAppContext, password: &str) {
        self.type_text(cx, password);
        self.keys(cx, "enter");
        cx.run_until_parked();
    }

    /// The one under the field. Letters are wider in a test than in the app,
    /// so the page is longer.
    fn presses_the_verb(&self, cx: &mut TestAppContext) {
        self.see(cx).simulate_resize(size(px(460.), px(900.)));
        self.click(cx, "fp-quiet-verb");
    }

    fn error(&self, cx: &mut TestAppContext) -> Option<UnlockFailure> {
        self.state
            .read_with(cx, |state, _| state.unlock_prompt()?.error)
    }

    /// The way it is after some tries: a password that can be read, wrong
    /// ones before it, and a key file.
    fn try_a_little(&self, cx: &mut TestAppContext) {
        self.type_text(cx, "regen tuba");
        self.with(cx, |view, window, cx| {
            view.lock.wrong_passwords = 3;
            view.lock
                .password
                .update(cx, |field, cx| field.set_masked(false, window, cx));
            view.use_key_file(Some(home().join("anything.keyx")), window, cx);
        });
        assert_eq!(self.secrets(cx), ["", "", "regen tuba"]);
    }

    #[track_caller]
    fn begins_anew(&self, cx: &mut TestAppContext, file: &Path) {
        self.on(cx, Step::Unlock);
        assert_eq!(self.secrets(cx), ["", "", ""]);
        assert_eq!(self.pending(cx), (Some(file.to_path_buf()), None));
        let (is_covered, wrong_passwords) = self.view.read_with(cx, |view, cx| {
            let field = view.lock.password.read(cx);
            (field.presentation().is_masked(), view.lock.wrong_passwords)
        });
        assert!(is_covered, "the next password would be read by everybody");
        assert_eq!(wrong_passwords, 0);
        assert!(self.password_has_the_caret(cx));
        assert!(holds(cx), "other programs see the keys");
    }
}

/// The page stays, since the file is still the one to open. What was typed
/// does not.
#[gpui::test]
fn a_lock_empties_the_lock_screen(cx: &mut TestAppContext) {
    let app = start(cx);
    let file = no_vault("Gesperrt");
    app.opens(cx, &file);
    app.try_a_little(cx);
    cx.update(|cx| lock_all(LockReason::Session, cx));
    cx.run_until_parked();
    app.begins_anew(cx, &file);
}

/// Another file comes while the first one still opens, or right after the answer
/// for it was there. Nobody has typed a wrong password for that one.
#[gpui::test]
fn a_wrong_password_counts_for_its_own_file_alone(cx: &mut TestAppContext) {
    use crate::ui::ds::components::ferris::drawings;
    let app = start(cx);
    fs::create_dir_all(home()).unwrap();
    let file = home().join("Zuerst.kdbx");
    create_vault(&file, "Zuerst", String::from(PASSWORD).into()).expect("a vault");
    for answered in [false, true] {
        app.opens(cx, &file);
        app.type_text(cx, "not this one");
        // Nothing goes on by itself after this.
        let send = |_, window: &mut Window, cx: &mut App| {
            app.view.update(cx, |view, cx| view.unlock(window, cx));
        };
        cx.update_window(app.window, send).expect("the window");
        while answered && app.error(cx).is_none() {
            assert!(cx.executor().tick(), "there is no answer");
        }
        let other = no_vault("Danach");
        app.opens(cx, &other);
        app.begins_anew(cx, &other);
        assert!(drawings::asleep());
    }
}

/// What the pointer has set off over one file does not go on over the next one,
/// also if both are no vault.
#[gpui::test]
fn ferris_moves_for_one_file_alone(cx: &mut TestAppContext) {
    use crate::ui::ds::components::{FerrisMoment, Snag};
    let app = start(cx);
    let [first, next] = ["Zuerst", "Danach"].map(no_vault);
    app.opens(cx, &first);
    app.sends(cx, PASSWORD);
    assert_eq!(app.error(cx), Some(UnlockFailure::NotAVault));
    let is_still = || {
        FerrisMoment::beside("", Snag::Shut)
            .on_the_ground()
            .rests_there()
    };
    assert!(is_still());
    let him = app.see(cx).debug_bounds("fp-ferris").expect("him").center();
    app.see(cx)
        .simulate_mouse_move(him, None, Modifiers::none());
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    app.see(cx)
        .update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    assert!(!is_still(), "the pointer sets him off");
    cx.update(|cx| {
        incoming::open(next, cx);
        app.state.update(cx, |state, cx| {
            state.set_unlock_error(UnlockFailure::NotAVault, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(app.error(cx), Some(UnlockFailure::NotAVault));
    assert!(is_still(), "he goes on over another file");
}

/// It is not called a wrong password. The field stays, because the page says
/// to put a good copy back, and that one opens here.
#[gpui::test]
fn a_damaged_file_says_so_and_a_good_copy_opens(cx: &mut TestAppContext) {
    let app = start(cx);
    let copy = home().join("Gute Kopie.kdbx");
    fs::create_dir_all(home()).unwrap();
    create_vault(&copy, "Beschädigt", String::from(PASSWORD).into()).expect("a good copy");
    let file = no_vault("Beschädigt");
    fs::write(&file, file_with_an_unreadable_color("a word from inside")).unwrap();
    app.opens(cx, &file);
    app.sends(cx, PASSWORD);
    assert_eq!(app.error(cx), Some(UnlockFailure::Damaged));
    app.on(cx, Step::Unlock);
    let wrong = app.view.read_with(cx, |view, _| view.lock.wrong_passwords);
    assert_eq!(wrong, 0);

    fs::copy(&copy, &file).unwrap();
    app.sends(cx, PASSWORD);
    let is_open = |state: &AppState, _: &App| state.is_unlocked_path(&file);
    assert!(app.state.read_with(cx, is_open));
}

/// The Ferris on this page answers as the one of the main window does: he says
/// no, keeps an eye open and sleeps on with the first key. The caret is in the
/// field all the time.
#[gpui::test]
fn ferris_answers_the_password_here_too(cx: &mut TestAppContext) {
    use crate::ui::ds::components::ferris::drawings;
    let app = start(cx);
    cx.update(|cx| cx.set_reduce_motion(false));
    fs::create_dir_all(home()).unwrap();
    let file = home().join("Sagt nein.kdbx");
    create_vault(&file, "Sagt nein", String::from(PASSWORD).into()).expect("a vault");
    app.opens(cx, &file);
    assert!(drawings::asleep());
    for _ in 0..2 {
        app.sends(cx, "not this one");
        assert!(matches!(
            app.error(cx),
            Some(UnlockFailure::WrongPassword { .. })
        ));
        assert!(app.password_has_the_caret(cx));
        cx.executor().advance_clock(Duration::from_millis(80));
        app.see(cx)
            .update(|window, cx| window.simulate_next_frame(cx));
        assert!(
            drawings::eyes_open() && !drawings::has_said_no(),
            "he moves"
        );
        cx.executor().advance_clock(Duration::from_millis(400));
        app.see(cx)
            .update(|window, cx| window.simulate_next_frame(cx));
        assert!(drawings::has_said_no());
        app.type_text(cx, "p");
        assert!(drawings::asleep());
        app.keys(cx, "backspace");
    }

    // One that is no vault, whoever tries.
    app.opens(cx, &no_vault("Zugenagelt"));
    assert!(drawings::asleep(), "nobody has tried yet");
    app.sends(cx, "regen tuba");
    assert!(!drawings::asleep());
    assert!(app.see(cx).debug_bounds("fp-ferris").is_some());
}

/// The field says what to type into it. A typing mistake is one, and only
/// after some of them the file may be the reason.
#[gpui::test]
fn the_third_wrong_password_may_be_a_damaged_file(cx: &mut TestAppContext) {
    let app = start(cx);
    let file = home().join("Drei Versuche.kdbx");
    fs::create_dir_all(home()).unwrap();
    create_vault(&file, "Drei Versuche", String::from(PASSWORD).into()).expect("a vault");
    app.opens(cx, &file);
    let says = app.view.read_with(cx, |view, cx| {
        let field = view.lock.password.read(cx);
        field.presentation().placeholder().to_string()
    });
    assert_eq!(says.trim(), &*tr!("glossary.password.master"));
    for tries in 1..=3 {
        app.sends(cx, "regen tuba");
        assert_eq!(
            app.error(cx),
            Some(UnlockFailure::WrongPassword { key_file: false })
        );
        let mut window = app.see(cx);
        assert!(window.debug_bounds("start-error").is_some(), "{tries}");
        let hint = window.debug_bounds("start-damaged");
        assert_eq!(hint.is_some(), tries == 3, "{tries}");
    }
}

/// The password of one vault does not get to another one, and choosing the
/// same one again is a new begin as well.
#[gpui::test]
fn every_file_begins_anew(cx: &mut TestAppContext) {
    let app = start(cx);
    let [first, second] = ["Erste", "Zweite"].map(no_vault);
    app.opens(cx, &first);
    for file in [&second, &second, &first] {
        app.try_a_little(cx);
        app.opens(cx, file);
        app.begins_anew(cx, file);
    }
}

/// While the vault is made, the field is still on the page.
#[gpui::test]
fn the_repeated_password_is_gone_once_it_was_right(cx: &mut TestAppContext) {
    const OWN: &str = "regen tuba blechdach sieben";
    let app = start(cx);
    app.up_to_the_own_one(cx, "Wiederholt", OWN);
    app.type_text(cx, OWN);
    app.with(cx, |view, window, cx| {
        view.again
            .update(cx, |field, cx| field.set_masked(false, window, cx));
    });
    app.at_once(cx, |view, window, cx| view.go_on(window, cx));
    assert!(app.flow(cx, FirstStart::is_making));
    app.on(cx, Step::Confirm);
    assert_eq!(app.secrets(cx), ["", "", ""]);
    cx.run_until_parked();
    app.on(cx, Step::Sheet);
    assert!(file("Wiederholt").exists());
}

/// Without a field there is no caret, no protection for it, and Escape is the
/// way back.
#[gpui::test]
fn a_file_that_is_no_vault_has_no_field(cx: &mut TestAppContext) {
    let app = start(cx);
    let file = no_vault("Kein Tresor");
    app.opens(cx, &file);
    app.sends(cx, "regen tuba");
    let is_shown = |cx: &mut TestAppContext| app.see(cx).debug_bounds("fp-capsule-field").is_some();
    // Return has nothing to do here.
    for _ in 0..2 {
        assert!(!is_shown(cx));
        assert!(!app.password_has_the_caret(cx));
        assert!(app.focus_is_seen(cx));
        assert!(!holds(cx));
        app.keys(cx, "enter");
    }
    app.keys(cx, "escape");
    app.on(cx, Step::Open);
}

/// The open panel for a key file may still be up when the vault opens, or
/// turns out to be none. By then nobody is asked for a password.
#[gpui::test]
fn a_key_file_is_for_a_page_that_asks_for_a_password(cx: &mut TestAppContext) {
    let app = start(cx);
    let file = no_vault("Ohne Feld");
    app.opens(cx, &file);
    let ask = |cx: &mut TestAppContext| {
        app.with(cx, |view, window, cx| view.choose_a_key_file(window, cx));
        assert!(cx.did_prompt_for_paths());
    };
    let answer = |cx: &mut TestAppContext| {
        cx.simulate_path_prompt_response(|_| Some(vec![home().join("Zu spät.keyx")]));
        cx.run_until_parked();
        assert_eq!(app.key_file(cx), None);
        assert!(!app.password_has_the_caret(cx), "nobody sees that field");
    };
    open_panel::finds(true);
    ask(cx);
    // The window lies behind it.
    app.see(cx).deactivate_window();
    app.state.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert_eq!(open_panel::take(), (0, 0));
    app.sends(cx, "regen tuba");
    assert_eq!(open_panel::take(), (0, 1), "nothing asks for one");
    let says = app.error(cx);
    assert!(says.is_some());
    // By now a dialog would have nothing to ask for.
    app.with(cx, |view, window, cx| view.choose_a_key_file(window, cx));
    cx.run_until_parked();
    answer(cx);
    assert!(!cx.did_prompt_for_paths(), "there was only the first one");
    assert_eq!(app.error(cx), says);

    app.opens(cx, &file);
    ask(cx);
    app.state
        .update(cx, |state, cx| state.begin_open(file.clone(), cx));
    cx.run_until_parked();
    assert_eq!(open_panel::take(), (0, 1), "it opens");
    answer(cx);
}

/// And whatever is chosen instead of it gets an answer.
#[gpui::test]
fn another_file_is_chosen_instead_of_one_that_is_no_vault(cx: &mut TestAppContext) {
    let app = start(cx);
    let picture = home().join("Kein Ersatz.jpg");
    fs::write(&picture, b"a picture").unwrap();
    let vault = no_vault("Ein Ersatz");
    for (chosen, step) in [(vault.clone(), Step::Unlock), (picture, Step::Open)] {
        app.opens(cx, &no_vault("Unbrauchbar"));
        app.sends(cx, "regen tuba");
        app.click(cx, "fp-quiet-verb");
        assert!(cx.did_prompt_for_paths());
        cx.simulate_path_prompt_response(|_| Some(vec![chosen.clone()]));
        cx.run_until_parked();
        app.on(cx, step);
        let says_no = app.flow(cx, |flow| flow.file_trouble().is_some());
        assert_eq!(says_no, step == Step::Open);
        if step == Step::Unlock {
            app.begins_anew(cx, &vault);
        }
    }
}

/// The same while the file is on its way from iCloud Drive. The caret comes
/// with the field.
#[gpui::test]
fn the_caret_waits_for_the_file(cx: &mut TestAppContext) {
    let app = start(cx);
    let file = no_vault("Unterwegs");
    app.opens(cx, &file);
    app.state.update(cx, |state, cx| state.fetch_for_test(cx));
    cx.run_until_parked();
    app.on(cx, Step::Unlock);
    assert!(!app.password_has_the_caret(cx));
    assert!(app.focus_is_seen(cx));
    assert!(!holds(cx));
    app.type_text(cx, "a");
    assert_eq!(app.secrets(cx), ["", "", ""]);
    app.state
        .update(cx, |state, cx| state.request_password(file.clone(), cx));
    cx.run_until_parked();
    app.begins_anew(cx, &file);

    // Nobody waits for it any more in the main window, and so nobody does here.
    app.state.update(cx, |state, cx| state.fetch_for_test(cx));
    cx.run_until_parked();
    app.state.update(cx, |state, cx| state.stop_fetching(cx));
    cx.run_until_parked();
    app.on(cx, Step::Open);
}

/// Another app in front may have a password field of its own.
#[gpui::test]
fn the_protection_comes_back_with_the_window(cx: &mut TestAppContext) {
    let app = start(cx);
    app.opens(cx, &no_vault("Im Hintergrund"));
    assert!(holds(cx));
    for _ in 0..2 {
        app.see(cx).deactivate_window();
        cx.run_until_parked();
        assert!(!holds(cx));
        app.with(cx, |_, window, _| window.activate_window());
        assert!(holds(cx));
    }
}

/// Return while the vault opens belongs to what was sent already.
#[gpui::test]
fn a_second_return_does_not_send_anything(cx: &mut TestAppContext) {
    let app = start(cx);
    app.opens(cx, &no_vault("Zweimal"));
    app.try_a_little(cx);
    app.at_once(cx, |view, window, cx| view.go_on(window, cx));
    let attempt =
        |cx: &mut TestAppContext| app.state.read_with(cx, |state, _| state.open_attempt());
    let first = attempt(cx);
    app.at_once(cx, |view, window, cx| view.go_on(window, cx));
    assert_eq!(attempt(cx), first);
    let opens = app.state.read_with(cx, |state, _| {
        matches!(state.vault_status(), VaultStatus::Opening { .. })
    });
    assert!(opens);
}

// --------------------------------------------------------- the key file --

/// Somebody chose a file that does not belong to the vault. That is neither
/// forgotten after the first try nor there for good, and the sentence does
/// not only blame the password.
#[gpui::test]
fn a_key_file_can_be_taken_away_again(cx: &mut TestAppContext) {
    let app = start(cx);
    let words = app.up_to_the_words(cx, "Kein Schlüssel");
    app.sends(cx, &words);
    app.close(cx);

    let app = start(cx);
    app.opens(cx, &file("Kein Schlüssel"));
    let key_file = home().join("Falscher Schlüssel.key");
    fs::write(&key_file, b"some other file").unwrap();
    app.presses_the_verb(cx);
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| Some(vec![key_file.clone()]));
    cx.run_until_parked();
    for _ in 0..2 {
        assert_eq!(app.key_file(cx), Some(key_file.clone()));
        app.sends(cx, &words);
        app.on(cx, Step::Unlock);
        let says = Some(UnlockFailure::WrongPassword { key_file: true });
        assert_eq!(app.error(cx), says);
    }
    app.presses_the_verb(cx);
    assert!(!cx.did_prompt_for_paths());
    assert_eq!((app.key_file(cx), app.error(cx)), (None, None));
    app.sends(cx, &words);
    app.on(cx, Step::Ready);
}

/// The one beside the vault goes with it as in the main window. It is on the
/// page, and it can be left out as well.
#[gpui::test]
fn a_key_file_beside_the_vault_is_named(cx: &mut TestAppContext) {
    let app = start(cx);
    let words = app.up_to_the_words(cx, "Schlüssel daneben");
    app.sends(cx, &words);
    app.close(cx);

    let key_file = file("Schlüssel daneben").with_extension("key");
    fs::write(&key_file, b"of something else").unwrap();
    let app = start(cx);
    app.opens(cx, &file("Schlüssel daneben"));
    let is_named =
        |cx: &mut TestAppContext| app.see(cx).debug_bounds("fp-text-field-error").is_some();
    assert_eq!(app.key_file(cx), Some(key_file));
    assert!(is_named(cx));
    app.presses_the_verb(cx);
    assert_eq!(app.key_file(cx), None);
    assert!(!is_named(cx));
    app.sends(cx, &words);
    app.on(cx, Step::Ready);
}

// -------------------------------------------------- the cost of a password --

/// The question about a slow vault is answered by the button that says so, and
/// never before it was on the screen.
#[gpui::test]
fn a_cost_that_nobody_has_seen_is_not_allowed(cx: &mut TestAppContext) {
    let app = start(cx);
    cx.update(keep_in_memory);
    let file = no_vault("Langsam");
    app.opens(cx, &file);
    app.type_text(cx, "regen tuba");
    let allowed = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let settings = SettingsStore::handle(cx);
            settings.read(cx).get().confirmed_kdf_costs.contains(&COST)
        })
    };
    let click = |view: &mut StartView, window: &mut Window, cx: &mut Context<StartView>| {
        crate::ui::ds::motion::note_input(crate::ui::ds::motion::Input::Pointer, cx);
        view.unlock(window, cx);
    };
    // The click comes between the answer about the file and the next picture.
    app.with(cx, |view, window, cx| {
        view.state.update(cx, |state, cx| {
            state.note_kdf_check(file.clone(), Some(COST), cx);
        });
        click(view, window, cx);
    });
    assert!(!allowed(cx));
    assert_eq!(app.secrets(cx), ["", "", "regen tuba"]);
    assert!(app.see(cx).debug_bounds("fp-start-hint").is_some());
    app.with(cx, click);
    assert!(allowed(cx));
}

/// Behind another window nobody reads the question.
#[gpui::test]
fn a_question_is_read_once_the_window_is_in_front(cx: &mut TestAppContext) {
    let app = start(cx);
    cx.update(keep_in_memory);
    let file = no_vault("Verdeckt");
    app.opens(cx, &file);
    app.state.update(cx, |state, cx| {
        state.note_kdf_check(file.clone(), Some(COST), cx);
    });
    cx.run_until_parked();
    app.see(cx).deactivate_window();
    cx.executor().advance_clock(Duration::from_secs(20));
    app.with(cx, |_, window, _| window.activate_window());
    app.type_text(cx, "regen tuba");
    app.keys(cx, "enter");
    assert_eq!(app.secrets(cx), ["", "", "regen tuba"], "it was sent");
    cx.executor().advance_clock(Duration::from_secs(2));
    app.keys(cx, "enter");
    assert_eq!(app.secrets(cx), ["", "", ""]);
}
