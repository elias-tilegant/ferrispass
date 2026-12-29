//! What the parts of the settings promise: what VoiceOver reads, which keys
//! they take, where they stand and what moves.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use gpui::accesskit::{Live, Toggled};
use gpui::{
    AnyElement, App, Bounds, FocusHandle, InteractiveElement as _, IntoElement as _, KeyDownEvent,
    KeyUpEvent, Keystroke, Modifiers, MouseButton, ParentElement as _, Pixels, Role, ScrollHandle,
    SharedString, Styled as _, TestAppContext, VisualTestContext, Window, div, px,
};

use super::super::main_window::{QuietVerb, heard};
use super::super::{Button, probe};
use super::*;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::motion::{self, Input};
use crate::ui::ds::tokens::{TEXT_SIZE_LARGE, TEXT_SIZE_STANDARD};

/// What a control in a test holds, and what it was asked for.
type Held<T> = Rc<Cell<T>>;

/// A window with text of the standard size that shows what `build` returns.
fn window(
    cx: &mut TestAppContext,
    build: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
) -> &mut VisualTestContext {
    window_at(TEXT_SIZE_STANDARD, cx, build)
}

fn window_at(
    text_size: f32,
    cx: &mut TestAppContext,
    build: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
) -> &mut VisualTestContext {
    let cx = probe::window(cx, move |window, cx| {
        window.set_rem_size(px(text_size));
        build(window, cx)
    });
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

fn at(cx: &mut VisualTestContext, part: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(part)
        .unwrap_or_else(|| panic!("{part} is not drawn"))
}

/// Presses Tab. While nothing has the focus it goes to the first stop.
fn tab(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("tab");
    draw(cx);
}

fn click(cx: &mut VisualTestContext, part: &'static str) {
    let place = at(cx, part).center();
    cx.update(|_, cx| motion::note_input(Input::Pointer, cx));
    cx.simulate_click(place, Modifiers::default());
}

fn press(cx: &mut VisualTestContext, key: &str) {
    cx.update(|_, cx| motion::note_input(Input::Keyboard, cx));
    heard::press(cx, key);
    draw(cx);
}

/// The repeats that macOS sends while `key` is held down.
fn hold(cx: &mut VisualTestContext, key: &str) {
    let event = KeyDownEvent {
        keystroke: Keystroke::parse_with_os(key, gpui::OperatingSystem::Mac).expect("a key"),
        is_held: true,
        prefer_character_input: false,
    };
    for _ in 0..3 {
        cx.simulate_event(event.clone());
        draw(cx);
    }
}

/// `key` comes up again.
fn let_go(cx: &mut VisualTestContext, key: &str) {
    let keystroke = Keystroke::parse_with_os(key, gpui::OperatingSystem::Mac).expect("a key");
    cx.simulate_event(KeyUpEvent { keystroke });
    draw(cx);
}

fn words<const N: usize>(words: [&'static str; N]) -> [SharedString; N] {
    words.map(SharedString::from)
}

/// `row` on a page as wide as the sheet of the settings.
fn on_a_page(row: OptionRow, scroll: &ScrollHandle) -> AnyElement {
    let page = OptionPage::new("page", "General", scroll);
    div()
        .w(px(584.))
        .h(px(400.))
        .child(page.group(OptionGroup::new("group", "Start").row(row)))
        .into_any_element()
}

// What VoiceOver reads.

/// A switch is called what its option is called, and not "switch", and the
/// sentence of the row is its description. The words of the row are no text
/// beside it, or they would be read twice.
#[gpui::test]
fn a_switch_has_the_words_of_its_row(cx: &mut TestAppContext) {
    let said = heard::of(cx, |_, _| {
        let flips = |on| Toggle::new("flips", on).on_flip(|_, _, _| {});
        div()
            .child(
                OptionRow::new("login", "Open at login")
                    .about("Your vaults stay locked.")
                    .control(flips(true)),
            )
            .child(
                OptionRow::new("personal", "Personal")
                    .control(flips(false).name("Touch ID for Personal")),
            )
            .into_any_element()
    });
    assert_eq!(
        heard::names(&said),
        ["Open at login", "Touch ID for Personal"]
    );
    assert!(said.iter().all(|node| node.role == Role::Switch));
    assert!(said.iter().all(|node| node.pressable));
    assert_eq!(said[0].description, "Your vaults stay locked.");
    assert_eq!(
        [said[0].toggled, said[1].toggled],
        [Some(Toggled::True), Some(Toggled::False)]
    );
}

/// What nobody can operate says so, with the sentence of its row, and offers
/// no press.
#[gpui::test]
fn what_does_not_work_says_so(cx: &mut TestAppContext) {
    let two = || words(["Standard", "Large"]);
    let said = heard::of(cx, move |_, _| {
        let row = |id: &'static str| OptionRow::new(id, "An option").about("Needs macOS 27.");
        let keys = RecorderShows::Nothing("No shortcut".into());
        div()
            .child(row("a").control(Toggle::new("switch", false)))
            .child(row("b").control(Segments::new("size", two(), 0)))
            .child(row("c").control(Pick::new("pick", two(), 0)))
            .child(row("d").control(Recorder::new("keys", keys, "Change shortcut")))
            .child(OptionRow::new("e", "Text size").control(Segments::new("alone", two(), 0)))
            .into_any_element()
    });
    let off = crate::tr!("a11y.not_available");
    let controls = said.iter().filter(|node| node.role != Role::RadioButton);
    let says: Vec<_> = controls.map(|node| node.description.clone()).collect();
    let whole = format!("{off}. Needs macOS 27.");
    assert_eq!(says, [&*whole, &*whole, &*whole, &*whole, &*off]);
    assert!(said.iter().all(|node| !node.pressable), "{said:?}");
}

/// Each group of choices is one of radio buttons, with the name of the option.
#[gpui::test]
fn choices_are_radio_buttons(cx: &mut TestAppContext) {
    let said = heard::of(cx, |_, cx| {
        let teal = cx.ds().colors.team_teal.hsla;
        let row = OptionRow::new("a", "Text size").about("For all windows.");
        let color = OptionRow::new("b", "Dot at every entry");
        let dots = ColorDots::new("dots", [("Teal".into(), teal), ("Moss".into(), teal)], 1);
        div()
            .child(row.control(
                Segments::new("size", words(["Standard", "Large"]), 0).on_choose(|_, _, _| {}),
            ))
            .child(color.control(dots.name("Color of the vault").on_choose(|_, _, _| {})))
            .child(
                LookPicker::new("look", "Appearance", words(["System", "Light", "Dark"]), 2)
                    .on_choose(|_, _, _| {}),
            )
            .child(
                ChoiceRows::new("order", "Order", words(["Usual", "Own"]), 0)
                    .on_choose(|_, _, _| {}),
            )
            .into_any_element()
    });
    let groups: Vec<_> = said
        .iter()
        .filter(|node| node.role == Role::RadioGroup)
        .map(|node| (node.name.as_str(), node.description.as_str()))
        .collect();
    assert_eq!(
        groups,
        [
            ("Text size", "For all windows."),
            ("Color of the vault", ""),
            ("Appearance", ""),
            ("Order", ""),
        ]
    );
    let choices: Vec<_> = said
        .iter()
        .filter(|node| node.role == Role::RadioButton)
        .map(|node| (node.name.as_str(), node.toggled, node.place))
        .collect();
    let (yes, no) = (Some(Toggled::True), Some(Toggled::False));
    assert_eq!(
        choices,
        [
            ("Standard", yes, Some((1, 2))),
            ("Large", no, Some((2, 2))),
            ("Teal", no, Some((1, 2))),
            ("Moss", yes, Some((2, 2))),
            ("System", no, Some((1, 3))),
            ("Light", no, Some((2, 3))),
            ("Dark", yes, Some((3, 3))),
            ("Usual", yes, Some((1, 2))),
            ("Own", no, Some((2, 2))),
        ]
    );
}

/// A pick says what is chosen and what holds, also in a sentence, where the
/// words around it are no name.
#[gpui::test]
fn a_pick_says_what_is_chosen(cx: &mut TestAppContext) {
    let said = heard::of(cx, |_, _| {
        let pick = |id: &'static str, at| {
            Pick::new(id, words(["4 minutes", "1 hour"]), at).on_choose(|_, _, _| {})
        };
        let sentence = PickSentence::new()
            .words("After")
            .pick(pick("after", 0).name("Time until locking"))
            .words("without input");
        div()
            .child(
                OptionRow::new("a", "Get changes")
                    .about("For all vaults.")
                    .control(pick("often", 1)),
            )
            .child(
                OptionRow::sentence("b", "After 4 minutes without input", sentence)
                    .about("Keys in other apps don't count."),
            )
            .into_any_element()
    });
    // The words around a pick are read with their group, and what follows
    // from them too.
    let whole = "After 4 minutes without input. Keys in other apps don't count.";
    assert_eq!(
        heard::names(&said),
        ["Get changes", whole, "Time until locking"]
    );
    assert_eq!(said[1].role, Role::Group);
    assert_eq!(said[0].description, "For all vaults.");
    assert_eq!([&*said[0].value, &*said[2].value], ["1 hour", "4 minutes"]);
    for node in [&said[0], &said[2]] {
        assert_eq!((node.role, node.expanded), (Role::ComboBox, Some(false)));
    }
}

/// Where the words belong to no control they are a text, whole and once.
#[gpui::test]
fn a_row_with_verbs_reads_its_words(cx: &mut TestAppContext) {
    let said = heard::of(cx, |_, _| {
        div()
            .child(
                OptionRow::new("sync", "Up to date, 10:42")
                    .sign(RowSign::Good)
                    .about("With iCloud Drive.")
                    .verb(QuietVerb::new("ends", "Disconnect …"))
                    .verb(QuietVerb::new("syncs", "Sync now")),
            )
            .child(OptionRow::new("loads", "Getting version 1.1").doing("42 %"))
            .child(OptionRow::new("key", "Key file").file("personal.keyx"))
            .into_any_element()
    });
    let texts: Vec<_> = said
        .iter()
        .filter(|node| node.role == Role::Label)
        .map(|node| node.value.as_str())
        .collect();
    assert_eq!(
        texts,
        [
            "Up to date, 10:42. With iCloud Drive.",
            "Getting version 1.1, 42 %",
            "Key file personal.keyx",
        ]
    );
    let verbs: Vec<_> = said
        .iter()
        .filter(|node| node.role == Role::Button)
        .map(|node| node.name.as_str())
        .collect();
    assert_eq!(verbs, ["Disconnect …", "Sync now"]);
}

/// The page has a heading, and each group its word.
#[gpui::test]
fn a_page_has_a_heading_and_groups(cx: &mut TestAppContext) {
    let scroll = ScrollHandle::new();
    let said = heard::of(cx, move |_, _| {
        OptionPage::new("page", "Personal", &scroll)
            .under(None, "12 entries")
            .group(OptionGroup::new("file", "File").row(OptionRow::new("a", "personal.kdbx")))
            .group(OptionGroup::new("end", "").row(OptionRow::new("b", "Do not show it")))
            .into_any_element()
    });
    let said: Vec<_> = said
        .iter()
        .map(|node| (node.role, node.name.as_str(), node.value.as_str()))
        .collect();
    assert_eq!(
        said,
        [
            (Role::Heading, "Personal", ""),
            (Role::Label, "", "12 entries"),
            (Role::Group, "File", ""),
            (Role::Label, "", "personal.kdbx"),
            (Role::Label, "", "Do not show it"),
        ]
    );
}

/// What became of an option is read out by itself: at once when it was
/// refused, and otherwise when VoiceOver is done.
#[gpui::test]
fn a_note_is_read_out(cx: &mut TestAppContext) {
    let said = heard::of(cx, |_, _| {
        div()
            .child(RowNote::new("a", NoteSign::Good, "It worked."))
            .child(RowNote::new("b", NoteSign::Bad, "It copies in every app.").then("Esc cancels."))
            .child(RowNote::new("c", NoteSign::Try, "Try it."))
            .child(RowNote::new(
                "d",
                NoteSign::Attention,
                "Something is missing.",
            ))
            .into_any_element()
    });
    assert_eq!(
        heard::read_out(&said),
        [
            ("It worked.", Live::Polite),
            ("It copies in every app. Esc cancels.", Live::Assertive),
            ("Try it.", Live::Polite),
            ("Something is missing.", Live::Polite),
        ]
    );
}

/// The keys are pictures, so the field says them in words, and it says that it
/// listens now.
#[gpui::test]
fn a_shortcut_is_said_in_words(cx: &mut TestAppContext) {
    let said = heard::of(cx, |_, _| {
        let field = |id: &'static str, shows| {
            Recorder::new(id, shows, "Change shortcut, Command P")
                .on_record(|_, _, _| {})
                .on_remove("Remove shortcut", |_, _, _| {})
        };
        div()
            .child(field("a", RecorderShows::Keys(words(["⌘", "P"]).into())))
            .child(field(
                "b",
                RecorderShows::Listening("Press the new keys".into()),
            ))
            .into_any_element()
    });
    // Nothing can be removed while it listens: the keys go to it.
    assert_eq!(
        heard::names(&said),
        [
            "Change shortcut, Command P",
            "Remove shortcut",
            "Change shortcut, Command P",
            ""
        ]
    );
    assert_eq!(
        heard::read_out(&said),
        [("Press the new keys", Live::Polite)]
    );
}

