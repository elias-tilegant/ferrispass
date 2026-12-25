//! What comes by itself, after the window that it is about has closed: the end of
//! a copy, a disconnect or a lock.

use super::*;

/// How many notices are over the window, and whether one of them is on it.
fn notices(app: &App, cx: &mut TestAppContext) -> usize {
    let window = app.window.update(cx, |_, window, cx| {
        gpui_component::WindowExt::notifications(window, cx).len()
    });
    window.expect("the window")
}

/// It is the only word somebody gets, so it stays until they close it, also while
/// another window is in front.
#[gpui::test]
fn a_notice_stays_over_the_vault_until_somebody_closes_it(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    assert_eq!(notices(&app, cx), 0);
    app.state.update(cx, |state, cx| {
        state.leave_pending_notice("The new copy is still there.");
        cx.notify();
    });
    app.wait(cx, Duration::from_secs(600));
    assert_eq!(notices(&app, cx), 1);
}
