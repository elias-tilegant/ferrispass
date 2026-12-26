//! Every way of locking ends with a copy of FerrisPass cleared.
use super::*;
use crate::app::VaultStatus;
use crate::app::services::clipboard::ClipboardService;
use crate::clipboard::{AccessBehavior, fake::FakePasteboard};
use crate::domain::{VaultGroup, VaultSnapshot};
use crate::keepass::VaultDocument;
use gpui::TestAppContext;
use gpui_component::Root;

fn open_document() -> VaultDocument {
    VaultDocument::new(
        ::keepass::db::Database::new(),
        VaultSnapshot::new(VaultGroup::default()),
        "pw".to_string(),
        None,
    )
}

/// Copies as the window does it, through the service.
fn copy_password(cx: &mut TestAppContext, password: &str) {
    cx.update(|cx| {
        ClipboardService::handle(cx).update(cx, |service, cx| {
            let clear_after = Some(Duration::from_secs(60));
            service
                .write_secret(Zeroizing::new(password.to_string()), clear_after, cx)
                .expect("the fake takes every copy");
        });
    });
    cx.run_until_parked();
}

#[gpui::test]
fn lock_clears_clipboard_ownership(cx: &mut TestAppContext) {
    let pasteboard = FakePasteboard::new(AccessBehavior::Default);
    let service = cx.update(|cx| {
        gpui_component::init(cx);
        crate::app::actions::init(cx);
        ClipboardService::install_for_test(cx, Box::new(pasteboard.clone()))
    });
    let path = PathBuf::from("/tmp/clipboard-lock.kdbx");
    let state = cx.new(|_| {
        let mut state = AppState::default();
        state.open_for_test(path.clone(), open_document());
        state
    });
    cx.add_window(|window, cx| {
        let view = cx.new(|cx| AppShell::new(state.clone(), window, cx));
        Root::new(view, window, cx)
    });
    cx.run_until_parked();

    copy_password(cx, "hunter2");
    assert_eq!(pasteboard.ledger().text.as_deref(), Some("hunter2"));
    assert!(service.read_with(cx, |service, _| service.has_pending()));

    // Cmd+L and the Lock button.
    cx.update(|cx| lock_service::lock_all(LockReason::Key, cx));
    cx.run_until_parked();
    state.read_with(cx, |state, _| {
        assert!(!state.has_any_unlocked());
        // A lock leads to the lock screen of the vault that was open.
        assert!(matches!(
            state.vault_status(),
            VaultStatus::AwaitingPassword { path: locked, .. } if *locked == path
        ));
    });
    assert!(
        !service.read_with(cx, |service, _| service.has_pending()),
        "locking left the clipboard copy owned"
    );
    assert_eq!(
        pasteboard.ledger().text,
        None,
        "locking left the password on the clipboard"
    );

    // A vault that closes any other way, as when another one takes its place,
    // is noticed by the lock service, which follows the state.
    state.update(cx, |state, cx| {
        state.open_for_test(path.clone(), open_document());
        cx.notify();
    });
    cx.run_until_parked();
    copy_password(cx, "hunter3");
    assert_eq!(pasteboard.ledger().text.as_deref(), Some("hunter3"));
    state.update(cx, |state, cx| {
        let _ = state.lock_vault(cx);
    });
    cx.run_until_parked();
    assert!(!service.read_with(cx, |service, _| service.has_pending()));
    assert_eq!(
        pasteboard.ledger().text,
        None,
        "a lock through the app state left the password on the clipboard"
    );
}