fn asks(focus: &FocusHandle, did: &Rc<RefCell<Vec<&'static str>>>) -> Question {
    let does = |what: &'static str| {
        let did = did.clone();
        move |_: &gpui::ClickEvent, _: &mut Window, _: &mut App| did.borrow_mut().push(what)
    };
    Question::new("asks", focus, "The file stays.")
        .compare([
            ("Here".into(), "64 MiB".into()),
            ("There".into(), "256 MiB".into()),
        ])
        .more("Sync waits until then.")
        .verb("Disconnect", does("ends"))
        .cancel("Cancel", does("goes back"))
}

/// The question is one group that says all of it, and its answers are buttons.
#[gpui::test]
fn a_question_says_all_of_it(cx: &mut TestAppContext) {
    let focus = cx.update(|cx| cx.focus_handle());
    let said = heard::of(cx, move |_, _| {
        asks(&focus, &Rc::default()).into_any_element()
    });
    assert_eq!(said[0].role, Role::Group);
    assert_eq!(
        heard::names(&said),
        [
            "The file stays. Here: 64 MiB. There: 256 MiB. Sync waits until then.",
            "Cancel"
        ],
    );
    // The keyboard goes past the group to its answer.
    assert_eq!(said[1].description, said[0].name);
}

// What the keys and the pointer do.

/// A switch asks for the other value with a click, Space and Return. The page
/// owns the value.
#[gpui::test]
fn a_switch_asks_for_the_other_value(cx: &mut TestAppContext) {
    let (on, asked) = (Held::new(Cell::new(false)), Rc::new(RefCell::new(vec![])));
    let after = cx.update(|cx| cx.focus_handle());
    let (holds, log) = (on.clone(), asked.clone());
    let cx = window(cx, move |_, _| {
        let log = log.clone();
        let toggle = Toggle::new("login", holds.get()).name("Open at login");
        div()
            .p(px(20.))
            .flex()
            .child(toggle.on_flip(move |to, _, _| log.borrow_mut().push(to)))
            .child(div().id("after").track_focus(&after.clone().tab_stop(true)))
            .into_any_element()
    });
    probe::assert_keyboard_focus_ring(cx, "fp-toggle");
    assert_eq!(asked.take(), [true], "the click of the check before");
    press(cx, "space");
    press(cx, "enter");
    assert_eq!(asked.take(), [true, true], "it does not turn by itself");
    on.set(true);
    draw(cx);
    click(cx, "fp-toggle");
    assert_eq!(asked.take(), [false]);
}

/// A switch without a handler is no stop for Tab and takes no click.
#[gpui::test]
fn a_switch_that_is_off_for_good_is_no_stop(cx: &mut TestAppContext) {
    let cx = window(cx, |_, _| {
        div()
            .p(px(20.))
            .flex()
            .child(Toggle::new("login", true).name("Open at login"))
            .into_any_element()
    });
    tab(cx);
    assert_eq!(cx.debug_bounds("fp-focus-ring"), None);
}

