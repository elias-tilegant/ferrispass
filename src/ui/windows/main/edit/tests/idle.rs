//! How long an entry that is not saved holds off the lock after the idle
//! time. Somebody looks up a word for it in the browser, and FerrisPass gets no
//! input for longer than the time in the settings.

use std::time::{Duration, SystemTime};

use gpui::{point, px};

use super::after::failed;
use super::*;
use crate::app::actions;
use crate::app::services::activity::{self, LONGEST_FOR_CHANGES};
use crate::app::services::lock::{IDLE_CHECK_SECS, idle_check_runs};
use crate::app::services::settings::change_in_memory;
use crate::platform::system_idle::{self, IdleError};

const FOUR_MINUTES: Duration = Duration::from_secs(240);
const FIVE_MINUTES: Duration = Duration::from_secs(300);
const SECOND: Duration = Duration::from_secs(1);

/// The lock after four minutes without input in FerrisPass.
fn locks_after_four_minutes(cx: &mut TestAppContext) {
    cx.update(|cx| {
        change_in_memory(cx, |settings| {
            settings.auto_lock_secs = Some(FOUR_MINUTES.as_secs());
            settings.mac_idle_lock_secs = None;
        })
    });
    cx.run_until_parked();
    assert!(cx.update(|cx| idle_check_runs(cx)));
}

impl App {
    /// Whether the vault is still open at the next look at the clocks, with
    /// the last input so long ago in FerrisPass and on the Mac.
    fn outlasts(&self, cx: &mut TestAppContext, here: Duration, on_the_mac: Duration) -> bool {
        cx.update(|cx| system_idle::fake::install_idle(cx, on_the_mac));
        self.outlasts_with(cx, here)
    }

    fn outlasts_with(&self, cx: &mut TestAppContext, here: Duration) -> bool {
        activity::reset(SystemTime::now() - here);
        self.wait(cx, Duration::from_secs(IDLE_CHECK_SECS));
        self.is_open(cx)
    }
}

/// An entry with an X behind its name that is not saved.
fn changed(cx: &mut TestAppContext) -> App {
    let app = open(cx, family());
    locks_after_four_minutes(cx);
    app.edit_entry(cx, "Mailbox");
    app.typed(cx, "X");
    app
}

/// Whoever is busy in another app does not lose what they typed. It goes once
/// the Mac is idle as well.
#[gpui::test]
fn changes_wait_for_somebody_who_is_at_the_mac(cx: &mut TestAppContext) {
    let app = changed(cx);
    assert!(app.outlasts(cx, FIVE_MINUTES, Duration::ZERO));
    assert!(app.outlasts(cx, FIVE_MINUTES, FOUR_MINUTES - SECOND));
    assert!(app.is_editing(cx), "the form is as it was");
    assert_eq!(app.value(cx, EntryField::Title), "MailboxX");
    let idle = activity::idle_for(SystemTime::now());
    assert!(
        idle >= FIVE_MINUTES,
        "input in another app moved the clock of FerrisPass, by which the rest goes"
    );
    assert!(!app.outlasts(cx, FIVE_MINUTES, FOUR_MINUTES));
}

/// An hour after the last input in FerrisPass it locks, whatever happens
/// elsewhere, and says what is gone.
#[gpui::test]
fn changes_wait_for_an_hour_at_most(cx: &mut TestAppContext) {
    let app = changed(cx);
    // A minute less, for a computer that is slow at this moment.
    let nearly = LONGEST_FOR_CHANGES - Duration::from_secs(60);
    assert!(app.outlasts(cx, nearly, Duration::ZERO));
    assert!(!app.outlasts(cx, LONGEST_FOR_CHANGES, Duration::ZERO));
    app.state.read_with(cx, |state, _| {
        let (notice, _) = state.notice().expect("it says so");
        let page = crate::tr!("app_settings.page.locking");
        let says = crate::tr!("notice.lost_draft_idle", page = page);
        assert_eq!(notice.text, says);
    });
}

/// A form with nothing to lose holds off no lock: one that is only open, one
/// with its changes taken back, and one whose changes the vault has, where they
/// wait behind the lock.
#[gpui::test]
fn a_form_without_changes_does_not_wait(cx: &mut TestAppContext) {
    let open_only = |cx: &mut TestAppContext| {
        let app = open(cx, family());
        app.edit_entry(cx, "Mailbox");
        app
    };
    let taken_back = |cx: &mut TestAppContext| {
        let app = changed(cx);
        assert!(app.outlasts(cx, FIVE_MINUTES, Duration::ZERO));
        app.keys(cx, "backspace");
        assert_eq!(app.value(cx, EntryField::Title), "Mailbox");
        app
    };
    type Form<'a> = &'a dyn Fn(&mut TestAppContext) -> App;
    let forms: [(&str, Form); 3] = [
        ("only open", &open_only),
        ("taken back", &taken_back),
        ("in the vault", &failed),
    ];
    for (name, form) in forms {
        let cx = &mut cx.new_app();
        let app = form(cx);
        locks_after_four_minutes(cx);
        assert!(app.is_editing(cx), "{name}");
        assert!(
            app.outlasts(cx, FOUR_MINUTES - Duration::from_secs(60), Duration::ZERO),
            "{name}"
        );
        assert!(!app.outlasts(cx, FOUR_MINUTES, Duration::ZERO), "{name}");
    }
}

