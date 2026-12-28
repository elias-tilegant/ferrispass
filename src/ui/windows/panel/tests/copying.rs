//! Which key copies what, and when nothing is copied: the rules in front of
//! everything that touches a secret in the open panel, whichever way it is
//! asked for, and a one-time code that is about to end.

use std::sync::Arc;
use std::time::Instant;

use gpui::{Modifiers, ScrollDelta, ScrollEvent, TouchPhase, VisualTestContext, point, px};

use super::apps::{
    OTP, SENTINEL, bounds, click, click_at_once, drawn, error_of, run_command, run_command_at_once,
    sales,
};
use super::*;
use crate::app::registry::{Surface, commands};
use crate::app::services::one_time_code::test_clock;
use crate::app::settings::{TextSize, ThemeChoice};
use crate::app::unlock::locked_panel::RETURN_SETTLE;
use crate::biometric::EnrollmentId;
use crate::biometric::memory::InMemoryBiometricStore;
use crate::biometric::registry::{BiometricEnrollment, BiometricRegistry};
use crate::ui::ds::components::{CopyState, probe};
use crate::ui::vm::panel::{MAX_HITS, Press, PressedBy, Value};
use crate::ui::windows::main::tests::unsaved;
use crate::ui::windows::panel::parts::{CopyHandler, preview};

/// What someone would paste after an ordinary copy.
fn pasted(cx: &mut TestAppContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|item| item.text())
}

/// What the bar says about a press that came too early.
fn refused(cx: &mut TestAppContext) -> Option<SharedString> {
    let says = [
        tr!("quick.footer.nothing_copied.again"),
        tr!("quick.footer.press_again"),
    ];
    status(cx).filter(|status| says.contains(status))
}

/// The question before `keys` copies something.
fn copy_question(keys: &str) -> Option<SharedString> {
    Some(tr!("quick.question.copy", keys = keys))
}

/// The digits of the entry's one-time code at this moment.
fn code_now(app: &Harness, cx: &mut TestAppContext, title: &str) -> String {
    let id = app.id(cx, title);
    cx.update(|cx| {
        let now = crate::app::services::one_time_code::now(cx);
        app.state
            .read(cx)
            .totp_for_entry(&id, now)
            .expect("a code")
            .code
            .chars()
            .filter(char::is_ascii_digit)
            .collect()
    })
}

fn advance(cx: &mut TestAppContext, millis: u64) {
    cx.executor().advance_clock(Duration::from_millis(millis));
    cx.run_until_parked();
}

/// A production system with everything there is to copy, listed first in an
/// empty search.
fn production() -> Fixture {
    entry("NHP 100")
        .user("N.WEISS")
        .password("sp-prd")
        .field("SAP_HOST", "nhp.example")
        .field("SAP_INSTANCE", "00")
        .field("SAP_CLIENT", "100")
        .field("otp", OTP)
        .starred()
}

// ------------------------------------------------------------- the keys --

/// Cmd+C copies the user name, Shift+Cmd+C the password and Option+Cmd+C the
/// one-time code, whatever the main action of the entry is, and the preview
/// and the action list show these keys.
#[gpui::test]
fn each_copy_key_copies_its_own_value(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales()]);
    let panel = app.open_panel(cx);
    type_into(cx, panel, "sales");
    let code = code_now(&app, cx, "Salesforce");
    for (at, (key, value)) in [
        ("cmd-c", "petra.engel@example.com"),
        ("cmd-shift-c", SENTINEL),
        ("alt-cmd-c", code.as_str()),
    ]
    .into_iter()
    .enumerate()
    {
        keys(cx, panel, key);
        assert_eq!(app.copied(), (at + 1, Some(value.to_string())), "{key}");
    }
    assert_eq!(pasted(cx), None, "nothing went the ordinary way");
    for (command, shown) in [
        (CommandId::ENTRY_COPY_USERNAME, "⌘C"),
        (CommandId::ENTRY_COPY_PASSWORD, "⇧⌘C"),
        (CommandId::ENTRY_COPY_CODE, "⌥⌘C"),
    ] {
        let text = crate::ui::ds::components::Shortcut::for_command(command).keys_text();
        assert_eq!(text.as_ref(), shown);
    }
}

/// With text selected in the search field Cmd+C copies that text, as in any
/// other app: the field writes it itself, not the clipboard service, and it
/// needs no moment to look. The bar says that it was the text, because
/// the preview shows the key next to the user name. The keys of the password
/// and the code never copy selected text. Without a selection Cmd+C is the
/// user name again.
#[gpui::test]
fn cmd_c_copies_text_selected_in_the_search_the_ordinary_way(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    let panel = app.open_panel(cx);
    type_into(cx, panel, "nhq");
    let confirmed = status;

    keys_at_once(cx, panel, "cmd-a cmd-c");
    assert_eq!(pasted(cx).as_deref(), Some("nhq"), "the whole search");
    assert_eq!(confirmed(cx), Some(tr!("quick.footer.copied.text")));
    keys_at_once(cx, panel, "right shift-left cmd-c");
    assert_eq!(pasted(cx).as_deref(), Some("q"), "the last letter");
    keys_at_once(cx, panel, "shift-left");
    cx.dispatch_action(panel, gpui_component::input::Copy);
    cx.run_until_parked();
    assert_eq!(
        pasted(cx).as_deref(),
        Some("hq"),
        "as the Edit menu sends it"
    );
    assert_eq!(app.copied(), (0, None), "the secret way");
    assert_eq!(confirmed(cx), Some(tr!("quick.footer.copied.text")));
    assert_eq!(app.query(cx), "nhq");

    keys(cx, panel, "cmd-shift-c");
    assert_eq!(app.copied(), (1, Some("sp-nhq".to_string())));
    assert_eq!(confirmed(cx), Some(tr!("quick.footer.copied.password")));
    assert_eq!(
        pasted(cx).as_deref(),
        Some("hq"),
        "the password went both ways"
    );

    keys(cx, panel, "right cmd-c");
    assert_eq!(app.copied(), (2, Some("N.WEISS".to_string())));
    assert_eq!(pasted(cx).as_deref(), Some("hq"), "the user name did");
}

/// Cut, Undo and Redo mean the search field alone. What is pasted into it is
/// one line of words, such as a name out of a table.
#[gpui::test]
fn the_other_edit_keys_stay_in_the_search(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    let panel = app.open_panel(cx);
    let paste = |cx: &mut TestAppContext, text: &str| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.to_owned()));
        keys(cx, panel, "cmd-v");
    };
    paste(cx, "from elsewhere");
    keys(cx, panel, "cmd-a backspace");
    for key in ["cmd-x", "cmd-shift-z"] {
        keys(cx, panel, key);
        assert!(app.copied() == (0, None), "{key}");
        assert!(pasted(cx).as_deref() == Some("from elsewhere"), "{key}");
        assert!(panel_is_open(cx), "{key}");
    }
    paste(cx, "nhq\t\r\n");
    assert_eq!(app.query(cx), "nhq");
    keys(cx, panel, "cmd-a");
    paste(cx, "sales\r\nforce");
    assert_eq!(app.query(cx), "sales force");
    keys(cx, panel, "cmd-z cmd-z cmd-z cmd-z cmd-z cmd-z");
    assert!(panel_is_open(cx));
    assert!(app.copied() == (0, None));
}

