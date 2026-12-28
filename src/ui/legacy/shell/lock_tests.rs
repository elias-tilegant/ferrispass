//! A lock takes away everything secret, whether the main window is there, has
//! gone, or goes in the same update. The main window hears why it was locked
//! and clears its own fields.
use super::*;
use crate::app::services::clipboard::ClipboardService;
use crate::app::services::lock::{IDLE_CHECK_SECS, fake_session_lock::FakeSessionLock};
use crate::app::services::settings::change_in_memory;
use crate::app::services::{activity, launches, menubar};
use crate::app::settings::{TextSize, ThemeChoice};
use crate::app::{SaveStatus, VaultStatus};
use crate::clipboard::fake::FakePasteboard;
use crate::domain::{VaultGroup, VaultSnapshot};
use crate::i18n::{Language, shown_in};
use crate::keepass::{SaveTrouble, VaultDocument};
use crate::launch::{LaunchHandle, TempLaunchFile};
use crate::platform::key_repeat;
use crate::platform::secure_input::fake::{Fake, FakeApi};
use crate::ui::ds::{self, typography::TextStyle};
use crate::ui::vm::lock_waits::{Stage, Way};
use crate::ui::vm::switcher::Stop;
use crate::ui::windows::panel::{
    self,
    tests::{entry, open_app_without_a_window, run_in_own_home},
};
use crate::ui::windows::start;
use gpui::TestAppContext;
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::time::SystemTime;

const LONG_AGO: Duration = Duration::from_secs(600);

pub(super) struct Bench {
    pub(super) state: Entity<AppState>,
    pasteboard: FakePasteboard,
    secure_input: Fake,
    session: FakeSessionLock,
}

/// The app with an open vault, an idle time of four minutes and no window.
pub(super) fn bench(cx: &mut TestAppContext) -> Bench {
    let session = cx.update(FakeSessionLock::install);
    let secure_input = cx.update(|cx| secure_input::fake::install(cx, FakeApi::new()));
    let (state, pasteboard) = open_app_without_a_window(cx, &[entry("Work")]);
    cx.update(|cx| {
        change_in_memory(cx, |settings| {
            settings.auto_lock_secs = Some(240);
            settings.mac_idle_lock_secs = None;
        });
    });
    cx.run_until_parked();
    Bench {
        state,
        pasteboard,
        secure_input,
        session,
    }
}

pub(super) fn vault(name: &str) -> PathBuf {
    format!("/nonexistent/ferrispass-lock-tests/{name}.kdbx").into()
}

pub(super) fn document() -> VaultDocument {
    let snapshot = VaultSnapshot::new(VaultGroup::default());
    VaultDocument::new(
        ::keepass::db::Database::new(),
        snapshot,
        "pw".to_string(),
        None,
    )
}

pub(super) fn shell<R>(
    window: AnyWindowHandle,
    cx: &mut TestAppContext,
    f: impl FnOnce(&mut AppShell, &mut Window, &mut Context<AppShell>) -> R,
) -> R {
    let result = window
        .update(cx, |_, window, cx| {
            crate::app::with_shared_shell(cx, |shell, cx| f(shell, window, cx))
        })
        .expect("the main window")
        .expect("its view");
    cx.run_until_parked();
    result
}

impl Bench {
    pub(super) fn open_window(&self, cx: &mut TestAppContext) -> AnyWindowHandle {
        cx.update(|cx| crate::app::open_main_window_for_test(cx, self.state.clone()));
        cx.run_until_parked();
        let main = cx
            .update(|cx| crate::app::actions::main_window(cx))
            .expect("the main window");
        main.update(cx, |_, window, _| window.activate_window())
            .unwrap();
        cx.run_until_parked();
        main
    }

    fn unlock(&self, cx: &mut TestAppContext) {
        self.state.update(cx, |state, cx| {
            state.open_for_test(vault("Work"), document());
            cx.notify();
        });
        cx.run_until_parked();
    }

    /// A password half typed on the unlock screen of a second vault, with the
    /// first still open behind it.
    fn type_a_password(&self, main: AnyWindowHandle, cx: &mut TestAppContext) {
        self.state
            .update(cx, |state, cx| state.request_password(vault("Second"), cx));
        cx.run_until_parked();
        shell(main, cx, |shell, window, cx| {
            shell
                .password_input
                .update(cx, |input, cx| input.focus(window, cx));
        });
        cx.simulate_input(main, "half a pass");
        cx.run_until_parked();
        assert_eq!(typed_password(main, cx), "half a pass");
        assert!(self.secure_input.held(), "the field holds secure input");
    }

    fn copy(&self, cx: &mut App) {
        ClipboardService::handle(cx).update(cx, |service, cx| {
            service
                .write_secret(Zeroizing::new("hunter2".into()), None, cx)
                .expect("the fake takes every copy")
        });
    }

