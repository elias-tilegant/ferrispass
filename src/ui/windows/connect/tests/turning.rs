//! A page that comes by itself, and a press that was meant for the one before.

use std::cell::Cell;
use std::rc::Rc;

use gpui::MouseButton;

use super::*;
use crate::app::connect::again;
use crate::app::differences::{Other, Phase, made_up::MadeUp};
use crate::app::{OpenVaultId, SyncFailure, SyncQuestion, SyncStatus, VaultStatus};
use crate::keepass::SaveTrouble;
use crate::keepass::limits::{Argon2Variant, KdfCost};
use crate::ui::vm::main::tests::differences::two_passwords;
use crate::ui::windows::main::tests::unsaved;

/// Stops as soon as the window has turned to `next`.
fn until(next: At, cx: &mut TestAppContext) {
    for _ in 0..100 {
        if at(cx) == next {
            return;
        }
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
    }
    panic!("never at {next:?}");
}

/// Somebody was in the browser, and the page with "Create the copy" has just come
/// to where "Copy the code" was.
fn just_signed_in(test: &str, cx: &mut TestAppContext) -> copies::Bench {
    let app = haus(test, cx);
    to_the_browser(cx);
    read(cx);
    app.microsoft.has_signed_in.set(true);
    until(At::Copy(CopyPage::Plan), cx);
    app
}

#[gpui::test]
fn a_press_for_the_page_before_makes_no_copy(cx: &mut TestAppContext) {
    let app = just_signed_in("turning", cx);
    click(cx, "fp-main-action");
    assert_eq!(at(cx), At::Copy(CopyPage::Plan));
    press(cx, "escape");
    assert_eq!(at(cx), At::Copy(CopyPage::Plan));
    assert!(app.settings().is_none());
    read(cx);
    click(cx, "fp-main-action");
    assert_eq!(at(cx), At::Copy(CopyPage::Done));
    app.end();
}

/// Whoever presses Return twice on a place has not read what a copy there needs.
#[gpui::test]
fn a_second_return_does_not_reach_the_next_page(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "a_second_return_does_not_reach_the_next_page",
    ) {
        return;
    }
    icloud_drive();
    let app = haus("turning-return", cx);
    press(cx, "down");
    press(cx, "enter");
    // A button that has the focus waits until the key is up.
    let keystroke = Keystroke::parse_with_os("enter", gpui::OperatingSystem::Mac).unwrap();
    see(cx).simulate_event(KeyUpEvent { keystroke });
    cx.run_until_parked();
    assert_eq!(at(cx), At::Copy(CopyPage::Plan));
    returns_count_after_a_moment(CopyPage::Plan, cx);
    assert!(app.settings().is_some(), "and then it makes the copy");
    app.end();
}

#[gpui::test]
fn a_return_waits_also_on_a_page_that_comes_by_itself(cx: &mut TestAppContext) {
    let app = just_signed_in("turning-by-itself", cx);
    returns_count_after_a_moment(CopyPage::Plan, cx);
    app.end();
}