/// A card with everything a card can have, and what any other entry has.
fn card() -> Fixture {
    entry("Everyday")
        .user("petra")
        .password("sp-portal")
        .protected("Number", "4000 0012")
        .protected("PIN", "4711")
        .protected("CVV", "123")
        .protected("Holder", "P. Engel")
        .field("otp", OTP)
}

fn network() -> Fixture {
    entry("Cabin")
        .user("petra")
        .password("sp-cabin")
        .field("SSID", "Seven Gulls")
}

/// On a card and on a Wi-Fi network the known keys copy what somebody wants
/// from it, Return the main thing of them, and the bar says which. The list
/// has the other values as well, without a key, and the preview shows no key
/// that would copy something else.
#[gpui::test]
fn a_card_and_a_network_copy_their_own_values(cx: &mut TestAppContext) {
    let app = open_app(cx, &[card(), network()]);
    let panel = app.open_panel(cx);
    let mut copies = 0;
    let mut presses = |cx: &mut TestAppContext, presses: &[(&str, &str, SharedString)]| {
        for (key, value, says) in presses {
            keys(cx, panel, key);
            copies += 1;
            assert_eq!(app.copied(), (copies, Some((*value).to_string())), "{key}");
            assert_eq!(status(cx).as_ref(), Some(says), "{key}");
            assert_eq!(error_of(&app, cx), None, "{key}");
        }
    };
    let listed = |cx: &mut TestAppContext| -> Vec<(CommandId, &'static str)> {
        let vm = app.vm(cx).read_with(cx, |vm, _| vm.clone());
        let mut vm = vm;
        vm.toggle_actions();
        let rows = vm.actions().map(|actions| actions.rows().to_vec());
        let rows = rows.unwrap_or_default().into_iter();
        let of_a_copy =
            |row: &crate::ui::ds::components::Action| Value::copied_by(row.command).is_some();
        rows.filter(of_a_copy)
            .map(|row| (row.command, row.keys))
            .collect()
    };

    type_into(cx, panel, "everyday");
    assert_eq!(main_action(cx), Some(CommandId::ENTRY_COPY_NUMBER));
    let number = tr!("quick.footer.copied.card_number");
    presses(
        cx,
        &[
            ("enter", "4000 0012", number.clone()),
            ("cmd-c", "4000 0012", number),
            ("cmd-shift-c", "4711", tr!("quick.footer.copied.pin")),
            ("alt-cmd-c", "123", tr!("quick.footer.copied.security_code")),
        ],
    );
    assert_eq!(
        listed(cx),
        [
            (CommandId::ENTRY_COPY_NUMBER, "enter"),
            (CommandId::ENTRY_COPY_USERNAME, ""),
            (CommandId::ENTRY_COPY_PASSWORD, ""),
            (CommandId::ENTRY_COPY_CODE, ""),
            (CommandId::ENTRY_COPY_PIN, "cmd-shift-c"),
            (CommandId::ENTRY_COPY_SECURITY_CODE, "alt-cmd-c"),
        ]
    );
    empty_the_search(cx, panel);

    type_into(cx, panel, "cabin");
    assert_eq!(main_action(cx), Some(CommandId::ENTRY_COPY_PASSWORD));
    let password = tr!("quick.footer.copied.password");
    presses(
        cx,
        &[
            ("enter", "sp-cabin", password.clone()),
            ("cmd-shift-c", "sp-cabin", password),
            ("cmd-c", "Seven Gulls", tr!("quick.footer.copied.network")),
        ],
    );
    assert_eq!(
        listed(cx),
        [
            (CommandId::ENTRY_COPY_PASSWORD, "enter"),
            (CommandId::ENTRY_COPY_USERNAME, ""),
            (CommandId::ENTRY_COPY_NETWORK, "cmd-c"),
        ]
    );
}

/// Nothing of a card is on the row, in the preview or in the bar, but what it
/// is.
#[gpui::test]
fn the_panel_says_that_it_is_a_card_and_no_more(cx: &mut TestAppContext) {
    let only_a_number = entry("Library")
        .protected("Number", "0042")
        .protected("Holder", "P. Engel");
    let app = open_app(cx, &[card(), network(), only_a_number]);
    let panel = app.open_panel(cx);
    for (search, about) in [
        ("everyday", tr!("glossary.type.card")),
        ("cabin", tr!("glossary.type.wifi")),
        ("library", tr!("glossary.type.card")),
    ] {
        drawn_texts();
        type_into(cx, panel, search);
        let vm = app.vm(cx).read_with(cx, |vm, _| vm.clone());
        let hit = vm.selected().expect(search).clone();
        assert_eq!(hit.about, about, "{search}");
        assert!(!hit.note, "{search}");
        assert!(hit.parts.accessible_name().contains(about.as_ref()));
        for text in drawn_texts() {
            for secret in ["4000", "4711", "123", "0042", "Engel", "Gulls"] {
                assert!(!text.contains(secret), "{search}: {text}");
            }
        }
        keys(cx, panel, "escape");
    }
}

/// A card can have a user name and a password for a website as well. The
/// preview shows them, without the keys that copy its number and its PIN.
#[gpui::test]
fn the_preview_of_a_card_shows_no_key_that_copies_something_else(cx: &mut TestAppContext) {
    let only_a_number = entry("Library")
        .protected("Number", "0042")
        .protected("Holder", "P. Engel");
    let app = open_app(cx, &[card(), network(), only_a_number, sales()]);
    let panel = app.open_panel(cx);
    let (user, password) = (Value::User, Value::Password);
    for (search, shown, nothing) in [
        ("everyday", vec![(user, None), (password, None)], true),
        ("cabin", vec![(user, None), (password, Some("⇧⌘C"))], true),
        ("library", vec![], true),
        (
            "sales",
            vec![(user, Some("⌘C")), (password, Some("⇧⌘C"))],
            false,
        ),
    ] {
        type_into(cx, panel, search);
        let model = app.vm(cx).read_with(cx, |vm, _| vm.preview());
        let model = model.expect(search);
        let (keys_of, says) = probe::in_frame(cx, move |window, cx| {
            let on_copy: CopyHandler = std::rc::Rc::new(|_, _, _, _| {});
            let parts = preview(&model, None, |_| CopyState::Idle, &on_copy);
            let cards = parts.cards.into_iter();
            let cards = cards.filter(|(value, _)| [user, password].contains(value));
            let keys_of: Vec<(Value, Option<String>)> = cards
                .map(|(value, card)| {
                    let node = card.node(window, cx);
                    (value, node.keyboard_shortcut().map(str::to_string))
                })
                .collect();
            let nothing = probe::part("nothing", parts.nothing).node;
            (keys_of, format!("{nothing:?}"))
        });
        let shown: Vec<(Value, Option<String>)> = shown
            .into_iter()
            .map(|(value, keys): (Value, Option<&str>)| (value, keys.map(str::to_string)))
            .collect();
        assert_eq!(keys_of, shown, "{search}");
        // An entry with a number has something to copy.
        let by_actions = says.contains(tr!("quick.preview.by_actions").as_ref());
        assert_eq!(by_actions, nothing, "{search}: {says}");
        keys(cx, panel, "escape");
    }
}