    fn assert_wiped(&self, launch: &Path, cx: &App) {
        let state = self.state.read(cx);
        assert!(matches!(state.vault_status(), VaultStatus::Empty));
        assert!(!state.has_any_unlocked(), "a vault is still open");
        assert_eq!(self.pasteboard.ledger().text, None, "the copy is there");
        assert!(!launch.exists(), "the launch file is there");
        assert!(!self.secure_input.held(), "secure input is still on");
    }
}

fn typed_password(main: AnyWindowHandle, cx: &mut TestAppContext) -> String {
    shell(main, cx, |shell, _, cx| {
        shell.password_input.read(cx).value().to_string()
    })
}

/// Locks with nothing of the main window left, then once more with the window
/// closing in the update that locks. `wait` brings the lock about the way it
/// comes on a Mac; `at_once` is what it runs.
fn locks_without_a_window(
    cx: &mut TestAppContext,
    wait: impl Fn(&Bench, &mut TestAppContext),
    at_once: impl Fn(&mut App),
) {
    let app = bench(cx);
    for same_update in [false, true] {
        app.unlock(cx);
        let main = app.open_window(cx);
        app.type_a_password(main, cx);
        // The window takes its own hold along. The quick access panel has one
        // of its own, which only the lock ends.
        let _panel = cx.update(|cx| secure_input::hold(cx)).expect("a hold");
        let launch = cx.update(|cx| {
            app.copy(cx);
            let file = TempLaunchFile::create("sapc", b"x").expect("a launch file");
            let path = file.path().to_path_buf();
            let handle = LaunchHandle {
                temp_file: Some(file),
                launcher_id: "test",
            };
            launches::keep(handle, cx);
            path
        });
        let close = |cx: &mut App| {
            main.update(cx, |_, window, _| window.remove_window())
                .unwrap();
        };
        if same_update {
            cx.update(|cx| {
                close(cx);
                at_once(cx);
                // Before any observer had its turn.
                app.assert_wiped(&launch, cx);
            });
        } else {
            cx.update(close);
            cx.run_until_parked();
            assert!(cx.windows().is_empty());
            assert!(
                cx.update(|cx| crate::app::with_shared_shell(cx, |_, _| ()))
                    .is_none(),
                "the typed password outlived its window"
            );
            assert!(app.pasteboard.ledger().text.is_some());
            assert!(launch.exists() && app.secure_input.held());
            wait(&app, cx);
        }
        cx.run_until_parked();
        cx.update(|cx| app.assert_wiped(&launch, cx));
        assert!(cx.windows().is_empty(), "the lock opened a window");
    }
}

#[gpui::test]
fn idle_time_locks_without_a_window(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "idle_time_locks_without_a_window") {
        return;
    }
    locks_without_a_window(
        cx,
        |_, cx| {
            activity::reset(SystemTime::now() - LONG_AGO);
            cx.executor()
                .advance_clock(Duration::from_secs(IDLE_CHECK_SECS));
        },
        |cx| {
            activity::reset(SystemTime::now() - LONG_AGO);
            assert!(crate::app::services::lock::lock_if_overdue(cx));
        },
    );
}

#[gpui::test]
fn a_session_lock_locks_without_a_window(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "a_session_lock_locks_without_a_window") {
        return;
    }
    locks_without_a_window(
        cx,
        |app, _| app.session.lock(),
        |cx| lock_service::lock_all(LockReason::Session, cx),
    );
}

#[gpui::test]
fn lock_everything_locks_without_a_window(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "lock_everything_locks_without_a_window") {
        return;
    }
    locks_without_a_window(cx, |_, cx| cx.update(menubar::lock_all), menubar::lock_all);
}

/// The Mac was locked with a password half typed and nothing open. The
/// password doesn't wait on the screen for whoever comes back.
#[gpui::test]
fn a_session_lock_clears_a_password_nobody_sent(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.state.update(cx, |state, cx| {
        let _ = state.lock_vault(cx);
    });
    let main = app.open_window(cx);
    app.type_a_password(main, cx);
    assert!(!app.state.read_with(cx, |state, _| state.has_any_unlocked()));

    app.session.lock();
    cx.run_until_parked();
    assert_eq!(typed_password(main, cx), "");
    assert!(!app.secure_input.held());
    app.state.read_with(cx, |state, _| {
        assert!(state.notice().is_none(), "there was no draft to lose");
    });
}