/// A group of choices is one stop. The arrows take the choice beside and stop
/// at the ends, a click takes any, and the ring shows for the keys only.
#[gpui::test]
fn the_arrows_choose_in_every_group(cx: &mut TestAppContext) {
    type Build = fn(usize, &App, Rc<dyn Fn(usize)>) -> AnyElement;
    let groups: [(&str, &str, Build); 4] = [
        ("segments", "fp-segment-0", |at, _, takes| {
            OptionRow::new("a", "Text size")
                .control(
                    Segments::new("size", words(["One", "Two", "Three"]), at)
                        .on_choose(move |to, _, _| takes(to)),
                )
                .into_any_element()
        }),
        ("dots", "fp-color-0", |at, cx, takes| {
            let teal = cx.ds().colors.team_teal.hsla;
            let dots = words(["Teal", "Plum", "Moss"]).map(|name| (name, teal));
            OptionRow::new("a", "Color")
                .control(ColorDots::new("dots", dots, at).on_choose(move |to, _, _| takes(to)))
                .into_any_element()
        }),
        ("rows", "fp-choice-0", |at, _, takes| {
            ChoiceRows::new("order", "Order", words(["Usual", "Name only", "Own"]), at)
                .on_choose(move |to, _, _| takes(to))
                .into_any_element()
        }),
        ("looks", "fp-look-0", |at, _, takes| {
            LookPicker::new("look", "Appearance", words(["System", "Light", "Dark"]), at)
                .on_choose(move |to, _, _| takes(to))
                .into_any_element()
        }),
    ];
    for (what, first, build) in groups {
        let holds = Held::new(Cell::new(1));
        let state = holds.clone();
        let cx = window(cx, move |_, cx| {
            let takes = state.clone();
            div()
                .p(px(20.))
                .w(px(400.))
                .child(build(state.get(), cx, Rc::new(move |to| takes.set(to))))
                .into_any_element()
        });
        tab(cx);
        let stop = cx.update(|window, cx| window.focused(cx));
        assert!(stop.is_some(), "{what}");
        assert!(cx.debug_bounds("fp-focus-ring").is_some(), "{what}");
        let mut went = Vec::new();
        for key in ["right", "down", "left", "up", "up", "end", "home"] {
            press(cx, key);
            went.push(holds.get());
        }
        assert_eq!(went, [2, 2, 1, 0, 0, 2, 0], "{what}");
        tab(cx);
        let next = cx.update(|window, cx| window.focused(cx));
        assert_eq!(next, stop, "{what} has one stop, so Tab comes back to it");
        holds.set(2);
        draw(cx);
        click(cx, first);
        draw(cx);
        assert_eq!(holds.get(), 0, "{what}");
        assert_eq!(cx.debug_bounds("fp-focus-ring"), None, "{what}: a click");
    }
}

/// A pick opens with a click, Space, Return and the arrows, and closes with a
/// choice, Escape and a click beside it. The focus goes back to its word.
#[gpui::test]
fn a_pick_opens_and_closes(cx: &mut TestAppContext) {
    let holds = Held::new(Cell::new(1));
    let state = holds.clone();
    let cx = window(cx, move |_, _| {
        let takes = state.clone();
        let pick = Pick::new(
            "often",
            words(["5 minutes", "15 minutes", "1 hour"]),
            state.get(),
        )
        .on_choose(move |to, _, _| takes.set(to));
        div()
            .size_full()
            .p(px(40.))
            .child(OptionRow::new("a", "Get changes").control(pick))
            .into_any_element()
    });
    tab(cx);
    let word = cx.update(|window, cx| window.focused(cx));
    let open = |cx: &mut VisualTestContext| cx.debug_bounds("fp-drop-list").is_some();
    for key in ["space", "enter", "up", "down"] {
        assert!(!open(cx), "before {key}");
        press(cx, key);
        assert!(open(cx), "{key} opens it");
        assert_ne!(cx.update(|window, cx| window.focused(cx)), word);
        press(cx, "escape");
        assert!(!open(cx), "Escape closes it");
        assert_eq!(cx.update(|window, cx| window.focused(cx)), word);
        assert_eq!(holds.get(), 1, "nothing was chosen");
    }
    // The mark begins on the one that holds.
    press(cx, "space");
    press(cx, "down");
    press(cx, "enter");
    assert_eq!((holds.get(), open(cx)), (2, false));
    assert_eq!(cx.update(|window, cx| window.focused(cx)), word);

    click(cx, "fp-pick");
    draw(cx);
    assert!(open(cx));
    cx.simulate_click(gpui::point(px(4.), px(300.)), Modifiers::default());
    draw(cx);
    assert!(!open(cx), "a click beside it closes it");
    assert_eq!(holds.get(), 2);
}

/// What a test about an open list holds.
struct OnePick {
    works: Held<bool>,
    count: Held<usize>,
    holds: Held<usize>,
    /// The keys that got past the pick.
    past: Rc<RefCell<Vec<String>>>,
    elsewhere: FocusHandle,
}

/// A window with one pick of up to three values, and its list open.
fn an_open_list(cx: &mut TestAppContext) -> (OnePick, &mut VisualTestContext) {
    let pick = OnePick {
        works: Held::new(Cell::new(true)),
        count: Held::new(Cell::new(3)),
        holds: Held::new(Cell::new(1)),
        past: Rc::default(),
        elsewhere: cx.update(|cx| cx.focus_handle()),
    };
    let (works, count, holds) = (pick.works.clone(), pick.count.clone(), pick.holds.clone());
    let (past, elsewhere) = (pick.past.clone(), pick.elsewhere.clone());
    let cx = window(cx, move |_, _| {
        let (takes, hears) = (holds.clone(), past.clone());
        let labels = words(["5 minutes", "15 minutes", "1 hour"]);
        let often = Pick::new(
            "often",
            labels.into_iter().take(count.get()),
            holds.get().min(count.get() - 1),
        );
        let often = if works.get() {
            often.on_choose(move |to, _, _| takes.set(to))
        } else {
            often
        };
        div()
            .size_full()
            .p(px(40.))
            .on_key_down(move |press, _, _| {
                hears.borrow_mut().push(press.keystroke.key.clone());
            })
            .child(OptionRow::new("a", "Get changes").control(often))
            .child(
                div()
                    .id("else")
                    .track_focus(&elsewhere.clone().tab_stop(true)),
            )
            .into_any_element()
    });
    tab(cx);
    press(cx, "space");
    pick.past.take();
    assert!(cx.debug_bounds("fp-drop-list").is_some());
    (pick, cx)
}

/// A pick that is switched off while its list is open closes for good and has
/// the focus itself: a list nobody opened would lie over the page with no way
/// out of it.
#[gpui::test]
fn a_pick_that_is_switched_off_closes_for_good(cx: &mut TestAppContext) {
    let (pick, cx) = an_open_list(cx);
    pick.works.set(false);
    draw(cx);
    assert_eq!(cx.debug_bounds("fp-drop-list"), None);
    pick.works.set(true);
    draw(cx);
    assert_eq!(cx.debug_bounds("fp-drop-list"), None, "nobody opened it");
    press(cx, "space");
    assert!(
        cx.debug_bounds("fp-drop-list").is_some(),
        "its word has the focus"
    );
}

/// The mark stays on a row when the list gets shorter under it.
#[gpui::test]
fn the_mark_stays_in_a_list_that_gets_shorter(cx: &mut TestAppContext) {
    let (pick, cx) = an_open_list(cx);
    press(cx, "end");
    pick.count.set(2);
    draw(cx);
    let (mark, last) = (at(cx, "fp-drop-mark"), at(cx, "fp-drop-row-1"));
    assert_eq!(mark, last);
}

/// A list that is closed from beside it gives the focus back only if it still
/// had it.
#[gpui::test]
fn a_list_that_closes_takes_no_focus(cx: &mut TestAppContext) {
    let (pick, cx) = an_open_list(cx);
    cx.update(|window, cx| window.focus(&pick.elsewhere, cx));
    draw(cx);
    cx.simulate_click(gpui::point(px(4.), px(300.)), Modifiers::default());
    draw(cx);
    assert_eq!(cx.debug_bounds("fp-drop-list"), None);
    assert!(cx.update(|window, _| pick.elsewhere.is_focused(window)));
}

/// A key that is held goes on with the mark. It opens, takes and closes
/// nothing, and it is not for the page either.
#[gpui::test]
fn a_held_key_opens_and_takes_nothing(cx: &mut TestAppContext) {
    let (pick, cx) = an_open_list(cx);
    let open = |cx: &mut VisualTestContext| cx.debug_bounds("fp-drop-list").is_some();
    for key in ["space", "enter", "escape", "tab"] {
        hold(cx, key);
        assert!(open(cx), "{key} is held since before the list");
    }
    hold(cx, "up");
    // It is taken as the key goes down, and the word has the rest of it.
    cx.simulate_keystrokes("space");
    draw(cx);
    assert_eq!((pick.holds.get(), open(cx)), (0, false));
    for key in ["space", "enter"] {
        hold(cx, key);
        let_go(cx, key);
        assert!(!open(cx), "{key} opens it again");
    }
    for key in ["up", "down"] {
        hold(cx, key);
        assert!(!open(cx), "{key}");
    }
    assert!(pick.past.borrow().is_empty(), "{:?}", pick.past);
    press(cx, "space");
    assert!(open(cx), "the next press does");
}

