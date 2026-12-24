//! The action list over the bar: how it opens and closes, that the bar and
//! Return follow its selected row, that every row passes the same question
//! as its key, and what VoiceOver gets of it.

use std::time::Duration;

use gpui::{RenderOnce, TestAppContext};

use super::apps::{
    OTP, SENTINEL, bounds, click, click_at_once, drawn, error_of, run_command_at_once, sales,
};
use super::*;
use crate::app::services::one_time_code::test_clock;
use crate::app::unlock::locked_panel::RETURN_SETTLE;
use crate::ui::vm::panel::{PanelError, Press, Value};

/// The commands of the open list, in its order.
fn rows(cx: &mut TestAppContext) -> Vec<CommandId> {
    let vm = cx.update(|cx| for_test(cx).1).expect("the model");
    vm.read_with(cx, |vm, _| {
        let rows = vm.actions().map(|actions| actions.rows().to_vec());
        let rows = rows.unwrap_or_default();
        rows.iter().map(|row| row.command).collect()
    })
}

fn is_open(cx: &mut TestAppContext) -> bool {
    let vm = cx.update(|cx| for_test(cx).1).expect("the model");
    vm.read_with(cx, |vm, _| vm.actions().is_some())
}

/// The command the arrow keys stand on in the open list.
fn stands_on(cx: &mut TestAppContext) -> Option<CommandId> {
    let vm = cx.update(|cx| for_test(cx).1).expect("the model");
    vm.read_with(cx, |vm, _| {
        let row = vm.actions().and_then(|actions| actions.selected_row());
        row.map(|row| row.command)
    })
}

/// Opens the list and moves to the row of `command`.
fn go_to(cx: &mut TestAppContext, panel: AnyWindowHandle, command: CommandId) {
    if !is_open(cx) {
        keys_at_once(cx, panel, "cmd-k");
    }
    for _ in 0..rows(cx).len() {
        if stands_on(cx) == Some(command) {
            return;
        }
        keys_at_once(cx, panel, "down");
    }
    assert_eq!(stands_on(cx), Some(command), "not in the list");
}

/// The selector of the row of `command` in the open list.
fn selector(cx: &mut TestAppContext, command: CommandId) -> &'static str {
    let at = rows(cx)
        .iter()
        .position(|listed| *listed == command)
        .expect("in the list");
    Box::leak(format!("fp-action-{at}").into_boxed_str())
}

/// A production system with everything there is to do with it, first in an
/// empty search.
fn production() -> Fixture {
    entry("NHP 100")
        .user("N.WEISS")
        .password("sp-prd")
        .url("https://nhp.example")
        .field("SAP_HOST", "nhp.example")
        .field("SAP_INSTANCE", "00")
        .field("SAP_CLIENT", "100")
        .field("otp", OTP)
        .starred()
}

// ------------------------------------------------------- open and closed --

/// Cmd+K and a click on the button open the list, over the preview and above
/// the bar. Cmd+K again, a click on the button, Escape, a click anywhere
/// else, a click on another result, Command with its number and typing close it, and each of them
/// does no more than that: the panel stays open and the search as it was,
/// but for what was typed.
#[gpui::test]
fn the_list_opens_and_closes(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales(), entry("Presales wiki").user("nora")]);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, "sales");
    look(cx, panel);
    let first = app.selected_title(cx);
    for open in ["cmd-k", "the button"] {
        for close in [
            "cmd-k",
            "the button",
            "escape",
            "the search line",
            "the preview",
            "another result",
            "cmd-2",
            "typing",
        ] {
            let what = format!("{open}, then {close}");
            assert!(!is_open(cx), "{what}");
            assert_eq!(bar(cx).actions, Some(false), "{what}");
            match open {
                "cmd-k" => keys(cx, panel, "cmd-k"),
                _ => click(cx, panel, "fp-action-bar-buttons"),
            }
            assert!(is_open(cx), "{what}: it did not open");
            assert_eq!(bar(cx).actions, Some(true), "{what}");
            let list = bounds(cx, panel, "fp-action-list");
            let bar_top = bounds(cx, panel, "fp-action-bar").top();
            assert_eq!(bar_top - list.bottom(), px(8.), "{what}: above the bar");
            assert!(list.top() > bounds(cx, panel, "fp-search-line").bottom());
            match close {
                "cmd-k" | "escape" | "cmd-2" => keys(cx, panel, close),
                "the button" => click(cx, panel, "fp-action-bar-buttons"),
                "the search line" => click(cx, panel, "fp-search-line-text"),
                "the preview" => click(cx, panel, "fp-preview-title"),
                "another result" => click(cx, panel, "fp-row"),
                _ => type_into(cx, panel, "s"),
            }
            assert!(!is_open(cx), "{what}: it stayed");
            assert!(!drawn(cx, panel, "fp-action-list"), "{what}");
            assert!(panel_is_open(cx), "{what}: the panel closed");
            assert_eq!(app.copied().0, 0, "{what}: something was copied");
            match close {
                "typing" => {
                    assert_eq!(app.query(cx), "saless", "{what}");
                    keys(cx, panel, "backspace");
                }
                "another result" | "cmd-2" => {
                    assert_ne!(app.selected_title(cx), first, "{what}");
                    keys(cx, panel, "cmd-1");
                }
                _ => assert_eq!(app.query(cx), "sales", "{what}"),
            }
            assert_eq!(app.selected_title(cx), first, "{what}");
        }
    }

    // After it was closed with the button, the next click opens it again.
    click(cx, panel, "fp-action-bar-buttons");
    click(cx, panel, "fp-action-bar-buttons");
    click(cx, panel, "fp-action-bar-buttons");
    assert!(is_open(cx), "the third click");
    cx.update(close);
    cx.run_until_parked();
    app.open_panel(cx);
    assert!(!is_open(cx), "a new panel starts with the list closed");
}