/// Without an answer from macOS FerrisPass's own clock counts alone, and so it
/// does after somebody set the clock back.
#[gpui::test]
fn changes_do_not_wait_for_a_clock_that_is_wrong(cx: &mut TestAppContext) {
    for reading in [Err(IdleError::Unsupported), Ok(f64::NAN), Ok(-1.0)] {
        let cx = &mut cx.new_app();
        let app = changed(cx);
        cx.update(|cx| system_idle::fake::install(cx, reading));
        assert!(app.outlasts_with(cx, FOUR_MINUTES - Duration::from_secs(60)));
        assert!(!app.outlasts_with(cx, FOUR_MINUTES), "{reading:?}");
    }
    let cx = &mut cx.new_app();
    let app = changed(cx);
    cx.update(|cx| system_idle::fake::install_idle(cx, Duration::ZERO));
    activity::reset(SystemTime::now() + FIVE_MINUTES);
    app.wait(cx, Duration::from_secs(IDLE_CHECK_SECS));
    assert!(!app.is_open(cx));
}

/// The changes keep every vault open, or they would lock with the one they are
/// in. Once another vault is on the screen its form is gone, and there is
/// nothing to wait for.
#[gpui::test]
fn changes_keep_the_other_vaults_open_as_well(cx: &mut TestAppContext) {
    for goes_away in [false, true] {
        let cx = &mut cx.new_app();
        let app = open_locked(cx);
        app.unlock(cx, "Home", consultant());
        app.state.update(cx, |state, _| state.park_for_test());
        app.unlock(cx, "Work", family());
        app.lock_screen_is_gone(cx);
        locks_after_four_minutes(cx);
        app.edit_entry(cx, "Mailbox");
        app.typed(cx, "X");
        let unlocked =
            |cx: &mut TestAppContext| app.state.read_with(cx, |state, _| state.unlocked_count());
        assert!(app.outlasts(cx, FIVE_MINUTES, Duration::ZERO));
        assert_eq!(unlocked(cx), 2);
        if goes_away {
            app.state.update(cx, |state, cx| {
                state.request_password("/nowhere/Other.kdbx".into(), cx);
            });
            cx.run_until_parked();
            assert_eq!(unlocked(cx), 2, "both are open behind that one");
            assert!(!app.outlasts(cx, FIVE_MINUTES, Duration::ZERO));
        } else {
            assert!(!app.outlasts(cx, FIVE_MINUTES, FIVE_MINUTES));
        }
        assert_eq!(unlocked(cx), 0);
    }
}

/// How a menu closes that has held up the checks.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Closes {
    /// With a click into the window.
    Here,
    /// With one that FerrisPass does not hear of.
    Elsewhere,
    /// With a command of the menu.
    WithACommand,
}

const ANY_WAY: [Closes; 3] = [Closes::Here, Closes::Elsewhere, Closes::WithACommand];

impl App {
    /// Whether the vault is still open after a menu that was open for `time`.
    /// Nobody did anything else, and macOS knows of the input that closed it.
    fn outlasts_a_menu(&self, cx: &mut TestAppContext, time: Duration, closes: Closes) -> bool {
        activity::time_passes(time);
        cx.update(|cx| system_idle::fake::install_idle(cx, Duration::ZERO));
        match closes {
            Closes::Here => self.click(cx, point(px(2.), px(2.))),
            Closes::Elsewhere => {}
            Closes::WithACommand => {
                let item = actions::in_the_app_menu(cx, &crate::tr!("menu.app.settings"));
                cx.update(|cx| cx.dispatch_action(item.as_ref()));
                cx.run_until_parked();
            }
        }
        self.wait(cx, Duration::from_secs(IDLE_CHECK_SECS));
        self.is_open(cx)
    }
}