/// A copy counts as using the entry, so the card is among the recent ones.
#[gpui::test]
fn a_copy_from_a_card_counts_as_using_it(cx: &mut TestAppContext) {
    let app = open_app(cx, &[card(), network()]);
    let panel = app.open_panel(cx);
    for (search, key, title) in [
        ("everyday", "cmd-c", "Everyday"),
        ("cabin", "cmd-c", "Cabin"),
    ] {
        type_into(cx, panel, search);
        assert!(!app.recently_used(cx).contains(&title.to_string()));
        keys(cx, panel, key);
        assert!(
            app.recently_used(cx).contains(&title.to_string()),
            "{title}"
        );
        empty_the_search(cx, panel);
    }
}

// ------------------------------------------------- a production system --

/// In an empty search nothing that touches a secret of a production system
/// happens unasked while nobody has picked it, and neither does copying its
/// user name: not by a key, not from the action list and not through the
/// field's own Copy, however long the row shows. The bar asks each time, and
/// whatever is not the same press again takes the question back.
#[gpui::test]
fn nothing_secret_leaves_an_unpicked_production_system_unasked(cx: &mut TestAppContext) {
    let app = open_app(cx, &[production()]);
    let panel = app.open_panel(cx);
    look(cx, panel);
    assert_eq!(app.selected_title(cx).as_deref(), Some("NHP 100"));
    let vm = app.vm(cx);
    let untouched = |cx: &mut TestAppContext, step: &str| {
        assert_eq!(app.copied(), (0, None), "{step}: copied");
        assert_eq!(pasted(cx), None, "{step}: an ordinary copy");
        assert!(launches().is_empty(), "{step}: signed in");
        assert!(panel_is_open(cx), "{step}: handed over");
        assert_eq!(error_of(&app, cx), None, "{step}: no failure");
        vm.read_with(cx, |vm, _| {
            assert_eq!(vm.waiting_code(), None, "{step}: waits for a code");
            assert!(vm.asks(), "{step}: the bar asks");
        });
    };

    // Each key asks its own question, so none answers another's.
    for _ in 0..3 {
        for (key, asks) in [
            ("cmd-c", copy_question("⌘C")),
            ("cmd-shift-c", copy_question("⇧⌘C")),
            ("alt-cmd-c", copy_question("⌥⌘C")),
            ("enter", sign_in_question()),
        ] {
            keys(cx, panel, key);
            untouched(cx, key);
            assert_eq!(question(cx), asks, "{key}");
        }
    }
    advance(cx, 5_000);
    cx.dispatch_action(panel, gpui_component::input::Copy);
    cx.run_until_parked();
    untouched(cx, "Copy from the Edit menu");
    keys(cx, panel, "escape");

    // Every command of the panel the rule covers, as the action list would
    // run it. No system has what a card or a network has.
    let only_elsewhere = [
        CommandId::ENTRY_COPY_NETWORK,
        CommandId::ENTRY_COPY_NUMBER,
        CommandId::ENTRY_COPY_PIN,
        CommandId::ENTRY_COPY_SECURITY_CODE,
    ];
    let covered: Vec<CommandId> = commands()
        .iter()
        .filter(|spec| spec.surfaces.contains(&Surface::Panel))
        .map(|spec| spec.id)
        .filter(|id| id.waits_for_the_row() && !only_elsewhere.contains(id))
        .collect();
    for needed in [
        CommandId::ENTRY_PRIMARY,
        CommandId::ENTRY_COPY_USERNAME,
        CommandId::ENTRY_COPY_PASSWORD,
        CommandId::ENTRY_COPY_CODE,
    ] {
        assert!(covered.contains(&needed), "{needed:?} in {covered:?}");
    }
    for command in covered {
        run_command(cx, panel, command);
        untouched(cx, &format!("{command:?}"));
        keys(cx, panel, "escape");
        assert_eq!(question(cx), None, "{command:?}: Escape");
    }
    assert!(panel_is_open(cx), "Escape took the question and no more");
}

/// The same key again is the answer, and it picks the row: what comes after
/// it is not asked about any more, but for the first sign-in.
#[gpui::test]
fn the_same_copy_key_again_copies_and_picks_the_row(cx: &mut TestAppContext) {
    let app = open_app(cx, &[production()]);
    let panel = app.open_panel(cx);
    look(cx, panel);
    keys(cx, panel, "cmd-shift-c");
    assert_eq!(question(cx), copy_question("⇧⌘C"));
    keys(cx, panel, "cmd-shift-c");
    assert_eq!(app.copied(), (1, Some("sp-prd".to_string())));
    assert_eq!(question(cx), None);
    assert_eq!(status(cx), Some(tr!("quick.footer.copied.password")));
    assert!(app.vm(cx).read_with(cx, |vm, _| vm.is_explicit()));

    keys(cx, panel, "cmd-c");
    assert_eq!(app.copied(), (2, Some("N.WEISS".to_string())), "at once");
    keys(cx, panel, "enter");
    assert!(launches().is_empty());
    assert_eq!(
        question(cx),
        sign_in_question(),
        "a copy confirms no sign-in"
    );
}

/// The copy keys ask nothing on a production system somebody picked, with an
/// arrow key or by its number, and nothing after a search that names it.
#[gpui::test]
fn a_search_or_a_number_picks_the_production_system(cx: &mut TestAppContext) {
    let app = open_app(cx, &[production()]);
    let panel = app.open_panel(cx);
    keys(cx, panel, "cmd-1 cmd-shift-c");
    assert_eq!(app.copied(), (1, Some("sp-prd".to_string())), "by number");
    type_into(cx, panel, "nhp");
    keys(cx, panel, "cmd-shift-c");
    assert_eq!(app.copied(), (2, Some("sp-prd".to_string())), "by search");
}

/// A pick counts for the opening it was made in. The panel opens again with
/// the production system still selected, and a copy asks again: someone else
/// may be at the Mac by then, or the same person in a hurry.
#[gpui::test]
fn a_pick_does_not_outlive_the_panel(cx: &mut TestAppContext) {
    let app = open_app(cx, &[production()]);
    let panel = app.open_panel(cx);
    keys(cx, panel, "down cmd-c");
    assert_eq!(app.copied().0, 1, "picked");
    keys(cx, panel, "escape");
    assert!(!panel_is_open(cx));

    advance(cx, 60_000);
    let panel = app.open_panel(cx);
    look(cx, panel);
    assert_eq!(app.selected_title(cx).as_deref(), Some("NHP 100"));
    keys(cx, panel, "cmd-c cmd-shift-c alt-cmd-c enter");
    assert_eq!(app.copied().0, 1, "nobody picked it in this opening");
    assert!(launches().is_empty());
    assert_eq!(question(cx), sign_in_question());
    keys(cx, panel, "down cmd-shift-c");
    assert_eq!(app.copied(), (2, Some("sp-prd".to_string())));
}