/// Escape takes away one layer with each press, in this order: a wait for
/// the next one-time code, the action list, the text of the search, the
/// panel.
#[gpui::test]
fn escape_takes_one_layer_with_each_press(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales()]);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, "sales");
    look(cx, panel);
    cx.update(|cx| test_clock::start_with(Duration::from_millis(3_000), cx));
    keys_at_once(cx, panel, "alt-cmd-c cmd-k");
    let layers = |cx: &mut TestAppContext| {
        let waits = app
            .vm(cx)
            .read_with(cx, |vm, _| vm.waiting_code().is_some());
        (
            waits,
            is_open(cx),
            !app.query(cx).is_empty(),
            panel_is_open(cx),
        )
    };
    assert_eq!(layers(cx), (true, true, true, true));
    keys_at_once(cx, panel, "escape");
    assert_eq!(layers(cx), (false, true, true, true), "the wait first");
    keys_at_once(cx, panel, "escape");
    assert_eq!(layers(cx), (false, false, true, true), "then the list");
    keys_at_once(cx, panel, "escape");
    assert_eq!(layers(cx), (false, false, false, true), "then the search");
    keys_at_once(cx, panel, "escape");
    assert!(!panel_is_open(cx), "the panel last");
    assert_eq!(app.copied().0, 0, "the code came anyway");
}

/// While locked there is no list: Cmd+K does nothing, and the bar has no
/// button for it.
#[gpui::test]
fn the_locked_panel_has_no_list(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales()]);
    app.state.update(cx, |state, cx| {
        let _ = state.lock_vault(cx);
    });
    cx.run_until_parked();
    let panel = app.open_panel(cx);
    activate(cx, panel);
    keys(cx, panel, "cmd-k");
    assert!(!is_open(cx));
    assert!(!drawn(cx, panel, "fp-action-list"));
    assert!(panel_is_open(cx));
}

// ------------------------------------------------------------- the rows --

/// The actions of the entry come first, then those of the app, in the order
/// of the command table: what Return does under its own name, the copies the
/// entry has something for, the address, showing it in FerrisPass. A website
/// is not listed twice. With nothing selected only the app's are left.
#[gpui::test]
fn the_list_holds_what_the_entry_has(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    let panel = app.open_panel(cx);
    let listed = |cx: &mut TestAppContext, query: &str| {
        if !app.query(cx).is_empty() {
            keys(cx, panel, "escape");
        }
        type_into(cx, panel, query);
        keys(cx, panel, "cmd-k");
        let rows = rows(cx);
        keys(cx, panel, "cmd-k");
        rows
    };
    let app_commands = [
        CommandId::APP_GENERATE_PASSWORD,
        CommandId::APP_OPEN,
        CommandId::APP_LOCK_ALL,
        CommandId::APP_SETTINGS,
    ];
    let mut system = vec![
        CommandId::ENTRY_SAP_LOGIN,
        CommandId::ENTRY_COPY_USERNAME,
        CommandId::ENTRY_COPY_PASSWORD,
        CommandId::ENTRY_SHOW_IN_APP,
    ];
    system.extend(app_commands);
    assert_eq!(listed(cx, "nhq"), system);
    let mut website = vec![
        CommandId::ENTRY_OPEN_WEBSITE,
        CommandId::ENTRY_COPY_USERNAME,
        CommandId::ENTRY_COPY_PASSWORD,
        CommandId::ENTRY_COPY_URL,
        CommandId::ENTRY_SHOW_IN_APP,
    ];
    website.extend(app_commands);
    assert_eq!(listed(cx, "webmail"), website);
    let mut nothing = vec![CommandId::APP_NEW_ENTRY];
    nothing.extend(app_commands);
    assert_eq!(listed(cx, "zzz"), nothing, "nothing selected");
}

