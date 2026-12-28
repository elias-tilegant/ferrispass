//! The panel over the other apps: over a hidden FerrisPass, the preview of
//! the selected entry, a search without a match, what the bar says when
//! something failed, an SAP client written as a spreadsheet leaves it, and
//! the action list.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    IntoElement as _, OwnedMenuItem, ParentElement as _, Styled as _, TestAppContext,
    VisualTestContext,
};

use super::*;
use crate::app::services::lock;
use crate::app::services::settings::{change_in_memory, keep_in_memory};
use crate::app::settings::{TextSize, ThemeChoice};
use crate::platform::activation::fake as shown;
use crate::ui::ds::components::fitted_text::tests::drawn_texts;
use crate::ui::ds::components::{Button, CopyState};
use crate::ui::ds::icons::FpIcon;
use crate::ui::ds::typography::TextStyle;
use crate::ui::vm::hud::Said;
use crate::ui::vm::panel::{PanelError, Value};
use crate::ui::windows::panel::parts::{
    CodeTime, CopyHandler, PreviewParts, missing, page, preview,
};

thread_local! {
    static OTP_TICKS: Cell<usize> = const { Cell::new(0) };
}

/// Called each time the one-time code ring is drawn again.
pub(crate) fn note_otp_tick() {
    OTP_TICKS.set(OTP_TICKS.get() + 1);
}

/// How often the ring was drawn again since [`reset`].
pub(super) fn otp_ticks() -> usize {
    OTP_TICKS.get()
}

/// No ticks, as at the start of a test.
pub(crate) fn reset() {
    OTP_TICKS.set(0);
}

/// The password of the web login, which the tests look for everywhere it
/// must not be.
pub(super) const SENTINEL: &str = "sp-pw-7Qx";

/// A one-time code secret; the code itself changes every 30 seconds.
pub(super) const OTP: &str = "otpauth://totp/X?secret=JBSWY3DPEHPK3PXP";

/// A web login with a user name, a password and a one-time code.
pub(super) fn sales() -> Fixture {
    entry("Salesforce")
        .user("petra.engel@example.com")
        .password(SENTINEL)
        .url("https://login.salesforce.com")
        .field("otp", OTP)
}

pub(super) fn error_of(app: &Harness, cx: &mut TestAppContext) -> Option<PanelError> {
    app.vm(cx).read_with(cx, |vm, _| vm.error())
}

/// Whether the panel's last frame drew the element marked `selector`.
pub(super) fn drawn(
    cx: &mut TestAppContext,
    panel: AnyWindowHandle,
    selector: &'static str,
) -> bool {
    let mut window = VisualTestContext::from_window(panel, cx);
    window.run_until_parked();
    window.debug_bounds(selector).is_some()
}

/// Clicks the middle of the element marked `selector` in the panel, as
/// someone who has looked at the row for a moment.
pub(super) fn click(cx: &mut TestAppContext, panel: AnyWindowHandle, selector: &'static str) {
    look(cx, panel);
    click_at_once(cx, panel, selector);
}

/// The same without that moment.
pub(super) fn click_at_once(
    cx: &mut TestAppContext,
    panel: AnyWindowHandle,
    selector: &'static str,
) {
    let mut window = VisualTestContext::from_window(panel, cx);
    window.run_until_parked();
    let bounds = window
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is drawn"));
    window.simulate_click(bounds.center(), gpui::Modifiers::none());
    cx.run_until_parked();
}

/// `digits` as they could show anywhere: as they are, in groups of three as
/// the ring writes them, and in pairs.
fn spellings(digits: &str) -> Vec<String> {
    let grouped = |size: usize| {
        digits
            .chars()
            .collect::<Vec<_>>()
            .chunks(size)
            .map(|chunk| chunk.iter().collect::<String>())
            .collect::<Vec<_>>()
            .join(" ")
    };
    vec![digits.to_string(), grouped(3), grouped(2)]
}

// ------------------------------------------------------ the hidden app --

/// Closes the open panel `panel` one of the ways the panel closes without
/// asking for the main window.
fn close_panel(app: &Harness, cx: &mut TestAppContext, panel: AnyWindowHandle, close: &str) {
    match close {
        "shortcut" => cx.update(toggle),
        "click elsewhere" => {
            activate(cx, panel);
            activate(cx, app.main);
        }
        "lock" => app.state.update(cx, |state, cx| {
            let _ = state.lock_vault(cx);
        }),
        keystroke => {
            activate(cx, panel);
            keys(cx, panel, keystroke);
        }
    }
    cx.run_until_parked();
    assert!(!panel_is_open(cx), "{close}: the panel closed");
}

/// The panel is made off the screen and shown once through
/// `platform::activation`, which exempts it from hiding first. That is what
/// keeps a hidden app hidden, so no other way may show it. Closing it, in
/// every way, leaves the main window alone.
#[gpui::test]
fn every_panel_is_shown_once_and_closing_it_leaves_the_main_window_alone(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    assert!(!cx.update(|cx| window_options(cx)).show);
    for close in ["escape", "cmd-w", "shortcut", "click elsewhere", "lock"] {
        shown::reset();
        let panel = app.open_panel(cx);
        assert_eq!(shown::shown(), [panel], "{close}: shown on opening");
        close_panel(&app, cx, panel, close);
        assert_eq!(shown::shown(), [panel], "{close}: nothing shown again");
        assert_eq!(
            cx.update(|cx| cx.windows()),
            [app.main],
            "{close}: only the main window is left"
        );
    }
}

/// Cmd+O: the user asked for the main window, and the panel makes way.
#[gpui::test]
fn the_main_window_comes_forward_when_the_panel_closes_for_it(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    let panel = app.open_panel(cx);
    type_into(cx, panel, "webmail");
    let active = |cx: &mut TestAppContext| {
        app.main
            .update(cx, |_, window, _| window.is_window_active())
            .unwrap()
    };
    assert!(!active(cx));
    keys(cx, panel, "cmd-o");
    cx.run_until_parked();
    assert!(!panel_is_open(cx));
    assert_eq!(cx.update(|cx| cx.windows()), [app.main]);
    assert!(active(cx), "the main window itself, not only the app");
}

/// A panel macOS never made key gets no Escape and no loss of the keyboard,
/// so it closes by itself. One that became key stays.
#[gpui::test]
fn a_panel_that_never_gets_the_keyboard_closes(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    app.open_panel(cx);
    cx.executor().advance_clock(view::KEY_WAIT / 2);
    cx.run_until_parked();
    assert!(panel_is_open(cx));
    cx.executor().advance_clock(view::KEY_WAIT);
    cx.run_until_parked();
    assert!(!panel_is_open(cx));

    let panel = app.open_panel(cx);
    activate(cx, panel);
    cx.executor().advance_clock(view::KEY_WAIT * 2);
    cx.run_until_parked();
    assert!(panel_is_open(cx));
}

/// Word that an old panel lost the keyboard can come after the next panel
/// opened. It must not make the app forget the new one, which a lock then
/// could not close.
#[gpui::test]
fn a_late_close_of_an_old_panel_leaves_the_new_one_open(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    let old = app.open_panel(cx);
    old.update(cx, |_, window, cx| {
        forget_window(cx);
        open(cx);
        close_from(window, cx);
    })
    .unwrap();
    cx.run_until_parked();
    let new = cx.update(|cx| cx.global::<PanelWindow>().handle);
    assert!(new.is_some() && new != Some(old));
    assert_eq!(cx.update(|cx| cx.global::<PanelWindow>().handle), new);
    assert!(!cx.update(|cx| closed_itself_just_now(cx)));
    cx.update(close);
    assert!(!panel_is_open(cx));
}

/// Nothing in the app unhides itself, orders a window in or out, or makes
/// one transparent. `canHide` changes only in `platform::activation`, which
/// takes it from every `PopUp` window: the panel, and the display after typing.
/// That one is shown over a hidden FerrisPass too, by `platform::floating`,
/// whose own test looks at how.
/// The dialog of macOS for a file is no window of the app. It can lie behind one,
/// and `platform::open_panel` brings it back when somebody asks for it again.
/// Before the panel was exempt from hiding, it took all of these to keep
/// the main window off the screen. Only Cmd+W hides the app.
#[test]
fn no_code_orders_windows_or_unhides_the_app() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    probe::rust_files(&root.join("src"), &mut files);
    let mut found = Vec::new();
    let mut hides = Vec::new();
    let floats = |file: &Path| file.ends_with("src/platform/floating.rs");
    let may = |file: &Path, call: &str| match call {
        "orderFront" => floats(file),
        "OrderFront" => file.ends_with("src/platform/open_panel.rs"),
        _ => false,
    };
    for file in files.iter().filter(|file| !is_test_source(file)) {
        let code = probe::code_only(&std::fs::read_to_string(file).expect("read source"));
        for call in [
            "unhideWithoutActivation",
            ".unhide(",
            "orderOut",
            "orderFront",
            "OrderFront",
            "orderBack",
            "orderWindow",
            "isHidden",
            "setAlphaValue",
        ] {
            if code.contains(call) && !may(file, call) {
                found.push(format!("{}: {call}", file.display()));
            }
        }
        let changes_it = file.ends_with("src/platform/activation.rs") || floats(file);
        if code.contains("setCanHide(") && !changes_it {
            found.push(format!("{}: setCanHide", file.display()));
        }
        let panels = code.matches("WindowKind::PopUp").count();
        let expected = ["src/ui/windows/panel/mod.rs", "src/ui/windows/hud.rs"]
            .iter()
            .filter(|one| file.ends_with(one))
            .count();
        if panels != expected {
            found.push(format!("{}: {panels} PopUp windows", file.display()));
        }
        for call in ["cx.hide(", "activation::hide("] {
            if code.contains(call) {
                let file = file.strip_prefix(root).expect("in the repo");
                hides.push((call, file.to_path_buf()));
            }
        }
    }
    assert!(found.is_empty(), "{found:#?}");
    hides.sort();
    let expected = [
        ("activation::hide(", "src/app/actions.rs"),
        ("cx.hide(", "src/platform/activation.rs"),
    ];
    assert_eq!(hides, expected.map(|(call, file)| (call, file.into())));
    let activation = std::fs::read_to_string(root.join("src/platform/activation.rs")).unwrap();
    assert!(probe::code_only(&activation).contains("#![forbid(unsafe_code)]"));
}