/// What the bar says about a copy belongs to the entry it was asked for.
/// When the vault changes and that entry is gone, neither the refusal nor
/// the confirmation stands under the entry that is selected instead, or
/// under an empty list. While the entry is still there both stay.
#[gpui::test]
fn what_the_bar_said_about_an_entry_goes_with_it(cx: &mut TestAppContext) {
    let app = open_app(
        cx,
        &[
            production(),
            entry("Webmail").user("nora").password("sp-mail"),
        ],
    );
    let panel = app.open_panel(cx);
    let read_again = |cx: &mut TestAppContext| {
        app.state.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
    };
    let delete = |cx: &mut TestAppContext, title: &str| {
        let id = app.id(cx, title);
        app.state.update(cx, |state, cx| {
            state.delete_entry(&id, cx).expect("deleted");
        });
        cx.run_until_parked();
    };

    keys_at_once(cx, panel, "cmd-1 cmd-c");
    let refusal = Some(tr!("quick.footer.nothing_copied.again"));
    assert_eq!(status(cx), refusal);
    read_again(cx);
    assert_eq!(status(cx), refusal, "the entry is still there");
    delete(cx, "NHP 100");
    assert_eq!(app.selected_title(cx).as_deref(), Some("Webmail"));
    assert_eq!(status(cx), None, "under another entry");

    keys(cx, panel, "cmd-shift-c");
    let confirmation = Some(tr!("quick.footer.copied.password"));
    assert_eq!(status(cx), confirmation);
    read_again(cx);
    assert_eq!(status(cx), confirmation, "the entry is still there");
    delete(cx, "Webmail");
    assert_eq!(app.selected_title(cx), None);
    assert_eq!(status(cx), None, "under an empty list");
}

/// Tab can take the keyboard to a card while text stays selected in the
/// search. The field does not get Cmd+C then, so the panel does not say
/// that the text was copied: the key means the user name again.
#[gpui::test]
fn selected_text_counts_only_while_the_search_has_the_keyboard(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    let panel = app.open_panel(cx);
    type_into(cx, panel, "nhq");
    keys_at_once(cx, panel, "cmd-a tab");
    let search_has_it = panel
        .update(cx, |_, window, cx| {
            let view = view_for_test(cx).expect("the view");
            view.read(cx).is_in_the_search(window, cx)
        })
        .expect("the panel");
    assert!(!search_has_it, "the test needs the keyboard elsewhere");
    keys(cx, panel, "cmd-c");
    assert_eq!(pasted(cx), None, "the field copied nothing");
    assert_eq!(app.copied(), (1, Some("N.WEISS".to_string())));
    assert_eq!(status(cx), Some(tr!("quick.footer.copied.user")));
}

// ------------------------------------------------------- 300 ms in view --