/// Reports from macOS trail in after the Mac woke up. By then the user can
/// have the quick access panel open and be typing: closing it would send the
/// rest to the app in front. There is nothing to lock behind it.
#[gpui::test]
fn a_late_wake_up_leaves_the_locked_panel_open(cx: &mut TestAppContext) {
    let app = bench(cx);
    let on_the_unlock_screen = |state: &AppState| state.pending_unlock_path().is_some();
    app.state.update(cx, |state, cx| {
        let _ = state.lock_vault(cx);
        state.request_password(vault("Second"), cx);
    });
    cx.run_until_parked();
    // Nor is there with a password behind it that was typed before the sleep.
    app.state.update(cx, |state, cx| {
        state.set_held(Held::TypedInMain, true, cx);
    });
    crate::app::time::wall_clock_for_test::move_forward(Duration::from_secs(3600));
    cx.update(panel::open);
    cx.run_until_parked();

    app.session.wake();
    cx.run_until_parked();
    assert!(cx.update(|cx| panel::is_open(cx)), "the panel is gone");
    app.state.update(cx, |state, cx| {
        state.set_held(Held::TypedInMain, false, cx);
    });
    assert!(
        app.state
            .read_with(cx, |state, _| on_the_unlock_screen(state))
    );

    // A real lock takes the panel and the unlock screen with it.
    app.session.lock();
    cx.run_until_parked();
    assert!(!cx.update(|cx| panel::is_open(cx)));
    assert!(
        !app.state
            .read_with(cx, |state, _| on_the_unlock_screen(state))
    );

    // With a vault open behind the unlock screen, or one being opened, there
    // is something the lock may have missed.
    type Setup<'a> = &'a dyn Fn(&mut TestAppContext);
    let something_to_lock: [Setup; 2] = [
        &|cx| {
            app.unlock(cx);
            app.state
                .update(cx, |state, cx| state.request_password(vault("Second"), cx));
        },
        // From before the Mac went to sleep, not by someone who is back.
        &|cx| {
            app.state.update(cx, |state, cx| {
                state.begin_open(vault("Second"), cx);
            });
            crate::app::time::wall_clock_for_test::move_forward(Duration::from_secs(3600));
        },
    ];
    for set_up in something_to_lock {
        set_up(cx);
        cx.run_until_parked();
        cx.update(panel::open);
        cx.run_until_parked();
        assert!(cx.update(|cx| panel::is_open(cx)));
        app.session.wake();
        cx.run_until_parked();
        assert!(!cx.update(|cx| panel::is_open(cx)));
        app.state.read_with(cx, |state, _| {
            assert!(matches!(state.vault_status(), VaultStatus::Empty));
            assert!(!state.has_any_unlocked());
        });
    }
}

/// Whoever draws the lock screen learns what the user did, or that nobody did
/// anything, and by then nothing is left to see. Closing the window is not
/// here: it hides the app, which the test platform cannot do.
#[gpui::test]
fn each_lock_says_why_once_everything_is_gone(cx: &mut TestAppContext) {
    let app = bench(cx);
    let main = app.open_window(cx);
    let heard = Rc::new(RefCell::new(Vec::new()));
    let service = cx.update(|cx| crate::app::services::lock::install(&app.state, cx));
    cx.update(|cx| {
        let heard = heard.clone();
        let state = app.state.clone();
        let pasteboard = app.pasteboard.clone();
        cx.subscribe(&service, move |_, event: &Locked, cx| {
            assert!(!state.read(cx).has_any_unlocked());
            assert_eq!(pasteboard.ledger().text, None);
            heard.borrow_mut().push(event.reason);
        })
        .detach();
    });

    type Way<'a> = (LockReason, &'a dyn Fn(&mut TestAppContext));
    let ways: [Way; 5] = [
        (LockReason::Click, &|cx| {
            shell(main, cx, |shell, window, cx| {
                shell.click_lock_vault(&ClickEvent::default(), window, cx)
            })
        }),
        (LockReason::Key, &|cx| cx.dispatch_action(main, LockVault)),
        (LockReason::Menu, &|cx| cx.update(menubar::lock_all)),
        (LockReason::Idle, &|cx| {
            activity::reset(SystemTime::now() - LONG_AGO);
            cx.executor()
                .advance_clock(Duration::from_secs(IDLE_CHECK_SECS));
        }),
        (LockReason::Session, &|_| app.session.lock()),
    ];
    for (reason, lock) in ways {
        app.unlock(cx);
        cx.update(|cx| app.copy(cx));
        lock(cx);
        cx.run_until_parked();
        assert_eq!(heard.take(), [reason]);
    }
}

/// Locks while a save runs that cannot work: the folder does not exist.
pub(super) fn lock_over_a_save_that_fails(app: &Bench, cx: &mut TestAppContext) {
    app.state.update(cx, |state, cx| state.save_async(cx));
    cx.update(|cx| lock_service::lock_all(LockReason::Idle, cx));
    cx.run_until_parked();
    app.state.read_with(cx, |state, _| {
        assert!(matches!(
            state.vault_status(),
            VaultStatus::LockedPendingSave
        ));
        assert!(state.failed_save_behind_the_lock().is_some());
    });
}