// --------------------------------------------------------- the layout --

/// Where the panel's last frame drew the element marked `selector`.
pub(super) fn bounds(
    cx: &mut TestAppContext,
    panel: AnyWindowHandle,
    selector: &'static str,
) -> gpui::Bounds<gpui::Pixels> {
    let mut window = VisualTestContext::from_window(panel, cx);
    window.run_until_parked();
    window
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is drawn"))
}

/// Everything lines up on one grid: the glyph of the search line, the tiles
/// and what the bar says begin 16 points from the left, the cards, the bar's
/// last key and the action list end 16 points from the right. At both text
/// sizes, on whole points at the standard one.
#[gpui::test]
fn the_edges_line_up(cx: &mut TestAppContext, large: &mut TestAppContext) {
    for (cx, size) in [(cx, TextSize::Standard), (large, TextSize::Large)] {
        let app = open_app(cx, &[sales(), entry("Webmail").password("sp-mail")]);
        cx.update(|cx| crate::ui::ds::init(ThemeChoice::Light, size, cx));
        let panel = app.open_panel(cx);
        type_into(cx, panel, "sales");
        let scale = crate::ui::ds::text_size_points(size) / TEXT_SIZE_STANDARD;
        let margin = 16. * scale;
        let left = |cx: &mut TestAppContext, what| f32::from(bounds(cx, panel, what).left());
        for what in ["fp-tile", "fp-action-bar-lead"] {
            let at = left(cx, what);
            assert!((at - margin).abs() < 0.6, "{size:?}: {what} at {at}");
        }
        // The glyph's own box is a little wider than what it draws.
        let glyph = left(cx, "fp-search-line-glyph");
        assert!(
            (glyph - margin).abs() < 2.,
            "{size:?}: the glyph at {glyph}"
        );
        let edge = f32::from(panel_size(crate::ui::ds::text_size_points(size)).width) - margin;
        let ends = |cx: &mut TestAppContext, what| {
            let at = f32::from(bounds(cx, panel, what).right());
            assert!(
                (at - edge).abs() < 0.6,
                "{size:?}: {what} ends at {at}, not {edge}"
            );
        };
        ends(cx, "fp-preview-password");
        let card = left(cx, "fp-preview-password");
        keys(cx, panel, "cmd-k");
        ends(cx, "fp-action-list");
        let list = left(cx, "fp-action-list");
        assert!(
            (card - list).abs() < 0.6,
            "{size:?}: a card at {card}, the list at {list}"
        );
    }
}

/// Four cards fit under a title of two lines without scrolling, at both text
/// sizes and with a user name and an address too long for their line: no card
/// is cut off at the edge of the preview.
#[gpui::test]
fn every_card_fits_under_the_longest_title(cx: &mut TestAppContext, large: &mut TestAppContext) {
    const TITLE: &str =
        "Integration Suite Entwicklungsumgebung Nordhafen Logistik Gruppe Europa Nord und Süd";
    for (cx, size) in [(cx, TextSize::Standard), (large, TextSize::Large)] {
        let app = open_app(
            cx,
            &[entry(TITLE)
                .user("technischer.benutzer.integration@nordhafen-logistik.example.com")
                .password(SENTINEL)
                .url("https://integration-suite.nordhafen.example/very/long/path/to/the/login")
                .field("otp", OTP)],
        );
        cx.update(|cx| crate::ui::ds::init(ThemeChoice::Light, size, cx));
        let panel = app.open_panel(cx);
        type_into(cx, panel, "integration");
        let title = bounds(cx, panel, "fp-preview-title");
        let line = TextStyle::Title3.line_height() * crate::ui::ds::text_size_points(size)
            / TEXT_SIZE_STANDARD;
        let lines = f32::from(title.size.height) / line;
        assert!((lines - 2.).abs() < 0.1, "{size:?}: {lines} lines of title");
        let room = bounds(cx, panel, "fp-preview-cards");
        let heights: Vec<f32> = [
            "fp-preview-user",
            "fp-preview-password",
            "fp-preview-code",
            "fp-preview-address",
        ]
        .map(|card| {
            let card = bounds(cx, panel, card);
            // The same room on both sides, for the focus ring.
            assert!(card.left() - room.left() >= px(3.), "{size:?}");
            assert_eq!(card.left() - room.left(), room.right() - card.right());
            assert_eq!(card.left(), title.left(), "{size:?}: under the title");
            f32::from(card.size.height)
        })
        .to_vec();
        let last = bounds(cx, panel, "fp-preview-address");
        assert!(
            last.bottom() <= room.bottom(),
            "{size:?}: the address ends at {:?}, the room at {:?}",
            last.bottom(),
            room.bottom()
        );
        for height in &heights {
            assert!((height - heights[0]).abs() < 0.1, "{size:?}: {heights:?}");
        }
    }
}

/// The panel has one size, and what frames its content one place, whatever it
/// shows: an empty search, results, a long title, no match, a copy, a failed
/// copy, the open action list.
#[gpui::test]
fn nothing_moves_whatever_the_panel_shows(cx: &mut TestAppContext) {
    let mut entries = sample();
    entries.push(sales());
    entries.push(entry("Bare"));
    let app = open_app(cx, &entries);
    let panel = app.open_panel(cx);
    look(cx, panel);
    let frame = |cx: &mut TestAppContext| {
        let size = panel
            .update(cx, |_, window, _| window.viewport_size())
            .expect("the panel");
        let parts = [
            "fp-search-line",
            "fp-search-line-text",
            "fp-search-line-edge",
            "fp-action-bar",
            "fp-action-bar-buttons-end",
        ];
        let places = parts.map(|part| match part {
            "fp-action-bar-buttons-end" => {
                let end = bounds(cx, panel, "fp-action-bar-buttons").right();
                gpui::Bounds::new(gpui::point(end, px(0.)), gpui::size(px(0.), px(0.)))
            }
            part => bounds(cx, panel, part),
        });
        (size, places)
    };
    let before = frame(cx);
    assert_eq!(before.0, panel_size(TEXT_SIZE_STANDARD));
    let list = bounds(cx, panel, "fp-search-group-list");
    for step in [
        "n",
        "h",
        "q",
        "escape",
        "cmd-shift-c",
        "cmd-k",
        "down",
        "escape",
        "z",
        "z",
        "cmd-shift-c",
        "escape",
        "b",
        "a",
        "r",
        "e",
        "cmd-shift-c",
    ] {
        keys(cx, panel, step);
        assert_eq!(frame(cx), before, "after {step}");
        // Without a row the page takes the whole width.
        if drawn(cx, panel, "fp-row") {
            assert_eq!(
                bounds(cx, panel, "fp-search-group-list"),
                list,
                "after {step}"
            );
        }
    }
}

/// Without a match, and in a vault without entries, a page takes the place
/// of the results: it says what is the matter and what helps, and nothing is
/// left over of the list and the preview.
#[gpui::test]
fn no_match_and_an_empty_vault_say_what_helps(cx: &mut TestAppContext, empty: &mut TestAppContext) {
    let app = open_app(cx, &[sales()]);
    let panel = app.open_panel(cx);
    type_into(cx, panel, "zzz");
    assert!(drawn(cx, panel, "fp-panel-page"));
    assert!(!drawn(cx, panel, "fp-preview"), "a preview of nothing");
    assert!(!drawn(cx, panel, "fp-row"));
    let line = bounds(cx, panel, "fp-search-line");
    let page = bounds(cx, panel, "fp-panel-page");
    let bar = bounds(cx, panel, "fp-action-bar");
    assert_eq!(page.top(), line.bottom());
    assert_eq!(page.bottom(), bar.top());
    assert_eq!(page.size.width, line.size.width, "over the whole width");

    let cx = empty;
    let app = open_app(cx, &[]);
    let panel = app.open_panel(cx);
    let vm = app.vm(cx);
    assert!(vm.read_with(cx, |vm, _| vm.nothing_saved() && !vm.no_match()));
    assert!(drawn(cx, panel, "fp-panel-page"));
    let said = vm.read_with(cx, |vm, _| {
        missing(vm, &"team-beratung".into(), false).map(|m| m.title)
    });
    assert_eq!(said, Some(tr!("quick.empty.text", vault = "team-beratung")));
}

// --------------------------------------------------------- the preview --