/// With nothing selected, on the page of a search without a match and in an
/// empty vault, the list starts on a new entry: Return pressed once too
/// often never locks.
#[gpui::test]
fn without_a_result_the_list_starts_on_a_new_entry(
    cx: &mut TestAppContext,
    empty: &mut TestAppContext,
) {
    for (cx, entries, search) in [(cx, sample(), "zzz"), (empty, Vec::new(), "")] {
        let app = open_app(cx, &entries);
        let panel = app.open_panel(cx);
        activate(cx, panel);
        if !search.is_empty() {
            type_into(cx, panel, search);
        }
        keys(cx, panel, "cmd-k");
        assert_eq!(stands_on(cx), Some(CommandId::APP_NEW_ENTRY), "{search}");
        assert_eq!(words(cx), Some(tr!("action.new_entry.label")));
        let list = bounds(cx, panel, "fp-action-list");
        assert!(list.top() > bounds(cx, panel, "fp-search-line").bottom());
        assert_eq!(
            bounds(cx, panel, "fp-action-bar").top() - list.bottom(),
            px(8.)
        );
        keys(cx, panel, "enter");
        assert!(app.vault_is_open(cx), "Return locked");
        assert!(!panel_is_open(cx));
        assert_eq!(
            app.state.read_with(cx, |state, _| state.overlay().clone()),
            crate::app::Overlay::AddEntry
        );
    }
}

/// The list stays under the title of the preview and over the bar, at both
/// text sizes. Ten rows, all that a website can have, show at once under a
/// title of one line. The eleven of a system with a website, and any longer
/// list under a title of two lines, scroll, and the row the arrows stand on
/// is in view, the first and the last.
#[gpui::test]
fn a_long_list_stays_in_its_place_and_scrolls(cx: &mut TestAppContext, large: &mut TestAppContext) {
    const LONG: &str = "NHP 100 Nordhafen Logistik Gruppe Europa, Produktivsystem der Werke Nord";
    for (cx, size) in [(cx, TextSize::Standard), (large, TextSize::Large)] {
        let mut long = production();
        long.title = LONG;
        let app = open_app(cx, &[production(), long, sales()]);
        cx.update(|cx| crate::ui::ds::init(crate::app::settings::ThemeChoice::Light, size, cx));
        let panel = app.open_panel(cx);
        for (search, title, count) in [
            ("salesforce", "Salesforce", 10),
            ("nhp", "NHP 100", 11),
            ("nhp nord", LONG, 11),
        ] {
            type_into(cx, panel, search);
            assert_eq!(app.selected_title(cx).as_deref(), Some(title));
            keys(cx, panel, "cmd-k");
            assert_eq!(rows(cx).len(), count, "{title}");
            let scrolls = count > 10;
            let what = format!("{size:?}, {title}");
            if scrolls {
                // At rest half a row says that the list goes on.
                let list = bounds(cx, panel, "fp-action-list");
                let cut = bounds(cx, panel, "fp-action-9");
                let shown = (list.bottom() - cut.top()) / cut.size.height;
                assert!((0.3..0.7).contains(&shown), "{what}: {shown} of a row");
            }
            for key in ["down", "up"] {
                for _ in 0..count {
                    keys_at_once(cx, panel, key);
                }
                let list = bounds(cx, panel, "fp-action-list");
                let head = bounds(cx, panel, "fp-preview-about");
                assert!(list.top() >= head.bottom(), "{what}: over the title");
                let bar = bounds(cx, panel, "fp-action-bar");
                assert!(list.bottom() < bar.top(), "{what}: over the bar");
                let row = stands_on(cx).expect("a row");
                let selector = selector(cx, row);
                let row = bounds(cx, panel, selector);
                // With the margin of the list between them.
                assert!(row.top() - list.top() >= px(5.), "{what}, {key}: above it");
                assert!(
                    list.bottom() - row.bottom() >= px(5.),
                    "{what}, {key}: below"
                );
                let last: &'static str =
                    Box::leak(format!("fp-action-{}", count - 1).into_boxed_str());
                let whole = bounds(cx, panel, last).bottom() <= list.bottom();
                assert_eq!(whole, !scrolls || key == "down", "{what}, {key}");
            }
            keys(cx, panel, "cmd-k escape");
        }
    }
}