/// The Mac wakes up over a vault that is locked and whose last save failed,
/// perhaps because the share had gone with the network. It is tried again,
/// unless the user is back already and types into the quick access panel.
#[gpui::test]
fn a_wake_up_tries_a_failed_save_again(cx: &mut TestAppContext) {
    let app = bench(cx);
    lock_over_a_save_that_fails(&app, cx);
    let locks = Rc::new(RefCell::new(Vec::new()));
    let service = cx.update(|cx| crate::app::services::lock::install(&app.state, cx));
    let heard = locks.clone();
    cx.update(|cx| {
        cx.subscribe(&service, move |_, event: &Locked, _| {
            heard.borrow_mut().push(event.reason);
        })
        .detach();
    });
    cx.update(panel::open);
    cx.run_until_parked();
    app.session.wake();
    cx.run_until_parked();
    assert!(cx.update(|cx| panel::is_open(cx)), "the panel is gone");
    assert_eq!(locks.take(), []);

    cx.update(panel::close);
    cx.run_until_parked();
    app.session.wake();
    cx.run_until_parked();
    assert_eq!(locks.take(), [LockReason::Session]);
}

/// FerrisPass tries again by itself while somebody reaches for a button. No
/// button may move then or give its place to another one. For a file that
/// another program changed "Save again" can't help, so it isn't there.
#[gpui::test]
fn the_buttons_behind_the_lock_stay_in_place_while_a_try_runs(cx: &mut TestAppContext) {
    let app = bench(cx);
    let main = app.open_window(cx);
    app.unlock(cx);
    lock_over_a_save_that_fails(&app, cx);
    let buttons = |cx: &mut TestAppContext| {
        let mut window = gpui::VisualTestContext::from_window(main, cx);
        let buttons = [
            "locked-retry-save",
            "locked-unlock-unsaved",
            "locked-discard-arm",
        ];
        buttons.map(|id| window.debug_bounds(id))
    };
    let before = buttons(cx);
    assert!(before.iter().all(Option::is_some), "{before:?}");
    app.state.update(cx, |state, cx| {
        state.retry_unpersisted_vault_saves(cx);
        assert_eq!(state.save_status(), &SaveStatus::Saving, "a try is running");
    });
    assert_eq!(buttons(cx), before);
    cx.run_until_parked();
    assert_eq!(buttons(cx), before);

    // With another reason, which takes another number of lines, the way out that
    // loses something stays where it is.
    app.state.update(cx, |state, cx| {
        state.pretend_the_reason_is(crate::keepass::SaveTrouble::NotAllowed, cx);
    });
    assert_eq!(buttons(cx)[2], before[2]);
    app.state.update(cx, |state, cx| {
        state.pretend_the_reason_is(crate::keepass::SaveTrouble::ChangedElsewhere, cx);
    });
    let [again, unlock, discard] = buttons(cx);
    assert_eq!(again, None, "a button that can't help");
    let sides = |bounds: Option<gpui::Bounds<gpui::Pixels>>| {
        bounds.map(|bounds| (bounds.left(), bounds.right()))
    };
    assert_eq!(sides(unlock), sides(before[0]), "the one that does");
    assert_eq!(discard, before[2]);
}

/// Whoever reads from the top knows what a press is about before they come to
/// the button. That goes for the reason and for what is lost with the changes.
#[gpui::test]
fn what_is_wrong_stands_above_the_button(cx: &mut TestAppContext) {
    let app = bench(cx);
    let main = app.open_window(cx);
    app.unlock(cx);
    lock_over_a_save_that_fails(&app, cx);
    let bounds = |id: &'static str, cx: &mut TestAppContext| {
        let mut window = gpui::VisualTestContext::from_window(main, cx);
        let bounds = window.debug_bounds(id);
        bounds.unwrap_or_else(|| panic!("no {id}"))
    };
    let gap = |button: &'static str, cx: &mut TestAppContext| {
        let words = bounds("fp-text-field-error", cx);
        f32::from(bounds(button, cx).top() - words.bottom())
    };
    let reason = gap("locked-retry-save", cx);
    app.state
        .update(cx, |state, cx| state.arm_discard_deferred(true, cx));
    cx.run_until_parked();
    let loss = gap("locked-discard-confirm", cx);
    assert!((reason - 20.).abs() < 0.6, "{reason}");
    assert_eq!(reason, loss);
}