/// The preview names the user and shows the password and the code as dots:
/// neither reaches a part of it, in any spelling. `preview` gets neither. It
/// is handed the model, which only says that there is one, and the time the
/// code has left; the source holds that `code_time` turns the code into
/// that time right after it read it, and that the panel's files read
/// a password only to copy it or to sign in.
#[gpui::test]
fn the_preview_shows_the_user_and_hides_the_secret_and_the_code(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales()]);
    let panel = app.open_panel(cx);
    type_into(cx, panel, "sales");
    let model = app
        .vm(cx)
        .read_with(cx, |vm, _| vm.preview())
        .expect("a preview");
    assert_eq!(model.user.as_deref(), Some("petra.engel@example.com"));
    assert!(model.has_password && model.has_code);
    for waits in [false, true] {
        let state = app.state.clone();
        let mut model = model.clone();
        model.waits_for_code = waits;
        let (texts, names, code) = probe::in_frame(cx, move |window, cx| {
            let now = crate::app::services::one_time_code::now(cx);
            let mut otp = state
                .read(cx)
                .totp_for_entry(&model.entry_id, now)
                .expect("a code");
            if waits {
                otp.remaining = Duration::from_millis(2_400);
            }
            let code: String = otp.code.chars().filter(|c| c.is_ascii_digit()).collect();
            let on_copy: CopyHandler = Rc::new(|_, _, _, _| {});
            let PreviewParts {
                title,
                about,
                vault,
                cards,
                nothing,
            } = preview(
                &model,
                Some(CodeTime::of(&otp)),
                |_| CopyState::Idle,
                &on_copy,
            );
            let mut texts = [title, about, vault].map(|text| text.to_string()).to_vec();
            texts.push(format!("{:?}", probe::part("nothing", nothing).node));
            let mut names = Vec::new();
            for (value, card) in cards {
                let node = card.node(window, cx);
                names.push((value, node.label().map(str::to_string)));
                // The whole node with every property it carries.
                texts.push(format!("{value:?}: {node:?}"));
            }
            (texts, names, code)
        });
        let expected = [
            (Value::User, tr!("action.copy_username.label")),
            (Value::Password, tr!("action.copy_password.label")),
            (Value::Code, tr!("action.copy_code.label")),
            (Value::Address, tr!("action.copy_url.label")),
        ]
        .map(|(value, name)| (value, Some(name.to_string())));
        assert_eq!(names, expected, "the cards in their order");
        assert!(
            texts
                .iter()
                .any(|text| text.contains("petra.engel@example.com"))
        );
        let mut forbidden = spellings(&code);
        forbidden.push(SENTINEL.to_string());
        for text in &texts {
            for sentinel in &forbidden {
                assert!(!text.contains(sentinel.as_str()), "{sentinel} in {text}");
            }
        }
    }

    let view = squeezed(&source_of("src/ui/windows/panel/view.rs"));
    let time = function(&view, "fncode_time(");
    assert!(
        time.contains(
            "letotp=self.state.read(cx).totp_for_entry(entry_id,now)?;Some(CodeTime::of(&otp))"
        ),
        "the code goes further than the statement after it: {time}"
    );
    assert_eq!(
        time.matches("otp").count(),
        "otp totp otp".split(' ').count()
    );
    let render = function(&view, "fnrender_open(");
    assert!(!render.contains("totp_for_entry"), "{render}");
    // The scan covers both windows. The main one reads a password where it
    // copies it, draws it or signs in with it, and a code only for a copy.
    let readers: [(&str, &[&str]); 2] = [
        ("password_for_entry", &["copy.rs", "entry.rs", "sign_in.rs"]),
        ("totp_for_entry", &["copy.rs"]),
    ];
    for (file, code) in panel_sources() {
        for (reader, main_window) in readers {
            let mut main_window = main_window.iter().map(|file| format!("main/{file}"));
            let allowed =
                file.ends_with("panel/view.rs") || main_window.any(|reads| file.ends_with(&reads));
            assert!(allowed || !code.contains(reader), "{file} calls {reader}");
        }
    }
    assert!(!render.contains("password_for_entry"), "{render}");
}

/// A value the entry does not have has no card and leaves no gap, and an
/// entry with none of the four says so.
#[gpui::test]
fn a_value_the_entry_lacks_leaves_no_gap(cx: &mut TestAppContext) {
    let app = open_app(
        cx,
        &[
            entry("Portal").user("nora").url("https://portal.example"),
            entry("Notiz").notes("only a note"),
        ],
    );
    let panel = app.open_panel(cx);
    type_into(cx, panel, "portal");
    let user = bounds(cx, panel, "fp-preview-user");
    let address = bounds(cx, panel, "fp-preview-address");
    assert_eq!(address.top() - user.bottom(), px(8.), "one gap");
    for card in ["fp-preview-password", "fp-preview-code"] {
        assert!(!drawn(cx, panel, card), "{card}");
    }
    assert!(!drawn(cx, panel, "fp-preview-nothing"));
    keys(cx, panel, "escape");
    type_into(cx, panel, "notiz");
    assert!(drawn(cx, panel, "fp-preview-nothing"));
    assert!(!drawn(cx, panel, "fp-preview-user"));

    // VoiceOver finds the sentence that stands there.
    let model = app.vm(cx).read_with(cx, |vm, _| vm.preview());
    let said = probe::in_frame(cx, move |_, _| {
        let model = model.clone().expect("a preview");
        let on_copy: CopyHandler = Rc::new(|_, _, _, _| {});
        let parts = preview(&model, None, |_| CopyState::Idle, &on_copy);
        let nothing = probe::part("nothing", parts.nothing);
        let mut texts = nothing.texts().into_iter();
        texts.find_map(|(_, text)| text.map(|text| text.to_string()))
    });
    assert_eq!(said.as_deref(), Some(tr!("quick.preview.note").as_ref()));
}

/// The page keeps its title and its buttons in reach where it is higher or
/// wider than its room: it starts at the top and scrolls, and its buttons go
/// under each other.
#[gpui::test]
fn a_page_without_room_scrolls_and_loses_nothing(cx: &mut TestAppContext) {
    for (width, height) in [(684., 380.), (684., 90.), (400., 380.)] {
        let cx = probe::window(cx, move |_, cx| {
            let buttons =
                ["one", "two"].map(|id| Button::secondary(id, "Switch in the main window").edged());
            let page = page(None, "No match", "A hint", buttons.into(), cx.ds().colors);
            gpui::div()
                .w(px(width))
                .h(px(height))
                .child(page)
                .into_any_element()
        });
        let what = format!("{width} x {height}");
        let page = cx.debug_bounds("fp-panel-page").expect("the page");
        let title = cx.debug_bounds("fp-panel-page-title").expect("the title");
        assert!(title.top() >= page.top(), "{what}: the title is cut");
        let low = height < 100.;
        if low {
            cx.simulate_event(gpui::ScrollEvent {
                position: page.center(),
                delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-2000.))),
                ..Default::default()
            });
            cx.run_until_parked();
        }
        let buttons = cx
            .debug_bounds("fp-panel-page-buttons")
            .expect("the buttons");
        assert_eq!(buttons.intersect(&page), buttons, "{what}: out of reach");
    }
}

/// The preview shows the entry the panel selected, never the main window's
/// selection: a click on its password copies the panel's entry.
#[gpui::test]
fn the_preview_reads_the_entry_of_the_hit_not_the_main_selection(cx: &mut TestAppContext) {
    let app = open_app(
        cx,
        &[
            entry("Alpha").user("main-user").password("sp-main-A"),
            entry("Bravo").user("panel-user").password("sp-panel-B"),
        ],
    );
    let bravo = app.id(cx, "Bravo");
    app.show_in_main(cx, "Alpha");
    let panel = app.open_panel(cx);
    type_into(cx, panel, "bravo");
    let shown = app.vm(cx).read_with(cx, |vm, _| vm.preview());
    assert_eq!(shown.map(|preview| preview.entry_id), Some(bravo));
    click(cx, panel, "fp-preview-password");
    assert_eq!(app.copied(), (1, Some("sp-panel-B".to_string())));
    assert_eq!(app.main_shows(cx).as_deref(), Some("Alpha"), "it stays");
}

/// Each card of the preview copies through the clipboard service with its
/// clear timer, and the panel stays open; the bar says what was copied, and
/// the card shows the copy: a flash after a click, then the tick, then
/// nothing.
#[gpui::test]
fn preview_copies_go_through_the_service_and_keep_the_panel_open(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales()]);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, "sales");
    let note = status;

    click(cx, panel, "fp-preview-password");
    assert_eq!(app.copied(), (1, Some(SENTINEL.to_string())));
    assert!(panel_is_open(cx), "a copy keeps the panel open");
    assert_eq!(note(cx), Some(tr!("quick.footer.copied.password")));
    assert!(
        cx.update(|cx| ClipboardService::handle(cx).read(cx).deadline())
            .is_some(),
        "the copy has a clear timer"
    );
    let state = |cx: &mut TestAppContext| {
        let view = cx.update(|cx| view_for_test(cx)).expect("the view");
        view.read_with(cx, |view, _| view.copied_for_test())
    };
    assert_eq!(state(cx), Some(CopyState::Flash), "a click flashes first");
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    assert_eq!(state(cx), Some(CopyState::Check));
    cx.executor()
        .advance_clock(crate::ui::ds::motion::HOLD_COPY_CHECK);
    cx.run_until_parked();
    assert_eq!(state(cx), None);

    click(cx, panel, "fp-preview-user");
    assert_eq!(
        app.copied(),
        (2, Some("petra.engel@example.com".to_string()))
    );
    assert_eq!(note(cx), Some(tr!("quick.footer.copied.user")));

    click(cx, panel, "fp-preview-code");
    let (writes, code) = app.copied();
    assert_eq!(writes, 3);
    let code = code.expect("a code");
    assert!(
        code.len() == 6 && code.chars().all(|c| c.is_ascii_digit()),
        "the code, without the space: {code:?}"
    );
    assert_eq!(note(cx), Some(tr!("quick.footer.copied.one_time_code")));
    click(cx, panel, "fp-preview-address");
    assert_eq!(
        app.copied(),
        (4, Some("https://login.salesforce.com".to_string()))
    );
    assert_eq!(note(cx), Some(tr!("quick.footer.copied.address")));
    assert!(panel_is_open(cx));
}

/// A copy changes the color of the entry's row and of the card for 120 ms
/// at most and nothing else, whether a key or a click made it and with
/// Reduce Motion too: it is the one sign of the copy next to the entry.
#[gpui::test]
fn a_copy_flashes_after_a_key_and_with_reduce_motion_too(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales(), entry("Presales portal").user("nora")]);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, "sales");
    let vm = app.vm(cx);
    let state = |cx: &mut TestAppContext| {
        let view = cx.update(|cx| view_for_test(cx)).expect("the view");
        let copied = view.read_with(cx, |view, _| view.copied_for_test());
        (copied, vm.read_with(cx, |vm, _| vm.flashing_row()))
    };
    for reduce_motion in [false, true] {
        cx.update(|cx| cx.set_reduce_motion(reduce_motion));
        for by_key in [true, false] {
            let what = format!("reduce motion {reduce_motion}, by key {by_key}");
            let copies = app.copied().0;
            if by_key {
                keys(cx, panel, "cmd-c");
            } else {
                click(cx, panel, "fp-preview-password");
            }
            assert_eq!(app.copied().0, copies + 1, "{what}");
            assert_eq!(state(cx), (Some(CopyState::Flash), Some(0)), "{what}");
            cx.executor().advance_clock(Duration::from_millis(120));
            cx.run_until_parked();
            assert_eq!(
                state(cx),
                (Some(CopyState::Check), None),
                "{what}: longer than 120 ms"
            );
            cx.executor()
                .advance_clock(crate::ui::ds::motion::HOLD_COPY_CHECK);
            cx.run_until_parked();
            assert_eq!(state(cx), (None, None), "{what}");
        }
    }
}

