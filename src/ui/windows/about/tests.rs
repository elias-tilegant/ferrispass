//! The small window as the app shows it: beside the main window, driven by
//! keys, in both languages and text sizes. The browser and the clipboard are
//! the ones of GPUI's test platform.

use std::cell::Cell;

use ::keepass::Database;
use gpui::{
    Entity, KeyUpEvent, Keystroke, Modifiers, MouseButton, TestAppContext, VisualTestContext,
    point as at,
};
use proptest::prelude::*;

use super::*;
use crate::about::{NEW_ADVISORY, NEW_ISSUE, Part, SOURCE_CODE, fake as libraries};
use crate::app::AppState;
use crate::app::actions;
use crate::app::services::clipboard::ClipboardService;
use crate::app::services::settings::keep_in_memory;
use crate::app::settings::TextSize;
use crate::clipboard::{AccessBehavior, fake::FakePasteboard};
use crate::i18n::shown_in;
use crate::keepass::VaultDocument;
use crate::platform::secure_input::fake::{self as secure_input, FakeApi};
use crate::ui::AppShell;
use crate::ui::ds::components::main_window::heard::{self, Heard};
use crate::ui::windows::settings;

struct Bench {
    state: Entity<AppState>,
    main: AnyWindowHandle,
    _keys: secure_input::Fake,
}

/// The app with a main window in the new shape and an unlocked vault. Nothing of
/// it reaches the clipboard, the settings or macOS.
fn bench(cx: &mut TestAppContext) -> Bench {
    crate::platform::activation::fake::reset();
    on_display::fake::take_looked_at();
    libraries::put(None);
    let keys = cx.update(|cx| {
        gpui_component::init(cx);
        keep_in_memory(cx);
        actions::init(cx);
        actions::bind_main_window_keys(cx);
        let pasteboard = FakePasteboard::new(AccessBehavior::Default);
        ClipboardService::install_for_test(cx, Box::new(pasteboard));
        secure_input::install(cx, FakeApi::new())
    });
    let state = cx.new(|_| AppState::default());
    cx.update(|cx| crate::app::open_main_window_for_test(cx, state.clone()));
    cx.run_until_parked();
    let main = cx.update(|cx| actions::main_window(cx));
    let main = main.expect("the main window");
    let shaped = main.update(cx, |_, window, cx| {
        window.activate_window();
        let shape = |shell: &mut AppShell, cx: &mut Context<AppShell>| {
            shell.use_new_main_view(window, cx);
        };
        crate::app::with_shared_shell(cx, shape)
    });
    shaped.expect("the main window").expect("its shell");
    let app = Bench {
        state,
        main,
        _keys: keys,
    };
    app.unlock(cx);
    app
}

const VAULT: &str = "/nonexistent/ferrispass-about-tests/Work.kdbx";

impl Bench {
    fn unlock(&self, cx: &mut TestAppContext) {
        self.state.update(cx, |state, cx| {
            let database = Database::new();
            let snapshot = crate::keepass::repository::snapshot_from_database(&database);
            let document = VaultDocument::new(database, snapshot, "SENTINEL".into(), None);
            state.remember_for_test(std::path::PathBuf::from(VAULT));
            state.open_for_test(VAULT.into(), document);
            cx.notify();
        });
        cx.run_until_parked();
    }

    fn is_unlocked(&self, cx: &mut TestAppContext) -> bool {
        let vault = std::path::Path::new(VAULT);
        self.state
            .read_with(cx, |state, _| state.is_unlocked_path(vault))
    }

    fn main(&self, cx: &TestAppContext) -> VisualTestContext {
        VisualTestContext::from_window(self.main, cx)
    }
}

fn open_it(cx: &mut TestAppContext) {
    cx.update(open);
    cx.run_until_parked();
}

fn is_open(cx: &mut TestAppContext) -> bool {
    cx.update(|cx| cx.has_global::<AboutWindow>())
}

fn handle(cx: &mut TestAppContext) -> AnyWindowHandle {
    cx.update(|cx| cx.global::<AboutWindow>().0)
}

fn see(cx: &mut TestAppContext) -> VisualTestContext {
    let handle = handle(cx);
    VisualTestContext::from_window(handle, cx)
}

fn with<R>(
    cx: &mut TestAppContext,
    f: impl FnOnce(&mut AboutView, &mut Window, &mut Context<AboutView>) -> R,
) -> R {
    let result = handle(cx).update(cx, |root, window, cx| {
        let root = root.downcast::<Root>().expect("a root");
        let view = root.read(cx).view().clone();
        let view = view.downcast::<AboutView>().expect("the view");
        view.update(cx, |view, cx| f(view, window, cx))
    });
    cx.run_until_parked();
    result.expect("the window")
}