/// The button went down on one page and comes up on the next one.
#[gpui::test]
fn a_click_belongs_to_the_button_it_began_on(cx: &mut TestAppContext) {
    let app = haus("turning-click", cx);
    to_the_browser(cx);
    let button = |cx: &mut TestAppContext| see(cx).debug_bounds("fp-main-action");
    let place = button(cx).expect("copy the code").center();
    see(cx).simulate_mouse_down(place, MouseButton::Left, Modifiers::none());
    app.microsoft.has_signed_in.set(true);
    wait(cx);
    assert_eq!(at(cx), At::Copy(CopyPage::Plan));
    read(cx);
    assert!(button(cx).is_some_and(|button| button.contains(&place)));
    see(cx).simulate_mouse_up(place, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(at(cx), At::Copy(CopyPage::Plan));
    app.end();
}

/// A window that has just opened has not been read either. What comes because
/// somebody pressed something is there for the next press at once.
#[gpui::test]
fn a_digit_waits_only_for_what_came_by_itself(cx: &mut TestAppContext) {
    prepare(cx);
    let app = copies::without_a_window("window-digits", cx);
    cx.update(|cx| open(About::Copy, app.vault(), cx));
    cx.run_until_parked();
    press(cx, "1");
    assert_eq!(at(cx), At::Copy(CopyPage::Where));
    read(cx);
    for (key, next) in [
        ("1", CopyPage::ICloudOff),
        ("escape", CopyPage::Where),
        ("1", CopyPage::ICloudOff),
    ] {
        press(cx, key);
        assert_eq!(at(cx), At::Copy(next), "{key}");
    }
    app.end();
}

/// "Done" is one page for several ends, and its button changes under the pointer.
#[gpui::test]
fn another_main_button_is_another_page(cx: &mut TestAppContext) {
    let app = haus("turning-button", cx);
    ask_for(About::SignInAgain, app.vault(), cx);
    ends_with(SyncStatus::Failed(SyncFailure::Offline.into()), &app, cx);
    shows_again(AgainPage::Done, cx);
    let does = |cx: &mut TestAppContext| page(cx).main.and_then(|main| main.act);
    assert_eq!(does(cx), Some(Act::TryAgain));
    read(cx);
    ends_with(SyncStatus::Idle, &app, cx);
    assert_eq!(does(cx), Some(Act::Done));
    click(cx, "fp-main-action");
    assert!(handle(cx).is_some(), "that was for the other button");
    read(cx);
    click(cx, "fp-main-action");
    assert_eq!(handle(cx), None);
    app.end();
}

/// The copy has another password. Trying again would only find that out again, and
/// the settings of the vault say what helps.
#[gpui::test]
fn what_no_try_can_help_leads_to_the_settings(cx: &mut TestAppContext) {
    let app = haus("turning-settings", cx);
    ask_for(About::SignInAgain, app.vault(), cx);
    let question = SyncStatus::Question {
        about: SyncQuestion::OtherPassword,
        revision: "remote-revision".into(),
    };
    ends_with(question, &app, cx);
    shows_again(AgainPage::Done, cx);
    read(cx);
    assert_eq!(page(cx).acts(), [Act::Settings, Act::Done]);
    click(cx, "fp-main-action");
    assert_eq!(handle(cx), None);
    let place = settings::tests::place(cx);
    assert_eq!(place, settings::Place::Vault(app.vault()));
    app.end();
}

/// The question itself is asked in the main window.
#[gpui::test]
fn a_decision_leads_to_the_main_window(cx: &mut TestAppContext) {
    let app = haus("turning-decision", cx);
    ask_for(About::SignInAgain, app.vault(), cx);
    let question = SyncStatus::Question {
        about: SyncQuestion::Cost {
            here: None,
            there: KdfCost {
                variant: Argon2Variant::Argon2id,
                memory: 1024 * 1024 * 1024,
                iterations: 40,
                parallelism: 4,
            },
            put_off: false,
        },
        revision: "remote-revision".into(),
    };
    ends_with(question, &app, cx);
    shows_again(AgainPage::Done, cx);
    read(cx);
    assert_eq!(page(cx).acts(), [Act::MainWindow, Act::Done]);
    assert!(cx.update(|cx| actions::main_window(cx)).is_none());
    click(cx, "fp-main-action");
    assert_eq!(handle(cx), None);
    assert!(cx.update(|cx| actions::main_window(cx)).is_some());
    app.state.read_with(cx, |state, _| {
        let status = state.vault_status();
        assert!(matches!(status, VaultStatus::Open { path, .. } if *path == app.vault()));
    });
    app.end();
}

/// Connecting has a window of its own, so nothing in the main window ends it.
#[gpui::test]
fn a_new_entry_in_the_main_window_leaves_it_alone(cx: &mut TestAppContext) {
    let app = haus("turning-new-entry", cx);
    let first = page(cx);
    cx.update(crate::app::show_main_window);
    cx.run_until_parked();
    let main = cx.update(|cx| actions::main_window(cx)).expect("a window");
    unsaved::begin(cx, main);
    cx.run_until_parked();
    assert!(page(cx) == first);
    unsaved::leave(cx, main);
    to_the_sign_in(cx);
    app.end();
}

/// The text for the IT is part of a page, and "Back" leads to that.
#[gpui::test]
fn the_text_for_the_it_has_a_way_back(cx: &mut TestAppContext) {
    let app = haus("turning-back", cx);
    ask_for(About::SignInAgain, app.vault(), cx);
    shows_again(AgainPage::Blocked, cx);
    read(cx);
    with(cx, |view, window, cx| view.run(Act::AskTheIt, window, cx));
    assert!(page(cx).acts().contains(&Act::CopyLetter));
    press(cx, "escape");
    assert!(handle(cx).is_some() && page(cx).acts().contains(&Act::AskTheIt));
    press(cx, "escape");
    assert_eq!(handle(cx), None);
    app.end();
}

/// Nobody could say which of two answers counts.
#[gpui::test]
fn there_is_one_dialog_for_a_folder(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "there_is_one_dialog_for_a_folder") {
        return;
    }
    let drive = icloud_drive();
    fs::create_dir(drive.join("Nora")).unwrap();
    let app = haus("turning-dialog", cx);
    press(cx, "1");
    let choose = |cx: &mut TestAppContext| {
        with(cx, |view, window, cx| {
            view.run(Act::OtherFolder, window, cx)
        });
    };
    for answer in [None, Some(drive.join("Nora/Haus.kdbx"))] {
        choose(cx);
        choose(cx);
        assert!(cx.did_prompt_for_new_path());
        cx.simulate_new_path_selection(|_| answer.clone());
        cx.run_until_parked();
        assert!(!cx.did_prompt_for_new_path(), "a second one");
        let folder = with(cx, |view, _, cx| match &view.steps {
            Steps::Copy(copy) => copy.read(cx).copy().folder().map(Path::to_path_buf),
            _ => None,
        });
        let chosen = answer.map(|_| drive.join("Nora"));
        assert_eq!(folder, chosen.or(Some(drive.join("FerrisPass"))));
    }
    app.end();
}