/// The copper thread stands under the search field from a copy until it is
/// cleared, a click on it clears the copy, and it moves neither the field
/// nor the list. A copy from before the panel opened shows too.
#[gpui::test]
fn the_thread_shows_the_copy_under_the_search_field(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales(), entry("Webmail").password("sp-mail")]);
    let bounds = |cx: &mut TestAppContext, panel, selector| {
        let mut window = VisualTestContext::from_window(panel, cx);
        window.run_until_parked();
        window.debug_bounds(selector)
    };
    let mut panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, "sales");
    assert!(!drawn(cx, panel, "fp-copy-thread-line"), "nothing copied");
    let row = bounds(cx, panel, "fp-row").expect("the first row");

    keys(cx, panel, "cmd-c");
    let thread = bounds(cx, panel, "fp-copy-thread").expect("the thread");
    let line = bounds(cx, panel, "fp-copy-thread-line").expect("the line");
    assert_eq!(
        line.size.width, thread.size.width,
        "all of the time is left"
    );
    assert!(thread.bottom() < row.top(), "over the list");
    assert_eq!(bounds(cx, panel, "fp-row"), Some(row), "the list moved");

    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    let later = bounds(cx, panel, "fp-copy-thread-line").expect("the line");
    assert!(later.size.width < line.size.width, "it gets shorter");

    // The panel goes and comes back; the copy is still there.
    keys(cx, panel, "escape");
    assert!(!panel_is_open(cx));
    panel = app.open_panel(cx);
    activate(cx, panel);
    assert!(drawn(cx, panel, "fp-copy-thread-line"), "the copy is older");

    click(cx, panel, "fp-copy-thread-strip");
    assert_eq!(app.copied().1, None, "a click clears the copy");
    assert!(panel_is_open(cx));
    cx.executor()
        .advance_clock(crate::ui::ds::motion::HOLD_THREAD_END);
    cx.run_until_parked();
    assert!(!drawn(cx, panel, "fp-copy-thread-line"), "the copy is gone");
}

/// "Clear now", the thread, the seconds in words and the clipboard itself
/// always say the same: all of them are there from a copy, by key or from
/// the main window, until it is cleared, by itself, with a click on "Clear
/// now", or because another app put something else there, and none after. A
/// click on "Clear now" leaves the panel open with the keyboard in the
/// search.
#[gpui::test]
fn clear_now_and_the_thread_go_together(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales()]);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, "sales");
    let shows = |cx: &mut TestAppContext, expected: bool, what: &str| {
        // Before macOS or a timer has told the panel anything.
        for _ in 0..2 {
            let held = app.copied().1.is_some_and(|text| text != "theirs");
            let words = status(cx).unwrap_or_default();
            let all = (
                held,
                bar(cx).clear,
                drawn(cx, panel, "fp-copy-thread-strip"),
                drawn(cx, panel, "fp-action-bar-clears"),
                words.contains("copied"),
            );
            let expected = (expected, expected, expected, expected, expected);
            assert_eq!(all, expected, "{what}: {words}");
            cx.run_until_parked();
        }
    };
    let clear_now = |cx: &mut TestAppContext| {
        let buttons = bounds(cx, panel, "fp-action-bar-buttons");
        let at = gpui::point(buttons.left() + px(20.), buttons.center().y);
        let mut window = VisualTestContext::from_window(panel, cx);
        window.simulate_click(at, gpui::Modifiers::none());
        window.run_until_parked();
    };
    shows(cx, false, "nothing copied");
    for (copy, value) in [
        ("cmd-shift-c", SENTINEL),
        ("cmd-c", "petra.engel@example.com"),
    ] {
        for end in ["Clear now", "the time", "another app"] {
            let what = format!("{copy}, then {end}");
            keys(cx, panel, copy);
            assert_eq!(app.copied().1.as_deref(), Some(value), "{what}");
            shows(cx, true, &what);
            cx.executor().advance_clock(Duration::from_secs(5));
            shows(cx, true, &what);
            match end {
                "Clear now" => clear_now(cx),
                "the time" => cx.executor().advance_clock(Duration::from_secs(5)),
                _ => {
                    app.pasteboard.foreign_write("theirs");
                    // The panel sees it the next time it draws the thread.
                    cx.executor().advance_clock(Duration::from_millis(200));
                }
            }
            cx.run_until_parked();
            shows(cx, false, &what);
            if end == "another app" {
                assert_eq!(app.copied().1.as_deref(), Some("theirs"), "{what}");
                assert_eq!(status(cx), None, "{what}");
            } else {
                assert_eq!(status(cx), Some(tr!("quick.footer.cleared")), "{what}");
            }
            assert!(panel_is_open(cx), "{what}");
        }
    }
    type_into(cx, panel, "f");
    assert_eq!(app.query(cx), "salesf", "the search kept the keyboard");
}

/// A click on a row of the results picks it, as an arrow key does, and runs
/// nothing.
#[gpui::test]
fn a_click_on_a_result_picks_it(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales(), entry("Webmail").password("sp-mail")]);
    let panel = app.open_panel(cx);
    look(cx, panel);
    let first = app.selected_title(cx);
    // The last row drawn is the second one.
    click(cx, panel, "fp-row");
    assert_ne!(app.selected_title(cx), first);
    assert!(app.vm(cx).read_with(cx, |vm, _| vm.is_explicit()));
    assert_eq!(app.copied().0, 0);
    assert_eq!(cx.opened_url(), None);
    assert!(panel_is_open(cx));
    type_into(cx, panel, "w");
    assert_eq!(app.query(cx), "w", "the search kept the keyboard");
}

/// All nine rows are equally high, however many there are, and the last one
/// comes into view with its number.
#[gpui::test]
fn every_row_is_48_points_high(cx: &mut TestAppContext) {
    let titles = ["A1", "A2", "A3", "A4", "A5", "A6", "A7", "A8", "A9", "A10"];
    let entries: Vec<Fixture> = titles
        .into_iter()
        .map(|title| entry(title).user("nora").password("x"))
        .collect();
    let app = open_app(cx, &[]);
    for count in [1, 2, 5, 9, 10] {
        app.state.update(cx, |state, cx| {
            state.open_for_test(PathBuf::from(VAULT), document(&entries[..count]));
            cx.notify();
        });
        cx.run_until_parked();
        let panel = app.open_panel(cx);
        if !app.query(cx).is_empty() {
            keys(cx, panel, "escape");
        }
        type_into(cx, panel, "a");
        let shown = count.min(9);
        assert_eq!(app.vm(cx).read_with(cx, |vm, _| vm.results().len()), shown);
        let row = bounds(cx, panel, "fp-row");
        assert_eq!(row.size.height, px(48.), "{count} rows");
        keys(cx, panel, &format!("cmd-{shown}"));
        let list = bounds(cx, panel, "fp-search-group-list");
        let last = bounds(cx, panel, "fp-row");
        assert_eq!(last.size.height, px(48.), "{count} rows");
        assert!(last.bottom() <= list.bottom(), "{count}: the last is cut");
        cx.update(close);
        cx.run_until_parked();
    }
}

/// The ring is drawn again ten times a second while it shows, and the
/// clock stops when the preview has no code, one with a secret nobody can
/// read, or shows no entry.
#[gpui::test]
fn the_ring_ticks_only_while_a_code_is_shown(cx: &mut TestAppContext) {
    let app = open_app(
        cx,
        &[
            sales(),
            entry("Webmail").password("sp-mail"),
            entry("Broken").field("otp", "otpauth://totp/X?secret=!!!"),
        ],
    );
    let ticks_in_a_second = |cx: &mut TestAppContext| {
        OTP_TICKS.set(0);
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        OTP_TICKS.get()
    };
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, "sales");
    let ticks = ticks_in_a_second(cx);
    assert!((9..=11).contains(&ticks), "{ticks} ticks in a second");
    keys(cx, panel, "escape");
    type_into(cx, panel, "webmail");
    assert_eq!(ticks_in_a_second(cx), 0, "an entry without a code");
    type_into(cx, panel, "zzz");
    assert_eq!(ticks_in_a_second(cx), 0, "no preview");
    keys(cx, panel, "escape");
    type_into(cx, panel, "broken");
    assert_eq!(app.selected_title(cx).as_deref(), Some("Broken"));
    assert!(!drawn(cx, panel, "fp-preview-code"));
    assert_eq!(ticks_in_a_second(cx), 0, "a code nobody can read");
}

/// Under the title stands what the entry is, when something says so: only one
/// with a website is a login, and one with the address of a remote desktop is
/// a server. A door code and a password without a website are not called
/// anything. The cards of all of them begin at the same height.
#[gpui::test]
fn the_preview_calls_only_a_website_a_login(cx: &mut TestAppContext) {
    let app = open_app(
        cx,
        &[
            entry("Webmail").user("nora").url("mail.example.com/login"),
            entry("Door").user("4711").notes("side entrance"),
            entry("Files").user("nora").url("ftp://files.example"),
            entry("Home").user("engel").password("x"),
            entry("Terminal")
                .user("nweiss")
                .url("rdp://ts1.nordhafen.example"),
        ],
    );
    let panel = app.open_panel(cx);
    let mut tops = Vec::new();
    for (search, about) in [
        ("webmail", tr!("glossary.type.web_login")),
        ("door", SharedString::default()),
        ("files", SharedString::default()),
        ("home", SharedString::default()),
        ("terminal", tr!("glossary.type.server")),
    ] {
        type_into(cx, panel, search);
        let shown = app
            .vm(cx)
            .read_with(cx, |vm, _| vm.preview().expect(search));
        assert_eq!(shown.about, about, "{search}");
        tops.push(bounds(cx, panel, "fp-preview-user").top());
        keys(cx, panel, "escape");
    }
    assert!(tops.iter().all(|top| *top == tops[0]), "{tops:?}");
}