/// On a display that is lower than the panel the bar stays, the cards
/// scroll, and so does the list, under the search line.
#[gpui::test]
fn a_low_display_keeps_the_bar(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales()]);
    let panel = app.open_panel(cx);
    let low = gpui::size(px(720.), px(330.));
    cx.simulate_window_resize(panel, low);
    type_into(cx, panel, "salesforce");
    let bar = bounds(cx, panel, "fp-action-bar");
    assert_eq!(bar.bottom(), low.height);
    let last = bounds(cx, panel, "fp-preview-address");
    assert!(
        last.bottom() > bar.top(),
        "the test needs cards that scroll"
    );
    keys(cx, panel, "cmd-k");
    let count = rows(cx).len();
    for key in ["down", "up"] {
        for _ in 0..count {
            keys_at_once(cx, panel, key);
        }
        let list = bounds(cx, panel, "fp-action-list");
        assert!(list.top() >= bounds(cx, panel, "fp-preview-about").bottom());
        assert!(list.bottom() < bounds(cx, panel, "fp-action-bar").top());
        let row = stands_on(cx).expect("a row");
        let selector = selector(cx, row);
        let row = bounds(cx, panel, selector);
        assert!(row.top() >= list.top() && row.bottom() <= list.bottom());
    }
}

/// Where Return does something else, opening the address has its own row.
#[gpui::test]
fn a_system_with_a_website_lists_open_address(cx: &mut TestAppContext) {
    let app = open_app(
        cx,
        &[entry("NHQ 100")
            .password("sp-nhq")
            .url("https://nhq.example")],
    );
    let panel = app.open_panel(cx);
    type_into(cx, panel, "nhq");
    keys(cx, panel, "cmd-k");
    let listed = rows(cx);
    assert!(listed.contains(&CommandId::ENTRY_OPEN_URL), "{listed:?}");
    assert!(
        !listed.contains(&CommandId::ENTRY_OPEN_WEBSITE),
        "{listed:?}"
    );
    go_to(cx, panel, CommandId::ENTRY_OPEN_URL);
    keys(cx, panel, "enter");
    assert_eq!(cx.opened_url().as_deref(), Some("https://nhq.example/"));
    assert!(!panel_is_open(cx), "the website takes over");
}

/// A web login with a whole SAP connection in protected fields: the panel
/// shows no system, so its list offers no sign-in to one, which would tell
/// what the fields hold. Each row does what it says, whatever Return does.
#[gpui::test]
fn a_connection_in_protected_fields_is_no_row(cx: &mut TestAppContext) {
    let app = open_app(
        cx,
        &[entry("Nordhafen portal")
            .user("N.WEISS")
            .password("sp-erp")
            .url("https://erp.example.com")
            .protected("SAP_HOST", "nhp.example")
            .protected("SAP_INSTANCE", "00")
            .protected("SAP_SID", "NHP")],
    );
    let panel = app.open_panel(cx);
    type_into(cx, panel, "nordhafen");
    look(cx, panel);
    keys(cx, panel, "cmd-k");
    let listed = rows(cx);
    assert!(!listed.contains(&CommandId::ENTRY_SAP_LOGIN), "{listed:?}");
    assert_eq!(listed.first(), Some(&CommandId::ENTRY_OPEN_WEBSITE));
    keys(cx, panel, "escape");
    run_command_at_once(cx, panel, CommandId::ENTRY_SAP_LOGIN);
    assert_eq!(cx.opened_url(), None, "a sign-in opened the website");
    assert!(launches().is_empty());
    run_command_at_once(cx, panel, CommandId::ENTRY_OPEN_WEBSITE);
    assert_eq!(cx.opened_url().as_deref(), Some("https://erp.example.com/"));
}