/// The list is not cut off by the page it hangs over, and keeps clear of the
/// edge of the window, however near its word stands to it.
#[gpui::test]
fn the_list_of_a_pick_stays_in_the_window(cx: &mut TestAppContext) {
    for below in (100..200).step_by(4) {
        let scroll = ScrollHandle::new();
        let cx = window(cx, move |_, _| {
            let labels = words(["every 5 minutes", "every 15 minutes", "every hour", "never"]);
            let pick = Pick::new("often", labels, 0).on_choose(|_, _, _| {});
            let row = OptionRow::new("a", "Get changes").control(pick);
            let page = div().h(px(below as f32)).child(on_a_page(row, &scroll));
            div()
                .size_full()
                .flex()
                .flex_col()
                .justify_end()
                .items_end()
                .child(page)
                .into_any_element()
        });
        click(cx, "fp-pick");
        draw(cx);
        let window = cx.update(|window, _| window.viewport_size());
        let list = at(cx, "fp-drop-list");
        assert!(list.right() <= window.width - px(8.), "{below}: {list:?}");
        assert!(list.bottom() <= window.height - px(8.), "{below}: {list:?}");
        assert!(list.size.height > px(4. * 26.), "all of it: {list:?}");
    }
}

/// The tool at the end of the field takes the shortcut away and does not make
/// it listen. Everywhere else the field does.
#[gpui::test]
fn a_recorder_listens_and_forgets(cx: &mut TestAppContext) {
    let did = Rc::new(RefCell::new(Vec::new()));
    let log = did.clone();
    let cx = window(cx, move |_, _| {
        let (records, removes) = (log.clone(), log.clone());
        let keys = RecorderShows::Keys(words(["⌃", "⌥", "⌘", "P"]).into());
        div()
            .p(px(20.))
            .flex()
            .child(
                Recorder::new("keys", keys, "Change shortcut")
                    .on_record(move |_, _, _| records.borrow_mut().push("listens"))
                    .on_remove("Remove shortcut", move |_, _, _| {
                        removes.borrow_mut().push("forgets")
                    }),
            )
            .into_any_element()
    });
    click(cx, "fp-caps");
    assert_eq!(did.take(), ["listens"], "on the keys");
    click(cx, "fp-tool");
    assert_eq!(did.take(), ["forgets"]);
    tab(cx);
    press(cx, "space");
    assert_eq!(did.take(), ["listens"], "the field is the first stop");
    tab(cx);
    press(cx, "space");
    assert_eq!(did.take(), ["forgets"], "and its tool the second");
}

/// A press that began on the tool is not one on the field under it, wherever
/// it ends.
#[gpui::test]
fn a_press_on_the_tool_never_listens(cx: &mut TestAppContext) {
    let did = Rc::new(RefCell::new(Vec::new()));
    let log = did.clone();
    let cx = window(cx, move |_, _| {
        let (records, removes) = (log.clone(), log.clone());
        let keys = RecorderShows::Keys(words(["⌃", "⌥", "⌘", "P"]).into());
        let field = Recorder::new("keys", keys, "Change shortcut")
            .on_record(move |_, _, _| records.borrow_mut().push("listens"))
            .on_remove("Remove shortcut", move |_, _, _| {
                removes.borrow_mut().push("forgets")
            });
        div().p(px(20.)).flex().child(field).into_any_element()
    });
    let (tool, keys) = (at(cx, "fp-tool").center(), at(cx, "fp-caps").center());
    let none = Modifiers::default();
    cx.simulate_mouse_down(tool, MouseButton::Left, none);
    cx.simulate_mouse_up(keys, MouseButton::Left, none);
    assert!(did.borrow().is_empty(), "{did:?}");
    cx.simulate_mouse_down(keys, MouseButton::Left, none);
    cx.simulate_mouse_up(tool, MouseButton::Left, none);
    assert!(!did.borrow().contains(&"forgets"), "{did:?}");
}

/// While the field listens it has the ring of the focus, and with keys it does
/// not take the ring says so. It does not jump with the words.
#[gpui::test]
fn a_recorder_shows_that_it_listens(cx: &mut TestAppContext) {
    let shows = [
        (RecorderShows::Keys(words(["⌘", "P"]).into()), false),
        (RecorderShows::Nothing("No shortcut".into()), false),
        (RecorderShows::Listening("Press".into()), true),
        (RecorderShows::Refused(words(["⌘", "C"]).into()), true),
    ];
    for (shows, ring) in shows {
        let what = format!("{shows:?}");
        let listening = matches!(shows, RecorderShows::Listening(_));
        let cx = window(cx, move |_, _| {
            let field = Recorder::new("keys", shows.clone(), "Change shortcut")
                .on_remove("Remove shortcut", |_, _, _| {});
            div().p(px(20.)).flex().child(field).into_any_element()
        });
        assert_eq!(cx.debug_bounds("fp-focus-ring").is_some(), ring, "{what}");
        // Escape and other keys are the ways out while it listens.
        assert_eq!(cx.debug_bounds("fp-tool").is_none(), ring, "{what}");
        let field = at(cx, "fp-recorder");
        assert_eq!(field.size.height, px(32.), "{what}");
        if listening {
            assert_eq!(field.size.width, px(166.));
        }
    }
}

/// The keyboard begins on the way back, so Return and Escape both take it. The
/// other answer takes a step of its own.
#[gpui::test]
fn return_takes_a_question_back(cx: &mut TestAppContext) {
    let did = Rc::new(RefCell::new(Vec::new()));
    let focus = cx.update(|cx| cx.focus_handle());
    let (log, handle) = (did.clone(), focus.clone());
    let cx = window(cx, move |_, _| {
        div()
            .size_full()
            .p(px(20.))
            .child(asks(&handle, &log))
            .into_any_element()
    });
    cx.update(|window, cx| window.focus(&focus, cx));
    // Whatever opened the question, it shows where the keyboard is.
    cx.update(|_, cx| motion::note_input(Input::Pointer, cx));
    draw(cx);
    let (ring, back) = (at(cx, "fp-focus-ring"), at(cx, "fp-quiet-verb"));
    assert_eq!(ring, back.dilate(px(3.)));
    let ends = at(cx, "fp-button-edge");
    assert_eq!(ring.left() - ends.right(), px(5.), "it stands clear");
    for key in ["enter", "space", "escape"] {
        press(cx, key);
        assert_eq!(did.take(), ["goes back"], "{key}");
    }
    press(cx, "shift-tab");
    press(cx, "enter");
    assert_eq!(did.take(), ["ends"]);
    // Escape works from there as well.
    press(cx, "escape");
    assert_eq!(did.take(), ["goes back"]);
}

/// Where both answers do something the keyboard begins on the first one, which
/// leaves everything as it is.
#[gpui::test]
fn without_a_way_back_the_verb_is_the_harmless_one(cx: &mut TestAppContext) {
    let did = Rc::new(RefCell::new(Vec::new()));
    let focus = cx.update(|cx| cx.focus_handle());
    let build = |focus: &FocusHandle, did: &Rc<RefCell<Vec<&'static str>>>| {
        let (leaves, changes) = (did.clone(), did.clone());
        Question::new("asks", focus, "Slower from now on?")
            .verb("Leave it", move |_, _, _| {
                leaves.borrow_mut().push("leaves")
            })
            .other("Accept", move |_, _, _| {
                changes.borrow_mut().push("changes")
            })
    };
    let (log, handle) = (did.clone(), focus.clone());
    let cx = window(cx, move |_, _| {
        let asks = build(&handle, &log);
        div().size_full().p(px(20.)).child(asks).into_any_element()
    });
    cx.update(|window, cx| window.focus(&focus, cx));
    cx.update(|_, cx| motion::note_input(Input::Pointer, cx));
    draw(cx);
    let (ring, leave) = (at(cx, "fp-focus-ring"), at(cx, "fp-button-edge"));
    assert_eq!(ring, leave.dilate(px(3.)));
    press(cx, "enter");
    assert_eq!(did.take(), ["leaves"]);
    tab(cx);
    press(cx, "enter");
    assert_eq!(did.take(), ["changes"]);
}