/// Somebody opens a menu and goes away. An open menu holds up the checks, and
/// the click with which somebody comes back sets the clocks to nothing before
/// the next one. The vault is not open for whoever that is, and changes do not
/// keep it open: nobody was at the Mac.
#[gpui::test]
fn a_menu_that_stays_open_keeps_nothing_open(cx: &mut TestAppContext) {
    for (here, on_the_mac, with_changes) in [
        (Some(240), None, true),
        (Some(240), None, false),
        (None, Some(240), false),
        (Some(3600), Some(240), true),
    ] {
        for closes in ANY_WAY {
            let cx = &mut cx.new_app();
            cx.update(actions::init);
            let app = changed(cx);
            if !with_changes {
                app.keys(cx, "backspace");
            }
            cx.update(|cx| {
                change_in_memory(cx, |settings| {
                    settings.auto_lock_secs = here;
                    settings.mac_idle_lock_secs = on_the_mac;
                })
            });
            cx.run_until_parked();
            let case = format!("{here:?}, {on_the_mac:?}, {with_changes}, {closes:?}");
            assert!(app.outlasts(cx, Duration::ZERO, Duration::ZERO), "{case}");
            // Ten seconds less, for a computer that is slow at this moment.
            let nearly = FOUR_MINUTES - SECOND * 10;
            assert!(app.outlasts_a_menu(cx, nearly, closes), "{case}: too soon");
            assert!(app.outlasts(cx, Duration::ZERO, Duration::ZERO), "{case}");
            let away = Duration::from_secs(20 * 60);
            assert!(!app.outlasts_a_menu(cx, away, closes), "{case}: still open");
        }
    }
}

/// Whoever is back in time is there. A menu that is open for a moment after that
/// brings nothing back from before.
#[gpui::test]
fn who_is_back_in_time_loses_nothing_to_a_menu(cx: &mut TestAppContext) {
    let nearly = |limit: Duration| limit - SECOND * 10;
    for closes in ANY_WAY {
        for (with_changes, here, on_the_mac) in [
            (true, nearly(LONGEST_FOR_CHANGES), SECOND),
            (true, nearly(FOUR_MINUTES), nearly(FOUR_MINUTES)),
            (false, nearly(FOUR_MINUTES), nearly(FOUR_MINUTES)),
        ] {
            let cx = &mut cx.new_app();
            cx.update(actions::init);
            let app = changed(cx);
            let case = format!("{closes:?}, {with_changes}, {here:?}");
            assert!(app.outlasts(cx, here, on_the_mac), "{case}");
            activity::time_passes(SECOND);
            app.typed(cx, "Y");
            if !with_changes {
                app.keys(cx, "backspace backspace");
            }
            assert!(app.outlasts_a_menu(cx, SECOND * 16, closes), "{case}");
            assert!(app.is_editing(cx), "{case}");
            let typed = if with_changes { "MailboxXY" } else { "Mailbox" };
            assert_eq!(app.value(cx, EntryField::Title), typed, "{case}");
        }
    }
}

/// The changes have kept the vault open while somebody was busy in another app.
/// Once they are saved nothing keeps it open, and nobody was away.
#[gpui::test]
fn saving_right_after_work_in_another_app_does_not_lock(cx: &mut TestAppContext) {
    for closes in ANY_WAY {
        let cx = &mut cx.new_app();
        cx.update(actions::init);
        let saved = Saved::open(cx, family());
        let app = &saved.app;
        locks_after_four_minutes(cx);
        app.edit_entry(cx, "Mailbox");
        app.typed(cx, "X");
        assert!(app.outlasts(cx, FIVE_MINUTES, SECOND));
        activity::time_passes(SECOND);
        app.keys(cx, "cmd-s");
        assert!(!app.is_editing(cx), "it is saved");
        assert!(app.outlasts_a_menu(cx, SECOND * 16, closes), "{closes:?}");
    }
}

/// While the checks come on time, whoever is busy in another app stays so for
/// as long as they like.
#[gpui::test]
fn checks_on_time_lock_nobody_who_is_at_the_mac(cx: &mut TestAppContext) {
    let app = changed(cx);
    for _ in 0..200 {
        assert!(app.outlasts(cx, FIVE_MINUTES, SECOND));
    }
}

/// Whoever never wants that lock has none, and whoever goes by the Mac goes by
/// the Mac.
#[gpui::test]
fn changes_do_not_move_the_other_settings(cx: &mut TestAppContext) {
    let app = changed(cx);
    let set = |cx: &mut TestAppContext, here: Option<u64>, on_the_mac: Option<u64>| {
        cx.update(|cx| {
            change_in_memory(cx, |settings| {
                settings.auto_lock_secs = here;
                settings.mac_idle_lock_secs = on_the_mac;
            })
        });
        cx.run_until_parked();
    };
    let day = Duration::from_secs(24 * 60 * 60);
    set(cx, None, None);
    assert!(!cx.update(|cx| idle_check_runs(cx)));
    assert!(app.outlasts(cx, day, day));
    set(cx, Some(240), Some(300));
    assert!(app.outlasts(cx, day, FIVE_MINUTES - SECOND));
    assert!(!app.outlasts(cx, SECOND, FIVE_MINUTES));
}