/// While the list lies over the card of the one-time code, nothing draws its
/// ring ten times a second. It goes on when the list closes.
#[gpui::test]
fn the_ring_of_the_code_rests_behind_the_list(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales()]);
    let panel = app.open_panel(cx);
    type_into(cx, panel, "sales");
    look(cx, panel);
    let ticks_in_a_second = |cx: &mut TestAppContext| {
        super::apps::reset();
        for _ in 0..10 {
            cx.executor().advance_clock(Duration::from_millis(100));
            cx.run_until_parked();
        }
        super::apps::otp_ticks()
    };
    assert!(ticks_in_a_second(cx) >= 9, "the test needs the ring");
    keys(cx, panel, "cmd-k");
    assert!(ticks_in_a_second(cx) <= 1, "it ticks behind the list");
    keys(cx, panel, "cmd-k");
    assert!(ticks_in_a_second(cx) >= 9, "it stopped for good");
}

/// A web login that a protected field makes a production system: the row of
/// Return is the website, as in the bar, and not signing in to SAP GUI.
#[gpui::test]
fn the_row_of_return_goes_by_what_the_panel_shows(cx: &mut TestAppContext) {
    let app = open_app(
        cx,
        &[entry("Nordhafen ERP")
            .user("N.WEISS")
            .password("sp-erp")
            .url("https://erp.example.com")
            .protected("SAP_SID", "NHP")
            .starred()],
    );
    let panel = app.open_panel(cx);
    keys(cx, panel, "cmd-1 cmd-k");
    assert_eq!(main_action(cx), Some(CommandId::ENTRY_OPEN_WEBSITE));
    assert_eq!(stands_on(cx), Some(CommandId::ENTRY_OPEN_WEBSITE));
    keys(cx, panel, "enter");
    assert_eq!(cx.opened_url().as_deref(), Some("https://erp.example.com/"));
}

// ---------------------------------------------------- the bar and Return --

/// While the list is open the bar says what its selected row does: the
/// whole sentence for the row of Return, the row's word for any other. The
/// arrows move in the list and leave the result selected, and Return does
/// what stands there: each row that copies is run once.
#[gpui::test]
fn the_bar_says_what_the_selected_row_does_and_return_does_it(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales(), entry("Presales wiki").user("nora")]);
    let panel = app.open_panel(cx);
    type_into(cx, panel, "sales");
    look(cx, panel);
    let sentence = words(cx);
    keys(cx, panel, "cmd-k");
    assert_eq!(words(cx), sentence, "the row of Return");
    let listed = rows(cx);
    for (at, command) in listed.iter().enumerate() {
        assert_eq!(stands_on(cx), Some(*command));
        if at > 0 {
            let label = crate::app::registry::command(*command).expect("a command");
            assert_eq!(bar(cx).action, Some(("enter", (label.label)())));
        }
        assert_eq!(app.selected_title(cx).as_deref(), Some("Salesforce"));
        keys(cx, panel, "down");
    }
    assert_eq!(
        stands_on(cx),
        listed.last().copied(),
        "the arrows stop at the end"
    );
    keys(cx, panel, "escape");
    assert_eq!(words(cx), sentence, "closed, Return is the entry's again");

    for (at, (command, value)) in [
        (CommandId::ENTRY_COPY_USERNAME, "petra.engel@example.com"),
        (CommandId::ENTRY_COPY_PASSWORD, SENTINEL),
        (CommandId::ENTRY_COPY_URL, "https://login.salesforce.com"),
    ]
    .into_iter()
    .enumerate()
    {
        go_to(cx, panel, command);
        keys(cx, panel, "enter");
        assert_eq!(app.copied(), (at + 1, Some(value.to_string())));
        assert_eq!(cx.opened_url(), None, "Return ran the entry's action");
        assert!(!is_open(cx), "it closes after a row has run");
        assert!(panel_is_open(cx));
    }
}

/// A click on a row runs it, whatever row the arrows stand on.
#[gpui::test]
fn a_click_runs_its_row(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales()]);
    let panel = app.open_panel(cx);
    type_into(cx, panel, "sales");
    keys(cx, panel, "cmd-k");
    let row = selector(cx, CommandId::ENTRY_COPY_USERNAME);
    click(cx, panel, row);
    assert_eq!(
        app.copied(),
        (1, Some("petra.engel@example.com".to_string()))
    );
    assert!(!is_open(cx));
    assert_eq!(status(cx), Some(tr!("quick.footer.copied.user")));

    keys(cx, panel, "cmd-k");
    let row = selector(cx, CommandId::APP_SETTINGS);
    click(cx, panel, row);
    assert!(!panel_is_open(cx), "Settings");
}

