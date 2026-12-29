//! The question before a production system: when it is asked, how often, what
//! answers it and what takes it back.

use std::time::Duration;

use gpui::TestAppContext;

use super::apps::{bounds, click, click_at_once, drawn};
use super::*;

/// A second vault next to [`VAULT`].
const OTHER_VAULT: &str = "/nonexistent/ferrispass-panel-tests/kunde-nord.kdbx";

fn system(title: &'static str, sid_host: &'static str) -> Fixture {
    entry(title)
        .user("N.WEISS")
        .password("sp-prd")
        .field("SAP_HOST", sid_host)
        .field("SAP_INSTANCE", "00")
        .field("SAP_CLIENT", "100")
}

/// Two production systems, the first of them first in an empty search too.
pub(super) fn two_systems() -> Vec<Fixture> {
    vec![
        system("NHP 100", "nhp.example").starred(),
        system("NKP 100", "nkp.example").starred(),
    ]
}

/// Presses Return in a panel opened for `search` and says whether it asked.
/// When it did, Return again has to sign in.
fn sign_in(app: &Harness, cx: &mut TestAppContext, search: &str) -> bool {
    let before = launches().len();
    if let Some(vm) = cx.update(|cx| for_test(cx).1) {
        vm.update(cx, |vm, _| vm.forget());
    }
    let panel = app.open_panel(cx);
    type_into(cx, panel, search);
    keys(cx, panel, "enter");
    let asks = question(cx) == sign_in_question();
    if asks {
        assert_eq!(launches().len(), before, "{search}: asked and signed in");
        keys(cx, panel, "enter");
    }
    assert_eq!(launches().len(), before + 1, "{search}");
    assert!(!panel_is_open(cx), "{search}");
    asks
}

// ------------------------------------------------------------ how often --

/// The bar asks once for each system. A sign-in that was confirmed asks no
/// more, also after the panel closed and its search is forgotten, and
/// another system is asked about for itself. A lock ends that.
#[gpui::test]
fn a_sign_in_is_asked_about_once_until_the_vault_locks(cx: &mut TestAppContext) {
    let app = open_app(cx, &two_systems());
    assert!(sign_in(&app, cx, "nhp"), "the first time");
    cx.executor().advance_clock(Duration::from_secs(600));
    assert!(!sign_in(&app, cx, "nhp"), "it was confirmed");
    assert!(sign_in(&app, cx, "nkp"), "another system");
    assert!(!sign_in(&app, cx, "nkp"));

    let same = app.database(cx);
    app.state.update(cx, |state, cx| {
        assert!(state.lock_vault(cx));
    });
    cx.run_until_parked();
    app.put_database(cx, VAULT, same);
    assert!(sign_in(&app, cx, "nhp"), "after a lock");
}

/// Going to another vault and back asks nothing again as long as the first
/// one stays unlocked. When it locks while the other one is open, its
/// systems are asked about again.
#[gpui::test]
fn what_was_confirmed_goes_with_the_vault_it_is_in(cx: &mut TestAppContext) {
    let app = open_app(cx, &two_systems());
    assert!(sign_in(&app, cx, "nhp"));

    // The other vault opens, and the first one waits unlocked.
    app.state.update(cx, |state, cx| {
        state.request_password(PathBuf::from(OTHER_VAULT), cx);
    });
    app.put(cx, OTHER_VAULT, &[entry("Webmail").user("nora")]);
    let back = |cx: &mut TestAppContext| {
        app.state.update(cx, |state, cx| {
            state.switch_to_unlocked(Path::new(VAULT), cx)
        })
    };
    assert!(back(cx), "the test needs the first vault unlocked");
    cx.run_until_parked();
    assert!(!sign_in(&app, cx, "nhp"), "it never locked");

    // Only the other vault is left, so the first one has locked.
    let same = app.database(cx);
    app.put(cx, OTHER_VAULT, &[entry("Webmail").user("nora")]);
    app.put_database(cx, VAULT, same);
    assert!(sign_in(&app, cx, "nhp"), "it was locked in between");
}

// --------------------------------------------------------- what answers --