/// A key goes down and up again. The first can close the window.
fn press(cx: &mut TestAppContext, key: &str) {
    let own = handle(cx);
    cx.simulate_keystrokes(own, key);
    if is_open(cx) {
        let keystroke = Keystroke::parse(key).expect("a key");
        see(cx).simulate_event(KeyUpEvent { keystroke });
    }
    cx.run_until_parked();
}

fn page(cx: &mut TestAppContext) -> Page {
    with(cx, |view, _, _| view.content.page)
}

/// The row with the keyboard.
fn row(cx: &mut TestAppContext) -> Option<usize> {
    with(cx, |view, window, _| view.row_with_the_keys(window))
}

/// Turns the wheel over the page.
fn wheel(cx: &mut TestAppContext, by: f32) {
    let mut own = see(cx);
    let page = own.debug_bounds("fp-about-page").expect("the page");
    own.simulate_event(gpui::ScrollWheelEvent {
        position: page.center(),
        delta: gpui::ScrollDelta::Pixels(at(px(0.), px(by))),
        ..Default::default()
    });
    cx.run_until_parked();
}

/// Whether what has the keyboard is drawn. Nothing else gets a key.
fn has_the_keys_and_is_drawn(cx: &mut TestAppContext) -> bool {
    with(cx, |view, window, cx| {
        view.focus.contains_focused(window, cx)
    })
}

/// Whether the row the keys are for is drawn, and not under an end of the page.
/// A page that comes along does so with the next frame.
fn shows_the_ring(cx: &mut TestAppContext) -> bool {
    said(cx);
    let mut own = see(cx);
    let ring = own.debug_bounds("fp-focus-ring-inside");
    let page = own.debug_bounds("fp-about-page").expect("the page");
    ring.is_some_and(|ring| ring.top() >= page.top() && ring.bottom() <= page.bottom())
}

/// Goes to a page with the keys alone.
fn go(cx: &mut TestAppContext, rows: &[usize]) {
    for row in rows {
        for _ in 0..=*row {
            press(cx, "down");
        }
        press(cx, "enter");
    }
}

fn said(cx: &mut TestAppContext) -> Vec<Heard> {
    heard::again(&mut see(cx))
}

fn says(cx: &mut TestAppContext, words: &str) -> bool {
    let said = said(cx);
    let mut texts = said.iter().flat_map(Heard::texts);
    texts.any(|text| text.contains(words))
}

fn copied(cx: &mut TestAppContext) -> Option<String> {
    cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()))
}

const LIST: &str = r#"{
    "libraries": [
        {"name": "aead", "version": "0.5.2", "license": "MIT OR Apache-2.0", "texts": [0, 1]},
        {"name": "ring", "version": "0.17.14", "license": "ISC", "texts": [1]}
    ],
    "texts": ["MIT License\n\nCopyright (c) A", "ISC License"]
}"#;

