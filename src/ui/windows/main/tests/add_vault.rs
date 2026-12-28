//! Adding a vault while one is open: from the plus over the other vaults, or
//! from the row under the only one.

use super::menu::MenuKind;
use super::*;
use crate::app::registry::CommandId;
use crate::app::services::first_start;
use crate::app::start::flow::Step;
use crate::ui::vm::main::{SidebarItem, Zone};

/// Which page of the window for one more vault is there.
pub(super) fn page_for_a_vault(cx: &mut TestAppContext) -> Option<Step> {
    let running = cx.update(|cx| first_start::running(cx))?;
    Some(running.read_with(cx, |running, _| running.flow().step()))
}

/// The plus hangs its menu below itself. A second press closes it. A new vault
/// comes first and has a window of its own, as a shared one has.
#[gpui::test]
fn the_plus_over_the_vaults_has_three_ways(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.knows_another_vault(cx);
    three_ways(cx, &app);
}

/// The only vault has no head with a plus below it but a row in words. It does
/// the same.
#[gpui::test]
fn the_row_under_the_only_vault_has_three_ways(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    assert!(app.view.read_with(cx, |view, _| {
        let mut rows = view.rows_of(Zone::Middle);
        rows.any(|row| row.item == SidebarItem::AddVault)
    }));
    three_ways(cx, &app);
}

fn three_ways(cx: &mut TestAppContext, app: &App) {
    app.pick(cx, "Mailbox");
    let plus = app
        .view
        .read_with(cx, |view, cx| view.sidebar_pane.read(cx).new_vault_at.get());
    let plus = plus.expect("the plus");
    app.click(cx, plus.center());
    assert!(app.row_menu_is_open(cx) && app.menu_is_painted(cx));
    let menu = app.at(cx, "fp-main-menu").expect("the menu");
    assert!(menu.top() >= plus.bottom(), "it covers the plus");
    app.click(cx, plus.center());
    assert!(!app.menu_is_open(cx), "the same press closes it");

    assert!(!cx.did_prompt_for_paths());
    app.click(cx, plus.center());
    app.choose(cx, CommandId::VAULT_OPEN_FILE);
    assert!(cx.did_prompt_for_paths(), "it asks for the file");

    app.click(cx, plus.center());
    app.choose(cx, CommandId::VAULT_NEW);
    assert_eq!(page_for_a_vault(cx), Some(Step::Place));
    assert_eq!(cx.update(|cx| cx.windows().len()), 2);

    app.click(cx, plus.center());
    app.choose(cx, CommandId::VAULT_ADD_SHAREPOINT);
    assert_eq!(page_for_a_vault(cx), Some(Step::Join));
    assert_eq!(cx.update(|cx| cx.windows().len()), 2, "the same window");
    assert_eq!(app.overlay(cx), Overlay::None, "not the old screen");
}

/// The plus is a stop for Tab. Its menu opens with the first way marked then,
/// and Escape gives the keyboard back to the plus.
#[gpui::test]
fn a_vault_is_added_by_key(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.knows_another_vault(cx);
    let plus = app
        .view
        .read_with(cx, |view, cx| view.sidebar_pane.read(cx).new_vault.clone());
    app.keys(cx, "tab");
    app.with(cx, |view, window, cx| {
        window.focus(&view.zone_focus[Zone::Middle as usize].clone(), cx);
    });
    for _ in 0..8 {
        if app.with(cx, |_, window, _| plus.is_focused(window)) {
            break;
        }
        app.keys(cx, "tab");
    }
    assert!(app.with(cx, |_, window, _| plus.is_focused(window)), "Tab");
    app.tap(cx, "enter");
    let menu = app.view.read_with(cx, |view, _| view.menu);
    let menu = menu.expect("the menu");
    assert_eq!((menu.kind, menu.at), (MenuKind::Row, Some(0)));
    app.keys(cx, "escape");
    assert!(!app.menu_is_open(cx));
    assert!(app.with(cx, |_, window, _| plus.is_focused(window)));
}

/// The row is one of the arrow keys, and Return on it does the same.
#[gpui::test]
fn the_first_other_vault_is_added_by_key(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.keys(cx, "tab");
    app.with(cx, |view, window, cx| {
        window.focus(&view.zone_focus[Zone::Middle as usize].clone(), cx);
    });
    app.keys(cx, "end");
    app.tap(cx, "enter");
    let menu = app.view.read_with(cx, |view, _| view.menu);
    let menu = menu.expect("the menu");
    assert_eq!((menu.kind, menu.at), (MenuKind::Row, Some(0)));
    app.keys(cx, "escape");
    assert!(!app.menu_is_open(cx));
    assert!(app.keys_are_in_the_sidebar(cx));
}