/// The question takes an answer 300 ms after it is on the screen, however
/// long the row itself has been there. Until then Return leaves it standing.
#[gpui::test]
fn the_answer_counts_300_ms_after_the_question_is_drawn(cx: &mut TestAppContext) {
    let app = open_app(cx, &two_systems());
    let panel = app.open_panel(cx);
    look(cx, panel);
    cx.executor().advance_clock(Duration::from_secs(60));
    keys_at_once(cx, panel, "enter enter enter");
    assert!(launches().is_empty(), "answered at once");
    cx.executor().advance_clock(Duration::from_millis(299));
    keys_at_once(cx, panel, "enter");
    assert!(launches().is_empty(), "299 ms");
    assert_eq!(question(cx), sign_in_question(), "it still asks");
    cx.executor().advance_clock(Duration::from_millis(1));
    keys_at_once(cx, panel, "enter");
    assert_eq!(launches().len(), 1, "300 ms");
}

/// A key held down asks and never answers, neither Return nor a copy key.
#[gpui::test]
fn a_held_key_does_not_answer_its_own_question(cx: &mut TestAppContext) {
    let app = open_app(cx, &two_systems());
    let panel = app.open_panel(cx);
    look(cx, panel);
    for (key, asks) in [
        ("enter", sign_in_question()),
        (
            "cmd-shift-c",
            Some(tr!("quick.question.copy", keys = "⇧⌘C")),
        ),
    ] {
        cx.simulate_keystrokes(panel, key);
        assert_eq!(question(cx), asks, "{key}");
        hold(cx, panel, key, 40);
        assert_eq!(question(cx), asks, "{key}: held");
        let_go(cx, panel, key);
    }
    assert!(launches().is_empty());
    assert_eq!(app.copied().0, 0);
    keys(cx, panel, "cmd-shift-c");
    assert_eq!(app.copied(), (1, Some("sp-prd".to_string())), "let go");
}

/// A key that was down before the panel opened, as the shortcut that opened
/// it can be, is no press at all.
#[gpui::test]
fn a_return_held_from_before_the_panel_asks_nothing(cx: &mut TestAppContext) {
    let app = open_app(cx, &two_systems());
    let panel = app.open_panel(cx);
    look(cx, panel);
    hold(cx, panel, "enter", 40);
    assert_eq!(question(cx), None);
    assert!(launches().is_empty());
}

/// A click on a card of the preview asks as its keys do, and the same click
/// again is the answer. Return after a click is another press.
#[gpui::test]
fn a_click_on_a_card_asks_and_a_second_one_answers(cx: &mut TestAppContext) {
    let app = open_app(cx, &two_systems());
    let panel = app.open_panel(cx);
    look(cx, panel);
    click(cx, panel, "fp-preview-password");
    assert_eq!(question(cx), Some(tr!("quick.question.click")));
    keys(cx, panel, "enter");
    assert_eq!(
        question(cx),
        sign_in_question(),
        "Return means something else"
    );
    click(cx, panel, "fp-preview-password");
    assert_eq!(app.copied().0, 0);
    assert_eq!(question(cx), Some(tr!("quick.question.click")));
    click_at_once(cx, panel, "fp-preview-password");
    assert_eq!(app.copied().0, 0, "a double click answers nothing");
    click(cx, panel, "fp-preview-password");
    assert_eq!(app.copied(), (1, Some("sp-prd".to_string())));
    assert_eq!(question(cx), None);
}

/// Return on a card asks about the card. Once the keyboard is back in the
/// search Return means the entry's main action, so the question goes, whether
/// the mouse went to an empty place or to the search itself.
#[gpui::test]
fn a_question_about_a_card_goes_when_the_keyboard_leaves_it(cx: &mut TestAppContext) {
    let app = open_app(cx, &two_systems());
    let panel = app.open_panel(cx);
    let main = Some(CommandId::ENTRY_SAP_LOGIN);
    for place in ["fp-preview-title", "fp-search-line-text"] {
        look(cx, panel);
        // The user name comes first, then the password.
        keys_at_once(cx, panel, "tab tab enter");
        let asks = Some(tr!("quick.question.copy", keys = "\u{23ce}"));
        assert_eq!(question(cx), asks, "{place}: Return on the card");
        click(cx, panel, place);
        assert_eq!(question(cx), None, "{place}: Return is no answer here");
        assert_eq!(main_action(cx), main);
        assert!(
            bar(cx).action.is_some(),
            "{place}: the bar says what it does"
        );
        keys(cx, panel, "enter");
        assert_eq!(question(cx), sign_in_question(), "{place}: and it does");
        keys(cx, panel, "escape");
    }
    assert_eq!(app.copied().0, 0);
}