/// An entry with a text is a note, on the row, for VoiceOver and in the
/// preview, and gets the glyph of one. It may have fields of its own. With
/// anything to sign in with it is no longer called that, and neither is one
/// that has nothing at all. Of the text itself nothing is shown.
#[gpui::test]
fn only_an_entry_with_nothing_but_a_text_is_a_note(cx: &mut TestAppContext) {
    const TEXT: &str = "frame number WTU 204 K";
    let app = open_app(
        cx,
        &[
            entry("A plain one").notes(TEXT),
            entry("B user").notes(TEXT).user("nora"),
            entry("C password").notes(TEXT).password("x"),
            entry("D website").notes(TEXT).url("https://shop.example"),
            entry("E code").notes(TEXT).field("otp", OTP),
            entry("F field").notes(TEXT).field("Number", "4711"),
            entry("G protected").notes(TEXT).protected("PIN", "4711"),
            entry("H title only"),
            entry("I half a system")
                .notes(TEXT)
                .field("SAP_CLIENT", "100"),
            entry("J office VPN").notes(TEXT),
        ],
    );
    let panel = app.open_panel(cx);
    type_into(cx, panel, "");
    let vm = app.vm(cx);
    let hits = vm.read_with(cx, |vm, _| vm.results().to_vec());
    assert_eq!(hits.len(), 9);
    for hit in hits {
        let name = hit.parts.accessible_name();
        let note = ["A plain one", "F field", "G protected"].contains(&hit.title.as_ref());
        let word = tr!("glossary.type.secure_note");
        assert_eq!(hit.note, note, "{name}");
        assert_eq!(name.contains(word.as_ref()), note, "{name}");
        assert_eq!(hit.about == word, note, "{name}");
        for text in [&name, &hit.about] {
            assert!(!text.contains("WTU") && !text.contains("4711"), "{text}");
        }
        let glyph = match hit.title.as_ref() {
            _ if note => FpIcon::TypeNote,
            "D website" => FpIcon::TypeWeb,
            _ => FpIcon::Key,
        };
        assert_eq!(super::super::parts::glyph(&hit), glyph, "{name}");
    }

    // With a name that says what it is for, it is that.
    type_into(cx, panel, "office");
    let hit = vm.read_with(cx, |vm, _| vm.selected().expect("a hit").clone());
    assert_eq!((hit.title.as_ref(), hit.note), ("J office VPN", false));
    assert_eq!(super::super::parts::glyph(&hit), FpIcon::TypeRemote);
}

/// A user name that is an address loses its end and keeps the person whole, on
/// the row, on the card and in the bar. The title in the bar gives way before
/// it, but never the system and the client.
#[gpui::test]
fn an_address_keeps_the_person_on_the_row_the_card_and_in_the_bar(cx: &mut TestAppContext) {
    const PERSON: &str = "petra.engel";
    let address = "petra.engel@integration.logistik.europa.nordhafen.example";
    let system = |title| {
        entry(title)
            .user(address)
            .password("sp-nhq")
            .field("SAP_HOST", "nhq.example")
            .field("SAP_INSTANCE", "00")
            .field("SAP_CLIENT", "100")
    };
    let app = open_app(
        cx,
        &[
            entry("Portal").user(address).url("https://portal.example"),
            system("NHQ 100 Nordhafen Logistik Gruppe Bremerhaven"),
            system("NHQ 100 Nordhafen Logistik Gruppe Rostock"),
        ],
    );
    let panel = app.open_panel(cx);
    let mut texts = |search: &str| {
        drawn_texts();
        type_into(cx, panel, search);
        let texts = drawn_texts();
        keys(cx, panel, "escape");
        texts
    };
    let shortened = |text: &str| {
        text.strip_suffix('…')
            .is_some_and(|text| address.starts_with(text) && text.starts_with(PERSON))
    };
    let portal = texts("portal");
    // The card has less room than the row, so it shows less of the domain.
    let shown: Vec<&String> = portal.iter().filter(|text| shortened(text)).collect();
    let shorter = shown.iter().any(|text| text.len() < shown[0].len());
    let longer = shown.iter().any(|text| text.len() > shown[0].len());
    assert!(shorter || longer, "on the row and on the card: {portal:?}");
    let name = portal.iter().filter(|text| text.starts_with("pe"));
    let cut: Vec<&String> = name.filter(|text| text.contains('…')).collect();
    assert_eq!(cut, shown, "nothing is shortened in another place");
    let bar = texts("nhq 100");
    let bar = bar.iter().rfind(|text| text.contains("NHQ 100"));
    let bar = bar.expect("the sentence of the bar");
    assert!(bar.contains(&format!(" as {PERSON}@")), "{bar}");
    assert!(bar.ends_with('…'), "{bar}");
    assert!(!bar.contains("Bremerhaven"), "{bar}");
}

/// Where a system stands is a word on its row, never letters, and a system
/// that nothing tells it of has none.
#[gpui::test]
fn a_row_says_the_role_of_a_system_in_a_word(cx: &mut TestAppContext) {
    let system = |title| {
        entry(title)
            .user("N.WEISS")
            .field("SAP_HOST", "nh.example")
            .field("SAP_INSTANCE", "00")
    };
    let titles = ["NHP 100", "NHQ 100", "NHD 100", "NHS 100", "NH1 100"];
    let app = open_app(cx, &titles.map(system));
    let panel = app.open_panel(cx);
    type_into(cx, panel, "nh");
    let hits = app.vm(cx).read_with(cx, |vm, _| vm.results().to_vec());
    let role = |title: &str| {
        let hit = hits.iter().find(|hit| hit.title.as_ref() == title);
        hit.expect(title).role.clone()
    };
    let words = titles.map(|title| role(title).map(|word| word.to_string()));
    let expected = ["Production", "Quality", "Development", "Sandbox"].map(String::from);
    assert_eq!(words[..4], expected.map(Some));
    assert_eq!(words[4], None);
    let german = crate::i18n::shown_in::with(crate::i18n::Language::German, || {
        [
            tr!("glossary.role_in_a_list.production"),
            tr!("glossary.role_in_a_list.quality"),
            tr!("glossary.role_in_a_list.development"),
            tr!("glossary.role_in_a_list.sandbox"),
        ]
    });
    assert_eq!(german, ["Produktion", "Qualität", "Entwicklung", "Sandbox"]);
}

/// Rows that would read the same say what tells them apart, on the row and
/// under the preview's title: the folder, all the folders on the way where
/// the last one is the same, or the host. A row like no other says nothing
/// more than it did.
#[gpui::test]
fn rows_that_read_the_same_say_what_tells_them_apart(cx: &mut TestAppContext) {
    let system = |title, folders| {
        entry(title)
            .user("N.WEISS")
            .password("sp-nhp")
            .field("SAP_HOST", "nhp.example")
            .field("SAP_INSTANCE", "00")
            .field("SAP_CLIENT", "100")
            .in_folder(folders)
    };
    let app = open_app(
        cx,
        &[
            system("NHP 100", &["Nordhafen", "Basis"]),
            system("NHP 100", &["Nordhafen", "Rollout"]),
            system("BRP 200", &["Brenner", "Basis"]),
            system("BRP 200", &["Falkenried", "Basis"]),
            entry("Portal").user("nora").url("https://a.portal.example"),
            entry("Portal").user("nora").url("https://b.portal.example"),
            // Folders whose names differ in spaces alone read the same.
            entry("Archive")
                .user("nora")
                .url("https://a.archive.example")
                .in_folder(&["Nordhafen", "Basis"]),
            entry("Archive")
                .user("nora")
                .url("https://b.archive.example")
                .in_folder(&["Nordhafen", " Basis "]),
            system("NHQ 100", &["Nordhafen", "Basis"]),
        ],
    );
    let panel = app.open_panel(cx);
    let mut told = |search: &str| {
        type_into(cx, panel, search);
        let vm = app.vm(cx);
        let names: Vec<String> = vm.read_with(cx, |vm, _| {
            let hits = vm.results().iter();
            hits.map(|hit| hit.parts.accessible_name().to_string())
                .collect()
        });
        let mut abouts = Vec::new();
        for _ in &names {
            abouts.push(vm.read_with(cx, |vm, _| vm.preview().expect("a row").about.to_string()));
            keys(cx, panel, "down");
        }
        keys(cx, panel, "escape");
        (names, abouts)
    };
    for (search, words) in [
        ("nhp", ["Basis", "Rollout"]),
        ("brp", ["Brenner / Basis", "Falkenried / Basis"]),
        ("portal", ["a.portal.example", "b.portal.example"]),
        ("archive", ["a.archive.example", "b.archive.example"]),
    ] {
        let (names, abouts) = told(search);
        assert_eq!(names.len(), 2, "{search}");
        for word in words {
            for said in [&names, &abouts] {
                let count = said.iter().filter(|said| said.contains(word)).count();
                assert_eq!(count, 1, "{search}: {word} in {said:?}");
            }
        }
    }
    let (names, abouts) = told("nhq");
    assert_eq!(names.len(), 1);
    for folder in ["Nordhafen", "Basis"] {
        assert!(!names[0].contains(folder), "{names:?}");
        assert!(!abouts[0].contains(folder), "{abouts:?}");
    }
}