/// A copy key is meant for the entry: it copies its value with the list open
/// too, and the list goes.
#[gpui::test]
fn a_copy_key_works_over_the_open_list(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales()]);
    let panel = app.open_panel(cx);
    type_into(cx, panel, "sales");
    keys(cx, panel, "cmd-k cmd-shift-c");
    assert_eq!(app.copied(), (1, Some(SENTINEL.to_string())));
    assert!(!is_open(cx));
}

// ------------------------------------------- the same question as the key --

/// The rows are the same for a production system nobody picked. Each that
/// touches a secret, the row of Return among them, asks first, and the list
/// stays open meanwhile: with Return and with a click, and the click takes
/// the arrows along, so that Return means the same row. The rows that touch
/// none run at once.
#[gpui::test]
fn a_row_on_an_unpicked_production_system_asks_first(cx: &mut TestAppContext) {
    let app = open_app(cx, &[production()]);
    let panel = app.open_panel(cx);
    look(cx, panel);
    keys(cx, panel, "cmd-k");
    let asking: Vec<CommandId> = rows(cx)
        .into_iter()
        .filter(|command| command.waits_for_the_row())
        .collect();
    assert_eq!(
        asking,
        [
            CommandId::ENTRY_SAP_LOGIN,
            CommandId::ENTRY_COPY_USERNAME,
            CommandId::ENTRY_COPY_PASSWORD,
            CommandId::ENTRY_COPY_CODE,
        ]
    );
    for command in asking {
        go_to(cx, panel, command);
        assert!(bar(cx).action.is_some(), "{command:?}: what the row does");
        keys(cx, panel, "enter");
        let asks = match command {
            CommandId::ENTRY_SAP_LOGIN => sign_in_question(),
            _ => Some(tr!("quick.question.copy", keys = "\u{23ce}")),
        };
        assert_eq!(question(cx), asks, "{command:?}: Return");
        keys(cx, panel, "down");
        assert_eq!(question(cx), None, "{command:?}: another row");
        let row = selector(cx, command);
        click(cx, panel, row);
        assert_eq!(question(cx), Some(tr!("quick.question.click")));
        assert_eq!(stands_on(cx), Some(command), "{command:?}: a click");
        assert!(is_open(cx), "{command:?} closed the list");
        assert_eq!(app.copied().0, 0, "{command:?} copied");
        assert!(launches().is_empty(), "{command:?} signed in");
        assert_eq!(error_of(&app, cx), None);
    }
    go_to(cx, panel, CommandId::ENTRY_COPY_URL);
    keys(cx, panel, "enter");
    assert_eq!(app.copied(), (1, Some("https://nhp.example".to_string())));

    // The answer: the same press on the same row again.
    assert!(!app.vm(cx).read_with(cx, |vm, _| vm.is_explicit()));
    go_to(cx, panel, CommandId::ENTRY_COPY_PASSWORD);
    let row = selector(cx, CommandId::ENTRY_COPY_PASSWORD);
    click(cx, panel, row);
    click(cx, panel, row);
    assert_eq!(app.copied(), (2, Some("sp-prd".to_string())));
    assert!(!is_open(cx), "it has run");
    keys(cx, panel, "cmd-k enter");
    assert_eq!(question(cx), sign_in_question());
    keys(cx, panel, "enter");
    assert_eq!(launches().len(), 1);
}