/// An Escape that is still held from something else takes no question back,
/// and does nothing behind it either.
#[gpui::test]
fn a_held_escape_answers_no_question(cx: &mut TestAppContext) {
    let did = Rc::new(RefCell::new(Vec::new()));
    let focus = cx.update(|cx| cx.focus_handle());
    let (log, handle) = (did.clone(), focus.clone());
    let cx = window(cx, move |_, _| {
        let behind = log.clone();
        div()
            .size_full()
            .on_key_down(move |_, _, _| behind.borrow_mut().push("goes past"))
            .child(asks(&handle, &log))
            .into_any_element()
    });
    cx.update(|window, cx| window.focus(&focus, cx));
    draw(cx);
    hold(cx, "escape");
    assert!(did.borrow().is_empty(), "{did:?}");
    press(cx, "escape");
    assert_eq!(did.take(), ["goes back"]);
}

/// An arrow that is held goes on through a group: each step only draws the
/// next choice, and the end stops it.
#[gpui::test]
fn a_held_arrow_goes_on_in_a_group(cx: &mut TestAppContext) {
    let holds = Held::new(Cell::new(0));
    let state = holds.clone();
    let cx = window(cx, move |_, _| {
        let takes = state.clone();
        let sizes = Segments::new("size", words(["One", "Two", "Three"]), state.get())
            .on_choose(move |to, _, _| takes.set(to));
        div()
            .p(px(20.))
            .child(OptionRow::new("a", "Text size").control(sizes))
            .into_any_element()
    });
    tab(cx);
    hold(cx, "right");
    assert_eq!(holds.get(), 2);
}

// Where things stand.

/// Each word of a comparison stands level with what it is about, however many
/// lines the one over it takes.
#[gpui::test]
fn a_comparison_stays_beside_its_words(cx: &mut TestAppContext) {
    let focus = cx.update(|cx| cx.focus_handle());
    let cx = window(cx, move |_, _| {
        let long = "in the folder of the whole team, where three of them change it every day";
        let asks = Question::new("asks", &focus, "Which one?").compare([
            ("Here".into(), long.into()),
            ("In the cloud".into(), "256 MiB".into()),
        ]);
        div().w(px(300.)).child(asks).into_any_element()
    });
    draw(cx);
    let (first, second) = (at(cx, "fp-compare-0"), at(cx, "fp-compare-1"));
    assert!(first.size.height > px(30.), "it takes two lines: {first:?}");
    assert_eq!(at(cx, "fp-compare-word-0").top(), first.top());
    assert_eq!(at(cx, "fp-compare-word-1").top(), second.top());
    assert_eq!(first.left(), second.left(), "one column");
    let word = at(cx, "fp-compare-word-1");
    assert!(word.right() < second.left(), "{word:?} {second:?}");
}

/// The bar under a row is as wide as the row, and as full as it is told.
#[gpui::test]
fn a_meter_shows_how_much_is_done(cx: &mut TestAppContext) {
    for (done, width) in [(0.42, px(84.)), (0., px(0.)), (1.5, px(200.))] {
        let cx = window(cx, move |_, _| {
            let meter = Meter::new(done);
            div().w(px(200.)).child(meter).into_any_element()
        });
        let bar = at(cx, "fp-meter");
        assert_eq!((bar.top(), bar.size.height), (px(12.), px(4.)));
        assert_eq!(bar.size.width, px(200.));
        assert_eq!(at(cx, "fp-meter-done").size.width, width, "{done}");
    }
}

/// The numbers of the design: the word of a group ends 20 before the axis,
/// everything of a row starts on the axis, and what operates it ends where the
/// column ends.
#[gpui::test]
fn everything_stands_on_the_axis(cx: &mut TestAppContext) {
    // The sheet is 584 wide with a rim of 32: the axis is at 168 and the
    // column ends at 552.
    const AXIS: Pixels = px(168.);
    const END: Pixels = px(552.);
    type Build = fn(OptionRow) -> OptionRow;
    let rows: [(&str, &str, Build); 5] = [
        ("a switch", "fp-toggle", |row| {
            row.control(Toggle::new("a", true).on_flip(|_, _, _| {}))
        }),
        ("segments", "fp-segments", |row| {
            row.control(Segments::new("a", words(["One", "Two"]), 0).on_choose(|_, _, _| {}))
        }),
        ("a pick", "fp-pick", |row| {
            row.control(Pick::new("a", words(["One", "Two"]), 0).on_choose(|_, _, _| {}))
        }),
        ("a recorder", "fp-recorder", |row| {
            let keys = RecorderShows::Keys(words(["⌘", "P"]).into());
            row.control(Recorder::new("a", keys, "Change").on_record(|_, _, _| {}))
        }),
        ("a verb", "fp-verb-edge", |row| {
            row.verb(QuietVerb::new("a", "Check now").on_click(|_, _, _| {}))
        }),
    ];
    for (what, control, build) in rows {
        let scroll = ScrollHandle::new();
        let cx = window(cx, move |_, _| {
            let row = OptionRow::new("row", "Open at login").about("It is there right away.");
            on_a_page(build(row), &scroll)
        });
        let title = at(cx, "fp-option-title");
        assert_eq!((title.left(), title.top()), (AXIS, px(26.)), "{what}");
        let group = at(cx, "fp-options");
        assert_eq!((group.left(), group.right()), (AXIS, END), "{what}");
        assert_eq!(at(cx, "fp-option-label").right(), px(148.), "{what}");
        let name = at(cx, "fp-option-name");
        assert_eq!(name.left(), AXIS, "{what}");
        assert_eq!(at(cx, "fp-option-about").left(), AXIS, "{what}");
        let operates = at(cx, control);
        assert_eq!(operates.right(), END, "{what}");
        // Level with the first line of the words, whatever its height.
        let off = operates.center().y - name.center().y;
        assert!(off.abs() <= px(0.5), "{what}: {off:?}");
        // And so does the word of the group.
        let off = at(cx, "fp-option-word").center().y - name.center().y;
        assert!(off.abs() <= px(0.5), "{what}: the word: {off:?}");
    }
}

/// Everything somebody presses in the settings ends on one line, whatever it
/// says and however large the text is. Two verbs stand apart from each other,
/// and no button touches the sentence under its row.
#[gpui::test]
fn the_buttons_of_a_page_end_on_one_line(cx: &mut TestAppContext) {
    for size in [TEXT_SIZE_STANDARD, 15.] {
        let ends = |cx: &mut TestAppContext, verbs: &'static [&'static str]| {
            let cx = window(cx, move |window, _| {
                window.set_rem_size(px(size));
                let row = OptionRow::new("row", "Up to date").about("With iCloud Drive.");
                let row = match verbs {
                    [] => row
                        .control(Pick::new("often", words(["1 hour"]), 0).on_choose(|_, _, _| {})),
                    _ => verbs.iter().fold(row, |row, says| {
                        row.verb(QuietVerb::new(*says, *says).on_click(|_, _, _| {}))
                    }),
                };
                let row = div().w(px(500.)).p(px(20.)).child(row);
                row.into_any_element()
            });
            let line = |cx: &mut VisualTestContext, what| {
                let at = at(cx, what);
                (at.right(), at.top(), at.bottom())
            };
            let control = if verbs.is_empty() {
                "fp-pick"
            } else {
                "fp-verb-edge"
            };
            let (end, about) = (line(cx, control), at(cx, "fp-option-about"));
            assert!(
                end.2 <= about.top() + px(3.),
                "{verbs:?}: {end:?} {about:?}"
            );
            (end, at(cx, "fp-option-end").size.width)
        };
        let (pick, _) = ends(cx, &[]);
        assert_eq!(pick.0, px(480.));
        let (one, short) = ends(cx, &["Show"]);
        assert_eq!(one, pick);
        let (_, long) = ends(cx, &["Disconnect …"]);
        let (last, both) = ends(cx, &["Disconnect …", "Show"]);
        assert_eq!(last, pick);
        assert_eq!(
            both - long - short,
            px(8. * size / TEXT_SIZE_STANDARD).round()
        );
    }
}