/// What just happened, and what failed, stands in the bar to its last
/// letter: in both languages, at both text sizes, on a system with a long
/// user name, and with "Clear now" there for an earlier copy. The action
/// gives way instead.
#[gpui::test]
fn what_just_happened_is_never_cut(cx: &mut TestAppContext, large: &mut TestAppContext) {
    use crate::i18n::{Language, shown_in};
    for (cx, size) in [(cx, TextSize::Standard), (large, TextSize::Large)] {
        let app = open_app(
            cx,
            &[
                entry("S4Q 100")
                    .user("TECHN_BENUTZER_ROLLOUT")
                    .password("sp-s4q")
                    .field("SAP_HOST", "s4q.example")
                    .field("SAP_INSTANCE", "00")
                    .field("SAP_CLIENT", "100")
                    .field("otp", OTP),
                production().starred(),
            ],
        );
        cx.update(|cx| crate::ui::ds::init(ThemeChoice::Light, size, cx));
        let panel = app.open_panel(cx);
        activate(cx, panel);
        let mut seen = Vec::new();
        for language in Language::ALL {
            shown_in::with(language, || {
                let mut note = |cx: &mut TestAppContext, what: &str, clear: bool| {
                    let model = bar(cx);
                    assert_eq!(model.clear, clear, "{language:?}, {what}");
                    let part = |cx: &mut TestAppContext, name| {
                        drawn(cx, panel, name).then(|| bounds(cx, panel, name))
                    };
                    let parts = [
                        part(cx, "fp-action-bar-lead"),
                        part(cx, "fp-action-bar-status"),
                        part(cx, "fp-action-bar-said"),
                        part(cx, "fp-action-bar-clears"),
                    ];
                    let what = format!("{size:?}, {language:?}, {what}");
                    seen.push((what, language, model, parts));
                };
                if !app.query(cx).is_empty() {
                    empty_the_search(cx, panel);
                }
                type_into(cx, panel, "s4q");
                keys_at_once(cx, panel, "cmd-shift-c");
                note(cx, "too early", false);
                keys(cx, panel, "cmd-shift-c");
                note(cx, "a copied password", true);
                keys(cx, panel, "cmd-c");
                note(cx, "a copied user name", true);
                empty_the_search(cx, panel);
                type_into(cx, panel, "s4q");
                keys_at_once(cx, panel, "cmd-shift-c");
                note(cx, "too early, after a copy", true);
                empty_the_search(cx, panel);
                let vm = app.vm(cx);
                for error in errors() {
                    vm.update(cx, |vm, cx| {
                        vm.fail(error);
                        cx.notify();
                    });
                    cx.run_until_parked();
                    note(cx, &format!("{error:?}"), true);
                }
                cx.executor().advance_clock(Duration::from_secs(10));
                cx.run_until_parked();
            });
        }
        // The same bar with all the room there could be.
        for (what, language, model, [lead, status, said, clears]) in seen {
            let failed = matches!(model.notice, Some(BarNotice::Failed(_)));
            let room = shown_in::with(language, || {
                let model = model.clone();
                let cx = probe::window(cx, move |_, _| {
                    gpui::div()
                        .w(px(4000.))
                        .child(action_bar(&model))
                        .into_any_element()
                });
                [
                    "fp-action-bar-lead",
                    "fp-action-bar-said",
                    "fp-action-bar-clears",
                ]
                .map(|name| cx.debug_bounds(name).map(|bounds| bounds.size.width))
            });
            let same =
                |shown: Option<gpui::Bounds<gpui::Pixels>>, whole: Option<gpui::Pixels>| match (
                    shown, whole,
                ) {
                    (Some(shown), Some(whole)) => shown.size.width + px(0.6) >= whole,
                    (None, None) => true,
                    _ => false,
                };
            if failed {
                assert!(same(lead, room[0]), "{what}: {lead:?} of {:?}", room[0]);
                continue;
            }
            assert!(model.news, "{what}: {said:?}");
            assert!(same(said, room[1]), "{what}: {said:?} of {:?}", room[1]);
            assert!(same(clears, room[2]), "{what}: {clears:?} of {:?}", room[2]);
            let status = status.expect("a status");
            for part in [said, clears].into_iter().flatten() {
                assert!(part.right() <= status.right() + px(0.6), "{what}: cut");
                assert!(part.left() + px(0.6) >= status.left(), "{what}: cut");
                assert!(
                    part.bottom() <= status.bottom() + px(0.6),
                    "{what}: wrapped"
                );
            }
        }
    }
}

/// Everything the bar can say failed.
fn errors() -> Vec<PanelError> {
    let mut errors = vec![PanelError::WebsiteFailed, PanelError::SignInFailed];
    for value in [Value::Password, Value::User, Value::Code, Value::Address] {
        errors.push(PanelError::CopyFailed(value));
        errors.push(PanelError::NothingToCopy(value));
    }
    errors
}

/// A production system, for the bar of one that nobody picked.
fn production() -> Fixture {
    entry("NHP 100")
        .user("N.WEISS")
        .password("sp-prd")
        .field("SAP_HOST", "nhp.example")
        .field("SAP_INSTANCE", "00")
        .field("SAP_CLIENT", "100")
}

// ---------------------------------------- no match and what has failed --

/// A search without a match names the vault searched and offers a new entry
/// with its keys. Cmd+N closes the panel and starts a new entry in the main
/// window. What it says with other vaults is in `other_vaults`.
#[gpui::test]
fn no_match_names_the_vault_and_offers_a_new_entry(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    let panel = app.open_panel(cx);
    type_into(cx, panel, "zzz");
    let vm = app.vm(cx);
    assert!(vm.read_with(cx, |vm, _| vm.no_match()));
    // An entry that is not saved holds nothing up with one vault.
    for entry_waits in [false, true] {
        let page = vm.read_with(cx, |vm, _| {
            missing(vm, &"team-beratung".into(), entry_waits)
        });
        let page = page.expect("a page");
        assert_eq!(
            [page.title, page.text],
            [
                tr!("quick.no_match.text", vault = "team-beratung"),
                tr!("quick.no_match.hint"),
            ]
        );
        assert!(page.new_entry.is_some() && page.open_app.is_none() && !page.goes_on);
    }

    keys(cx, panel, "cmd-n");
    assert!(!panel_is_open(cx), "Cmd+N closes the panel");
    assert!(app.is_editing(cx), "the main window starts a new entry");
}

/// The main window is not always there. It comes with a new entry in it, and
/// with the generator open if that is what was asked for.
#[gpui::test]
fn a_new_entry_brings_the_main_window_with_it(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    for key in ["cmd-n", "alt-cmd-g"] {
        cx.update(|cx| {
            let main = actions::main_window(cx).expect("the main window");
            let _ = main.update(cx, |_, window, _| window.remove_window());
        });
        cx.run_until_parked();
        assert!(cx.windows().is_empty(), "{key}");
        let panel = app.open_panel(cx);
        keys(cx, panel, key);
        assert!(!panel_is_open(cx), "{key}");
        assert_eq!(cx.windows().len(), 1, "{key}");
        assert!(app.is_editing(cx), "{key}");
        let has_a_password = unsaved::password(cx).is_some_and(|it| !it.is_empty());
        assert_eq!(has_a_password, key == "alt-cmd-g", "{key}");
    }
}

/// A website that does not open says so in the bar: an alert, in the words
/// of `quick.error.website_failed`, without the entry's title or its host.
/// The panel stays open.
#[gpui::test]
fn a_failed_website_is_said_in_the_bar_without_the_title(cx: &mut TestAppContext) {
    let app = open_app(
        cx,
        &[entry("Nordhafen Portal").url("file://intranet.example/portal")],
    );
    let panel = app.open_panel(cx);
    type_into(cx, panel, "nordhafen portal");
    open_address(cx, panel);
    assert_eq!(cx.opened_url(), None);
    assert!(panel_is_open(cx));
    assert_eq!(error_of(&app, cx), Some(PanelError::WebsiteFailed));
    let said = failed(cx).expect("the bar says what failed");
    assert_eq!(said, tr!("quick.error.website_failed"));
    for word in ["Nordhafen", "Portal", "intranet.example"] {
        assert!(!said.contains(word), "{word} in {said}");
    }
}

/// What the bar says failed.
fn failed(cx: &mut TestAppContext) -> Option<SharedString> {
    match bar(cx).notice {
        Some(BarNotice::Failed(text)) => Some(text),
        _ => None,
    }
}

/// Runs `command` as Return on its row of the action list does, a moment
/// after the entry came into view.
pub(super) fn run_command(cx: &mut TestAppContext, panel: AnyWindowHandle, command: CommandId) {
    look(cx, panel);
    run_command_at_once(cx, panel, command);
}

/// The same without that moment.
pub(super) fn run_command_at_once(
    cx: &mut TestAppContext,
    panel: AnyWindowHandle,
    command: CommandId,
) {
    let view = cx.update(|cx| view_for_test(cx)).expect("the view");
    panel
        .update(cx, |_, window, cx| {
            view.update(cx, |view, cx| {
                view.run_row(command, PressedBy::Return, window, cx);
            });
        })
        .expect("the panel");
    cx.run_until_parked();
}

/// A copy that does not work says which value it was about: one the entry
/// does not have, and one the pasteboard refused. No value fails in
/// silence, and no sentence names the entry or the value itself.
#[gpui::test]
fn a_failed_copy_names_its_value(cx: &mut TestAppContext) {
    let app = open_app(
        cx,
        &[
            sales(),
            entry("Bare entry"),
            entry("Broken code").field("otp", "otpauth://totp/X?secret=!"),
            entry("Everyday")
                .protected("Number", "4000")
                .protected("PIN", "4711")
                .protected("CVV", "123")
                .protected("SSID", "Gulls"),
        ],
    );
    let of_a_login = [
        (CommandId::ENTRY_COPY_PASSWORD, Value::Password),
        (CommandId::ENTRY_COPY_USERNAME, Value::User),
        (CommandId::ENTRY_COPY_CODE, Value::Code),
        (CommandId::ENTRY_COPY_URL, Value::Address),
    ];
    let of_the_others = [
        (CommandId::ENTRY_COPY_NETWORK, Value::Network),
        (CommandId::ENTRY_COPY_NUMBER, Value::CardNumber),
        (CommandId::ENTRY_COPY_PIN, Value::Pin),
        (CommandId::ENTRY_COPY_SECURITY_CODE, Value::SecurityCode),
    ];
    let panel = app.open_panel(cx);
    let vm = app.vm(cx);
    app.pasteboard.fail_writes(true);
    let mut said = Vec::new();
    let nothing = PanelError::NothingToCopy as fn(Value) -> PanelError;
    for (title, failed, values) in [
        ("bare entry", nothing, of_a_login),
        ("salesforce", PanelError::CopyFailed, of_a_login),
        ("bare entry", nothing, of_the_others),
        ("everyday", PanelError::CopyFailed, of_the_others),
    ] {
        if !app.query(cx).is_empty() {
            keys(cx, panel, "escape");
        }
        type_into(cx, panel, title);
        for (command, value) in values {
            vm.update(cx, |vm, _| vm.clear_error());
            run_command(cx, panel, command);
            let error = error_of(&app, cx);
            assert_eq!(error, Some(failed(value)), "{title}, {value:?}");
            said.push(error.expect("an error").text().to_string());
        }
    }
    assert_eq!(app.copied().0, 0);
    let mut different = said.clone();
    different.sort();
    different.dedup();
    assert_eq!(different.len(), 16, "a sentence for each: {said:#?}");
    for text in &said {
        for word in [
            "Salesforce",
            "Bare",
            "petra",
            SENTINEL,
            "login.",
            "4711",
            "Gulls",
        ] {
            assert!(!text.contains(word), "{word} in {text}");
        }
    }

    // A code is set up, but no digits come of it: it is there and cannot be
    // copied.
    keys(cx, panel, "escape");
    type_into(cx, panel, "broken code");
    run_command(cx, panel, CommandId::ENTRY_COPY_CODE);
    assert_eq!(
        error_of(&app, cx),
        Some(PanelError::CopyFailed(Value::Code))
    );

    // The keys say it too.
    keys(cx, panel, "escape");
    type_into(cx, panel, "bare entry");
    for (key, value) in [
        ("cmd-shift-c", Value::Password),
        ("cmd-c", Value::User),
        ("alt-cmd-c", Value::Code),
        ("cmd-shift-l", Value::Address),
    ] {
        keys(cx, panel, key);
        assert_eq!(
            error_of(&app, cx),
            Some(PanelError::NothingToCopy(value)),
            "{key}"
        );
    }
}

