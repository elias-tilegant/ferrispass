//! The starfish that wobbles once for the very first favorite on a Mac.

use super::*;
use crate::app::services::settings::SettingsStore;
use crate::ui::windows::panel::tests::run_in_own_home;

fn two_logins() -> VaultDocument {
    vault(|root| {
        new("Mail").login("nora", "pw").add(root);
        new("Musik").login("nora", "pw").add(root);
    })
}

/// Whether the starfish stands in the place of the star.
fn wobbles(app: &App, cx: &mut TestAppContext) -> bool {
    app.see(cx).debug_bounds("fp-ferris").is_some()
}

/// The next frame of the display, `later`.
fn next_frame(app: &App, cx: &mut TestAppContext, later: u64) {
    app.wait(cx, Duration::from_millis(later));
    app.see(cx)
        .update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

fn was_given(cx: &mut TestAppContext) -> bool {
    cx.update(|cx| SettingsStore::handle(cx).read(cx).get().first_star_given)
}

/// The key as well as the click, since the page without favorites says ⌘D.
/// Then never again: not for the next star, not for the same one given a
/// second time, and not after a restart, which reads what was written.
#[gpui::test]
fn the_very_first_star_wobbles_once(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "the_very_first_star_wobbles_once") {
        return;
    }
    let app = open(cx, two_logins());
    cx.update(|cx| cx.set_reduce_motion(false));
    app.pick(cx, "Mail");
    assert!(!was_given(cx) && !wobbles(&app, cx));

    app.keys(cx, "cmd-d");
    assert!(wobbles(&app, cx));
    assert!(was_given(cx));
    app.pick(cx, "Musik");
    assert!(!wobbles(&app, cx), "it stands on the entry with the star");
    app.pick(cx, "Mail");
    next_frame(&app, cx, 300);
    assert!(wobbles(&app, cx));
    next_frame(&app, cx, 400);
    assert!(!wobbles(&app, cx), "and then the star does");

    for keys in ["cmd-d", "cmd-d"] {
        app.keys(cx, keys);
        assert!(!wobbles(&app, cx), "the same star again");
    }
    app.pick(cx, "Musik");
    app.keys(cx, "cmd-d");
    assert!(!wobbles(&app, cx), "the second star");
    assert!(crate::app::settings::load().first_star_given);
}

/// With Reduce Motion the star stands there at once. That was the first one
/// all the same.
#[gpui::test]
fn the_first_star_stands_still_with_reduce_motion(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "the_first_star_stands_still_with_reduce_motion",
    ) {
        return;
    }
    let app = open(cx, two_logins());
    cx.update(|cx| cx.set_reduce_motion(true));
    app.pick(cx, "Mail");
    app.keys(cx, "cmd-d");
    assert!(was_given(cx) && !wobbles(&app, cx));
    cx.update(|cx| cx.set_reduce_motion(false));
    app.pick(cx, "Musik");
    app.keys(cx, "cmd-d");
    assert!(!wobbles(&app, cx));
}

/// A vault that comes with favorites is not where somebody gives the first.
#[gpui::test]
fn nothing_wobbles_in_a_vault_with_favorites(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "nothing_wobbles_in_a_vault_with_favorites") {
        return;
    }
    let app = open(
        cx,
        vault(|root| {
            new("Mail").login("nora", "pw").starred().add(root);
            new("Musik").login("nora", "pw").add(root);
        }),
    );
    cx.update(|cx| cx.set_reduce_motion(false));
    app.pick(cx, "Musik");
    app.keys(cx, "cmd-d");
    assert!(was_given(cx) && !wobbles(&app, cx));
}