/// A field a row asks something in is as high as its button, with 9 between
/// them, and its error stands under it. A sentence of its own is a text.
#[gpui::test]
fn a_row_asks_in_a_field(cx: &mut TestAppContext) {
    let build = |wrong: bool, focused: bool| {
        let input = div().h(px(18.)).w_full();
        let turns_on = SharedString::from("Turn on");
        let field = AskField::new("asks", input)
            .label("Current password")
            .focused(focused)
            .error(wrong.then(|| "This password does not fit.".into()))
            .action(Button::primary("does", turns_on).boxed());
        div()
            .p(px(20.))
            .w(px(424.))
            .child(field)
            .child(RowText::new("text", "It is stored in the keychain."))
            .into_any_element()
    };
    let mut before = None;
    for (wrong, focused) in [(false, false), (true, false), (false, true)] {
        let cx = window(cx, move |_, _| build(wrong, focused));
        let (field, button) = (at(cx, "fp-ask-field"), at(cx, "fp-button-edge"));
        assert_eq!((field.left(), field.size.height), (px(20.), px(32.)));
        assert_eq!(button.size.height, px(32.));
        assert_eq!(button.left() - field.right(), px(9.));
        assert_eq!(button.right(), px(404.));
        let ring = cx.debug_bounds("fp-focus-ring");
        assert_eq!(ring, focused.then(|| field.dilate(px(3.))));
        let note = cx.debug_bounds("fp-row-note");
        assert_eq!(note.map(|note| note.top()), wrong.then(|| field.bottom()));
        assert_eq!(*before.get_or_insert(field), field);
    }
    let said = heard::of(cx, move |_, _| build(true, false));
    assert_eq!(
        heard::read_out(&said),
        [("This password does not fit.", Live::Assertive)]
    );
    let is_a_text = |node: &&heard::Heard| node.role == Role::Label;
    let texts: Vec<_> = said
        .iter()
        .filter(is_a_text)
        .map(|node| &*node.value)
        .collect();
    assert!(
        texts.contains(&"It is stored in the keychain."),
        "{texts:?}"
    );
}

/// `rows` rows, the last one with `more` under it, on a page 400 high.
fn long_page(rows: usize, more: Option<Pixels>, scroll: &ScrollHandle) -> AnyElement {
    let mut group = OptionGroup::new("group", "Start");
    for at in 1..rows {
        group = group.row(OptionRow::new(at, "Open at login"));
    }
    let last = div().debug_selector(|| "last".into()).child(match more {
        None => OptionRow::new("last", "Stop showing this vault"),
        Some(height) => OptionRow::new("last", "Stop showing this vault")
            .under(Unfolds::new("more", div().h(height)))
            .stays_in_view(scroll),
    });
    div()
        .w(px(584.))
        .h(px(400.))
        .child(OptionPage::new("page", "General", scroll).group(group.part(last)))
        .into_any_element()
}

/// A page that fits does not scroll. In a longer one the options go away
/// under the title, which stays.
#[gpui::test]
fn the_title_stays_while_the_options_scroll(cx: &mut TestAppContext) {
    // The hairline at the upper edge that is not the one of a group.
    let hairline = |cx: &mut VisualTestContext| {
        let top = at(cx, "fp-option-scroll").top();
        cx.update(|window, _| {
            let scale = window.scale_factor();
            let (top, thin) = (top.scale(scale), px(1.).scale(scale));
            let mut quads = window.painted_quads().into_iter().map(|quad| quad.bounds);
            quads.find(|quad| quad.origin.y == top && quad.size.height == thin)
        })
    };
    for (rows, scrolls) in [(3, false), (14, true)] {
        let scroll = ScrollHandle::new();
        let shown = scroll.clone();
        let cx = window(cx, move |_, _| long_page(rows, None, &shown));
        draw(cx);
        assert_eq!(scroll.max_offset().y > px(0.), scrolls, "{rows} rows");
        let (title, group) = (at(cx, "fp-option-title"), at(cx, "fp-options"));
        assert_eq!(hairline(cx), None, "{rows} rows");
        scroll.set_offset(gpui::point(px(0.), px(-50.)));
        draw(cx);
        assert_eq!(at(cx, "fp-option-title"), title);
        let went = group.top() - at(cx, "fp-options").top();
        assert_eq!(went, if scrolls { px(50.) } else { px(0.) });
        // The group takes its hairline away, and another one takes its place.
        let line = hairline(cx).map(|line| (line.left(), line.right()));
        let scale = cx.update(|window, _| window.scale_factor());
        let long = (group.left().scale(scale), group.right().scale(scale));
        assert_eq!(line, scrolls.then_some(long), "{rows} rows");
    }
}

/// What unfolds in a row shows whole, and never at the cost of the row it is
/// about. After that the page can be scrolled away from it.
#[gpui::test]
fn a_row_with_something_unfolded_stays_in_view(cx: &mut TestAppContext) {
    for (input, more) in [
        (Input::Pointer, px(120.)),
        (Input::Keyboard, px(120.)),
        // More than there is room for.
        (Input::Pointer, px(600.)),
        (Input::Keyboard, px(600.)),
    ] {
        let scroll = ScrollHandle::new();
        let open = Held::new(Cell::new(false));
        let (shown, unfolds) = (scroll.clone(), open.clone());
        let cx = window(cx, move |_, _| {
            long_page(8, unfolds.get().then_some(more), &shown)
        });
        cx.update(|_, cx| motion::note_input(input, cx));
        draw(cx);
        assert_eq!(scroll.offset().y, px(0.));
        open.set(true);
        for _ in 0..12 {
            draw(cx);
            let (view, row) = (at(cx, "fp-option-scroll"), at(cx, "last"));
            assert!(row.top() >= view.top(), "{input:?}, {more:?}: {row:?}");
            cx.executor().advance_clock(Duration::from_millis(40));
        }
        let (view, row) = (at(cx, "fp-option-scroll"), at(cx, "last"));
        assert!(row.size.height > more, "all of it is unfolded");
        if more < px(200.) {
            assert!(row.bottom() <= view.bottom(), "{row:?} in {view:?}");
        } else {
            assert_eq!(row.top(), view.top(), "the row first");
        }
        scroll.set_offset(gpui::point(px(0.), px(0.)));
        draw(cx);
        draw(cx);
        assert_eq!(scroll.offset().y, px(0.), "nobody is held there");
    }
}

/// In a row that is higher than the page somebody reads what is on it. A
/// sentence that comes or goes there does not take them back to the top.
#[gpui::test]
fn a_high_row_stays_where_it_is_read(cx: &mut TestAppContext) {
    let scroll = ScrollHandle::new();
    let more = Held::new(Cell::new(px(600.)));
    let (shown, height) = (scroll.clone(), more.clone());
    let cx = window(cx, move |_, _| long_page(8, Some(height.get()), &shown));
    draw(cx);
    draw(cx);
    let end = |scroll: &ScrollHandle| gpui::point(px(0.), -scroll.max_offset().y);
    scroll.set_offset(end(&scroll));
    draw(cx);
    let read = at(cx, "last").top();
    assert!(read < at(cx, "fp-option-scroll").top(), "its top is away");
    for height in [px(630.), px(600.)] {
        more.set(height);
        draw(cx);
        draw(cx);
        assert_eq!(at(cx, "last").top(), read, "{height:?}");
    }
    // One that is there whole again shows whole.
    more.set(px(60.));
    draw(cx);
    draw(cx);
    let (view, row) = (at(cx, "fp-option-scroll"), at(cx, "last"));
    assert!(row.top() >= view.top() && row.bottom() <= view.bottom());
}

/// Tab goes to nothing that cannot be seen: the page comes along, down and up
/// again. It stays when somebody scrolls, and for the pointer.
#[gpui::test]
fn tab_brings_its_row_into_view(cx: &mut TestAppContext) {
    let scroll = ScrollHandle::new();
    let shown = scroll.clone();
    let after = cx.update(|cx| cx.focus_handle());
    let handle = after.clone();
    let cx = window(cx, move |_, _| {
        let mut group = OptionGroup::new("group", "Start");
        for at in 0..14_usize {
            let flips = Toggle::new(("flips", at), false).on_flip(|_, _, _| {});
            group = group.row(OptionRow::new(at, "Open at login").control(flips));
        }
        let last = div()
            .debug_selector(|| "part".into())
            .id("after")
            .h(px(60.))
            .track_focus(&handle.clone().tab_stop(true));
        let page = OptionPage::new("page", "General", &shown).group(group.part(last));
        div().w(px(584.)).h(px(400.)).child(page).into_any_element()
    });
    let sees = |cx: &mut VisualTestContext| {
        draw(cx);
        let view = at(cx, "fp-option-scroll");
        let ring = at(cx, "fp-focus-ring");
        assert!(
            ring.top() >= view.top() && ring.bottom() <= view.bottom(),
            "{ring:?} in {view:?}"
        );
    };
    for _ in 0..14 {
        tab(cx);
        sees(cx);
    }
    assert!(scroll.offset().y < px(-100.));
    tab(cx);
    draw(cx);
    assert!(cx.update(|window, _| after.is_focused(window)));
    let (view, part) = (at(cx, "fp-option-scroll"), at(cx, "part"));
    assert!(part.bottom() <= view.bottom(), "{part:?} in {view:?}");
    for _ in 0..14 {
        cx.simulate_keystrokes("shift-tab");
        draw(cx);
        sees(cx);
    }
    assert_eq!(scroll.offset().y, px(0.));
    // Somebody looks at the rest and leaves the focus where it is.
    scroll.set_offset(gpui::point(px(0.), px(-150.)));
    draw(cx);
    draw(cx);
    assert_eq!(scroll.offset().y, px(-150.));
}