/// That the changes are not saved is the title, and that FerrisPass is locked is
/// none then. It is longer than the usual one and takes one line all the same, or
/// the button under it would move once a save has failed.
#[gpui::test]
fn the_title_of_a_failed_save_takes_one_line(cx: &mut TestAppContext) {
    let app = bench(cx);
    let main = app.open_window(cx);
    app.unlock(cx);
    lock_over_a_save_that_fails(&app, cx);
    for (language, title, usual) in [
        (
            Language::English,
            "lock-title Your changes are not saved yet",
            "lock-title FerrisPass is locked",
        ),
        (
            Language::German,
            "lock-title Deine Änderungen sind noch nicht gesichert",
            "lock-title FerrisPass ist gesperrt",
        ),
    ] {
        for text in [TextSize::Standard, TextSize::Large] {
            shown_in::with(language, || {
                cx.update(|cx| {
                    ds::apply_choice(ThemeChoice::Light, text, None, cx);
                    cx.refresh_windows();
                });
                let mut window = gpui::VisualTestContext::from_window(main, cx);
                window.simulate_resize(gpui::size(gpui::px(900.), gpui::px(600.)));
                window.run_until_parked();
                let title = window.debug_bounds(title).expect("what is wrong");
                let line = TextStyle::Display.line_height() * ds::text_size_points(text)
                    / ds::text_size_points(TextSize::Standard);
                assert!(
                    (f32::from(title.size.height) - line).abs() < 1.5,
                    "{language:?} {text:?}"
                );
                assert_eq!(window.debug_bounds(usual), None, "{language:?} {text:?}");
            });
        }
    }
    // What is in the file already is not called unsaved.
    app.state.update(cx, |state, cx| {
        state.pretend_the_reason_is(crate::keepass::SaveTrouble::Unconfirmed, cx);
    });
    cx.run_until_parked();
    let mut window = gpui::VisualTestContext::from_window(main, cx);
    let usual = window.debug_bounds("lock-title FerrisPass is locked");
    assert!(usual.is_some());
}

/// The person is about to confirm the discard, and just then a try gets past
/// the point where it can be stopped. The button is dimmed until that is over.
#[gpui::test]
fn a_discard_cannot_be_confirmed_while_a_try_publishes(cx: &mut TestAppContext) {
    let app = bench(cx);
    let main = app.open_window(cx);
    app.unlock(cx);
    lock_over_a_save_that_fails(&app, cx);
    app.state
        .update(cx, |state, cx| state.arm_discard_deferred(true, cx));
    let confirm = |cx: &mut TestAppContext| {
        let mut window = gpui::VisualTestContext::from_window(main, cx);
        let button = window.debug_bounds("locked-discard-confirm");
        button.expect("the button stays there")
    };
    let before = confirm(cx);
    app.state
        .update(cx, |state, cx| state.pretend_a_try_publishes(cx));
    assert_eq!(confirm(cx), before);
    let mut window = gpui::VisualTestContext::from_window(main, cx);
    window.simulate_click(before.center(), gpui::Modifiers::none());
    app.state.read_with(cx, |state, _| {
        assert!(state.discard_deferred_armed(), "the click went through");
        assert!(state.failed_save_behind_the_lock().is_some());
    });
}