/// Many libraries, so that the list scrolls.
fn a_long_list() -> String {
    let library = |at: usize| {
        format!(
            r#"{{"name": "lib-{at:03}", "version": "1.0.{at}", "license": "MIT", "texts": [0]}}"#
        )
    };
    let all: Vec<_> = (0..120).map(library).collect();
    format!(r#"{{"libraries": [{}], "texts": ["MIT"]}}"#, all.join(","))
}

// ----------------------------------------------------------- the window --

/// Rule 1: asked for again it comes to the front, on the page it is on.
#[gpui::test]
fn there_is_one_window(cx: &mut TestAppContext) {
    let app = bench(cx);
    open_it(cx);
    assert_eq!(cx.windows().len(), 2);
    go(cx, &[1]);
    assert_eq!(page(cx), Page::Report);
    let first = handle(cx);
    app.main
        .update(cx, |_, window, _| window.activate_window())
        .expect("the main window");
    cx.run_until_parked();
    open_it(cx);
    assert_eq!((cx.windows().len(), handle(cx)), (2, first));
    assert_eq!(page(cx), Page::Report);
    let in_front = first.update(cx, |_, window, _| window.is_window_active());
    assert!(in_front.expect("the window"));
}

/// Rule 2: it closes with ⌘W and with the red button, and locks nothing. The
/// next ⌘W is about the main window again.
#[gpui::test]
fn closing_it_locks_nothing(cx: &mut TestAppContext) {
    let app = bench(cx);
    open_it(cx);
    let own = handle(cx);
    cx.simulate_keystrokes(own, "cmd-w");
    cx.run_until_parked();
    assert!(!is_open(cx));
    assert_eq!(cx.windows(), [app.main]);
    assert!(app.is_unlocked(cx));

    open_it(cx);
    let own = handle(cx);
    assert!(see(cx).simulate_close(), "nothing holds it");
    own.update(cx, |_, window, _| window.remove_window())
        .expect("the window");
    assert!(!is_open(cx));
    assert!(app.is_unlocked(cx));

    open_it(cx);
    app.main
        .update(cx, |_, window, _| window.activate_window())
        .expect("the main window");
    cx.run_until_parked();
    assert!(!cx.update(close_in_front), "the main window is in front");
    assert!(is_open(cx));
}

/// It says nothing about a vault, so a lock does not close it, and ⌘L works
/// from here.
#[gpui::test]
fn it_stays_when_everything_locks(cx: &mut TestAppContext) {
    let app = bench(cx);
    open_it(cx);
    go(cx, &[3]);
    press(cx, "cmd-l");
    assert!(!app.is_unlocked(cx));
    assert_eq!(page(cx), Page::Licenses);
}

#[gpui::test]
fn the_settings_open_from_here(cx: &mut TestAppContext) {
    let _app = bench(cx);
    let asked = Rc::new(Cell::new(0));
    cx.update(|cx| {
        let asked = asked.clone();
        cx.on_action(move |_: &OpenSettings, _| asked.set(asked.get() + 1));
    });
    open_it(cx);
    press(cx, "cmd-,");
    assert_eq!(asked.get(), 1);
    assert!(is_open(cx));
}

/// The menu opens it from any window, and what somebody writes stays there.
#[gpui::test]
fn an_entry_that_is_being_written_stays(cx: &mut TestAppContext) {
    let app = bench(cx);
    cx.dispatch_action(app.main, actions::NewEntry);
    cx.simulate_input(app.main, "Router");
    cx.run_until_parked();
    let mut main = app.main(cx);
    main.dispatch_action(crate::app::actions::OpenAbout);
    cx.run_until_parked();
    // Without the switch for the new window this is the dialog of the old one,
    // and the form stays under it.
    open_it(cx);
    assert!(is_open(cx));
    let is_there = main.update(|_, cx| {
        crate::app::with_shared_shell(cx, |shell, cx| {
            let view = shell.main_view_for_test().expect("the new window");
            view.read(cx).has_unsaved_entry(cx)
        })
    });
    assert_eq!(is_there, Some(true), "it is still there");
}

// ------------------------------------------------------------ the pages --

/// Rule 5, with nothing but the keys.
#[gpui::test]
fn the_keyboard_comes_back_to_the_row(cx: &mut TestAppContext) {
    let _app = bench(cx);
    libraries::put(Some(LIST));
    open_it(cx);
    assert!(with(cx, |view, window, _| view.title.is_focused(window)));
    go(cx, &[3]);
    assert_eq!(page(cx), Page::Licenses);
    assert!(with(cx, |view, window, _| view.title.is_focused(window)));
    go(cx, &[4]);
    assert_eq!(page(cx), Page::Libraries);
    go(cx, &[1]);
    assert_eq!(page(cx), Page::Library(1));
    assert!(says(cx, "0.17.14, ISC"));
    press(cx, "escape");
    assert_eq!((page(cx), row(cx)), (Page::Libraries, Some(1)));
    press(cx, "escape");
    assert_eq!((page(cx), row(cx)), (Page::Licenses, Some(4)));
    press(cx, "escape");
    assert_eq!((page(cx), row(cx)), (Page::About, Some(3)));
    press(cx, "escape");
    assert!(!is_open(cx));
}

/// Held down, Escape would go back and then close the window. Return acts when
/// it is let go.
#[gpui::test]
fn an_escape_that_is_held_down_goes_back_once(cx: &mut TestAppContext) {
    let _app = bench(cx);
    open_it(cx);
    go(cx, &[3, 0]);
    press(cx, "escape");
    assert_eq!(page(cx), Page::Licenses);
    let again = KeyDownEvent {
        keystroke: Keystroke::parse("escape").expect("a key"),
        is_held: true,
        prefer_character_input: false,
    };
    for _ in 0..3 {
        see(cx).simulate_event(again.clone());
    }
    cx.run_until_parked();
    assert_eq!(page(cx), Page::Licenses);
    press(cx, "escape");
    assert_eq!(page(cx), Page::About);
}

#[gpui::test]
fn software_by_others_needs_its_list(cx: &mut TestAppContext) {
    let _app = bench(cx);
    for (list, rows) in [(None, 4), (Some("no list"), 4), (Some(LIST), 5)] {
        libraries::put(list);
        open_it(cx);
        go(cx, &[3]);
        assert_eq!(with(cx, |view, _, _| view.rows.len()), rows);
        assert_eq!(says(cx, "Software by others"), rows == 5);
        cx.update(close_in_front);
        cx.run_until_parked();
    }
}

/// The arrows go from row to row and stop at the ends. The long list comes
/// along.
#[gpui::test]
fn the_arrows_go_from_row_to_row(cx: &mut TestAppContext) {
    let _app = bench(cx);
    libraries::put(Some(&a_long_list()));
    open_it(cx);
    press(cx, "up");
    assert_eq!(row(cx), None);
    for expected in [0, 1, 2, 3, 3] {
        press(cx, "down");
        assert_eq!(row(cx), Some(expected));
    }
    press(cx, "enter");
    go(cx, &[4]);
    for _ in 0..40 {
        press(cx, "down");
    }
    assert_eq!(row(cx), Some(39));
    let scrolled = with(cx, |view, _, _| view.scrolls().offset().y);
    assert!(scrolled < px(-1000.), "{scrolled:?}");
    let shown = said(cx);
    assert!(shown.iter().any(|one| one.name.contains("lib-039")));
    // And it is where it was after a look at one of them.
    press(cx, "enter");
    press(cx, "escape");
    assert_eq!(row(cx), Some(39));
    assert_eq!(with(cx, |view, _, _| view.scrolls().offset().y), scrolled);
}

/// The wheel takes the row of the keyboard out of sight, and a list draws only
/// the rows that show. All keys go on, and the arrows from where they were.
#[gpui::test]
fn the_wheel_takes_no_key_away(cx: &mut TestAppContext) {
    let app = bench(cx);
    libraries::put(Some(&a_long_list()));
    open_it(cx);
    go(cx, &[3, 4]);
    press(cx, "down");
    press(cx, "down");
    assert!(shows_the_ring(cx));
    wheel(cx, -3000.);
    assert!(!shows_the_ring(cx) && has_the_keys_and_is_drawn(cx));
    press(cx, "cmd-l");
    assert!(!app.is_unlocked(cx));
    press(cx, "down");
    assert_eq!(row(cx), Some(2));
    assert!(shows_the_ring(cx));
    // A click beside the list, and the next arrow is there again.
    let title = see(cx).debug_bounds("fp-about-title").expect("the title");
    see(cx).simulate_click(title.center(), Modifiers::default());
    cx.run_until_parked();
    assert_eq!(row(cx), None);
    press(cx, "down");
    assert_eq!(row(cx), Some(2));
    wheel(cx, -3000.);
    press(cx, "escape");
    assert_eq!((page(cx), row(cx)), (Page::Licenses, Some(4)));

    // Tab comes to the row as well, wherever the list is.
    press(cx, "enter");
    wheel(cx, -3000.);
    press(cx, "tab");
    assert_eq!(row(cx), Some(0));
    assert!(shows_the_ring(cx));
}

/// A row of the long list opens with a click, with Return and with Space. A
/// Return that is held down since the page before opens none.
#[gpui::test]
fn a_library_opens(cx: &mut TestAppContext) {
    let _app = bench(cx);
    libraries::put(Some(&a_long_list()));
    open_it(cx);
    go(cx, &[3, 4]);
    press(cx, "down");
    let held = KeyDownEvent {
        keystroke: Keystroke::parse("enter").expect("a key"),
        is_held: true,
        prefer_character_input: false,
    };
    see(cx).simulate_event(held);
    cx.run_until_parked();
    assert_eq!(page(cx), Page::Libraries);
    for key in ["enter", "space"] {
        press(cx, key);
        assert_eq!(page(cx), Page::Library(0), "{key}");
        press(cx, "escape");
    }
    // The last one that is drawn, just below its upper edge.
    let last = see(cx).debug_bounds("fp-about-row").expect("a row");
    let place = last.origin + at(px(20.), px(2.));
    see(cx).simulate_click(place, Modifiers::default());
    cx.run_until_parked();
    let opened = match page(cx) {
        Page::Library(at) => at,
        other => panic!("{other:?}"),
    };
    assert!((5..15).contains(&opened), "{opened}");
    press(cx, "escape");
    assert_eq!((page(cx), row(cx)), (Page::Libraries, Some(opened)));
    assert!(shows_the_ring(cx));
}

/// Another text size makes the rows higher. The same ones show, also on the
/// page somebody comes back to.
#[gpui::test]
fn the_row_stays_with_another_text_size(cx: &mut TestAppContext) {
    let _app = bench(cx);
    libraries::put(Some(&a_long_list()));
    open_it(cx);
    go(cx, &[3, 4]);
    for _ in 0..80 {
        press(cx, "down");
    }
    for text_size in [TextSize::Large, TextSize::Standard] {
        settings::tests::make_the_text(cx, text_size);
        cx.run_until_parked();
        assert!(has_the_keys_and_is_drawn(cx));
        press(cx, "enter");
        assert_eq!(page(cx), Page::Library(79));
        let other = match text_size {
            TextSize::Large => TextSize::Standard,
            _ => TextSize::Large,
        };
        settings::tests::make_the_text(cx, other);
        cx.run_until_parked();
        press(cx, "escape");
        assert_eq!(row(cx), Some(79));
        assert!(shows_the_ring(cx));
        press(cx, "up");
        press(cx, "down");
        assert_eq!(row(cx), Some(79));
    }
}

/// The part of the page that showed does so with another text size, also when
/// somebody goes by the mouse.
#[gpui::test]
fn a_page_stays_where_it_is_with_another_text_size(cx: &mut TestAppContext) {
    let _app = bench(cx);
    libraries::put(Some(&a_long_list()));
    open_it(cx);
    go(cx, &[3, 4]);
    wheel(cx, -2000.);
    // The list measures its very first row wherever it is, so that one says
    // nothing.
    let first = |cx: &mut TestAppContext| {
        let said = said(cx);
        let rows = said.iter().filter(|one| one.name.starts_with("lib-"));
        let places = rows.filter_map(|one| one.place).map(|(at, _)| at);
        places.filter(|at| *at > 1).min().expect("a row")
    };
    let before = first(cx);
    assert!(before > 20, "{before}");
    settings::tests::make_the_text(cx, TextSize::Large);
    cx.run_until_parked();
    assert!(before.abs_diff(first(cx)) <= 1);
    // Not the topmost one: "Back" shows the row wherever it is, and that would
    // hide a page at the wrong place.
    let opened = before + 4;
    with(cx, |view, window, cx| {
        view.does(
            Does::Leads(opened, Leads::To(Page::Library(opened))),
            window,
            cx,
        );
    });
    settings::tests::make_the_text(cx, TextSize::Standard);
    cx.run_until_parked();
    let back = see(cx).debug_bounds("fp-start-back").expect("the way back");
    see(cx).simulate_click(back.center(), Modifiers::default());
    cx.run_until_parked();
    assert_eq!(page(cx), Page::Libraries);
    assert!(before.abs_diff(first(cx)) <= 1);
    assert_eq!(row(cx), Some(opened));
    assert!(!shows_the_ring(cx), "no key was pressed");
}

/// On a small display the rows can be under the edge. The page comes along with
/// the arrows, in both directions.
#[gpui::test]
fn the_page_comes_along_with_the_arrows(cx: &mut TestAppContext) {
    let _app = bench(cx);
    libraries::put(Some(LIST));
    for (rows, count) in [(&[][..], 4), (&[1], 2), (&[3], 5)] {
        open_it(cx);
        go(cx, rows);
        see(cx).simulate_resize(size(px(380.), px(330.)));
        cx.run_until_parked();
        assert!(with(cx, |view, _, _| view.scroll.max_offset().y > px(50.)));
        let down = std::iter::repeat_n("down", count);
        for (step, key) in down.chain(std::iter::repeat_n("up", count - 1)).enumerate() {
            press(cx, key);
            assert!(shows_the_ring(cx), "{rows:?}, step {step}");
        }
        // Before the first row is the version, under the name and on the line
        // for a report.
        if page(cx) != Page::Licenses {
            wheel(cx, -3000.);
            press(cx, "shift-tab");
            said(cx);
            let mut own = see(cx);
            let ring = own.debug_bounds("fp-focus-ring").expect("its ring");
            let page = own.debug_bounds("fp-about-page").expect("the page");
            assert!(ring.top() >= page.top(), "{rows:?}");
        }
        cx.update(close_in_front);
        cx.run_until_parked();
    }
}

#[gpui::test]
fn the_keys_scroll_a_license(cx: &mut TestAppContext) {
    let _app = bench(cx);
    open_it(cx);
    go(cx, &[3, 0]);
    let at = |cx: &mut TestAppContext| with(cx, |view, _, _| view.scroll.offset().y);
    assert_eq!(at(cx), px(0.));
    press(cx, "down");
    let line = at(cx);
    assert!(line < px(0.));
    press(cx, "pagedown");
    let further = at(cx);
    assert!(further < line * 4.);
    press(cx, "end");
    let end = at(cx);
    assert!(end < further);
    press(cx, "down");
    assert_eq!(at(cx), end);
    press(cx, "pageup");
    assert!(at(cx) > end);
    press(cx, "home");
    assert_eq!(at(cx), px(0.));
    // What fades at an end goes by where the text is, so it is never beyond.
    with(cx, |view, _, cx| {
        for (by, end) in [(px(1e6), -view.scroll.max_offset().y), (px(-1e6), px(0.))] {
            view.scroll_by(by, cx);
            assert_eq!(view.scroll.offset().y, end);
        }
    });
}

// ------------------------------------------------- what leaves the window --

/// Rule 4: the browser, and nothing about this Mac in the address.
#[gpui::test]
fn the_rows_lead_to_the_addresses_of_the_project(cx: &mut TestAppContext) {
    let _app = bench(cx);
    for (rows, address) in [
        (&[2][..], SOURCE_CODE),
        (&[1, 0], NEW_ISSUE),
        (&[1, 1], NEW_ADVISORY),
    ] {
        open_it(cx);
        go(cx, rows);
        assert_eq!(cx.opened_url().as_deref(), Some(address));
        assert!(is_open(cx), "it stays for whoever comes back");
        cx.update(close_in_front);
        cx.run_until_parked();
    }
}

/// VoiceOver knows before that a row leads out of the app.
#[gpui::test]
fn a_row_that_leads_out_is_a_link(cx: &mut TestAppContext) {
    let _app = bench(cx);
    open_it(cx);
    let first = said(cx);
    let source = first.iter().find(|one| one.name == "Source code, GitHub");
    let source = source.expect("the row");
    assert_eq!(source.role, gpui::Role::Link);
    assert_eq!(source.description, "Opens the browser");
    go(cx, &[1]);
    let report = said(cx);
    for (name, says) in [
        ("Something does not work, GitHub", "Everyone can read"),
        ("A security problem, GitHub", "Confidential."),
    ] {
        let way = report.iter().find(|one| one.name == name).expect("the way");
        assert_eq!(way.role, gpui::Role::Link);
        assert!(way.description.contains(says));
        assert!(way.description.ends_with("Opens the browser"));
    }
}

/// The page about this version is in the main window, so that one comes.
#[gpui::test]
fn whats_new_goes_on_in_the_main_window(cx: &mut TestAppContext) {
    let app = bench(cx);
    crate::news::RUNS.set(Some((1, 0, 0)));
    open_it(cx);
    go(cx, &[0]);
    assert!(!is_open(cx));
    assert_eq!(cx.windows(), [app.main]);
    let mut main = app.main(cx);
    assert!(main.debug_bounds("fp-news").is_some());
}

#[gpui::test]
fn the_version_can_be_copied(cx: &mut TestAppContext) {
    let _app = bench(cx);
    crate::news::RUNS.set(Some((1, 0, 2)));
    open_it(cx);
    let says_so = |cx: &mut TestAppContext| with(cx, |view, _, _| view.copied.is_some());
    for (key, waits) in [("cmd-c", false), ("tab", true)] {
        cx.update(|cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("before".into())));
        press(cx, key);
        if waits {
            assert_eq!(copied(cx).as_deref(), Some("before"));
            press(cx, "space");
        }
        assert_eq!(copied(cx).as_deref(), Some("FerrisPass 1.0.2, macOS 27.2"));
        assert!(says_so(cx));
        let read_out = said(cx);
        let read_out = heard::read_out(&read_out);
        assert!(read_out.iter().any(|(words, _)| *words == "Copied"));
        cx.executor().advance_clock(COPIED);
        cx.run_until_parked();
        assert!(!says_so(cx));
    }
    // Copied again meanwhile, it says so for the whole time again.
    press(cx, "cmd-c");
    cx.executor().advance_clock(COPIED / 2);
    press(cx, "cmd-c");
    cx.executor().advance_clock(COPIED / 2);
    cx.run_until_parked();
    assert!(says_so(cx));
    // The next page has the same line with a button of its own.
    go(cx, &[1]);
    assert_eq!(page(cx), Page::Report);
    assert!(!says_so(cx));
}