/// The vault has settings for a copy, and its last sync ended like this.
pub(super) fn ends_with(how: SyncStatus, app: &copies::Bench, cx: &mut TestAppContext) {
    app.state.update(cx, |state, cx| {
        state.sync_for_test(&app.vault(), how, cx);
        cx.notify();
    });
    cx.run_until_parked();
}

/// Shows a page of signing in again, whatever has led to it.
pub(super) fn shows_again(page: AgainPage, cx: &mut TestAppContext) {
    let again = again::tests::every_page("n.weiss@nordhafen.example");
    let again = again.into_iter().find(|again| again.page() == page);
    with(cx, |view, _, cx| {
        let Steps::Again(service) = &view.steps else {
            panic!("signing in again");
        };
        let again = again.expect("the page");
        service.update(cx, |service, cx| service.show_for_test(again, cx));
    });
}

/// The page after a pause says whether FerrisPass goes on by itself. Another window
/// can change that while this one is open.
#[gpui::test]
fn it_follows_a_change_in_the_settings(cx: &mut TestAppContext) {
    cx.update(crate::app::services::settings::keep_in_memory);
    let app = haus("turning-settings", cx);
    let (_, view) = cx.update(|cx| window::view(cx)).expect("the window");
    let drawn_again = Rc::new(Cell::new(false));
    let seen = drawn_again.clone();
    let _follows = cx.update(|cx| cx.observe(&view, move |_, _| seen.set(true)));
    cx.update(|cx| crate::ui::vm::settings::vault::set_often(None, cx));
    cx.run_until_parked();
    assert!(drawn_again.get());
    app.end();
}