const CHANGE: &str = "Change";

/// Also in a row that is higher than the page, where the row alone says only
/// to show it from its top. Both ways, and never past the row.
#[gpui::test]
fn tab_brings_the_parts_of_a_high_row_into_view(cx: &mut TestAppContext) {
    let scroll = ScrollHandle::new();
    let shown = scroll.clone();
    let cx = window(cx, move |_, _| {
        let parts = (0..5_usize).map(|at| {
            let part = Button::quiet(("stop", at), CHANGE).on_click(|_, _, _| {});
            InView::new(("part", at), &shown, div().h(px(120.)).child(part))
        });
        let row = OptionRow::new("row", "Master password")
            .under(div().children(parts))
            .stays_in_view(&shown);
        let below = Toggle::new("below", false).on_flip(|_, _, _| {});
        let below = OptionRow::new("below", "Open at login").control(below);
        let group = OptionGroup::new("group", "Password").row(row).row(below);
        let page = OptionPage::new("page", "General", &shown).group(group);
        div().w(px(584.)).h(px(400.)).child(page).into_any_element()
    });
    let sees = |way: &str, cx: &mut VisualTestContext| {
        draw(cx);
        draw(cx);
        let view = at(cx, "fp-option-scroll");
        let ring = at(cx, "fp-focus-ring");
        assert!(
            ring.top() >= view.top() && ring.bottom() <= view.bottom(),
            "{way}: {ring:?} in {view:?}"
        );
    };
    for _ in 0..6 {
        tab(cx);
        sees("down", cx);
    }
    for _ in 0..5 {
        cx.simulate_keystrokes("shift-tab");
        sees("up", cx);
    }
}

/// Three rows and one with five parts, which is higher than the page. In the
/// part with the number `wrong` something is.
fn high_row(wrong: Option<usize>, scroll: &ScrollHandle) -> AnyElement {
    let parts = (0..5_usize).map(|number| {
        let wrong = wrong.filter(|wrong| *wrong == number);
        let words = SharedString::from("Too short");
        let error = wrong.map(|_| {
            let error = div().debug_selector(|| "error".into());
            error.h(px(40.)).child(words)
        });
        let button = Button::quiet(("stop", number), CHANGE).on_click(|_, _, _| {});
        let button = div().h(px(120.)).child(button);
        let part = div().child(button).children(error);
        InView::new(("part", number), scroll, part).error(wrong)
    });
    let mut group = OptionGroup::new("group", "Password");
    for number in 0..3_usize {
        group = group.row(OptionRow::new(number, "Open at login"));
    }
    let row = OptionRow::new("row", "Master password")
        .under(div().children(parts))
        .stays_in_view(scroll);
    let page = OptionPage::new("page", "General", scroll).group(group.row(row));
    div().w(px(584.)).h(px(400.)).child(page).into_any_element()
}

fn assert_in_view(cx: &mut VisualTestContext, part: &'static str, when: usize) {
    let (view, part) = (at(cx, "fp-option-scroll"), at(cx, part));
    assert!(
        part.top() >= view.top() && part.bottom() <= view.bottom(),
        "{when}: {part:?} in {view:?}"
    );
}

/// The row would show from its top, and in the same frame a part of it has to
/// be seen, further down. That one goes first.
#[gpui::test]
fn a_high_row_leaves_the_page_to_its_parts(cx: &mut TestAppContext) {
    let scroll = ScrollHandle::new();
    let shown = scroll.clone();
    let cx = window(cx, move |_, _| high_row(None, &shown));
    draw(cx);
    tab(cx);
    for number in 1..5 {
        // Somebody looks at the rows above.
        scroll.set_offset(gpui::point(px(0.), px(-10.)));
        draw(cx);
        tab(cx);
        draw(cx);
        assert_in_view(cx, "fp-focus-ring", number);
    }
}

/// What is wrong can be read, wherever it comes up and wherever the keyboard
/// is. After that nobody is held there.
#[gpui::test]
fn an_error_in_a_high_row_comes_into_view(cx: &mut TestAppContext) {
    let scroll = ScrollHandle::new();
    let wrong = Held::new(Cell::new(None));
    let (shown, number) = (scroll.clone(), wrong.clone());
    let cx = window(cx, move |_, _| high_row(number.get(), &shown));
    draw(cx);
    draw(cx);
    for number in [4, 0, 3, 1] {
        wrong.set(Some(number));
        draw(cx);
        draw(cx);
        assert_in_view(cx, "error", number);
    }
    let end = gpui::point(px(0.), -scroll.max_offset().y);
    for offset in [gpui::point(px(0.), px(0.)), end] {
        scroll.set_offset(offset);
        draw(cx);
        draw(cx);
        assert_eq!(scroll.offset(), offset);
    }
}

/// A page that somebody has scrolled comes back for the whole row, and only
/// that far, although a part of the row wants to be seen as well.
#[gpui::test]
fn a_part_and_its_row_scroll_once(cx: &mut TestAppContext) {
    let scroll = ScrollHandle::new();
    let shown = scroll.clone();
    let cx = window(cx, move |_, _| {
        let mut group = OptionGroup::new("group", "Start");
        for at in 0..6_usize {
            group = group.row(OptionRow::new(at, "Open at login"));
        }
        let parts = (0..2_usize).map(|at| {
            let part = Button::quiet(("stop", at), CHANGE).on_click(|_, _, _| {});
            InView::new(("part", at), &shown, div().h(px(60.)).child(part))
        });
        let row = OptionRow::new("row", "Master password")
            .under(div().children(parts))
            .stays_in_view(&shown);
        group = group.part(div().debug_selector(|| "last".into()).child(row));
        for at in 6..14_usize {
            group = group.row(OptionRow::new(at, "Open at login"));
        }
        let page = OptionPage::new("page", "General", &shown).group(group);
        div().w(px(584.)).h(px(400.)).child(page).into_any_element()
    });
    draw(cx);
    tab(cx);
    draw(cx);
    scroll.set_offset(gpui::point(px(0.), px(0.)));
    draw(cx);
    let (view, row) = (at(cx, "fp-option-scroll"), at(cx, "last"));
    let away = row.bottom() - view.bottom();
    assert!(away > px(0.), "{row:?} in {view:?}");
    tab(cx);
    draw(cx);
    draw(cx);
    let by = -scroll.offset().y;
    assert!(by >= away && by < away + px(60.), "{by:?} for {away:?}");
}

/// The sizes of the controls, and that they grow with the text.
#[gpui::test]
fn the_controls_grow_with_the_text(cx: &mut TestAppContext) {
    for text_size in [TEXT_SIZE_STANDARD, TEXT_SIZE_LARGE] {
        let cx = window_at(text_size, cx, |_, _| {
            let keys = RecorderShows::Keys(words(["⌘", "P"]).into());
            let sizes = Segments::new("b", words(["One", "Two"]), 0);
            div()
                .flex()
                .flex_col()
                .items_start()
                .child(Toggle::new("a", true).name("Open at login"))
                .child(OptionRow::new("b", "Text size").control(sizes))
                .child(Pick::new("c", words(["One", "Two"]), 0))
                .child(Recorder::new("d", keys, "Change"))
                .into_any_element()
        });
        let grown = text_size / TEXT_SIZE_STANDARD;
        for (part, height) in [
            ("fp-toggle", 20.),
            ("fp-segments", 28.),
            ("fp-pick", 28.),
            ("fp-recorder", 32.),
        ] {
            let off = at(cx, part).size.height - px(height * grown);
            assert!(off.abs() <= px(0.5), "{part} at {text_size}: {off:?}");
        }
        let off = at(cx, "fp-toggle").size.width - px(36. * grown);
        assert!(off.abs() <= px(0.5), "{off:?}");
    }
}