#[gpui::test]
fn a_save_that_fails_after_the_lock_waits_for_the_next_window(cx: &mut TestAppContext) {
    let app = bench(cx);
    app.unlock(cx);
    let slip = |cx: &mut TestAppContext| {
        app.state.read_with(cx, |state, _| {
            let (notice, all) = state.notice()?;
            assert_eq!(all, 1, "said twice");
            Some(notice.text.clone())
        })
    };
    lock_over_a_save_that_fails(&app, cx);

    let main = app.open_window(cx);
    let says = crate::tr!("lock.not_saved", vault = "Work.kdbx");
    assert_eq!(slip(cx), Some(says.clone()));
    app.state.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert_eq!(slip(cx), Some(says));

    // The window that is there shows the failed save itself, as before.
    app.state
        .update(cx, |state, cx| state.discard_deferred_saves_and_lock(cx));
    app.unlock(cx);
    lock_over_a_save_that_fails(&app, cx);
    assert_eq!(slip(cx), None);

    // Once the changes are given up there is nothing left to say.
    main.update(cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    app.state.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    app.state
        .update(cx, |state, cx| state.discard_deferred_saves_and_lock(cx));
    cx.run_until_parked();
    app.open_window(cx);
    assert_eq!(slip(cx), None);
}

/// Each screen of a lock begins at its top, however far down somebody was in
/// the one before.
#[gpui::test]
fn every_screen_of_a_lock_begins_at_its_top(cx: &mut TestAppContext) {
    let app = bench(cx);
    let main = app.open_window(cx);
    gpui::VisualTestContext::from_window(main, cx).simulate_resize(gpui::size(px(860.), px(300.)));
    let is_down = |cx: &mut TestAppContext| {
        shell(main, cx, |shell, _, _| {
            let scroll = shell.lock_scroll();
            assert!(scroll.max_offset().y > px(20.), "the test needs a cut");
            scroll.offset().y < px(0.)
        })
    };
    let scroll_down = |cx: &mut TestAppContext| {
        shell(main, cx, |shell, _, cx| {
            let scroll = shell.lock_scroll();
            scroll.set_offset(gpui::point(px(0.), -scroll.max_offset().y));
            cx.notify();
        });
        assert!(is_down(cx));
    };
    for round in 0..2 {
        app.unlock(cx);
        lock_over_a_save_that_fails(&app, cx);
        assert!(!is_down(cx), "the one that waits, {round}");
        scroll_down(cx);
        app.state
            .update(cx, |state, cx| state.discard_deferred_saves_and_lock(cx));
        cx.run_until_parked();
        assert!(!is_down(cx), "the one that asks, {round}");
        scroll_down(cx);
        app.state
            .update(cx, |state, cx| state.request_password(vault("Second"), cx));
        cx.run_until_parked();
        assert!(!is_down(cx), "the one of another vault, {round}");
        scroll_down(cx);
    }
}

/// Return presses the one button there is, the way out needs a click, and
/// Escape takes the question back. A held Return does nothing.
#[gpui::test]
fn return_never_gives_the_changes_up(cx: &mut TestAppContext) {
    let app = bench(cx);
    let main = app.open_window(cx);
    app.unlock(cx);
    lock_over_a_save_that_fails(&app, cx);
    let keys = |cx: &mut TestAppContext, keys: &str| {
        gpui::VisualTestContext::from_window(main, cx).simulate_keystrokes(keys);
        cx.run_until_parked();
    };
    let armed = |cx: &mut TestAppContext| {
        app.state
            .read_with(cx, |state, _| state.discard_deferred_armed())
    };
    let waits = |cx: &mut TestAppContext| {
        app.state
            .read_with(cx, |state, _| state.failed_save_behind_the_lock().is_some())
    };
    keys(cx, "enter");
    assert!(waits(cx), "another try, which fails as well");
    assert!(!armed(cx));

    let mut window = gpui::VisualTestContext::from_window(main, cx);
    let arm = window
        .debug_bounds("locked-discard-arm")
        .expect("the way out");
    window.simulate_click(arm.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    assert!(armed(cx));
    keys(cx, "enter enter");
    assert!(waits(cx) && armed(cx), "Return does not answer it");
    keys(cx, "escape");
    assert!(!armed(cx));
    assert!(waits(cx));
}

/// While a lock waits for a save, nothing leads to another vault: neither the
/// switcher nor a file. Before it, all of them do.
#[gpui::test]
fn a_waiting_lock_opens_no_other_vault(cx: &mut TestAppContext) {
    let app = bench(cx);
    let main = app.open_window(cx);
    app.unlock(cx);
    let leads_away = |cx: &mut TestAppContext, action: &dyn gpui::Action| {
        let mut window = gpui::VisualTestContext::from_window(main, cx);
        window.update(|window, cx| window.dispatch_action(action.boxed_clone(), cx));
        cx.run_until_parked();
        let overlay = app.state.read_with(cx, |state, _| state.overlay().clone());
        app.state.update(cx, |state, cx| state.close_overlay(cx));
        let asks_for_a_file = cx.did_prompt_for_paths();
        if asks_for_a_file {
            cx.simulate_path_prompt_response(|_| None);
        }
        cx.run_until_parked();
        let another = cx.update(|cx| start::handle(cx));
        if let Some(window) = another {
            let mut window = gpui::VisualTestContext::from_window(window, cx);
            window.update(crate::app::actions::request_window_close);
            cx.run_until_parked();
        }
        overlay != crate::app::Overlay::None || asks_for_a_file || another.is_some()
    };
    // Only the shell keeps the file and the window for one more vault away.
    // The state refuses the others as well.
    let ways: [(&dyn gpui::Action, &str); 4] = [
        (&OpenVault, "a file"),
        (&CreateVault, "a new vault"),
        (&OpenVaultSwitcher, "the switcher"),
        (&AddSharePointVault, "SharePoint"),
    ];
    for (action, says) in ways {
        assert!(leads_away(cx, action), "{says}");
    }

    lock_over_a_save_that_fails(&app, cx);
    for (action, says) in ways {
        assert!(!leads_away(cx, action), "{says}");
    }
}

/// Locks over changes in two vaults that cannot be saved: their folders do
/// not exist.
fn lock_over_two_vaults(app: &Bench, cx: &mut TestAppContext) {
    for name in ["Work", "Club"] {
        app.state.update(cx, |state, cx| {
            state.park_for_test();
            state.open_for_test(vault(name), document());
            state.save_async(cx);
        });
        cx.run_until_parked();
    }
    cx.update(|cx| lock_service::lock_all(LockReason::Idle, cx));
    cx.run_until_parked();
    let waits = app
        .state
        .read_with(cx, |state, _| state.vaults_behind_the_lock().len());
    assert_eq!(waits, 2);
}

/// Every vault that waits is named, since giving the changes up is about all
/// of them, and the reason says whose it is.
#[gpui::test]
fn a_waiting_lock_names_every_vault(cx: &mut TestAppContext) {
    let app = bench(cx);
    let main = app.open_window(cx);
    lock_over_two_vaults(&app, cx);
    let screen = |cx: &mut TestAppContext| {
        shell(main, cx, |shell, _, cx| shell.waiting_lock(cx)).expect("the lock waits")
    };
    let (names, paths) = screen(cx).names().expect("two vaults");
    assert_eq!(names, "Work, Club");
    assert!(paths.contains("Work.kdbx") && paths.contains("Club.kdbx"));
    assert_eq!(screen(cx).whose("No room.".into()), "Work: No room.");

    let mut window = gpui::VisualTestContext::from_window(main, cx);
    let arm = window.debug_bounds("locked-discard-arm").expect("a button");
    window.simulate_click(arm.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    let screen = screen(cx);
    assert!(screen.facts.discards);
    assert_eq!(screen.facts.vaults, 2);
    let (names, _) = screen.names().expect("two vaults");
    assert_eq!(names, "Work, Club", "the question is about both");
}

/// One vault alone needs no name before the reason: it stands above.
#[gpui::test]
fn a_waiting_lock_over_one_vault_says_its_name_once(cx: &mut TestAppContext) {
    let app = bench(cx);
    let main = app.open_window(cx);
    app.unlock(cx);
    lock_over_a_save_that_fails(&app, cx);
    let screen = shell(main, cx, |shell, _, cx| shell.waiting_lock(cx));
    let screen = screen.expect("the lock waits");
    assert_eq!(screen.names().expect("a vault").0, "Work");
    assert_eq!(screen.whose("No room.".into()), "No room.");
}

/// Something can still be lost here, so Ferris is not on the screen: neither
/// while it saves, nor once that has failed, nor while it asks, nor on the
/// lock screen that leads back to the changes. What stands below his place
/// stands where it does with him.
#[gpui::test]
fn ferris_is_not_beside_changes_that_can_be_lost(cx: &mut TestAppContext) {
    let app = bench(cx);
    let main = app.open_window(cx);
    let at = |cx: &mut TestAppContext, id: &'static str| {
        gpui::VisualTestContext::from_window(main, cx).debug_bounds(id)
    };
    app.unlock(cx);
    lock_over_a_save_that_fails(&app, cx);
    let place = at(cx, "lock-figure").expect("his place");
    let nobody = |cx: &mut TestAppContext, when: &str| {
        assert_eq!(at(cx, "fp-ferris"), None, "{when}");
        assert_eq!(at(cx, "lock-figure"), Some(place), "{when}");
    };
    nobody(cx, "the save has failed");
    app.state.update(cx, |state, cx| state.save_on_request(cx));
    let facts = shell(main, cx, |shell, _, cx| shell.waiting_lock(cx));
    assert!(facts.is_some());
    nobody(cx, "it tries again");
    app.state
        .update(cx, |state, cx| state.arm_discard_deferred(true, cx));
    cx.run_until_parked();
    nobody(cx, "it asks whether they are to go");
    app.state.update(cx, |state, cx| {
        state.arm_discard_deferred(false, cx);
        state.pretend_the_reason_is(SaveTrouble::BothChanged, cx);
        state.unlock_unsaved_vault(cx);
    });
    cx.run_until_parked();
    assert!(shell(main, cx, |shell, window, cx| shell.lock_screen(window, cx)).is_some());
    nobody(cx, "the way back to them");
    // Its file does not exist in this test, and the field is there.
    cx.simulate_input(main, "pw");
    // A press on the button is what wakes him over any other vault.
    let button = at(cx, "unlock-submit").expect("the field");
    let button = gpui::point(button.right() - px(30.), button.center().y);
    gpui::VisualTestContext::from_window(main, cx).simulate_click(button, gpui::Modifiers::none());
    cx.run_until_parked();
    assert!(app.state.read_with(cx, |state, _| state.has_any_unlocked()));
    assert!(shell(main, cx, |shell, _, _| shell.leaving.is_none()));
    // Another vault has nothing to do with it.
    app.state
        .update(cx, |state, cx| state.request_password(vault("Second"), cx));
    cx.run_until_parked();
    assert!(at(cx, "fp-ferris").is_some());
}

/// Both sides have changed the same thing, and a save looks at it once more.
/// Perhaps nothing is left to choose, so the screen only says that it saves.
/// What was changed can still be given up: this is no save that takes long.
#[gpui::test]
fn a_waiting_lock_speaks_of_two_versions_after_its_save(cx: &mut TestAppContext) {
    let app = bench(cx);
    let main = app.open_window(cx);
    app.unlock(cx);
    lock_over_a_save_that_fails(&app, cx);
    let both_changed = SaveTrouble::BothChanged;
    app.state.update(cx, |state, cx| {
        state.pretend_the_reason_is(both_changed, cx)
    });
    let facts = |cx: &mut TestAppContext| {
        let screen = shell(main, cx, |shell, _, cx| shell.waiting_lock(cx));
        screen.expect("the lock waits").facts
    };
    let has_ended = facts(cx);
    assert_eq!(has_ended.trouble, Some(both_changed));
    assert!(matches!(
        has_ended.stage(),
        Stage::Failed {
            way: Way::Unlock,
            ..
        }
    ));

    app.state.update(cx, |state, cx| state.save_on_request(cx));
    let runs = facts(cx);
    assert_eq!(runs.stage(), Stage::Saving { slow: None });
    assert!(runs.offers_to_discard());
    cx.run_until_parked();
    assert!(matches!(facts(cx).stage(), Stage::Failed { .. }));
}

/// A Return that is still held from somewhere else presses no button of the
/// waiting lock. A fresh one presses the button somebody went to with Tab, and
/// the keyboard does not stay on a button that goes.
#[gpui::test]
fn a_held_return_presses_no_button_of_a_waiting_lock(cx: &mut TestAppContext) {
    let app = bench(cx);
    let main = app.open_window(cx);
    app.unlock(cx);
    lock_over_a_save_that_fails(&app, cx);
    let armed = |cx: &mut TestAppContext| {
        app.state
            .read_with(cx, |state, _| state.discard_deferred_armed())
    };
    let tap = |cx: &mut TestAppContext, key: &str| {
        let mut window = gpui::VisualTestContext::from_window(main, cx);
        window.simulate_keystrokes(key);
        window.simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse_with_os(key, gpui::OperatingSystem::Mac)
                .expect("a key"),
        });
        cx.run_until_parked();
    };
    let has_the_keyboard = |cx: &mut TestAppContext| {
        shell(main, cx, |shell, window, _| {
            shell.focus_handle.is_focused(window)
        })
    };
    tap(cx, "tab");
    assert!(!has_the_keyboard(cx), "a button has it");
    tap(cx, "enter");
    assert!(
        !has_the_keyboard(cx),
        "a button that cannot be pressed for a while keeps the keyboard"
    );

    for stop in ["Unlock…", "Discard changes…"] {
        tap(cx, "tab");
        key_repeat::fake::set_held(true);
        tap(cx, "enter");
        key_repeat::fake::set_held(false);
        assert!(!armed(cx), "it was held on {stop}");
        let waits = shell(main, cx, |shell, _, cx| shell.waiting_lock(cx).is_some());
        assert!(waits, "it was held on {stop}");
    }
    tap(cx, "enter");
    assert!(armed(cx), "a press of its own");
}