/// The answer makes the sign-in with the entry as it is, and the bar names
/// the same system and user before.
#[gpui::test]
fn the_question_names_the_system_and_the_user(cx: &mut TestAppContext) {
    let app = open_app(cx, &two_systems());
    let panel = app.open_panel(cx);
    type_into(cx, panel, "nkp");
    heard();
    keys(cx, panel, "enter");
    let (question, about) = asked(cx).expect("a question");
    assert_eq!(
        about,
        tr!("quick.question.about", target = "NKP 100", user = "N.WEISS")
    );
    // VoiceOver reads both out at once, and again when Return asks again.
    let spoken = |text: &str| text.contains(question.as_ref()) && text.contains(about.as_ref());
    let (text, live) = heard().pop().expect("it is read out");
    assert!(spoken(&text), "{text}");
    assert_eq!(live, Live::Assertive);
    keys(cx, panel, "escape enter");
    assert!(heard().pop().is_some_and(|(text, _)| spoken(&text)));

    // It is on the screen, whole.
    let texts = drawn_texts();
    assert!(
        texts.iter().any(|drawn| drawn == about.as_ref()),
        "{texts:?}"
    );
}

// ---------------------------------------------------- what takes it back --

/// Everything that is not the same press on the same entry takes the question
/// back: another row, another key, the action list, Tab, a new search,
/// Escape, which does no more than that, a change of the entry, and closing
/// the panel. Return asks anew after each of them.
#[gpui::test]
fn whatever_else_happens_takes_the_question_back(cx: &mut TestAppContext) {
    let app = open_app(cx, &two_systems());
    for step in [
        "down",
        "up",
        "cmd-1",
        "cmd-2",
        "cmd-shift-c",
        "cmd-k",
        "tab",
        "escape",
        "typing",
        "a click on the row",
        "a sync",
        "closing",
    ] {
        app.put(cx, VAULT, &two_systems());
        if let Some(vm) = cx.update(|cx| for_test(cx).1) {
            vm.update(cx, |vm, _| vm.forget());
        }
        let mut panel = app.open_panel(cx);
        type_into(cx, panel, "n");
        look(cx, panel);
        keys(cx, panel, "enter");
        assert_eq!(
            question(cx),
            sign_in_question(),
            "{step}: the test needs it"
        );
        cx.executor().advance_clock(Duration::from_secs(1));
        match step {
            "typing" => type_into(cx, panel, "h"),
            "a click on the row" => click(cx, panel, "fp-row"),
            "a sync" => app.change(cx, "NHP 100", |entry| {
                entry.set_unprotected(fields::USERNAME, "K.BRAUN");
            }),
            "closing" => {
                cx.update(close);
                cx.run_until_parked();
                panel = app.open_panel(cx);
            }
            key => keys_at_once(cx, panel, key),
        }
        assert!(panel_is_open(cx), "{step}");
        assert_eq!(question(cx), None, "{step}");
        if step == "escape" {
            assert_eq!(app.query(cx), "n", "Escape did more");
        }
        if matches!(step, "cmd-k" | "tab") {
            // Back to the search, where Return means the entry.
            keys_at_once(cx, panel, "up");
        }
        keys(cx, panel, "enter");
        assert!(
            launches().is_empty(),
            "{step}: Return was taken as the answer"
        );
        cx.update(close);
        cx.run_until_parked();
    }
}

/// A sync that leaves the vault as it is does not take the question back;
/// neither does the panel being drawn again.
#[gpui::test]
fn drawing_again_leaves_the_question(cx: &mut TestAppContext) {
    let app = open_app(cx, &two_systems());
    let panel = app.open_panel(cx);
    look(cx, panel);
    keys(cx, panel, "enter");
    for _ in 0..3 {
        cx.executor().advance_clock(Duration::from_millis(100));
        app.state.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert_eq!(question(cx), sign_in_question());
    }
    keys_at_once(cx, panel, "enter");
    assert_eq!(launches().len(), 1, "300 ms after the first frame");
}