/// Words that are longer than their place go to the next line. They push no
/// control out of the column, and none of them is cut.
#[gpui::test]
fn long_words_take_more_lines(cx: &mut TestAppContext) {
    let scroll = ScrollHandle::new();
    let cx = window(cx, move |_, _| {
        let name = "A name that is much longer than there is room for beside a switch, and more";
        let row = OptionRow::new("row", name)
            .about("A sentence that is longer than a line, so that it goes on in the next one.")
            .control(Toggle::new("a", true).on_flip(|_, _, _| {}));
        on_a_page(row, &scroll)
    });
    assert_eq!(at(cx, "fp-toggle").right(), px(552.));
    let name = at(cx, "fp-option-name");
    assert!(name.size.height >= px(36.), "{name:?}");
    assert!(name.right() <= px(552. - 36. - 20.), "{name:?}");
    // The switch stays with the first line.
    let top = at(cx, "fp-toggle").center().y - name.top();
    assert!((top - px(9.)).abs() <= px(1.), "{top:?}");
}

/// The ring and the edge of a question take no room from its words.
#[gpui::test]
fn a_ring_moves_nothing(cx: &mut TestAppContext) {
    let focus = cx.update(|cx| cx.focus_handle());
    let mut before = None;
    for ringed in [false, true] {
        let (handle, focus) = (focus.clone(), focus.clone());
        let cx = window(cx, move |_, _| {
            div()
                .w(px(384.))
                .child(asks(&handle, &Rc::default()))
                .into_any_element()
        });
        if ringed {
            cx.update(|window, cx| window.focus(&focus, cx));
            draw(cx);
        }
        assert_eq!(cx.debug_bounds("fp-focus-ring").is_some(), ringed);
        let asks = at(cx, "fp-question");
        assert_eq!(at(cx, "fp-question-edge"), asks);
        let places = [asks, at(cx, "fp-question-answers")];
        assert_eq!(*before.get_or_insert(places), places);
    }
}

// What moves.

/// How far the thumb of a switch is from the left edge of its track.
fn thumb(cx: &mut VisualTestContext) -> Pixels {
    draw(cx);
    at(cx, "fp-toggle-thumb").left() - at(cx, "fp-toggle").left()
}

/// A window with a switch that does what it is asked.
fn one_switch<'a>(on: &Held<bool>, cx: &'a mut TestAppContext) -> &'a mut VisualTestContext {
    let holds = on.clone();
    window(cx, move |_, _| {
        let takes = holds.clone();
        let flips = Toggle::new("a", holds.get()).name("Open at login");
        div()
            .p(px(20.))
            .flex()
            .child(flips.on_flip(move |to, _, _| takes.set(to)))
            .into_any_element()
    })
}

fn wait(cx: &mut VisualTestContext, millis: u64) {
    cx.executor().advance_clock(Duration::from_millis(millis));
}

/// The thumb slides after a click on it. After a key, after something nobody
/// did there and with Reduce Motion it is at the other end at once.
#[gpui::test]
fn a_thumb_slides_after_a_click_only(cx: &mut TestAppContext) {
    type Flips = fn(&Held<bool>, &mut VisualTestContext);
    let clicks: Flips = |_, cx| click(cx, "fp-toggle");
    let presses: Flips = |_, cx| {
        tab(cx);
        cx.update(|_, cx| motion::note_input(Input::Keyboard, cx));
        heard::press(cx, "space");
    };
    // The pointer was the last thing this window has seen, long ago.
    let elsewhere: Flips = |on, cx| {
        cx.update(|_, cx| motion::note_input(Input::Pointer, cx));
        on.set(true);
    };
    for (what, flips, reduce, slides) in [
        ("a click", clicks, false, true),
        ("a click with Reduce Motion", clicks, true, false),
        ("a key", presses, false, false),
        ("another window", elsewhere, false, false),
    ] {
        let on = Held::new(Cell::new(false));
        let cx = one_switch(&on, cx);
        cx.update(|_, cx| cx.set_reduce_motion(reduce));
        assert_eq!(thumb(cx), px(3.), "it is off");
        flips(&on, cx);
        assert!(on.get(), "{what}");
        let first = thumb(cx);
        wait(cx, 30);
        let second = thumb(cx);
        wait(cx, 500);
        let end = thumb(cx);
        assert_eq!(end, px(18.), "{what}");
        if slides {
            assert!(first < second && second < end, "{first:?} {second:?}");
        } else {
            assert_eq!((first, second), (end, end), "{what}");
        }
    }
}

/// What moves is at its end at once when a key is pressed, when another window
/// comes to the front and when Reduce Motion is switched on.
#[gpui::test]
fn what_moves_ends_at_once(cx: &mut TestAppContext) {
    type Ends = fn(&mut VisualTestContext);
    let ways: [(&str, Ends); 3] = [
        ("a key", |cx| {
            cx.update(|_, cx| motion::note_input(Input::Keyboard, cx));
        }),
        ("another window", |cx| {
            cx.deactivate_window();
            cx.run_until_parked();
        }),
        ("Reduce Motion", |cx| {
            cx.update(|_, cx| cx.set_reduce_motion(true));
        }),
    ];
    for (what, ends) in ways {
        let on = Held::new(Cell::new(false));
        let cx = one_switch(&on, cx);
        cx.update(|_, cx| cx.set_reduce_motion(false));
        draw(cx);
        click(cx, "fp-toggle");
        thumb(cx);
        wait(cx, 30);
        assert!(thumb(cx) < px(18.), "it is on its way");
        ends(cx);
        assert_eq!(thumb(cx), px(18.), "{what}");
    }
    let focus = cx.update(|cx| cx.focus_handle());
    for (what, ends) in ways {
        let open = Held::new(Cell::new(false));
        let (shows, handle) = (open.clone(), focus.clone());
        let cx = window(cx, move |_, _| {
            let asks = shows.get().then(|| asks(&handle, &Rc::default()));
            let row = div().w(px(384.)).children(asks);
            row.into_any_element()
        });
        cx.update(|_, cx| {
            cx.set_reduce_motion(false);
            motion::note_input(Input::Pointer, cx);
        });
        let height = |cx: &mut VisualTestContext| {
            draw(cx);
            at(cx, "fp-unfolds").size.height
        };
        open.set(true);
        assert_eq!(height(cx), px(0.));
        wait(cx, 40);
        let some = height(cx);
        ends(cx);
        let whole = height(cx);
        assert!(whole > some + px(20.), "{what}: {some:?} {whole:?}");
        wait(cx, 500);
        assert_eq!(height(cx), whole, "{what}");
    }
}

/// Nothing moves in a window behind another one. What unfolds there is whole
/// in its first picture, which may be the only one for a while.
#[gpui::test]
fn nothing_moves_behind_another_window(cx: &mut TestAppContext) {
    let focus = cx.update(|cx| cx.focus_handle());
    let open = Held::new(Cell::new(false));
    let (shows, handle) = (open.clone(), focus.clone());
    let cx = window(cx, move |_, _| {
        let asks = shows.get().then(|| asks(&handle, &Rc::default()));
        div().w(px(384.)).children(asks).into_any_element()
    });
    cx.update(|_, cx| {
        cx.set_reduce_motion(false);
        motion::note_input(Input::Pointer, cx);
    });
    cx.deactivate_window();
    cx.run_until_parked();
    open.set(true);
    draw(cx);
    assert!(at(cx, "fp-unfolds").size.height > px(100.));
}

/// A question unfolds after a click and pushes down what is below it. In every
/// other case it is there at once.
#[gpui::test]
fn a_question_unfolds_after_a_click_only(cx: &mut TestAppContext) {
    let focus = cx.update(|cx| cx.focus_handle());
    for (input, reduce, unfolds) in [
        (Input::Pointer, false, true),
        (Input::Pointer, true, false),
        (Input::Keyboard, false, false),
        (Input::System, false, false),
    ] {
        let open = Held::new(Cell::new(false));
        let (shows, handle) = (open.clone(), focus.clone());
        let cx = window(cx, move |_, _| {
            let row = OptionRow::new("sync", "Up to date");
            let row = if shows.get() {
                row.under(asks(&handle, &Rc::default()))
            } else {
                row
            };
            div().w(px(384.)).child(row).into_any_element()
        });
        cx.update(|_, cx| {
            cx.set_reduce_motion(reduce);
            motion::note_input(input, cx);
        });
        let height = |cx: &mut VisualTestContext| {
            draw(cx);
            at(cx, "fp-option").size.height
        };
        let shut = height(cx);
        open.set(true);
        let first = height(cx);
        cx.executor().advance_clock(Duration::from_millis(40));
        let second = height(cx);
        cx.executor().advance_clock(Duration::from_millis(500));
        let end = height(cx);
        assert!(end > shut + px(100.), "{end:?}");
        if unfolds {
            assert_eq!(first, shut, "it starts from nothing");
            assert!(shut < second && second < end, "{second:?}");
        } else {
            assert_eq!((first, second), (end, end), "{input:?}, {reduce}");
        }
    }
}
