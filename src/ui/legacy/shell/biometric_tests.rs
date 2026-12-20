//! The unlock screen's own Touch ID prompt next to the quick access panel's.
//!
//! The unlock screen schedules its prompt when it comes to the front and
//! starts it a moment later. An attempt the panel starts in between must not
//! be replaced by it: the second attempt would make the first one stale,
//! and the vault would stay locked after two prompts.

use super::*;
use crate::app::services::clipboard::ClipboardService;
use crate::app::unlock::touch_id::{self, Answer, PanelTrigger};
use crate::biometric::memory::InMemoryBiometricStore;
use crate::biometric::registry::{BiometricEnrollment, BiometricRegistry};
use crate::biometric::{BiometricError, BiometricStore, EnrollmentId};
use crate::clipboard::{AccessBehavior, fake::FakePasteboard};
use crate::platform::secure_input::{self, fake::FakeApi};
use gpui::{TestAppContext, WindowHandle};
use gpui_component::Root;
use keepass::config::{DatabaseConfig, KdfConfig};
use keepass::{Database, DatabaseKey};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

/// The unlock screen of an enrolled vault, in a window of the real shell.
struct Screen {
    state: Entity<AppState>,
    store: Arc<InMemoryBiometricStore>,
    shell: Entity<AppShell>,
    window: WindowHandle<Root>,
    path: PathBuf,
    _dir: tempfile::TempDir,
}

/// What every shell here needs: the GPUI Kit, the actions, and fakes for
/// the clipboard and secure input.
fn app(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_component::init(cx);
        crate::app::actions::init(cx);
        ClipboardService::install_for_test(
            cx,
            Box::new(FakePasteboard::new(AccessBehavior::Default)),
        );
        secure_input::fake::install(cx, FakeApi::new());
    });
}

/// The unlock screen for a vault file that exists, enrolled for Touch ID
/// with the sensor in reach. The window comes to the front while the
/// vault's header check is still out, so the screen schedules nothing yet.
fn screen(cx: &mut TestAppContext) -> Screen {
    let dir = tempfile::tempdir().expect("a folder for the vault");
    let path = dir.path().join("nordhafen.kdbx");
    let database = Database::with_config(DatabaseConfig {
        kdf_config: KdfConfig::Aes { rounds: 1_000 },
        ..DatabaseConfig::default()
    });
    let mut file = std::fs::File::create(&path).expect("create the vault file");
    database
        .save(&mut file, DatabaseKey::new().with_password("pw"))
        .expect("write the vault file");
    let store = Arc::new(InMemoryBiometricStore::available());
    let id = EnrollmentId::new_random();
    store.enroll(&id, "pw").expect("enrol");
    let mut registry = BiometricRegistry::new();
    registry.upsert(
        path.clone(),
        BiometricEnrollment {
            id,
            keyfile: None,
            enrolled_at: chrono::Local::now(),
        },
    );
    let shared: Arc<dyn BiometricStore> = store.clone();
    let waiting = path.clone();
    let state = cx.new(|cx| {
        let mut state = AppState::with_biometric(shared, registry);
        state.request_password(waiting, cx);
        state
    });
    let mut shell = None;
    let window = cx.add_window(|window, cx| {
        let view = cx.new(|cx| AppShell::new(state.clone(), window, cx));
        shell = Some(view.clone());
        Root::new(view, window, cx)
    });
    cx.run_until_parked();
    // A header check that has not come back holds the prompt.
    state.update(cx, |state, cx| {
        state.begin_kdf_check(cx);
    });
    AnyWindowHandle::from(window)
        .update(cx, |_, window, _| window.activate_window())
        .expect("the window");
    cx.run_until_parked();
    let screen = Screen {
        state,
        store,
        shell: shell.expect("the shell"),
        window,
        path,
        _dir: dir,
    };
    assert_eq!(screen.retrieves(), 0, "a prompt before the header was read");
    screen
}

impl Screen {
    fn retrieves(&self) -> usize {
        self.store.retrieve_calls().len()
    }

    /// The header check comes back and the screen schedules its prompt.
    /// When `panel` says so, the panel starts its attempt right after, in
    /// the same turn, before the scheduled prompt starts. Then everything
    /// runs. Returns the panel's answer, if it had one.
    fn schedule(&self, cx: &mut TestAppContext, panel: bool) -> Vec<Answer> {
        let answers = Rc::new(RefCell::new(Vec::new()));
        let noted = answers.clone();
        let (shell, state, path) = (self.shell.clone(), self.state.clone(), self.path.clone());
        AnyWindowHandle::from(self.window)
            .update(cx, |_, window, cx| {
                state.update(cx, |state, cx| {
                    let check = state.begin_kdf_check(cx);
                    state.finish_kdf_check(check, path, None, cx);
                });
                shell.update(cx, |shell, cx| {
                    shell.schedule_automatic_biometric_unlock(window, cx);
                });
                if panel {
                    let token = touch_id::confirm(PanelTrigger::ReturnKey).expect("Return");
                    let on_done = Box::new(move |answer, _: &mut gpui::App| {
                        noted.borrow_mut().push(answer);
                    });
                    touch_id::unlock_from_panel(token, state, false, Box::new(|_| {}), on_done, cx)
                        .expect("the panel's attempt starts");
                }
            })
            .expect("the window");
        cx.run_until_parked();
        answers.borrow().clone()
    }
}