/// What failed and what was copied never stand next to each other: the
/// later one takes the earlier one away, also after a click, which unlike a
/// key does not take away what failed.
#[gpui::test]
fn a_failure_and_a_confirmation_replace_each_other(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales()]);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, "sales");
    let note = status;

    app.pasteboard.fail_writes(true);
    keys(cx, panel, "cmd-shift-c");
    assert_eq!(
        error_of(&app, cx),
        Some(PanelError::CopyFailed(Value::Password))
    );
    app.pasteboard.fail_writes(false);
    click(cx, panel, "fp-preview-user");
    assert_eq!(note(cx), Some(tr!("quick.footer.copied.user")));
    assert_eq!(error_of(&app, cx), None, "the old failure stayed");

    app.pasteboard.fail_writes(true);
    click(cx, panel, "fp-preview-code");
    assert_eq!(
        error_of(&app, cx),
        Some(PanelError::CopyFailed(Value::Code))
    );
    assert_eq!(note(cx), None, "the old confirmation stayed");
    let copied = cx
        .update(|cx| view_for_test(cx))
        .expect("the view")
        .read_with(cx, |view, _| view.copied_for_test());
    assert_eq!(copied, None, "a card still shows its tick");
}

/// What failed goes with the next key, whatever it is.
#[gpui::test]
fn what_failed_goes_with_the_next_key(cx: &mut TestAppContext) {
    let app = open_app(cx, &[entry("Script portal").url("javascript:alert(1)")]);
    let panel = app.open_panel(cx);
    for next in ["down", "x"] {
        if !app.query(cx).is_empty() {
            keys(cx, panel, "escape");
        }
        type_into(cx, panel, "script portal");
        open_address(cx, panel);
        assert!(failed(cx).is_some(), "the bar says it");
        keys(cx, panel, next);
        assert_eq!(error_of(&app, cx), None, "{next} took it away");
        assert_eq!(failed(cx), None, "{next}");
    }
}

/// A system in client `client`.
fn a_system(title: &'static str, client: &'static str) -> Fixture {
    entry(title)
        .field("SAP_HOST", "nhq.example")
        .field("SAP_INSTANCE", "00")
        .field("SAP_CLIENT", client)
}

/// SAP GUI cannot be handed a password with `&`: Return starts it without
/// one, and the password is on the clipboard for the screen that asks for it.
/// The panel goes as after any sign-in, and what is left to do is said over
/// SAP GUI, without the title, the user, the server or the sign. The copy is
/// there as long as a launch file is, although others go after 10 seconds.
#[gpui::test]
fn a_password_sap_gui_cannot_be_handed_is_copied_for_it(cx: &mut TestAppContext) {
    let systems = [
        ("NHQ 100", "sp&pw-7Qx"),
        ("NHQ 200", "sp=pw-7Qx"),
        ("NHQ 300", "sp\npw-7Qx"),
    ];
    let entries = systems.map(|(title, password)| {
        a_system(title, title.trim_start_matches("NHQ "))
            .user("N.WEISS")
            .password(password)
    });
    cx.update(keep_in_memory);
    let app = open_app(cx, &entries);
    cx.update(|cx| change_in_memory(cx, |settings| settings.clipboard_clear_secs = Some(10)));
    for (at, (title, password)) in systems.into_iter().enumerate() {
        let panel = app.open_panel(cx);
        if !app.query(cx).is_empty() {
            keys(cx, panel, "escape");
        }
        type_into(cx, panel, title);
        keys(cx, panel, "enter");
        assert_eq!(launches().len(), at + 1, "{title}");
        assert_eq!(launches()[at], (app.id(cx, title), false), "{title}");
        let copied = || app.pasteboard.ledger().text.clone();
        assert!(copied().as_deref() == Some(password), "{title}: not copied");
        assert!(!panel_is_open(cx), "{title}: the panel stayed open");
        assert_eq!(app.recently_used(cx).len(), at + 1, "{title}");

        let said = |cx: &mut TestAppContext| cx.update(|cx| hud::said_for_test(cx));
        assert_eq!(said(cx), Some(Said::PasswordToPaste), "{title}");
        for word in ["&", "=", "NHQ", "WEISS", "nhq.example"] {
            let whole = Said::PasswordToPaste.whole();
            assert!(!whole.contains(word), "{word} is named");
        }
        for (seconds, is_there) in [(29, true), (2, false)] {
            cx.executor().advance_clock(Duration::from_secs(seconds));
            cx.run_until_parked();
            assert_eq!(copied().is_some(), is_there, "{title}: the copy");
            assert_eq!(said(cx).is_some(), is_there, "{title}: the display");
        }
    }
}

/// Nothing is copied for a sign-in that did not begin, and a copy that did not
/// work is said where Return was pressed: SAP GUI would ask for something that
/// is not there.
#[gpui::test]
fn a_sign_in_by_hand_that_fails_is_said_in_the_bar(cx: &mut TestAppContext) {
    let app = open_app(
        cx,
        &[
            a_system("NHQ 100", "100")
                .user("N&WEISS")
                .password("sp&pw-7Qx"),
            a_system("NHQ 200", "200")
                .user("N.WEISS")
                .password("sp&pw-7Qx"),
        ],
    );
    let panel = app.open_panel(cx);
    type_into(cx, panel, "nhq 100");
    keys(cx, panel, "enter");
    assert!(launches().is_empty(), "SAP GUI started");
    assert_eq!(app.pasteboard.ledger().text, None);
    let error = PanelError::SignInFailed;
    assert_eq!(error_of(&app, cx), Some(error));
    assert_eq!(failed(cx), Some(error.text()));
    for word in ["&", "NHQ", "WEISS", "nhq.example"] {
        assert!(!error.text().contains(word), "{word} is named");
    }

    app.pasteboard.fail_writes(true);
    keys(cx, panel, "escape");
    type_into(cx, panel, "nhq 200");
    keys(cx, panel, "enter");
    assert_eq!(launches().len(), 1, "SAP GUI started");
    let error = PanelError::CopyFailed(Value::Password);
    assert_eq!(error_of(&app, cx), Some(error));
    assert!(panel_is_open(cx));
    assert_eq!(cx.update(|cx| hud::said_for_test(cx)), None);
    assert!(app.recently_used(cx).is_empty());
}

// ------------------------------------------------------ the SAP client --

/// An SAP system whose `SAP_CLIENT` is 1, as a spreadsheet leaves it: SAP
/// GUI gets client 001, so the row names client 001, and "NHP 001" is its
/// exact identifier.
#[gpui::test]
fn a_short_client_shows_and_ranks_as_the_launch_writes_it(cx: &mut TestAppContext) {
    let app = open_app(
        cx,
        &[
            entry("Nordhafen ERP")
                .user("N.WEISS")
                .password("sp-erp")
                .field("SAP_SID", "NHP")
                .field("SAP_HOST", "nhp.example")
                .field("SAP_INSTANCE", "00")
                .field("SAP_CLIENT", "1"),
            entry("NHP 002").password("sp-other"),
        ],
    );
    let panel = app.open_panel(cx);
    type_into(cx, panel, "NHP 001");
    let hit = app
        .vm(cx)
        .read_with(cx, |vm, _| vm.results().first().cloned())
        .expect("a row");
    assert_eq!(app.selected_title(cx).as_deref(), Some("Nordhafen ERP"));
    assert!(hit.exact, "NHP 001 names it exactly");
    let name = hit.parts.accessible_name();
    assert!(
        name.contains(&format!("{} 001", tr!("glossary.sap_client"))),
        "{name}"
    );
    assert!(!name.contains(&format!("{} 1,", tr!("glossary.sap_client"))));
}

/// The bar names the client the launch writes, 001 for a `SAP_CLIENT` of
/// 1, so signing in uses what the bar says.
#[gpui::test]
fn the_bar_names_the_client_the_launch_writes(cx: &mut TestAppContext) {
    let app = open_app(
        cx,
        &[entry("Nordhafen ERP")
            .user("N.WEISS")
            .password("sp-erp")
            .field("SAP_SID", "NHP")
            .field("SAP_HOST", "nhp.example")
            .field("SAP_INSTANCE", "00")
            .field("SAP_CLIENT", " 1 ")],
    );
    let panel = app.open_panel(cx);
    type_into(cx, panel, "nordhafen");
    assert_eq!(
        words(cx),
        Some(tr!(
            "quick.footer.sap_login",
            target = tr!("quick.footer.sap_system", sid = "NHP", client = "001"),
            user = "N.WEISS"
        ))
    );
}

/// Two entries for NHP, one with `SAP_CLIENT` 1 and one with 001, stand
/// for the same system, and the bar counts them.
#[gpui::test]
fn one_and_001_are_twins(cx: &mut TestAppContext) {
    let app = open_app(
        cx,
        &[
            entry("Nordhafen ERP")
                .user("N.WEISS")
                .password("sp-north")
                .field("SAP_SID", "NHP")
                .field("SAP_HOST", "nhp-north.example")
                .field("SAP_INSTANCE", "00")
                .field("SAP_CLIENT", "1"),
            entry("Nordhafen ERP old")
                .user("K.BRAUN")
                .password("sp-south")
                .field("SAP_SID", "NHP")
                .field("SAP_HOST", "nhp-south.example")
                .field("SAP_INSTANCE", "00")
                .field("SAP_CLIENT", "001"),
        ],
    );
    let panel = app.open_panel(cx);
    type_into(cx, panel, "nordhafen");
    let twins: Vec<usize> = app.vm(cx).read_with(cx, |vm, _| {
        vm.results().iter().map(|hit| hit.twins).collect()
    });
    assert_eq!(twins, [2, 2]);
}

