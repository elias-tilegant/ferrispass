use super::*;
use crate::platform::{
    activation::fake as windows,
    status_item::fake::{self, Step},
};
use crate::ui::windows::panel::tests::{Harness, entry, open_app};
use gpui::{AnyWindowHandle, TestAppContext};
use std::time::{Duration, SystemTime};

fn setup(cx: &mut TestAppContext) -> Harness {
    let app = open_app(cx, &[entry("Work")]);
    fake::enable();
    cx.update(|cx| install(app.state.clone(), cx));
    cx.run_until_parked();
    app
}

fn activate(cx: &mut TestAppContext, handle: AnyWindowHandle) {
    handle
        .update(cx, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
}

fn opened(cx: &mut TestAppContext) -> bool {
    cx.update(|cx| panel::is_open(cx))
}

fn click(cx: &mut TestAppContext) {
    fake::click();
    cx.run_until_parked();
}

const IDLE: Duration = Duration::from_secs(600);

fn idle() -> Duration {
    activity::idle_for(SystemTime::now())
}

#[gpui::test]
fn a_click_opens_the_panel_and_counts_as_activity(cx: &mut TestAppContext) {
    let _app = setup(cx);
    activity::reset(SystemTime::now() - IDLE);
    click(cx);
    assert!(opened(cx));
    assert!(idle() < Duration::from_secs(1));
}

#[gpui::test]
fn a_click_on_the_item_closes_an_open_panel_in_either_order(cx: &mut TestAppContext) {
    let app = setup(cx);
    let window = app.open_panel(cx);
    activate(cx, window);
    click(cx);
    assert!(!opened(cx));

    let window = app.open_panel(cx);
    activate(cx, window);
    activate(cx, app.main);
    assert!(!opened(cx));
    cx.executor().advance_clock(Duration::from_millis(50));
    click(cx);
    assert!(!opened(cx));
    cx.executor().advance_clock(Duration::from_millis(350));
    click(cx);
    assert!(opened(cx));
}

#[gpui::test]
fn a_click_over_a_hidden_app_opens_the_panel_and_keeps_the_item(cx: &mut TestAppContext) {
    let _app = setup(cx);
    windows::hide_for_test();
    click(cx);
    assert!(opened(cx));
    assert!(fake::item_on_screen());
    assert_eq!(
        windows::steps(),
        [windows::Step::Unhide, windows::Step::OrderOut]
    );
}

#[gpui::test]
fn installing_twice_starts_one_listener(cx: &mut TestAppContext) {
    let app = setup(cx);
    let before = fake::steps();
    cx.update(|cx| install(app.state.clone(), cx));
    click(cx);
    assert_eq!(fake::steps(), before);
    assert!(opened(cx));
    assert!(!fake::misuse());
}

#[gpui::test]
fn the_service_does_nothing_without_an_item(cx: &mut TestAppContext) {
    let app = open_app(cx, &[]);
    cx.update(|cx| {
        install(app.state.clone(), cx);
        assert!(!cx.has_global::<Listener>());
    });
    click(cx);
    assert!(!opened(cx));
    assert!(fake::steps().is_empty());
    assert!(!fake::misuse());
}

fn lock(app: &Harness, cx: &mut TestAppContext) {
    app.state.update(cx, |state, cx| {
        let _ = state.lock_vault(cx);
    });
    cx.run_until_parked();
}

fn unlock(app: &Harness, cx: &mut TestAppContext) {
    use crate::keepass::{VaultDocument, repository::snapshot_from_database};
    use ::keepass::db::{Database, fields};
    let mut db = Database::new();
    {
        let mut root = db.root_mut();
        let mut hit = root.add_entry();
        hit.set_unprotected(fields::TITLE, "SENTINEL-TITLE-7Qx");
        hit.set_unprotected(fields::USERNAME, "SENTINEL-USER-7Qx");
        hit.set_unprotected(fields::URL, "https://sentinel-7qx.invalid");
    }
    let snapshot = snapshot_from_database(&db);
    let document = VaultDocument::new(db, snapshot, "pw".into(), None);
    app.state.update(cx, |state, cx| {
        state.open_for_test(
            "/nonexistent/ferrispass-panel-tests/SENTINEL-VAULT-7Qx.kdbx".into(),
            document,
        );
        cx.notify();
    });
    cx.run_until_parked();
}

fn locked_start(cx: &mut TestAppContext) -> Harness {
    let app = open_app(cx, &[entry("Work")]);
    lock(&app, cx);
    fake::enable();
    cx.update(|cx| install(app.state.clone(), cx));
    cx.run_until_parked();
    app
}

#[gpui::test]
fn the_image_follows_lock_and_unlock(cx: &mut TestAppContext) {
    let app = locked_start(cx);
    unlock(&app, cx);
    app.state.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    lock(&app, cx);
    let images: Vec<_> = fake::steps()
        .into_iter()
        .filter_map(|s| match s {
            Step::SetImage { locked } => Some(locked),
            _ => None,
        })
        .collect();
    assert_eq!(images, [true, false, true]);
    assert!(!fake::misuse());
}