/// Anywhere else ⌘C is about what is selected, and does nothing without.
#[gpui::test]
fn a_part_of_a_license_can_be_copied(cx: &mut TestAppContext) {
    let _app = bench(cx);
    open_it(cx);
    go(cx, &[3, 3]);
    assert_eq!(page(cx), Page::License(Part::Lucide));
    cx.update(|cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("before".into())));
    press(cx, "cmd-c");
    assert_eq!(copied(cx).as_deref(), Some("before"));
    select_some_of_it(cx);
    press(cx, "cmd-c");
    let text = copied(cx).expect("a text");
    assert!(
        text.starts_with("ISC License\nCopyright (c) 2026 Lucide"),
        "{text}"
    );
    // The same place on another page is not selected.
    cx.update(|cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("before".into())));
    press(cx, "escape");
    press(cx, "up");
    press(cx, "enter");
    assert_eq!(page(cx), Page::License(Part::JetBrains));
    press(cx, "cmd-c");
    assert_eq!(copied(cx).as_deref(), Some("before"));
}

fn select_some_of_it(cx: &mut TestAppContext) {
    let mut own = see(cx);
    let first = own
        .debug_bounds("fp-about-paragraph-0")
        .expect("a paragraph");
    let from = first.origin + at(px(1.), px(6.));
    let to = first.origin + at(px(300.), px(34.));
    own.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    own.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    own.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
}