/// Something is chosen in the switcher only while it is there: not by the
/// second of two presses, and not once a lock waits.
#[gpui::test]
fn nothing_is_chosen_in_a_switcher_that_is_gone(cx: &mut TestAppContext) {
    let app = bench(cx);
    let main = app.open_window(cx);
    app.unlock(cx);
    let choose = |cx: &mut TestAppContext, stop: Stop| {
        shell(main, cx, |shell, window, cx| {
            shell.choose_vault(stop, window, cx);
        });
    };
    let asks_for_a_file = |cx: &mut TestAppContext| {
        let asks = cx.did_prompt_for_paths();
        if asks {
            cx.simulate_path_prompt_response(|_| None);
            cx.run_until_parked();
        }
        asks
    };
    choose(cx, Stop::OpenFile);
    assert!(!asks_for_a_file(cx), "no switcher is there");
    app.state.update(cx, |state, cx| {
        state.open_overlay(Overlay::NotSaved, cx);
    });
    choose(cx, Stop::OpenFile);
    assert!(!asks_for_a_file(cx));
    app.state.read_with(cx, |state, _| {
        assert_eq!(
            *state.overlay(),
            Overlay::NotSaved,
            "it closes nothing else"
        );
    });
    let open = |cx: &mut TestAppContext| {
        app.state.update(cx, |state, cx| {
            state.open_overlay(Overlay::VaultSwitcher, cx);
        });
        cx.run_until_parked();
    };
    open(cx);
    choose(cx, Stop::OpenFile);
    assert!(asks_for_a_file(cx), "it is there");

    lock_over_a_save_that_fails(&app, cx);
    open(cx);
    choose(cx, Stop::OpenFile);
    assert!(!asks_for_a_file(cx), "a lock waits");
}

/// What somebody typed into the switcher does not outlast it.
#[gpui::test]
fn the_switcher_forgets_what_was_typed(cx: &mut TestAppContext) {
    let app = bench(cx);
    let main = app.open_window(cx);
    app.unlock(cx);
    let typed = |cx: &mut TestAppContext| {
        shell(main, cx, |shell, _, cx| {
            shell.vault_switcher.read(cx).typed(cx)
        })
    };
    let begin = |cx: &mut TestAppContext| {
        let mut window = gpui::VisualTestContext::from_window(main, cx);
        window.simulate_keystrokes("cmd-o w o");
        cx.run_until_parked();
        assert_eq!(typed(cx), "wo");
    };
    begin(cx);
    gpui::VisualTestContext::from_window(main, cx).simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(typed(cx), "");
    begin(cx);
    cx.update(|cx| lock_service::lock_all(LockReason::Idle, cx));
    cx.run_until_parked();
    assert_eq!(typed(cx), "");
}