// ------------------------------------------------------ the action list --

/// The keys the action list shows next to its rows work in the panel, with
/// the list closed as with it open: Shift+Cmd+L
/// copies the address, Option+Return opens it, Cmd+, shows the settings and
/// Cmd+L locks.
#[gpui::test]
fn the_keys_in_the_action_list_work_in_the_panel(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales(), entry("Files").url("ftp://files.example")]);
    let panel = app.open_panel(cx);
    activate(cx, panel);

    // With nothing selected, a key for an entry has nothing to act on.
    type_into(cx, panel, "zzz");
    keys(cx, panel, "cmd-shift-l alt-enter");
    assert_eq!(app.copied().0, 0);
    assert_eq!(error_of(&app, cx), None);

    keys(cx, panel, "escape");
    type_into(cx, panel, "files");
    keys(cx, panel, "cmd-shift-l");
    assert_eq!(
        app.copied(),
        (1, Some("ftp://files.example".to_string())),
        "Shift+Cmd+L"
    );
    keys(cx, panel, "alt-enter");
    assert_eq!(cx.opened_url(), None, "only http and https open");
    assert_eq!(error_of(&app, cx), Some(PanelError::WebsiteFailed));
    assert!(panel_is_open(cx));

    empty_the_search(cx, panel);
    type_into(cx, panel, "sales");
    keys(cx, panel, "alt-enter");
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://login.salesforce.com/"),
        "Option+Return"
    );
    assert!(!panel_is_open(cx), "the website takes over");

    let panel = app.open_panel(cx);
    activate(cx, panel);
    keys(cx, panel, "cmd-,");
    assert!(!panel_is_open(cx), "Cmd+, hands over");
    assert!(crate::ui::windows::settings::tests::is_open(cx));

    let panel = app.open_panel(cx);
    activate(cx, panel);
    keys(cx, panel, "cmd-l");
    assert!(!app.vault_is_open(cx), "Cmd+L locks");
    assert!(!panel_is_open(cx), "and the panel is gone");
    assert_eq!(app.copied().0, 1);
}

/// The items in the menu of the app that macOS shows in gray. Like GPUI on a
/// Mac this asks the app and not a window.
fn gray(cx: &mut TestAppContext) -> Vec<String> {
    let menus = cx.update(|cx| cx.get_menus()).expect("the menus");
    let menu = menus.into_iter().next().expect("the menu of the app");
    let commands = menu.items.into_iter().filter_map(|item| match item {
        OwnedMenuItem::Action { name, action, .. } => Some((name, action)),
        _ => None,
    });
    let commands: Vec<_> = commands.collect();
    assert!(commands.len() > 2, "the menu has its commands");
    cx.update(|cx| {
        let gray = commands
            .into_iter()
            .filter(|(_, action)| !cx.is_action_available(action.as_ref()));
        gray.map(|(name, _)| name).collect()
    })
}

/// Somebody chooses "Lock Everything" there.
fn lock_from_the_menu(cx: &mut TestAppContext) {
    let lock = actions::in_the_app_menu(cx, &tr!("menu.app.lock_all"));
    cx.update(|cx| cx.dispatch_action(lock.as_ref()));
    cx.run_until_parked();
}

/// The panel is in front. GPUI on a Mac finds no window then, since it looks
/// for one that is no panel, and the test platform would name this one.
fn open_the_panel_in_front(app: &Harness, cx: &mut TestAppContext) {
    let panel = app.open_panel(cx);
    if let Some(window) = cx.update(|cx| cx.active_window()) {
        VisualTestContext::from_window(window, cx).deactivate_window();
    }
    assert!(panel_window(cx) == Some(panel), "it is still there");
    assert_eq!(cx.update(|cx| cx.active_window()), None);
}

fn is_anything_unlocked(app: &Harness, cx: &mut TestAppContext) -> bool {
    app.state.read_with(cx, |state, _| state.has_any_unlocked())
}

/// Everything in the menu of the app can be chosen over the panel, and "Lock
/// Everything" only while something is unlocked. That can be a vault behind
/// the one the panel waits for.
#[gpui::test]
fn the_menu_of_the_app_works_over_the_panel(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales()]);
    open_the_panel_in_front(&app, cx);
    assert_eq!(gray(cx), [""; 0]);
    lock_from_the_menu(cx);
    assert!(!is_anything_unlocked(&app, cx), "it locks");
    assert!(!panel_is_open(cx), "and the panel is gone, as with Cmd+L");

    app.state.update(cx, |state, cx| {
        let other = Path::new("/nonexistent/ferrispass-panel-tests/Other.kdbx");
        state.open_in_front_for_test(other, Database::new());
        state.request_password(VAULT.into(), cx);
        cx.notify();
    });
    cx.run_until_parked();
    open_the_panel_in_front(&app, cx);
    assert!(!app.vault_is_open(cx), "the panel is locked");
    assert_eq!(gray(cx), [""; 0], "the other one can be locked");
    lock_from_the_menu(cx);
    assert!(!is_anything_unlocked(&app, cx), "and is");
    assert!(!panel_is_open(cx));

    let lock = tr!("menu.app.lock_all").to_string();
    open_the_panel_in_front(&app, cx);
    assert_eq!(gray(cx), [lock], "there is nothing left to lock");
    lock_from_the_menu(cx);
    assert!(panel_is_open(cx), "and nothing happens");
}

/// The same over windows that listen for Cmd+L themselves, as all three of these
/// do. One press locks once.
#[gpui::test]
fn the_menu_of_the_app_locks_once_over_every_window(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales()]);
    cx.update(|cx| {
        crate::ui::windows::settings::open(None, cx);
        crate::ui::windows::about::open(cx);
    });
    cx.run_until_parked();
    let windows = cx.windows();
    assert_eq!(windows.len(), 3);
    let locks = |cx: &mut TestAppContext| cx.update(|cx| lock::locks(cx));
    for (at, window) in windows.into_iter().enumerate() {
        app.put(cx, VAULT, &[sales()]);
        activate(cx, window);
        assert_eq!(cx.update(|cx| cx.active_window()), Some(window));
        assert_eq!(gray(cx), [""; 0], "{at}");
        let before = locks(cx);
        lock_from_the_menu(cx);
        assert!(!is_anything_unlocked(&app, cx), "{at}");
        assert_eq!(locks(cx), before + 1, "{at}");
        activate(cx, window);
        assert_eq!(gray(cx), [tr!("menu.app.lock_all").to_string()], "{at}");
    }
}

/// An unsaved entry holds no lock back, from the menu or with the panel's key: it
/// waits behind it. The main window can be in front itself. GPUI hands it the
/// command then, and it is busy with that while the app hears of it.
#[gpui::test]
fn a_draft_holds_back_no_lock(cx: &mut TestAppContext) {
    type Way = fn(&Harness, &mut TestAppContext);
    let ways: [(&str, Way); 3] = [
        ("the menu over the panel", |app, cx| {
            open_the_panel_in_front(app, cx);
            lock_from_the_menu(cx);
        }),
        ("the menu over the main window", |app, cx| {
            activate(cx, app.main);
            lock_from_the_menu(cx);
        }),
        ("the key in the panel", |app, cx| {
            let panel = app.open_panel(cx);
            activate(cx, panel);
            keys(cx, panel, "cmd-l");
        }),
    ];
    for (name, locks) in ways {
        let cx = &mut cx.new_app();
        let app = open_app(cx, &[sales()]);
        unsaved::begin(cx, app.main);
        locks(&app, cx);
        assert!(!is_anything_unlocked(&app, cx), "{name}");
        assert!(!unsaved::is_there(cx) && !panel_is_open(cx), "{name}");
        let waits = app.state.read_with(cx, |state, _| state.a_draft_waits());
        assert!(waits, "{name}");
        // It comes back with the vault, so Ferris can sleep. Once somebody was
        // told that quitting loses it, he is not in his place any more.
        for warned in [false, true] {
            if warned {
                let count = app.state.update(cx, |state, _| state.warns_of_drafts());
                assert_eq!(count, Some(1), "{name}");
            }
            let panel = app.open_panel(cx);
            let mut window = gpui::VisualTestContext::from_window(panel, cx);
            assert!(window.debug_bounds("fp-locked-figure").is_some(), "{name}");
            assert_eq!(window.debug_bounds("fp-ferris").is_none(), warned, "{name}");
            keys(cx, panel, "escape");
        }
    }
}

/// With one vault open behind the unlock screen of another, the panel is
/// locked and Cmd+L still locks the one that is open.
#[gpui::test]
fn cmd_l_locks_a_vault_behind_another_ones_unlock_screen(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales()]);
    app.state.update(cx, |state, cx| {
        state.request_password("/nonexistent/ferrispass-panel-tests/Second.kdbx".into(), cx)
    });
    cx.run_until_parked();
    let panel = app.open_panel(cx);
    activate(cx, panel);
    assert!(!app.vault_is_open(cx), "the unlock screen is in front");
    assert!(app.state.read_with(cx, |state, _| state.has_any_unlocked()));
    keys(cx, panel, "cmd-l");
    assert!(!app.state.read_with(cx, |state, _| state.has_any_unlocked()));
    assert!(!panel_is_open(cx));
}

/// In the locked panel the keys for an entry do nothing, nor does the one for
/// locking with every vault locked, and the settings open.
#[gpui::test]
fn the_locked_panel_answers_only_the_keys_it_has(cx: &mut TestAppContext) {
    let app = open_app(cx, &[sales()]);
    app.state.update(cx, |state, cx| {
        let _ = state.lock_vault(cx);
    });
    cx.run_until_parked();
    let writes = app.copied().0;
    let panel = app.open_panel(cx);
    activate(cx, panel);
    for key in ["cmd-shift-l", "alt-enter", "cmd-l", "cmd-n", "alt-cmd-g"] {
        keys(cx, panel, key);
        assert!(panel_is_open(cx), "{key} closed the locked panel");
        assert_eq!(app.copied().0, writes, "{key}");
        assert_eq!(cx.opened_url(), None, "{key}");
        assert_eq!(error_of(&app, cx), None, "{key}");
    }
    keys(cx, panel, "cmd-,");
    assert!(!panel_is_open(cx), "Cmd+, hands over");
    assert!(crate::ui::windows::settings::tests::is_open(cx));
}