// ------------------------------------------------------- how it is drawn --

const SIZES: [(TextSize, (f32, f32)); 2] = [
    (TextSize::Standard, (380., 560.)),
    (TextSize::Large, (438., 646.)),
];

/// Every page that does not scroll by nature has room for all of it, in both
/// languages and text sizes, and the window has the size of the text at once.
#[gpui::test]
fn everything_has_its_room(cx: &mut TestAppContext) {
    let _app = bench(cx);
    libraries::put(Some(LIST));
    for language in [Language::English, Language::German] {
        shown_in::with(language, || {
            for (text_size, (width, height)) in SIZES {
                settings::tests::make_the_text(cx, text_size);
                open_it(cx);
                for rows in [&[][..], &[1], &[3]] {
                    go(cx, rows);
                    let mut own = see(cx);
                    let window = own.update(|window, _| window.viewport_size());
                    assert_eq!(window, size(px(width), px(height)));
                    let left = with(cx, |view, _, _| view.scroll.max_offset().y);
                    assert_eq!(left, px(0.), "{language:?} {rows:?}");
                    let sheet = own.debug_bounds("fp-start-sheet").expect("the sheet");
                    for part in ["fp-about-title", "fp-about-lead", "fp-about-row"] {
                        if let Some(part) = own.debug_bounds(part) {
                            assert!(part.left() >= sheet.left() + px(20.));
                            assert!(part.right() <= sheet.right() - px(20.));
                        }
                    }
                    if !rows.is_empty() {
                        press(cx, "escape");
                    }
                }
                cx.update(close_in_front);
                cx.run_until_parked();
            }
        });
    }
}