#[gpui::test]
fn the_unlock_form_pauses_both_fields_until_system_cancel(cx: &mut TestAppContext) {
    app(cx);
    for password in [true, false] {
        let s = screen(cx);
        let handle = AnyWindowHandle::from(s.window);
        let field = cx.read(|cx| {
            let shell = s.shell.read(cx);
            if password {
                shell.password_input.clone()
            } else {
                shell.keyfile_input.clone()
            }
        });
        let focus = |cx: &mut TestAppContext| {
            handle
                .update(cx, |_, window, cx| {
                    field.update(cx, |input, cx| input.focus(window, cx));
                })
                .unwrap();
            cx.run_until_parked();
        };
        focus(cx);
        cx.simulate_input(handle, "a");
        assert_eq!(cx.read(|cx| field.read(cx).value().len()), 1);
        let launch = s
            .state
            .update(cx, |state, cx| state.begin_biometric_unlock(cx))
            .unwrap();
        cx.run_until_parked();
        cx.simulate_input(handle, "b");
        assert_eq!(
            cx.read(|cx| field.read(cx).value().len()),
            1,
            "the form accepted text during the system prompt"
        );
        handle
            .update(cx, |_, window, cx| {
                let shell = s.shell.read(cx);
                for input in [&shell.password_input, &shell.keyfile_input] {
                    assert!(!input.read(cx).is_editable());
                    assert!(!input.read(cx).focus_handle(cx).is_focused(window));
                }
                assert!(shell.secure_input.is_none());
            })
            .unwrap();
        s.state.update(cx, |state, cx| {
            state.fail_biometric_unlock(
                s.path.clone(),
                launch.generation,
                BiometricError::UserCancelled,
                cx,
            );
        });
        cx.run_until_parked();
        assert!(cx.read(|cx| field.read(cx).is_editable()));
        cx.simulate_input(handle, "x");
        assert_eq!(
            cx.read(|cx| field.read(cx).value().len()),
            1,
            "an input regained focus without a click or Tab"
        );
        focus(cx);
        cx.simulate_input(handle, "c");
        assert_eq!(cx.read(|cx| field.read(cx).value().len()), 2);
    }
}

#[gpui::test]
fn the_unlock_form_rejects_actions_during_system_authentication(cx: &mut TestAppContext) {
    app(cx);
    let s = screen(cx);
    let handle = AnyWindowHandle::from(s.window);
    let launch = s
        .state
        .update(cx, |state, cx| state.begin_biometric_unlock(cx))
        .unwrap();
    cx.run_until_parked();
    handle
        .update(cx, |_, window, cx| {
            s.shell.update(cx, |shell, cx| {
                shell.on_action_toggle_biometric_enrollment(
                    &crate::app::actions::ToggleBiometricEnrollment,
                    window,
                    cx,
                );
                assert!(!shell.state.read(cx).pending_biometric_enrollment());
                shell.on_action_forget_biometric(&crate::app::actions::ForgetBiometric, window, cx);
                assert!(s.store.forget_calls().is_empty());
                shell.submit_password(window, cx);
                assert!(
                    shell
                        .state
                        .read(cx)
                        .unlock_prompt()
                        .unwrap()
                        .error
                        .is_none()
                );
                shell
                    .password_input
                    .update(cx, |input, cx| input.set_value("draft", window, cx));
                shell.submit_password(window, cx);
                assert_eq!(shell.password_input.read(cx).value().len(), 5);
                let keyfile = shell.keyfile_input.clone();
                keyfile.update(cx, |input, cx| input.set_value("ignored", window, cx));
                shell.on_keyfile_input_event(&keyfile, &InputEvent::Change, window, cx);
                assert!(shell.state.read(cx).pending_unlock_keyfile().is_none());
                shell.submit_biometric_unlock(window, cx);
                assert!(
                    shell
                        .state
                        .read(cx)
                        .biometric_unlock_is_current(launch.generation)
                );
                shell.cancel_unlock(window, cx);
                assert!(
                    shell
                        .state
                        .read(cx)
                        .biometric_unlock_is_current(launch.generation)
                );
            });
        })
        .unwrap();
    cx.simulate_keystrokes(handle, "enter escape");
    assert!(cx.read(|cx| {
        s.state
            .read(cx)
            .biometric_unlock_is_current(launch.generation)
    }));
    assert_eq!(s.retrieves(), 0);
}