/// The list opened right after typing runs nothing that touches a secret
/// before the result has been in view for 300 ms, not with Return and not
/// with a click. The list stays open on its row, a copy says that there was
/// none, and the next press after that time does it.
#[gpui::test]
fn the_list_waits_the_same_300_ms(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales(), sample()[0].clone()]);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    let settle = u64::try_from(RETURN_SETTLE.as_millis()).expect("short");
    let mut copies = 0;
    for command in [
        CommandId::ENTRY_COPY_PASSWORD,
        CommandId::ENTRY_COPY_USERNAME,
        CommandId::ENTRY_COPY_CODE,
    ] {
        for by_click in [false, true] {
            let what = format!("{command:?}, click: {by_click}");
            if !app.query(cx).is_empty() {
                keys_at_once(cx, panel, "escape");
            }
            type_into(cx, panel, "sales");
            cx.update(|cx| test_clock::start_with(Duration::from_secs(20), cx));
            go_to(cx, panel, command);
            let row = selector(cx, command);
            let run = |cx: &mut TestAppContext| match by_click {
                true => click_at_once(cx, panel, row),
                false => keys_at_once(cx, panel, "enter"),
            };
            run(cx);
            cx.executor()
                .advance_clock(Duration::from_millis(settle - 1));
            run(cx);
            assert_eq!(app.copied().0, copies, "{what}: too early");
            assert!(is_open(cx), "{what}: the list closed");
            assert_eq!(stands_on(cx), Some(command), "{what}");
            assert_eq!(status(cx), Some(tr!("quick.footer.nothing_copied.again")));
            cx.executor().advance_clock(Duration::from_millis(1));
            assert_eq!(app.copied().0, copies, "{what}: kept and done later");
            run(cx);
            copies += 1;
            assert_eq!(app.copied().0, copies, "{what}: after 300 ms");
            assert!(!is_open(cx), "{what}");
        }
    }

    // Signing in, the row of Return.
    keys_at_once(cx, panel, "escape");
    type_into(cx, panel, "nhq");
    keys_at_once(cx, panel, "cmd-k enter");
    assert!(launches().is_empty(), "signed in at once");
    assert!(is_open(cx));
    assert_eq!(status(cx), Some(tr!("quick.footer.press_again")));
    cx.executor().advance_clock(RETURN_SETTLE);
    keys_at_once(cx, panel, "enter");
    assert_eq!(launches().len(), 1);
}

/// Every row goes through `PanelVm::press`, also one the list does not offer:
/// a command the model does not let through runs nothing, whoever calls for it.
#[gpui::test]
fn no_row_gets_past_the_question(cx: &mut TestAppContext) {
    let app = open_app(cx, &[production()]);
    let panel = app.open_panel(cx);
    look(cx, panel);
    let now = cx.executor().now();
    for command in [
        CommandId::ENTRY_SAP_LOGIN,
        CommandId::ENTRY_OPEN_WEBSITE,
        CommandId::ENTRY_COPY_USERNAME,
        CommandId::ENTRY_COPY_PASSWORD,
        CommandId::ENTRY_COPY_CODE,
    ] {
        // On a copy, so that this press asks nothing in the panel.
        let mut vm = app.vm(cx).read_with(cx, |vm, _| vm.clone());
        let press = vm.press(command, PressedBy::Return, false, now);
        assert!(!matches!(press, Press::Run(_)), "{command:?}: {press:?}");
        run_command_at_once(cx, panel, command);
        assert_eq!(app.copied().0, 0, "{command:?}");
        assert!(launches().is_empty(), "{command:?}");
        assert_eq!(cx.opened_url(), None, "{command:?}");
        assert!(panel_is_open(cx), "{command:?}");
    }
}

// ----------------------------------------------- when the entry changes --

/// The list is about the selected entry. A change behind it that leaves the
/// entry selected, as after a sync, keeps it open with the arrows on the
/// same command and offers what the entry has now; when the entry goes, the
/// list goes.
#[gpui::test]
fn the_list_follows_its_entry_and_goes_with_it(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales(), entry("Webmail").password("sp-mail")]);
    let panel = app.open_panel(cx);
    type_into(cx, panel, "sales");
    let id = app.id(cx, "Salesforce");
    go_to(cx, panel, CommandId::ENTRY_COPY_PASSWORD);
    app.state.update(cx, |state, cx| {
        state.mark_entry_used(&id);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(is_open(cx), "the entry is the same");
    assert_eq!(stands_on(cx), Some(CommandId::ENTRY_COPY_PASSWORD));

    app.state.update(cx, |state, cx| {
        let document = document(&[entry("Webmail").password("sp-mail")]);
        state.open_for_test(PathBuf::from(VAULT), document);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(!is_open(cx), "the entry is gone");
}

/// A failure is read before the list opens, and one that a row causes closes
/// the list, so that its sentence stands in the bar.
#[gpui::test]
fn what_failed_shows_in_the_bar_and_not_behind_the_list(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales()]);
    let panel = app.open_panel(cx);
    type_into(cx, panel, "sales");
    app.pasteboard.fail_writes(true);
    go_to(cx, panel, CommandId::ENTRY_COPY_PASSWORD);
    keys(cx, panel, "enter");
    let error = PanelError::CopyFailed(Value::Password);
    assert!(!is_open(cx));
    assert_eq!(bar(cx).notice, Some(BarNotice::Failed(error.text())));
    click(cx, panel, "fp-action-bar-buttons");
    assert!(is_open(cx));
    assert_eq!(bar(cx).notice, None, "it stands over what Return does now");
}

/// A sync takes the password away while its row is on the screen. A click on
/// the row that is still drawn says that there is none, in the bar, and the
/// list does not stay in front of that.
#[gpui::test]
fn a_row_whose_value_is_gone_closes_the_list(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales()]);
    let panel = app.open_panel(cx);
    type_into(cx, panel, "sales");
    keys(cx, panel, "cmd-k");
    look(cx, panel);
    app.change(cx, "Salesforce", |entry| {
        entry.set_protected(fields::PASSWORD, "");
    });
    assert!(is_open(cx), "the test needs the list still open");
    let shown = app.id(cx, "Salesforce");
    let view = cx.update(|cx| view_for_test(cx)).expect("the view");
    panel
        .update(cx, |_, window, cx| {
            view.update(cx, |view, cx| {
                view.click_row(
                    CommandId::ENTRY_COPY_PASSWORD,
                    Some(&shown),
                    &gpui::ClickEvent::default(),
                    window,
                    cx,
                );
            });
        })
        .expect("the panel");
    cx.run_until_parked();
    assert_eq!(app.copied().0, 0);
    let error = PanelError::NothingToCopy(Value::Password);
    assert_eq!(bar(cx).notice, Some(BarNotice::Failed(error.text())));
    assert!(!is_open(cx));
}

