//! The window shortcuts are bound to the shell, so they only arrive while
//! something inside it has the focus. A field that goes away with the focus
//! still in it, such as the master password field after an unlock, must not
//! take Cmd+L with it.
use super::*;
use crate::app::VaultStatus;
use crate::app::services::clipboard::ClipboardService;
use crate::clipboard::{AccessBehavior, fake::FakePasteboard};
use crate::domain::{VaultGroup, VaultSnapshot};
use crate::keepass::VaultDocument;
use crate::platform::secure_input::fake::FakeApi;
use gpui::{TestAppContext, VisualTestContext, WindowHandle};
use gpui_component::Root;

const VAULT: &str = "/tmp/focus-after-unlock.kdbx";

struct Harness {
    state: Entity<AppState>,
    shell: Entity<AppShell>,
    window: WindowHandle<Root>,
}

/// The unlock screen with the cursor in the master password field, the way
/// choosing a vault leaves it.
fn typing_the_password(cx: &mut TestAppContext) -> Harness {
    cx.update(|cx| {
        gpui_component::init(cx);
        crate::app::actions::init(cx);
        ClipboardService::install_for_test(
            cx,
            Box::new(FakePasteboard::new(AccessBehavior::Default)),
        );
        secure_input::fake::install(cx, FakeApi::new());
    });
    let state = cx.new(|cx| {
        let mut state = AppState::default();
        state.request_password(PathBuf::from(VAULT), cx);
        state
    });
    let mut shell = None;
    let window = cx.add_window(|window, cx| {
        let view = cx.new(|cx| AppShell::new(state.clone(), window, cx));
        shell = Some(view.clone());
        Root::new(view, window, cx)
    });
    cx.run_until_parked();
    let harness = Harness {
        state,
        shell: shell.expect("shell view"),
        window,
    };
    let shell = harness.shell.clone();
    AnyWindowHandle::from(window)
        .update(cx, |_, window, cx| {
            window.activate_window();
            shell.update(cx, |shell, cx| {
                shell
                    .password_input
                    .update(cx, |input, cx| input.focus(window, cx));
            });
        })
        .unwrap();
    cx.run_until_parked();
    assert!(
        password_has_focus(cx, &harness),
        "the test needs the cursor in the password field"
    );
    harness
}

fn password_has_focus(cx: &mut TestAppContext, harness: &Harness) -> bool {
    let shell = harness.shell.clone();
    AnyWindowHandle::from(harness.window)
        .update(cx, |_, window, cx| {
            let field = shell.read(cx).password_input.clone();
            field.read(cx).focus_handle(cx).is_focused(window)
        })
        .unwrap()
}

/// How a successful unlock ends: the vault is open, and the unlock screen
/// goes away with the field that had the focus.
fn unlock(cx: &mut TestAppContext, harness: &Harness) {
    harness.state.update(cx, |state, cx| {
        state.open_for_test(
            PathBuf::from(VAULT),
            VaultDocument::new(
                ::keepass::db::Database::new(),
                VaultSnapshot::new(VaultGroup::default()),
                "pw".to_string(),
                None,
            ),
        );
        cx.notify();
    });
    cx.run_until_parked();
    assert!(is_open(cx, harness));
}

fn is_open(cx: &mut TestAppContext, harness: &Harness) -> bool {
    harness.state.read_with(cx, |state, _| {
        matches!(state.vault_status(), VaultStatus::Open { .. })
    })
}

fn press(cx: &mut TestAppContext, harness: &Harness, keys: &str) {
    cx.simulate_keystrokes(harness.window.into(), keys);
    cx.run_until_parked();
}

#[gpui::test]
fn cmd_l_locks_right_after_a_password_unlock(cx: &mut TestAppContext) {
    let harness = typing_the_password(cx);
    unlock(cx, &harness);

    press(cx, &harness, "cmd-l");

    assert!(!is_open(cx, &harness), "Cmd+L did not lock the vault");
}

#[gpui::test]
fn cmd_f_and_settings_work_right_after_a_password_unlock(cx: &mut TestAppContext) {
    let harness = typing_the_password(cx);
    unlock(cx, &harness);

    press(cx, &harness, "cmd-f");
    let shell = harness.shell.clone();
    let searching = AnyWindowHandle::from(harness.window)
        .update(cx, |_, window, cx| {
            let field = shell.read(cx).search_input.clone();
            field.read(cx).focus_handle(cx).is_focused(window)
        })
        .unwrap();
    assert!(searching, "Cmd+F did not reach the search field");

    press(cx, &harness, "cmd-,");
    harness.state.read_with(cx, |state, _| {
        assert!(matches!(state.overlay(), Overlay::Settings));
    });
}

/// The same with the title field of the entry editor.
#[gpui::test]
fn cmd_l_locks_after_the_editor_closed_under_the_cursor(cx: &mut TestAppContext) {
    let harness = typing_the_password(cx);
    unlock(cx, &harness);
    cx.dispatch_action(harness.window.into(), NewEntry);
    cx.run_until_parked();
    harness.state.read_with(cx, |state, _| {
        assert!(matches!(state.overlay(), Overlay::AddEntry));
    });

    harness
        .state
        .update(cx, |state, cx| state.close_overlay(cx));
    cx.run_until_parked();
    press(cx, &harness, "cmd-l");

    assert!(!is_open(cx, &harness), "Cmd+L did not lock the vault");
}

/// Restoring the focus must not bring it back into a window that is behind
/// another app, or put the cursor into a field.
#[gpui::test]
fn the_restored_focus_is_the_shell_and_not_a_field(cx: &mut TestAppContext) {
    let harness = typing_the_password(cx);
    VisualTestContext::from_window(harness.window.into(), cx).deactivate_window();
    unlock(cx, &harness);

    let shell = harness.shell.clone();
    AnyWindowHandle::from(harness.window)
        .update(cx, |_, window, cx| {
            assert!(!window.is_window_active());
            assert!(shell.read(cx).focus_handle.is_focused(window));
        })
        .unwrap();
}