/// Where the changes are can change while a page about it is there: a save fails or
/// waits for an answer, and it works later.
#[gpui::test]
fn it_follows_the_saves_of_the_vault(cx: &mut TestAppContext) {
    let app = haus("turning-saves", cx);
    let (_, view) = cx.update(|cx| window::view(cx)).expect("the window");
    let drawn_again = Rc::new(Cell::new(false));
    let seen = drawn_again.clone();
    let _follows = cx.update(|cx| cx.observe(&view, move |_, _| seen.set(true)));
    let vault = app.state.read_with(cx, |state, _| {
        let shown = state.open_vault().expect("a vault").id();
        OpenVaultId::of(shown.session()).expect("a vault")
    });
    type Change = Box<dyn Fn(&mut AppState, &mut Context<AppState>)>;
    let made_up = |phase| -> Change {
        let question = MadeUp {
            other: Other::File,
            phase,
            ..MadeUp::new(vec![two_passwords()])
        };
        Box::new(move |state, cx| {
            state.make_up(vault, question.clone());
            cx.notify();
        })
    };
    let is_full: Change = Box::new(|state, cx| {
        state.fail_save_for_test(SaveTrouble::NoRoom);
        cx.notify();
    });
    let is_answered: Change = Box::new(move |state, cx| {
        state.made_up_is_saved(vault);
        cx.notify();
    });
    // Each with whether the file has everything then.
    let saves: [(Change, bool); 5] = [
        (is_full, false),
        (Box::new(|state, cx| state.save_async_local_only(cx)), true),
        (made_up(Phase::Asking), false),
        (made_up(Phase::Saving), false),
        (is_answered, true),
    ];
    type Shows = fn(&copies::Bench, &mut TestAppContext);
    let pages: [(Shows, &str); 2] = [
        (
            |app, cx| {
                shows_a_copy(CopyPage::Late, cx);
                ends_with(SyncStatus::Failed(SyncFailure::Offline.into()), app, cx);
            },
            "What you change is in the file on this Mac.",
        ),
        (
            |app, cx| {
                ask_for(About::SignInAgain, app.vault(), cx);
                ends_with(SyncStatus::Reconnect, app, cx);
                shows_again(AgainPage::Code, cx);
            },
            "Your data is safe.",
        ),
    ];
    for (n, (shows, says)) in pages.into_iter().enumerate() {
        shows(&app, cx);
        let shown = at(cx);
        let says_it = |cx: &mut TestAppContext| {
            page(cx).blocks.into_iter().any(|block| match block {
                vm::Block::Facts(facts) => facts.iter().any(|fact| fact.says.contains(says)),
                _ => false,
            })
        };
        assert!(says_it(cx), "page {n}");
        for (step, (change, is_saved)) in saves.iter().enumerate() {
            drawn_again.set(false);
            app.state.update(cx, |state, cx| change(state, cx));
            cx.run_until_parked();
            assert_eq!(at(cx), shown);
            assert_eq!(says_it(cx), *is_saved, "page {n}, step {step}");
            assert!(drawn_again.get(), "page {n}, step {step}");
        }
    }
    app.end();
}

/// A first sync that has not worked. Who goes on is a setting, and what no other try
/// can help with leads to the settings of the vault.
fn a_late_sync_says_what_helps(
    test: &str,
    shows: impl FnOnce(&mut TestAppContext),
    cx: &mut TestAppContext,
) {
    cx.update(crate::app::services::settings::keep_in_memory);
    let app = haus(test, cx);
    shows(cx);
    let shown = at(cx);
    ends_with(SyncStatus::Failed(SyncFailure::Offline.into()), &app, cx);
    for often in [Some(15 * 60), None] {
        cx.update(|cx| crate::ui::vm::settings::vault::set_often(often, cx));
        cx.run_until_parked();
        let lead = page(cx).lead.expect("a sentence");
        let goes_on = lead.contains("FerrisPass tries again by itself.");
        assert_eq!(goes_on, often.is_some(), "{lead}");
        assert_eq!(page(cx).acts(), [Act::TryAgain, Act::Done]);
    }
    ends_with(
        SyncStatus::Failed(SyncFailure::CopyUnreadable.into()),
        &app,
        cx,
    );
    assert_eq!(at(cx), shown);
    read(cx);
    assert_eq!(page(cx).acts(), [Act::Settings, Act::Done]);
    click(cx, "fp-main-action");
    assert_eq!(handle(cx), None);
    let place = settings::tests::place(cx);
    assert_eq!(place, settings::Place::Vault(app.vault()));
    app.end();
}