/// A row that a sync makes a production system while it is picked was not
/// picked as one: copying from it asks first.
#[gpui::test]
fn an_entry_that_becomes_production_is_asked_about(cx: &mut TestAppContext) {
    let app = open_app(cx, &[system("NHX 100", "nhx.example").starred()]);
    let panel = app.open_panel(cx);
    keys(cx, panel, "cmd-1 cmd-shift-c");
    assert_eq!(app.copied().0, 1, "an ordinary system");
    app.change(cx, "NHX 100", |entry| {
        entry.set_unprotected("SAP_ROLE", "PRD");
    });
    let vm = app.vm(cx);
    assert!(
        vm.read_with(cx, |vm, _| vm.selected().is_some_and(|hit| hit.production)),
        "the test needs the same entry as a production system"
    );
    keys(cx, panel, "cmd-shift-c");
    assert_eq!(app.copied().0, 1, "copied unasked");
    assert_eq!(question(cx), Some(tr!("quick.question.copy", keys = "⇧⌘C")));
}

// --------------------------------------------------------- how it looks --

/// With "Clear now" in the bar as well the system and the user still show
/// whole. An address for a user name gets shorter, the system never does.
#[gpui::test]
fn the_system_stays_readable_next_to_clear_now(
    cx: &mut TestAppContext,
    large: &mut TestAppContext,
) {
    const ADDRESS: &str = "petra.engel@nordhafen-logistik.example.com";
    for (cx, size) in [(cx, TextSize::Standard), (large, TextSize::Large)] {
        let mut entries = two_systems();
        entries[1] = system("NKP 100", "nkp.example").user(ADDRESS);
        let app = open_app(cx, &entries);
        cx.update(|cx| crate::ui::ds::init(crate::app::settings::ThemeChoice::Light, size, cx));
        for (search, system, whole) in [("nhp", "NHP 100 ", true), ("nkp", "NKP 100 ", false)] {
            let panel = app.open_panel(cx);
            type_into(cx, panel, search);
            keys(cx, panel, "cmd-c");
            drawn_texts();
            keys(cx, panel, "enter");
            assert!(bar(cx).clear, "the test needs the button");
            let (_, about) = asked(cx).expect("a question");
            let drawn = drawn_texts();
            // The last one drawn: the title of the row is one as well.
            let shown = drawn.iter().rfind(|text| text.starts_with(system));
            let shown = shown.unwrap_or_else(|| panic!("{about} in {drawn:?}"));
            assert_eq!(shown == about.as_ref(), whole, "{size:?}: {shown}");
            // Only the end goes, and more than the first letters of the person
            // stay.
            let start = shown.strip_suffix('…').unwrap_or(shown);
            assert!(about.starts_with(start), "{size:?}: {shown}");
            let least = system.len() + "as pet".len();
            assert!(start.len() >= least, "{size:?}: {shown}");
            // The question, the search, the panel.
            keys(cx, panel, "escape cmd-a backspace escape");
        }
    }
}

/// The question and what it is about stand in the bar next to its buttons, at
/// both text sizes: nothing lies over anything else.
#[gpui::test]
fn the_question_fits_the_bar(cx: &mut TestAppContext, large: &mut TestAppContext) {
    for (cx, size) in [(cx, TextSize::Standard), (large, TextSize::Large)] {
        let app = open_app(cx, &two_systems());
        cx.update(|cx| crate::ui::ds::init(crate::app::settings::ThemeChoice::Light, size, cx));
        let panel = app.open_panel(cx);
        look(cx, panel);
        for key in ["enter", "cmd-shift-c"] {
            keys(cx, panel, key);
            assert!(drawn(cx, panel, "fp-action-bar-about"), "{size:?}, {key}");
            let sentence = bounds(cx, panel, "fp-action-bar-sentence");
            let about = bounds(cx, panel, "fp-action-bar-about");
            let buttons = bounds(cx, panel, "fp-action-bar-buttons");
            assert!(sentence.right() <= about.left(), "{size:?}, {key}");
            assert!(about.right() <= buttons.left(), "{size:?}, {key}");
        }
    }
}