#[gpui::test]
fn the_unlock_form_returns_after_a_cancel_failure_or_interruption(cx: &mut TestAppContext) {
    app(cx);
    for error in [
        BiometricError::UserCancelled,
        BiometricError::AuthFailed,
        BiometricError::Interrupted,
    ] {
        let s = screen(cx);
        let handle = AnyWindowHandle::from(s.window);
        let check_frame = |cx: &mut TestAppContext, pending| {
            let mut view = gpui::VisualTestContext::from_window(handle, cx);
            view.run_until_parked();
            assert_eq!(view.debug_bounds("unlock-pending").is_some(), pending);
            assert_eq!(view.debug_bounds("unlock-submit").is_none(), pending);
        };
        check_frame(cx, false);
        let launch = s
            .state
            .update(cx, |state, cx| state.begin_biometric_unlock(cx))
            .unwrap();
        check_frame(cx, true);
        s.state.update(cx, |state, cx| {
            state.fail_biometric_unlock(s.path.clone(), launch.generation, error, cx);
        });
        check_frame(cx, false);
        assert!(cx.read(|cx| s.shell.read(cx).password_input.read(cx).is_editable()));
        assert!(cx.read(|cx| s.shell.read(cx).keyfile_input.read(cx).is_editable()));
    }
}

#[gpui::test]
fn the_unlock_form_does_not_block_escape_in_an_open_vault(cx: &mut TestAppContext) {
    use crate::domain::{VaultGroup, VaultSnapshot};
    use crate::keepass::VaultDocument;
    app(cx);
    let s = screen(cx);
    // Model switching to a parked vault without pushing a real recent.
    s.state.update(cx, |state, cx| {
        state.begin_biometric_unlock(cx).unwrap();
        state.open_for_test(
            s.path.with_file_name("other.kdbx"),
            VaultDocument::new(
                Database::new(),
                VaultSnapshot::new(VaultGroup::default()),
                "pw".to_string(),
                None,
            ),
        );
        cx.notify();
    });
    cx.run_until_parked();
    AnyWindowHandle::from(s.window)
        .update(cx, |_, window, cx| {
            s.shell.update(cx, |shell, cx| {
                shell
                    .search_input
                    .update(cx, |input, cx| input.set_value("query", window, cx));
                shell.cancel_unlock(window, cx);
                assert!(
                    shell.search_input.read(cx).value().is_empty(),
                    "Escape left the vault search intact"
                );
            });
        })
        .unwrap();
}

#[gpui::test]
fn the_unlock_form_releases_focus_even_when_the_window_is_inactive(cx: &mut TestAppContext) {
    app(cx);
    let s = screen(cx);
    let handle = AnyWindowHandle::from(s.window);
    let field = cx.read(|cx| s.shell.read(cx).password_input.clone());
    handle
        .update(cx, |_, window, cx| {
            field.update(cx, |input, cx| {
                input.set_masked(false, window, cx);
                input.focus(window, cx);
            });
        })
        .unwrap();
    cx.run_until_parked();
    assert!(cx.read(|cx| s.shell.read(cx).secure_input.is_some()));
    cx.simulate_input(handle, "a");
    gpui::VisualTestContext::from_window(handle, cx).deactivate_window();
    cx.run_until_parked();
    assert!(!cx.read(|cx| field.read(cx).presentation().is_masked()));
    let launch = s
        .state
        .update(cx, |state, cx| state.begin_biometric_unlock(cx))
        .unwrap();
    cx.run_until_parked();
    handle
        .update(cx, |_, window, cx| {
            assert!(!window.is_window_active());
            assert!(!field.read(cx).focus_handle(cx).is_focused(window));
            window.activate_window();
        })
        .unwrap();
    cx.run_until_parked();
    assert!(cx.read(|cx| s.shell.read(cx).secure_input.is_none()));
    s.state.update(cx, |state, cx| {
        state.fail_biometric_unlock(
            s.path.clone(),
            launch.generation,
            BiometricError::UserCancelled,
            cx,
        );
    });
    cx.run_until_parked();
    assert!(cx.read(|cx| field.read(cx).presentation().is_masked()));
    assert!(cx.read(|cx| s.shell.read(cx).secure_input.is_none()));
    cx.simulate_input(handle, "x");
    assert_eq!(cx.read(|cx| field.read(cx).value().len()), 1);
    handle
        .update(cx, |_, window, cx| {
            field.update(cx, |input, cx| input.focus(window, cx));
        })
        .unwrap();
    cx.run_until_parked();
    assert!(cx.read(|cx| s.shell.read(cx).secure_input.is_some()));
}