// ----------------------------------------------------------- VoiceOver --

/// Exactly one element says that it is the active descendant: the selected
/// result, and while the action list is open its selected row instead. The
/// result keeps its own selection then, without the claim and without a
/// description that says what Return does in the list.
#[gpui::test]
fn one_element_claims_to_be_the_active_descendant(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales(), entry("Presales wiki").user("nora")]);
    let panel = app.open_panel(cx);
    type_into(cx, panel, "sales");
    for open in [false, true, false] {
        if is_open(cx) != open {
            keys(cx, panel, "cmd-k");
        }
        let model = app.vm(cx).read_with(cx, |vm, _| vm.clone());
        let in_list = model
            .actions()
            .map_or(0, |actions| usize::from(actions.selected().is_some()));
        let (claiming, described, selected) = probe::in_frame(cx, move |window, cx| {
            let group = group_of(&model, window, cx);
            let claiming = group.claiming_rows(window, cx);
            let mut described = 0;
            let mut selected = 0;
            for row in rows_of(&model) {
                let (_, node) = probe::node(RenderOnce::render(row, window, cx));
                described += usize::from(node.description().is_some());
                selected += usize::from(node.is_selected() == Some(true));
            }
            (claiming, described, selected)
        });
        assert_eq!(claiming.len() + in_list, 1, "open: {open}, {claiming:?}");
        assert_eq!(claiming.is_empty(), open);
        assert_eq!(described, usize::from(!open), "open: {open}");
        assert_eq!(selected, 1, "open: {open}");
        assert_eq!(bar(cx).actions, Some(open), "there is a button");
        let button = action_bar(&bar(cx));
        assert_eq!(button.is_open(), open, "the button says it");
    }
}

/// The keyboard stays in the search field while the list is open, so typing
/// goes on where it was.
#[gpui::test]
fn the_search_keeps_the_keyboard(cx: &mut TestAppContext) {
    use gpui::Focusable as _;
    let app = open_app(cx, &[sales()]);
    let panel = app.open_panel(cx);
    type_into(cx, panel, "sale");
    let focused = |cx: &mut TestAppContext| {
        panel
            .update(cx, |_, window, cx| {
                let view = view_for_test(cx).expect("the view");
                let search = view.read(cx).search_for_test();
                search.read(cx).focus_handle(cx).is_focused(window)
            })
            .expect("the panel")
    };
    keys(cx, panel, "cmd-k");
    assert!(focused(cx), "after Cmd+K");
    keys(cx, panel, "cmd-k");
    click(cx, panel, "fp-action-bar-buttons");
    assert!(focused(cx), "after a click on the button");
    let row = selector(cx, CommandId::ENTRY_COPY_USERNAME);
    click(cx, panel, row);
    assert!(focused(cx), "after a click on a row");
    type_into(cx, panel, "s");
    assert_eq!(app.query(cx), "sales");
}