/// The settings are open beside it and make the text larger.
#[gpui::test]
fn the_window_follows_the_text_size(cx: &mut TestAppContext) {
    let _app = bench(cx);
    open_it(cx);
    go(cx, &[1]);
    settings::tests::make_the_text(cx, TextSize::Large);
    said(cx);
    let window = see(cx).update(|window, _| window.bounds().size);
    assert_eq!(window, size(px(438.), px(646.)));
    assert_eq!(page(cx), Page::Report);
    assert_eq!(on_display::fake::take_looked_at(), ["About FerrisPass"]);
}

/// macOS shows its name in the menu, and AppKit finds the window by it.
#[gpui::test]
fn its_name_follows_the_language(cx: &mut TestAppContext) {
    let _app = bench(cx);
    open_it(cx);
    shown_in::with(Language::German, || {
        said(cx);
        cx.run_until_parked();
        let name = see(cx).window_title();
        assert_eq!(name.as_deref(), Some("Über FerrisPass"));
        settings::tests::make_the_text(cx, TextSize::Large);
        said(cx);
        cx.run_until_parked();
        assert_eq!(on_display::fake::take_looked_at(), ["Über FerrisPass"]);
        assert_eq!(actions::menu_titles(cx)[1], "Ablage", "the menus as well");
    });
}