#[gpui::test]
fn the_unlock_form_stays_paused_until_the_panel_finishes_opening(cx: &mut TestAppContext) {
    app(cx);
    let s = screen(cx);
    let handle = AnyWindowHandle::from(s.window);
    let password = cx.read(|cx| s.shell.read(cx).password_input.clone());
    handle
        .update(cx, |_, window, cx| {
            password.update(cx, |input, cx| input.focus(window, cx));
        })
        .unwrap();
    cx.run_until_parked();
    gpui::VisualTestContext::from_window(handle, cx).deactivate_window();
    cx.run_until_parked();
    let answered = Rc::new(std::cell::Cell::new(false));
    let mark = answered.clone();
    let result = Rc::new(RefCell::new(None));
    let done = result.clone();
    let path = s.path.clone();
    cx.update(|cx| {
        s.state.update(cx, |state, cx| {
            let check = state.begin_kdf_check(cx);
            state.finish_kdf_check(check, path.clone(), None, cx);
        });
        let token = touch_id::confirm(PanelTrigger::ReturnKey).unwrap();
        touch_id::unlock_from_panel(
            token,
            s.state.clone(),
            false,
            Box::new(move |_| {
                // Simulate a file change between reading the header and opening
                // this test's temporary vault. The open must fail after approval.
                std::fs::write(path, b"invalid").unwrap();
                mark.set(true);
            }),
            Box::new(move |answer, _| *done.borrow_mut() = Some(answer)),
            cx,
        )
        .unwrap();
    });
    while !answered.get() {
        assert!(cx.executor().tick());
    }
    assert!(result.borrow().is_none());
    assert!(!cx.read(|cx| password.read(cx).is_editable()));
    cx.run_until_parked();
    assert_eq!(*result.borrow(), Some(Answer::NotOpened));
    assert_eq!(s.retrieves(), 1);
    assert!(cx.read(|cx| password.read(cx).is_editable()));
    handle
        .update(cx, |_, window, cx| {
            assert!(!window.is_window_active());
            assert!(!password.read(cx).focus_handle(cx).is_focused(window));
            // Isolate focus restoration from the separate retry policy.
            // Model a visit that already used its automatic prompt.
            s.shell.update(cx, |shell, _| {
                shell.automatic_biometric_attempted_for = Some(s.path.clone());
            });
            window.activate_window();
        })
        .unwrap();
    cx.run_until_parked();
    assert_eq!(
        s.retrieves(),
        1,
        "an automatic retry masked the panel result"
    );
    cx.simulate_input(handle, "x");
    assert!(cx.read(|cx| password.read(cx).value().is_empty()));
}

/// The screen schedules its prompt, the panel starts an attempt before the
/// prompt starts, and then the scheduled start runs: it starts nothing, so
/// Touch ID asks once, and the panel's attempt is the one answered. Without
/// the panel's attempt, the screen's own prompt runs as before.
#[gpui::test]
fn the_automatic_prompt_yields_to_a_panel_attempt(cx: &mut TestAppContext) {
    app(cx);
    let screen = screen(cx);
    screen
        .store
        .fail_next_retrieve(BiometricError::UserCancelled);
    let answers = screen.schedule(cx, true);
    assert_eq!(
        screen.retrieves(),
        1,
        "the automatic prompt replaced the panel's"
    );
    assert_eq!(
        answers,
        vec![Answer::Failed(BiometricError::UserCancelled)],
        "the panel's attempt was not the one answered"
    );

    let screen = self::screen(cx);
    screen
        .store
        .fail_next_retrieve(BiometricError::UserCancelled);
    let answers = screen.schedule(cx, false);
    assert!(answers.is_empty());
    assert_eq!(screen.retrieves(), 1, "the automatic prompt did not run");
}

#[gpui::test]
fn a_deferred_prompt_waits_for_confirmation_if_quick_access_intervenes(cx: &mut TestAppContext) {
    app(cx);
    let screen = screen(cx);
    screen
        .store
        .fail_next_retrieve(BiometricError::UserCancelled);
    AnyWindowHandle::from(screen.window)
        .update(cx, |_, window, cx| {
            screen.state.update(cx, |state, cx| {
                let check = state.begin_kdf_check(cx);
                state.finish_kdf_check(check, screen.path.clone(), None, cx);
            });
            screen.shell.update(cx, |shell, cx| {
                shell.schedule_automatic_biometric_unlock(window, cx);
                assert_eq!(
                    shell.automatic_biometric_attempted_for.as_ref(),
                    Some(&screen.path)
                );
            });
            screen
                .state
                .update(cx, |state, _| state.require_biometric_confirmation());
        })
        .unwrap();
    cx.run_until_parked();
    assert_eq!(
        screen.retrieves(),
        0,
        "the queued attempt ran without confirmation"
    );
}