/// How a test asks for something that touches a secret.
#[derive(Clone, Copy, Debug)]
enum Way {
    Key(&'static str),
    Click(&'static str),
    Row(CommandId),
}

impl Way {
    fn go(self, cx: &mut TestAppContext, panel: AnyWindowHandle) {
        match self {
            Self::Key(key) => keys_at_once(cx, panel, key),
            Self::Click(selector) => click_at_once(cx, panel, selector),
            Self::Row(command) => run_command_at_once(cx, panel, command),
        }
    }
}

/// A key, a click in the preview and a row of the action list that touch a
/// secret, or copy the user name, do nothing until the row has been in view
/// for 300 ms, here for an exact match. The bar says that it came too early.
/// It is dropped, not kept: the time passes and nothing happens until it is
/// asked for again.
#[gpui::test]
fn nothing_secret_happens_before_the_row_was_in_view_for_300_ms(cx: &mut TestAppContext) {
    let vpn = || {
        entry("Nordhafen VPN")
            .user("nweiss")
            .password("sp-vpn")
            .field("otp", OTP)
    };
    let app = open_app(cx, &[vpn(), entry("Webmail").password("sp-mail")]);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    let vm = app.vm(cx);
    assert_eq!(RETURN_SETTLE, Duration::from_millis(300));
    for way in [
        // The main action of this entry is copying its password.
        Way::Key("enter"),
        Way::Key("cmd-c"),
        Way::Key("cmd-shift-c"),
        Way::Key("alt-cmd-c"),
        Way::Click("fp-preview-password"),
        Way::Click("fp-preview-user"),
        Way::Click("fp-preview-code"),
        Way::Row(CommandId::ENTRY_COPY_USERNAME),
        Way::Row(CommandId::ENTRY_COPY_PASSWORD),
        Way::Row(CommandId::ENTRY_COPY_CODE),
    ] {
        // Each way starts from another search, so the row comes into view
        // anew.
        if !app.query(cx).is_empty() {
            empty_the_search(cx, panel);
        }
        type_into(cx, panel, "nordhafen vpn");
        assert!(vm.read_with(cx, |vm, _| vm.selected().is_some_and(|hit| hit.exact)));
        let before = app.copied().0;
        way.go(cx, panel);
        assert_eq!(app.copied().0, before, "{way:?} at once");
        advance(cx, 299);
        way.go(cx, panel);
        assert_eq!(app.copied().0, before, "{way:?} after 299 ms");
        assert_eq!(
            refused(cx),
            Some(tr!("quick.footer.nothing_copied.again")),
            "{way:?}"
        );
        advance(cx, 1);
        assert_eq!(app.copied().0, before, "{way:?} was kept and came later");
        way.go(cx, panel);
        assert_eq!(app.copied().0, before + 1, "{way:?} after 300 ms");
        assert_eq!(refused(cx), None, "{way:?}");
        assert!(panel_is_open(cx), "{way:?}");
    }
}

/// While a vault is being unlocked nothing touches a secret, however long
/// the row has been in view: no command that waits for the row is permitted,
/// Return runs none of them, and neither a key, nor a click, nor a row of
/// the action list copies or signs in. Once the unlock is over all of it works.
/// The app starts an unlock only with no vault open; the test opens one
/// under it.
#[gpui::test]
fn nothing_secret_happens_while_a_vault_is_being_unlocked(cx: &mut TestAppContext) {
    let entries = [sales(), sample()[0].clone(), card(), network()];
    let app = open_app(cx, &entries);
    app.state.update(cx, |state, cx| {
        let mut enrolled = BiometricRegistry::new();
        enrolled.upsert(
            PathBuf::from(VAULT),
            BiometricEnrollment {
                id: EnrollmentId::new_random(),
                keyfile: None,
                enrolled_at: chrono::Local::now(),
            },
        );
        state.install_biometric(Arc::new(InMemoryBiometricStore::available()), enrolled);
        assert!(state.lock_vault(cx));
        state.request_password(PathBuf::from(VAULT), cx);
        assert!(
            state.begin_biometric_unlock(None, cx).is_some(),
            "an attempt"
        );
        state.open_for_test(PathBuf::from(VAULT), document(&entries));
    });
    cx.run_until_parked();
    let panel = app.open_panel(cx);
    activate(cx, panel);
    let vm = app.vm(cx);
    let guarded: Vec<CommandId> = commands()
        .iter()
        .map(|spec| spec.id)
        .filter(|id| id.waits_for_the_row())
        .collect();
    let mut offered = Vec::new();
    for (search, main_action) in [
        ("sales", CommandId::ENTRY_OPEN_WEBSITE),
        ("everyday", CommandId::ENTRY_COPY_NUMBER),
        ("cabin", CommandId::ENTRY_COPY_PASSWORD),
        ("nhq", CommandId::ENTRY_SAP_LOGIN),
    ] {
        if !app.query(cx).is_empty() {
            keys_at_once(cx, panel, "escape");
        }
        type_into(cx, panel, search);
        advance(cx, 60_000);
        let now = cx.executor().now();
        // On a copy, so that no press here changes what the panel shows.
        let mut vm = vm.read_with(cx, |vm, _| vm.clone());
        assert_eq!(vm.main_action(), Some(main_action));
        for command in &guarded {
            let mut press = |under_way| vm.press(*command, PressedBy::Return, under_way, now);
            if matches!(press(false), Press::Run(_)) {
                offered.push(*command);
                assert_eq!(press(true), Press::NotSeenYet, "{command:?} on {search}");
            }
        }
        for way in [
            Way::Key("cmd-c"),
            Way::Key("cmd-shift-c"),
            Way::Key("alt-cmd-c"),
            Way::Key("enter"),
            Way::Click("fp-preview-password"),
            Way::Click("fp-preview-user"),
            Way::Row(CommandId::ENTRY_COPY_USERNAME),
            Way::Row(CommandId::ENTRY_COPY_PASSWORD),
            Way::Row(CommandId::ENTRY_SAP_LOGIN),
        ] {
            way.go(cx, panel);
            assert_eq!(app.copied(), (0, None), "{way:?} on {search}");
            assert!(launches().is_empty(), "{way:?} on {search}");
            assert_eq!(cx.opened_url(), None, "{way:?} on {search}");
        }
    }
    for command in guarded {
        assert!(offered.contains(&command), "{command:?} was never asked");
    }

    app.state
        .update(cx, |state, _| state.clear_biometric_attempt_public());
    keys(cx, panel, "cmd-shift-c");
    assert_eq!(app.copied(), (1, Some("sp-nhq".to_string())));
    keys(cx, panel, "enter");
    assert_eq!(launches().len(), 1);
}

/// A refused copy takes the flash of the copy before it along, and so does
/// the text of the search that Cmd+C copies: no row stays in that color.
#[gpui::test]
fn no_row_stays_in_the_color_of_a_copy(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    let panel = app.open_panel(cx);
    type_into(cx, panel, "nh");
    let vm = app.vm(cx);
    let flashes = |cx: &mut TestAppContext| vm.read_with(cx, |vm, _| vm.flashing_row());
    for next in ["down cmd-shift-c", "cmd-a cmd-c"] {
        keys(cx, panel, "cmd-1 cmd-shift-c");
        assert_eq!(flashes(cx), Some(0), "the test needs the flash");
        keys_at_once(cx, panel, next);
        assert_eq!(flashes(cx), None, "{next}");
    }
}

/// Changing the selected entry where it stands starts the time again for
/// everything Return does with it, opening a website among it, which needs
/// the row only on the screen: what the sync brought has to be seen first.
#[gpui::test]
fn a_changed_entry_starts_the_time_again_for_a_website_too(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    let panel = app.open_panel(cx);
    type_into(cx, panel, "webm");
    look(cx, panel);
    app.change(cx, "Webmail", |entry| {
        entry.set_unprotected(fields::URL, "https://other.example.com");
    });
    keys_at_once(cx, panel, "enter");
    assert_eq!(cx.opened_url(), None, "nobody has seen that address");
    assert_eq!(status(cx), Some(tr!("quick.footer.press_again")));
    advance(cx, 300);
    keys_at_once(cx, panel, "enter");
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://other.example.com/")
    );
}

/// The row that was selected when the panel closed is in view when it opens
/// again, also below the first rows, so that the first key works.
#[gpui::test]
fn the_remembered_row_comes_into_view(cx: &mut TestAppContext) {
    let titles: Vec<&'static str> = (1..=9)
        .map(|number| &*Box::leak(format!("Service {number}").into_boxed_str()))
        .collect();
    let entries: Vec<Fixture> = titles
        .iter()
        .map(|title| entry(title).user(title).password(title))
        .collect();
    let app = open_app(cx, &entries);
    cx.update(|cx| crate::ui::ds::init(ThemeChoice::Light, TextSize::Large, cx));
    let panel = app.open_panel(cx);
    type_into(cx, panel, "service");
    keys(cx, panel, "cmd-9");
    let ninth = app.selected_title(cx);
    cx.update(close);
    let panel = app.open_panel(cx);
    assert_eq!(app.selected_title(cx), ninth);
    look(cx, panel);
    let seen = app
        .vm(cx)
        .read_with(cx, |vm, _| vm.in_view().since(8).is_some());
    assert!(seen, "the row is out of view");
    keys_at_once(cx, panel, "cmd-shift-c");
    assert_eq!(app.copied(), (1, ninth), "the first key");
}

/// Where the results go on, the last row fades into the panel, and so does the
/// first one once rows have gone up. The arrows go through all of them, and
/// each row they come to counts as seen: none of it is under a fade.
#[gpui::test]
fn long_results_fade_and_the_chosen_row_does_not(cx: &mut TestAppContext) {
    let titles: Vec<&'static str> = (1..=MAX_HITS)
        .map(|number| &*Box::leak(format!("Service {number}").into_boxed_str()))
        .collect();
    let entries: Vec<Fixture> = titles.iter().map(|title| entry(title)).collect();
    let app = open_app(cx, &entries);
    let panel = app.open_panel(cx);
    let vm = app.vm(cx);
    let fades = |cx: &mut TestAppContext| {
        look(cx, panel);
        let quads = panel.update(cx, |_, window, _| window.painted_quads());
        let surfaces = quads.expect("the panel");
        let surfaces = surfaces.iter().map(|quad| format!("{:?}", quad.background));
        surfaces.filter(|one| one.contains("Gradient")).count()
    };
    let is_seen = |cx: &mut TestAppContext, row: usize| {
        vm.read_with(cx, |vm, _| vm.in_view().since(row).is_some())
    };
    type_into(cx, panel, "service");
    let at_the_top = fades(cx);
    for row in 1..MAX_HITS {
        keys(cx, panel, "down");
        look(cx, panel);
        assert!(is_seen(cx, row), "down to {row}");
    }
    let at_the_end = fades(cx);
    let mut between = 0;
    for row in (0..MAX_HITS - 1).rev() {
        keys(cx, panel, "up");
        look(cx, panel);
        assert!(is_seen(cx, row), "up to {row}");
        between = between.max(fades(cx));
    }
    // One result has nothing to fade.
    type_into(cx, panel, " 9");
    let none = fades(cx);
    let more = [at_the_top, between, at_the_end].map(|fades| fades - none);
    assert_eq!(more, [1, 2, 1], "below, at both edges, above");
}

/// Signing in is held back the same way, and a new selection starts the time
/// again.
#[gpui::test]
fn another_row_has_a_time_of_its_own(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    let panel = app.open_panel(cx);
    type_into(cx, panel, "nh");
    look(cx, panel);
    keys_at_once(cx, panel, "down");
    keys_at_once(cx, panel, "enter");
    assert!(launches().is_empty(), "Return right after moving there");
    run_command_at_once(cx, panel, CommandId::ENTRY_SAP_LOGIN);
    assert!(launches().is_empty(), "a row right after moving there");
    keys_at_once(cx, panel, "cmd-shift-c");
    assert_eq!(app.copied().0, 0, "a copy right after moving there");
    advance(cx, 299);
    keys_at_once(cx, panel, "enter");
    assert!(launches().is_empty(), "Return 299 ms after moving there");
    advance(cx, 1);
    keys_at_once(cx, panel, "enter");
    assert_eq!(launches().len(), 1, "Return after 300 ms");
}

/// A sync can put another entry in the place of the selected one, under the
/// finger that is about to press. What follows means the entry that was
/// there, so the new one has to be in view for 300 ms of its own.
#[gpui::test]
fn an_entry_that_takes_the_place_of_another_starts_the_time_again(cx: &mut TestAppContext) {
    let vpn = |title, password| entry(title).user("nweiss").password(password);
    let app = open_app(cx, &[vpn("Alpha VPN", "sp-alpha")]);
    let panel = app.open_panel(cx);
    type_into(cx, panel, "vpn");
    let mut titles = [("Beta VPN", "sp-beta"), ("Alpha VPN", "sp-alpha")]
        .into_iter()
        .cycle();
    for (copies, way) in [
        Way::Key("cmd-shift-c"),
        Way::Key("enter"),
        Way::Click("fp-preview-password"),
        Way::Row(CommandId::ENTRY_COPY_PASSWORD),
    ]
    .into_iter()
    .enumerate()
    {
        look(cx, panel);
        let (title, password) = titles.next().expect("a title");
        app.state.update(cx, |state, cx| {
            state.open_for_test(PathBuf::from(VAULT), document(&[vpn(title, password)]));
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(app.selected_title(cx).as_deref(), Some(title));
        way.go(cx, panel);
        assert_eq!(app.copied().0, copies, "{way:?} at once");
        advance(cx, 299);
        way.go(cx, panel);
        assert_eq!(app.copied().0, copies, "{way:?} after 299 ms");
        advance(cx, 1);
        way.go(cx, panel);
        assert_eq!(app.copied(), (copies + 1, Some(password.to_string())));
    }
}

/// The panel closes and opens again with its search: the row has to be in view
/// there for as long as in the first one.
#[gpui::test]
fn a_panel_opened_again_starts_the_time_again(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    let panel = app.open_panel(cx);
    type_into(cx, panel, "nhq");
    look(cx, panel);
    cx.update(close);
    advance(cx, 60_000);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    assert_eq!(app.query(cx), "nhq", "the search was kept");
    keys_at_once(cx, panel, "cmd-shift-c enter");
    assert_eq!(app.copied().0, 0);
    assert!(launches().is_empty());
    advance(cx, 300);
    keys_at_once(cx, panel, "cmd-shift-c");
    assert_eq!(app.copied(), (1, Some("sp-nhq".to_string())));
}

/// Moves the wheel over the list by `points`; upwards with a positive
/// number.
fn scroll(cx: &mut TestAppContext, panel: AnyWindowHandle, points: f32) {
    // The last row that was drawn, which may be cut off at the edge of the
    // list; two rows above it the pointer is over the list for certain.
    let last = bounds(cx, panel, "fp-row");
    let over = last.center() - point(px(0.), last.size.height * 2.);
    let mut window = VisualTestContext::from_window(panel, cx);
    window.simulate_event(ScrollEvent {
        position: over,
        delta: ScrollDelta::Pixels(point(px(0.), px(points))),
        modifiers: Modifiers::none(),
        touch_phase: TouchPhase::Moved,
        ..ScrollEvent::default()
    });
    cx.run_until_parked();
}

/// Cmd+1 to Cmd+9 select a row and scroll it into view, also when it was
/// selected already and had been scrolled away. A row that is not wholly in
/// view gives nothing away, however long it has been selected; the key that
/// was dropped brings it back. In large text, where nine rows do not fit.
#[gpui::test]
fn cmd_numbers_bring_the_row_into_view_and_a_row_out_of_view_gives_nothing(
    cx: &mut TestAppContext,
) {
    let titles: Vec<&'static str> = (1..=9)
        .map(|number| &*Box::leak(format!("Service {number}").into_boxed_str()))
        .collect();
    let entries: Vec<Fixture> = titles
        .iter()
        .map(|title| entry(title).user(title).password(title))
        .collect();
    let app = open_app(cx, &entries);
    cx.update(|cx| crate::ui::ds::init(ThemeChoice::Light, TextSize::Large, cx));
    let panel = app.open_panel(cx);
    type_into(cx, panel, "service");
    look(cx, panel);
    let vm = app.vm(cx);
    let seen = |cx: &mut TestAppContext, index: usize| -> Option<Instant> {
        vm.read_with(cx, |vm, _| vm.in_view().since(index))
    };
    let ninth = app.titles(cx)[8].clone();
    assert!(seen(cx, 0).is_some(), "the first row is in view");

    keys_at_once(cx, panel, "cmd-9");
    assert_eq!(app.selected_title(cx), Some(ninth.clone()));
    assert!(seen(cx, 8).is_some(), "Cmd+9 did not scroll to the row");
    keys_at_once(cx, panel, "cmd-shift-c");
    assert_eq!(app.copied().0, 0, "a copy right after Cmd+9");

    // Scrolled away, the row is still selected.
    scroll(cx, panel, 400.);
    assert_eq!(app.selected_title(cx), Some(ninth.clone()));
    assert_eq!(seen(cx, 8), None, "the test needs the row out of view");
    advance(cx, 5_000);
    keys_at_once(cx, panel, "cmd-shift-c");
    assert_eq!(app.copied().0, 0, "a copy from a row out of view");
    assert_eq!(refused(cx), Some(tr!("quick.footer.nothing_copied.again")));
    assert!(seen(cx, 8).is_some(), "the dropped key brings the row back");
    advance(cx, 299);
    keys_at_once(cx, panel, "cmd-shift-c");
    assert_eq!(app.copied().0, 0, "299 ms after it came back");
    advance(cx, 1);
    keys_at_once(cx, panel, "cmd-shift-c");
    assert_eq!(app.copied(), (1, Some(ninth.clone())));

    // The same number again scrolls back as well.
    scroll(cx, panel, 400.);
    assert_eq!(seen(cx, 8), None);
    keys_at_once(cx, panel, "cmd-9");
    assert!(seen(cx, 8).is_some(), "Cmd+9 on the row selected already");
}

/// A new search starts at the top, also when the first row was selected
/// before and the list had been scrolled away from it.
#[gpui::test]
fn a_new_search_brings_the_first_row_back_into_view(cx: &mut TestAppContext) {
    let titles: Vec<&'static str> = (1..=9)
        .map(|number| &*Box::leak(format!("Service {number}").into_boxed_str()))
        .collect();
    let entries: Vec<Fixture> = titles
        .iter()
        .map(|title| entry(title).user(title).password(title))
        .collect();
    let app = open_app(cx, &entries);
    cx.update(|cx| crate::ui::ds::init(ThemeChoice::Light, TextSize::Large, cx));
    let panel = app.open_panel(cx);
    type_into(cx, panel, "servic");
    look(cx, panel);
    let vm = app.vm(cx);
    let seen = |cx: &mut TestAppContext| -> Option<Instant> {
        vm.read_with(cx, |vm, _| vm.in_view().since(0))
    };
    assert!(seen(cx).is_some(), "the first row is in view");
    scroll(cx, panel, -400.);
    assert_eq!(seen(cx), None, "the test needs the row out of view");
    type_into(cx, panel, "e");
    look(cx, panel);
    assert!(seen(cx).is_some(), "the list stayed where it was");
    keys_at_once(cx, panel, "cmd-shift-c");
    assert_eq!(app.copied().0, 1);
}

// ------------------------------------------- a code that is about to end --

/// An entry with a code and one without, which the same search finds.
fn code_app(cx: &mut TestAppContext) -> Harness {
    open_app(
        cx,
        &[
            sales(),
            entry("Sales portal").user("nora").password("sp-portal"),
        ],
    )
}

/// Opens the panel with the entry that has a code in view, `remaining`
/// before its code ends.
fn code_ending(app: &Harness, cx: &mut TestAppContext, remaining: Duration) -> AnyWindowHandle {
    let panel = app.open_panel(cx);
    type_into(cx, panel, "sales");
    if app.selected_title(cx).as_deref() != Some("Salesforce") {
        keys(cx, panel, "down");
    }
    assert_eq!(app.selected_title(cx).as_deref(), Some("Salesforce"));
    look(cx, panel);
    cx.update(|cx| test_clock::start_with(remaining, cx));
    panel
}

fn waits(app: &Harness, cx: &mut TestAppContext) -> bool {
    app.vm(cx)
        .read_with(cx, |vm, _| vm.waiting_code().is_some())
}

/// In its last five seconds a code is not copied. The panel says when the
/// next one starts, copies that, and only that, when it does, and the copy
/// is cleared as any other. Five seconds before the end a code still goes at
/// once.
#[gpui::test]
fn a_code_about_to_end_waits_for_the_next_one(cx: &mut TestAppContext) {
    let app = code_app(cx);
    let panel = code_ending(&app, cx, Duration::from_millis(5_000));
    let old = code_now(&app, cx, "Salesforce");
    keys_at_once(cx, panel, "alt-cmd-c");
    assert_eq!(app.copied(), (1, Some(old.clone())), "five seconds left");
    assert!(!waits(&app, cx));

    advance(cx, 2_400);
    keys_at_once(cx, panel, "alt-cmd-c");
    assert_eq!(app.copied().0, 1, "2.6 s left: the old code was copied");
    assert!(waits(&app, cx));
    assert!(drawn(cx, panel, "fp-field-card-next-code"), "the countdown");
    assert_eq!(status(cx), Some(tr!("quick.footer.waiting_for_code")));
    assert!(panel_is_open(cx));

    advance(cx, 2_500);
    assert_eq!(app.copied().0, 1, "0.1 s before the next code");
    advance(cx, 200);
    let new = code_now(&app, cx, "Salesforce");
    assert_ne!(new, old, "the test needs two codes");
    assert_eq!(app.copied(), (2, Some(new)), "the next code");
    assert!(!waits(&app, cx));
    assert_eq!(status(cx), Some(tr!("quick.footer.copied.one_time_code")));
    assert!(
        !drawn(cx, panel, "fp-field-card-next-code"),
        "the dots are back"
    );
    advance(cx, 11_000);
    assert_eq!(app.copied().0, 2, "copied once");
    assert_eq!(app.copied().1, None, "and cleared");
}

/// The wait is over with Escape, which leaves the panel and the search as
/// they are, with another selection, a new search, another copy, whether of
/// a value, of text selected in the search or in another app, a lock, and
/// when the panel closes. No code is copied after that, so it never takes
/// the place of what was copied last.
#[gpui::test]
fn a_wait_for_the_next_code_ends_with_escape_or_another_selection(cx: &mut TestAppContext) {
    let app = code_app(cx);
    for end in [
        "escape",
        "up or down",
        "a new search",
        "another copy",
        "selected text",
        "a copy in another app",
        "Cmd+W",
        "a lock",
    ] {
        let panel = code_ending(&app, cx, Duration::from_millis(3_000));
        let before = app.copied().0;
        keys_at_once(cx, panel, "alt-cmd-c");
        assert!(waits(&app, cx), "{end}: the test needs a wait");
        advance(cx, 1_000);
        let mut copies = before;
        match end {
            "escape" => {
                keys_at_once(cx, panel, "escape");
                assert!(panel_is_open(cx), "Escape closed the panel");
                assert_eq!(app.query(cx), "sales", "Escape cleared the search");
                assert_eq!(status(cx), None);
                assert!(
                    !drawn(cx, panel, "fp-field-card-next-code"),
                    "the dots are back"
                );
            }
            "up or down" => {
                let at = app.vm(cx).read_with(cx, |vm, _| vm.selection().index());
                keys_at_once(cx, panel, if at == Some(0) { "down" } else { "up" });
                assert_eq!(app.selected_title(cx).as_deref(), Some("Sales portal"));
                assert_eq!(status(cx), None);
            }
            "a new search" => type_into(cx, panel, "f"),
            "another copy" => {
                keys_at_once(cx, panel, "cmd-c");
                copies += 1;
            }
            "selected text" => {
                keys_at_once(cx, panel, "cmd-a cmd-c");
                assert_eq!(pasted(cx).as_deref(), Some("sales"));
            }
            "a copy in another app" => {
                app.pasteboard.foreign_write("a note");
                advance(cx, 300);
                assert_eq!(status(cx), None, "the panel still says it waits");
            }
            "Cmd+W" => keys_at_once(cx, panel, "cmd-w"),
            _ => {
                app.state.update(cx, |state, cx| {
                    let _ = state.lock_vault(cx);
                });
                cx.run_until_parked();
            }
        }
        assert!(!waits(&app, cx), "{end} left the wait");
        assert_eq!(app.copied().0, copies, "{end}");
        advance(cx, 3_000);
        assert_eq!(app.copied().0, copies, "{end}: a code was copied later");
        cx.update(close);
        app.vm(cx).update(cx, |vm, _| vm.forget());
        cx.run_until_parked();
    }
}

/// The key that started the wait was allowed seconds ago. When the next code
/// starts the panel asks again: a row that is scrolled away by then gives
/// nothing, however long it was in view before. The bar says so, the row
/// comes back, and the code is not made up for later. A row that is back in
/// time gets its code.
#[gpui::test]
fn the_next_code_is_copied_only_with_its_row_in_view(cx: &mut TestAppContext) {
    let entries: Vec<Fixture> = (1..=9)
        .map(|number| &*Box::leak(format!("Service {number}").into_boxed_str()))
        .map(|title| entry(title).user(title).password(title).field("otp", OTP))
        .collect();
    let app = open_app(cx, &entries);
    cx.update(|cx| crate::ui::ds::init(ThemeChoice::Light, TextSize::Large, cx));
    let panel = app.open_panel(cx);
    type_into(cx, panel, "service");
    look(cx, panel);
    let first = app.selected_title(cx).expect("a selected row");
    let vm = app.vm(cx);
    let seen = |cx: &mut TestAppContext| vm.read_with(cx, |vm, _| vm.in_view().since(0).is_some());

    cx.update(|cx| test_clock::start_with(Duration::from_millis(3_000), cx));
    keys_at_once(cx, panel, "alt-cmd-c");
    scroll(cx, panel, -400.);
    advance(cx, 2_900);
    assert!(!seen(cx), "the test needs the row out of view");
    assert!(waits(&app, cx), "scrolling away alone ends nothing");
    advance(cx, 200);
    assert_eq!(app.copied(), (0, None), "a code from a row out of view");
    assert!(!waits(&app, cx), "the wait is over");
    assert_eq!(refused(cx), Some(tr!("quick.footer.nothing_copied.again")));
    assert!(seen(cx), "the row comes back");
    advance(cx, 5_000);
    assert_eq!(app.copied(), (0, None), "the code came later");

    cx.update(|cx| test_clock::start_with(Duration::from_millis(3_000), cx));
    keys_at_once(cx, panel, "alt-cmd-c");
    scroll(cx, panel, -400.);
    advance(cx, 1_000);
    assert!(!seen(cx), "the test needs the row out of view");
    scroll(cx, panel, 400.);
    advance(cx, 2_100);
    assert_eq!(app.copied(), (1, Some(code_now(&app, cx, &first))));
}

/// The vault changes under the open panel, as after a sync, and the results
/// are read again. As long as the same entry stands in the same place the
/// wait goes on, also when that happens right before the next code starts.
#[gpui::test]
fn reading_the_same_results_again_does_not_end_the_wait(cx: &mut TestAppContext) {
    let app = code_app(cx);
    let panel = code_ending(&app, cx, Duration::from_millis(3_000));
    keys_at_once(cx, panel, "alt-cmd-c");
    for pause in [1_000, 1_000, 950] {
        advance(cx, pause);
        app.state.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert!(waits(&app, cx), "the wait ended early");
    }
    advance(cx, 100);
    assert_eq!(app.copied(), (1, Some(code_now(&app, cx, "Salesforce"))));
}

/// The main window waits for a code, and a password is copied in quick
/// access meanwhile. The password stays: the code would otherwise land in the
/// password field someone is about to paste into.
#[gpui::test]
fn a_copy_in_quick_access_ends_a_wait_in_the_main_window(cx: &mut TestAppContext) {
    let app = code_app(cx);
    let shown =
        |cx: &mut TestAppContext| unsaved::view(cx).read_with(cx, |view, _| view.shown_title());
    for _ in 0..2 {
        if shown(cx).as_deref() != Some("Salesforce") {
            cx.simulate_keystrokes(app.main, "down");
        }
    }
    assert_eq!(shown(cx).as_deref(), Some("Salesforce"));
    cx.update(|cx| test_clock::start_with(Duration::from_millis(3_000), cx));
    cx.dispatch_action(app.main, actions::CopyCode);
    cx.run_until_parked();
    assert!(unsaved::waits_for_code(cx), "the test needs a wait");

    let panel = app.open_panel(cx);
    type_into(cx, panel, "sales portal");
    keys(cx, panel, "cmd-shift-c");
    assert_eq!(app.copied(), (1, Some("sp-portal".to_string())));
    advance(cx, 300);
    assert!(!unsaved::waits_for_code(cx), "it still counts down");
    advance(cx, 3_000);
    assert_eq!(app.copied(), (1, Some("sp-portal".to_string())));
}

/// A password copied before is cleared when its time is over. Nobody copied
/// anything then, so a wait for the next code goes on.
#[gpui::test]
fn clearing_an_earlier_copy_does_not_end_the_wait(cx: &mut TestAppContext) {
    let app = code_app(cx);
    let panel = code_ending(&app, cx, Duration::from_millis(12_000));
    keys_at_once(cx, panel, "cmd-shift-c");
    assert_eq!(app.copied(), (1, Some(SENTINEL.to_string())));
    advance(cx, 9_000);
    keys_at_once(cx, panel, "alt-cmd-c");
    assert!(waits(&app, cx), "3 s left");
    advance(cx, 1_300);
    assert_eq!(app.copied(), (1, None), "the password is cleared");
    assert!(waits(&app, cx), "the clear ended the wait");
    advance(cx, 1_800);
    assert_eq!(app.copied(), (2, Some(code_now(&app, cx, "Salesforce"))));
}

/// A row in view asks for the code from an empty search as well, and its card
/// counts down there too.
#[gpui::test]
fn the_countdown_shows_from_an_empty_search_too(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales().starred()]);
    let panel = app.open_panel(cx);
    look(cx, panel);
    assert!(!drawn(cx, panel, "fp-field-card-next-code"));
    cx.update(|cx| test_clock::start_with(Duration::from_secs(2), cx));
    keys_at_once(cx, panel, "alt-cmd-c");
    assert_eq!(app.copied().0, 0);
    assert!(drawn(cx, panel, "fp-field-card-next-code"));
    advance(cx, 2_100);
    assert_eq!(app.copied().0, 1);
}

/// A click on the card waits as its key does.
#[gpui::test]
fn a_click_on_the_code_waits_as_its_key_does(cx: &mut TestAppContext) {
    let app = code_app(cx);
    let panel = code_ending(&app, cx, Duration::from_millis(3_300));
    click(cx, panel, "fp-preview-code");
    assert_eq!(app.copied().0, 0, "the code that ends in 3 s was copied");
    assert!(waits(&app, cx));
    advance(cx, 3_100);
    assert_eq!(
        app.copied(),
        (1, Some(code_now(&app, cx, "Salesforce"))),
        "the next code"
    );
}

/// A copied code never outlives its time: with eight seconds left and ten in
/// the settings it goes after eight. A copy waits for nothing else then, and
/// a password still has its ten seconds.
#[gpui::test]
fn a_copied_code_is_cleared_when_the_code_ends(cx: &mut TestAppContext) {
    let app = code_app(cx);
    let panel = code_ending(&app, cx, Duration::from_millis(8_000));
    let code = code_now(&app, cx, "Salesforce");
    keys_at_once(cx, panel, "alt-cmd-c");
    assert_eq!(app.copied(), (1, Some(code.clone())));
    advance(cx, 7_900);
    assert_eq!(app.copied().1, Some(code), "cleared early");
    advance(cx, 100);
    assert_eq!(app.copied().1, None, "the code outlived its time");

    keys_at_once(cx, panel, "cmd-shift-c");
    advance(cx, 9_900);
    assert_eq!(app.copied(), (2, Some(SENTINEL.to_string())));
    advance(cx, 100);
    assert_eq!(app.copied().1, None);
}

/// The same with the setting on "Never", which keeps every other copy until
/// the vault locks. Saving the setting is why this runs in a home of its
/// own.
#[gpui::test]
fn never_clearing_does_not_keep_a_code_that_has_ended(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("copying::never_clearing_does_not_keep_a_code_that_has_ended") {
        return;
    }
    let app = code_app(cx);
    let panel = code_ending(&app, cx, Duration::from_millis(20_000));
    cx.update(|cx| {
        crate::app::with_shared_shell(cx, |shell, cx| {
            shell.update_settings(|settings| settings.clipboard_clear_secs = None, cx);
        })
    })
    .expect("the main window's shell");
    cx.run_until_parked();
    keys_at_once(cx, panel, "alt-cmd-c");
    assert_eq!(app.copied().0, 1);
    advance(cx, 19_900);
    assert!(app.copied().1.is_some(), "cleared early");
    advance(cx, 100);
    assert_eq!(app.copied().1, None, "the code outlived its time");

    keys_at_once(cx, panel, "cmd-shift-c");
    cx.update(close);
    advance(cx, 3_600_000);
    assert_eq!(app.copied(), (2, Some(SENTINEL.to_string())), "with Never");
}