#[gpui::test]
fn a_late_sync_of_a_new_copy_says_what_helps(cx: &mut TestAppContext) {
    let shows = |cx: &mut TestAppContext| shows_a_copy(CopyPage::Late, cx);
    a_late_sync_says_what_helps("turning-late-copy", shows, cx);
}

#[gpui::test]
fn a_late_sync_with_a_file_says_what_helps(cx: &mut TestAppContext) {
    let shows = |cx: &mut TestAppContext| {
        let mut files = files::tests::every_page(Cloud::OneDrive, true, "Haus").into_iter();
        let late = files.find(|there| there.page() == TherePage::Late);
        shows_a_file(late.expect("the page"), "Haus", cx);
    };
    a_late_sync_says_what_helps("turning-late-file", shows, cx);
}

/// Microsoft takes the vault and refuses the sign-in right after that. No try helps
/// before somebody has signed in, and the way there ends with a vault that syncs.
#[gpui::test]
fn a_first_sync_without_a_sign_in_leads_to_one(cx: &mut TestAppContext) {
    let app = haus("turning-late-sign-in", cx);
    app.microsoft.runs_out_with_the_file.set(true);
    app.microsoft.has_signed_in.set(true);
    to_the_browser(cx);
    wait(cx);
    assert_eq!(at(cx), At::Copy(CopyPage::Plan));
    read(cx);
    press(cx, "enter");
    let asks = |cx: &mut TestAppContext| {
        assert_eq!(at(cx), At::Copy(CopyPage::Late));
        assert_eq!(page(cx).acts(), [Act::SignInForIt, Act::Done]);
    };
    asks(cx);
    app.state.update(cx, |state, cx| {
        state.auto_sync_all(cx);
        state.sync_now_for_path(&app.vault(), cx);
    });
    cx.run_until_parked();
    asks(cx);

    app.microsoft.has_run_out.set(false);
    read(cx);
    click(cx, "fp-main-action");
    assert_eq!(at(cx), At::Again(AgainPage::Code));
    assert!(app.settings().is_some(), "the vault stays tied");
    read(cx);
    press(cx, "enter");
    wait(cx);
    assert_eq!(at(cx), At::Again(AgainPage::Done));
    assert_eq!(page(cx).title, "Up to date again");
    assert_eq!(page(cx).acts(), [Act::Done]);
    app.end();
}

/// Two versions wait for an answer. The main window shows its page for them.
#[gpui::test]
fn two_versions_lead_to_the_questions(cx: &mut TestAppContext) {
    let app = haus("turning-versions", cx);
    ask_for(About::SignInAgain, app.vault(), cx);
    app.state.update(cx, |state, _| {
        let shown = state.open_vault().expect("a vault").id();
        let vault = OpenVaultId::of(shown.session()).expect("a vault");
        state.make_up(vault, MadeUp::new(vec![two_passwords()]));
    });
    ends_with(SyncStatus::Waiting, &app, cx);
    shows_again(AgainPage::Done, cx);
    read(cx);
    assert_eq!(page(cx).acts(), [Act::MainWindow, Act::Done]);
    click(cx, "fp-main-action");
    assert_eq!(handle(cx), None);
    assert!(unsaved::is_at_the_questions(cx));
    app.end();
}
