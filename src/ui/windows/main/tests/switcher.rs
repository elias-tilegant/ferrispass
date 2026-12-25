//! The vault switcher over the window (Command+O).

use super::add_vault::page_for_a_vault;
use super::*;
use crate::app::start::flow::Step;

const SWITCHER: Overlay = Overlay::VaultSwitcher;

impl App {
    /// The window with "Work" in it, and "Home" unlocked beside it.
    pub(super) fn with_two_vaults(cx: &mut TestAppContext) -> Self {
        let app = open_locked(cx);
        app.unlock(cx, "Home", consultant());
        app.state.update(cx, |state, _| state.park_for_test());
        app.unlock(cx, "Work", consultant());
        app
    }

    pub(in crate::ui::windows::main) fn vault_shown(
        &self,
        cx: &mut TestAppContext,
    ) -> Option<PathBuf> {
        self.state.read_with(cx, |state, _| {
            state.open_vault().map(|vault| vault.path().to_path_buf())
        })
    }
}

/// Command+O and Return go to the other vault, and the same two keys back.
#[gpui::test]
fn two_keys_go_to_the_other_vault_and_back(cx: &mut TestAppContext) {
    let app = App::with_two_vaults(cx);
    let work = app.vault_shown(cx).expect("a vault");
    app.keys(cx, "cmd-o");
    assert_eq!(app.overlay(cx), SWITCHER);
    assert!(app.at(cx, "vault-switcher").is_some());
    app.keys(cx, "enter");
    assert_eq!(app.overlay(cx), Overlay::None);
    assert_eq!(app.vault_shown(cx), Some(path("Home")));
    app.keys(cx, "cmd-o enter");
    assert_eq!(app.vault_shown(cx), Some(work));
}

/// The arrows move the mark and leave the keyboard in the field, so a letter
/// after them still searches. Escape closes it and changes nothing.
#[gpui::test]
fn the_arrows_leave_the_keyboard_in_the_field(cx: &mut TestAppContext) {
    let app = App::with_two_vaults(cx);
    let shown = app.vault_shown(cx);
    app.keys(cx, "cmd-o down down h o");
    assert!(app.at(cx, "vault-switcher-row-0").is_some());
    assert_eq!(app.at(cx, "vault-switcher-row-1"), None, "one is left");
    app.keys(cx, "x");
    assert!(app.at(cx, "vault-switcher-nothing").is_some());
    assert!(app.at(cx, "vault-switcher-file").is_some(), "the ways stay");
    app.keys(cx, "escape");
    assert_eq!(app.overlay(cx), Overlay::None);
    assert_eq!(app.vault_shown(cx), shown);
    assert!(app.with(cx, |view, window, _| view.list_focus.is_focused(window)));
    // It begins anew.
    app.keys(cx, "cmd-o");
    assert!(app.at(cx, "vault-switcher-row-1").is_some());
}

/// The last three rows are the ways to a vault that is not in the list.
#[gpui::test]
fn the_switcher_leads_to_a_vault_it_does_not_know(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.keys(cx, "cmd-o down enter");
    assert!(cx.did_prompt_for_paths(), "a file");
    app.keys(cx, "cmd-o enter");
    let first = page_for_a_vault(cx);
    assert_eq!(first, Some(Step::Place), "the only vault is shown already");
    app.keys(cx, "cmd-o down down enter");
    assert_eq!(page_for_a_vault(cx), Some(Step::Join));
    assert_eq!(app.overlay(cx), Overlay::None);
}

/// A click on a row goes to its vault, and one next to the card closes it.
#[gpui::test]
fn the_switcher_is_clicked(cx: &mut TestAppContext) {
    let app = App::with_two_vaults(cx);
    app.keys(cx, "cmd-o");
    app.click_on(cx, "vault-switcher-row-0");
    assert_eq!(app.vault_shown(cx), Some(path("Home")));
    app.keys(cx, "cmd-o");
    app.click(cx, point(px(4.), px(300.)));
    assert_eq!(app.overlay(cx), Overlay::None, "a click next to the card");
}

/// The mouse button goes down on a vault, and before it comes up another one
/// stands in that row. Nothing opens.
#[gpui::test]
fn a_click_means_the_vault_it_began_on(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let remember = |cx: &mut TestAppContext, name: &str| {
        app.state.update(cx, |state, cx| {
            state.remember_for_test(path(name));
            cx.notify();
        });
        cx.run_until_parked();
    };
    remember(cx, "Home");
    app.keys(cx, "cmd-o");
    let at = app.at(cx, "vault-switcher-row-0").expect("Home").center();
    let none = Modifiers::default();
    app.see(cx)
        .simulate_mouse_down(at, gpui::MouseButton::Left, none);
    remember(cx, "Club");
    app.see(cx)
        .simulate_mouse_up(at, gpui::MouseButton::Left, none);
    cx.run_until_parked();
    assert_eq!(app.overlay(cx), SWITCHER, "nothing was chosen");
    app.click(cx, at);
    assert_eq!(app.overlay(cx), Overlay::None, "a click of its own");
}