/// On a very small display the end of a page scrolls.
#[test]
fn it_is_not_larger_than_the_display() {
    let whole = size(px(438.), px(646.));
    for (room, expected) in [
        (None, whole),
        (Some(size(px(1280.), px(700.))), whole),
        (Some(size(px(1024.), px(600.))), size(px(438.), px(600.))),
    ] {
        assert_eq!(size_for(15., room), expected);
    }
}

/// The settings change the language beside it. It stays on its page and says it
/// in the other one.
#[gpui::test]
fn it_goes_on_in_another_language(cx: &mut TestAppContext) {
    let _app = bench(cx);
    open_it(cx);
    go(cx, &[1]);
    assert!(says(cx, "Report a problem"));
    shown_in::with(Language::German, || {
        assert!(says(cx, "Problem melden") && !says(cx, "Report a problem"));
        assert_eq!(page(cx), Page::Report);
    });
}

// ------------------------------------------------------- whatever is done --

#[derive(Clone, Copy, Debug)]
enum Step {
    Key(&'static str),
    Wheel(f32),
    Text(TextSize),
    Language(Language),
    Lock,
    Unlock,
    Wait,
}

fn steps() -> impl Strategy<Value = Vec<Step>> {
    let key = prop::sample::select(vec![
        "up",
        "down",
        "down",
        "down",
        "enter",
        "enter",
        "space",
        "tab",
        "shift-tab",
        "escape",
        "home",
        "end",
        "pagedown",
        "pageup",
        "cmd-c",
    ]);
    let step = prop_oneof![
        12 => key.prop_map(Step::Key),
        3 => prop::sample::select(vec![-3000., -200., 200., 3000.]).prop_map(Step::Wheel),
        1 => prop::sample::select(SIZES.map(|(size, _)| size).to_vec()).prop_map(Step::Text),
        1 => prop::sample::select(vec![Language::English, Language::German])
            .prop_map(Step::Language),
        1 => Just(Step::Lock),
        1 => Just(Step::Unlock),
        2 => Just(Step::Wait),
    ];
    prop::collection::vec(step, 1..40)
}

/// Whatever is done, what has the keyboard is drawn, "Back" leads to the first
/// page in the end, nothing about a vault is said, and nothing here locks or
/// unlocks one.
#[gpui::test]
fn whatever_is_pressed_it_keeps_its_promises(cx: &mut TestAppContext) {
    let app = bench(cx);
    libraries::put(Some(&a_long_list()));
    let mut runner = proptest::test_runner::TestRunner::new(ProptestConfig {
        cases: 24,
        failure_persistence: None,
        ..ProptestConfig::default()
    });
    let mut all = Vec::new();
    for _ in 0..24 {
        let tree = steps().new_tree(&mut runner).expect("steps");
        all.push(proptest::strategy::ValueTree::current(&tree));
    }
    for (case, steps) in all.into_iter().enumerate() {
        settings::tests::make_the_text(cx, TextSize::Standard);
        open_it(cx);
        // The long list is far away for keys that are pressed at random.
        if case % 2 == 1 {
            go(cx, &[3, 4]);
        }
        let mut unlocked = app.is_unlocked(cx);
        let mut language = Language::English;
        for step in steps {
            if let Step::Language(another) = step {
                language = another;
            }
            shown_in::with(language, || {
                if !is_open(cx) {
                    open_it(cx);
                }
                do_it(&app, cx, step, &mut unlocked);
                assert_eq!(app.is_unlocked(cx), unlocked, "case {case}, {step:?}");
                if is_open(cx) {
                    keeps_its_promises(cx, &format!("case {case}, {step:?}"));
                }
            });
        }
        cx.update(|cx| {
            let own = cx.try_global::<AboutWindow>().map(|open| open.0);
            if let Some(own) = own {
                let _ = own.update(cx, |_, window, cx| close(window, cx));
            }
        });
        cx.run_until_parked();
    }
}

fn do_it(app: &Bench, cx: &mut TestAppContext, step: Step, unlocked: &mut bool) {
    match step {
        Step::Key(key) => press(cx, key),
        Step::Wheel(by) => wheel(cx, by),
        Step::Text(text_size) => settings::tests::make_the_text(cx, text_size),
        Step::Language(_) => drop(said(cx)),
        Step::Lock => {
            cx.update(|cx| {
                menubar::lock_all(cx);
            });
            *unlocked = false;
        }
        Step::Unlock if !*unlocked => {
            app.unlock(cx);
            *unlocked = true;
        }
        Step::Unlock => {}
        Step::Wait => cx.executor().advance_clock(COPIED),
    }
    cx.run_until_parked();
}

fn keeps_its_promises(cx: &mut TestAppContext, when: &str) {
    assert!(has_the_keys_and_is_drawn(cx), "{when}");
    let pages = with(cx, |view, _, _| view.before.len());
    let expected = match page(cx) {
        Page::About => 0,
        Page::Report | Page::Licenses => 1,
        Page::License(_) | Page::Libraries => 2,
        Page::Library(_) => 3,
    };
    assert_eq!(pages, expected, "{when}");
    assert!(!says(cx, "Work"), "{when}");
    let name = with(cx, |view, _, _| view.name.now().clone());
    assert_eq!(name, title(), "{when}");
}

/// He looks at the pointer and turns his key after a click. In the first start
/// he waves as soon as the pointer is on him.
#[gpui::test]
fn a_click_on_ferris_turns_his_key(cx: &mut TestAppContext) {
    use crate::ui::ds::components::ferris::drawings;

    bench(cx);
    cx.update(|cx| cx.set_reduce_motion(false));
    open_it(cx);
    see(cx).update(|window, _| window.activate_window());
    cx.run_until_parked();
    assert!(crate::ui::ds::components::FerrisMoment::at_home("").rests_there());
    let later = |cx: &mut TestAppContext| {
        cx.executor().advance_clock(Duration::from_millis(200));
        cx.run_until_parked();
        let asked = see(cx).update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        asked
    };
    let him = see(cx).debug_bounds("fp-ferris").expect("he is there");
    see(cx).simulate_mouse_move(him.center(), None, Modifiers::default());
    cx.run_until_parked();
    later(cx);
    later(cx);
    drawings::take();
    assert_eq!(
        (later(cx), drawings::take()),
        (0, 0),
        "the pointer is on him"
    );
    see(cx).simulate_click(him.center(), Modifiers::default());
    cx.run_until_parked();
    assert!(later(cx) > 0 && drawings::take() > 0, "and now a click");
}
