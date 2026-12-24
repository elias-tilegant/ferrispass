//! What the parts of the first start promise: what VoiceOver hears, that a
//! secret reaches it only while it runs, what a key and a click do, and that
//! nothing moves where nothing may.

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, IntoElement as _, Modifiers, ParentElement as _, Role, ScrollHandle,
    SharedString, Styled as _, TestAppContext, VisualTestContext, Window,
    accesskit::{Live, Toggled},
    div, px, size,
};
use zeroize::Zeroizing;

use super::super::main_window::nodes::heard::{Heard, names, of, press, read_out};
use super::super::main_window::{EntryShape, MainAction, QuietVerb};
use super::super::{Switch, probe};
use super::frame::Slide;
use super::*;
use crate::ui::ds::icons::FpIcon;

const WORDS: [&str; 5] = ["ofen", "kurve", "anker", "fahne", "tal"];

fn secrets(words: &[&str]) -> Vec<Zeroizing<String>> {
    (words.iter())
        .map(|word| Zeroizing::new(word.to_string()))
        .collect()
}

fn go() -> MainAction {
    MainAction::new("go", EntryShape::default(), "Continue").on_click(|_, _, _| {})
}

/// The nodes of a page in the frame, with a way back and the dots.
fn whole(page: StartPage) -> AnyElement {
    StartFrame::new(Stage::Low, page)
        .step(2, "Step 2 of 4")
        .back("Back", |_, _, _| {})
        .into_any_element()
}

fn with_role(heard: &[Heard], role: Role) -> Vec<&Heard> {
    heard.iter().filter(|node| node.role == role).collect()
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = (cx.debug_bounds(selector)).unwrap_or_else(|| panic!("{selector} is drawn"));
    cx.simulate_click(bounds.center(), Modifiers::default());
}

/// A role that does not go through `spoken` would be missing from what the
/// tests here read.
#[test]
fn every_node_of_the_start_can_be_heard_by_a_test() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui/ds/components/start");
    let mut files = Vec::new();
    probe::rust_files(&folder, &mut files);
    assert!(files.len() > 10, "{files:?}");
    for path in files {
        let name = path.file_name().expect("a name").to_string_lossy();
        if name == "tests.rs" {
            continue;
        }
        let file = format!("start/{name}");
        let count = |call| probe::calls_in(&file, call).len();
        // A text gets its role from `text`, where it is not counted.
        let roles = count(".role(") + count(".make(") + count("text(\"");
        let roles = roles - usize::from(name == "page.rs");
        assert_eq!(roles, count("spoken("), "{file}");
    }
}

/// A new page says its name by itself: the window stays the same one, so
/// VoiceOver would not notice that something else is on it.
#[gpui::test]
fn a_page_says_its_title_and_reads_without_its_line_breaks(cx: &mut TestAppContext) {
    let heard = of(cx, |_, _| {
        whole(
            StartPage::new("A place for your vault")
                .lead("A vault is an encrypted file.\nYou decide where it is kept.")
                .action(go()),
        )
    });
    assert_eq!(read_out(&heard), [("A place for your vault", Live::Polite)]);
    let title = with_role(&heard, Role::Heading);
    assert_eq!(title.len(), 1);
    assert_eq!(
        (title[0].name.as_str(), title[0].level),
        ("A place for your vault", Some(1))
    );
    assert!(
        (heard.iter())
            .any(|node| node.value == "A vault is an encrypted file. You decide where it is kept."),
        "{heard:?}"
    );
    let dots = with_role(&heard, Role::Image);
    assert_eq!(dots.len(), 1);
    assert_eq!(dots[0].name, "Step 2 of 4");
    let buttons = with_role(&heard, Role::Button);
    assert!(names(&heard).contains(&"Back"), "{buttons:?}");
}

/// Tab goes down the page and reaches the way back last, so that the first
/// press of Tab does not leave the page.
#[gpui::test]
fn the_way_back_comes_after_the_page(cx: &mut TestAppContext) {
    let pressed = Rc::new(RefCell::new(Vec::new()));
    let log = pressed.clone();
    let cx = probe::window(cx, move |_, _| {
        let note = |what: &'static str| {
            let log = log.clone();
            move |_: &gpui::ClickEvent, _: &mut Window, _: &mut App| log.borrow_mut().push(what)
        };
        let page = StartPage::new("Title")
            .action(
                MainAction::new("go", EntryShape::default(), "Continue").on_click(note("continue")),
            )
            .other(QuietVerb::new("later", "Later").on_click(note("later")));
        StartFrame::new(Stage::Low, page)
            .back("Back", note("back"))
            .into_any_element()
    });
    for _ in 0..3 {
        cx.update(|window, cx| window.focus_next(cx));
        press(cx, "space");
    }
    assert_eq!(*pressed.borrow(), ["continue", "later", "back"]);
}

/// The sheet slides from where it is, comes to rest, and stands still at once
/// where nothing may move.
#[test]
fn the_sheet_slides_and_rests() {
    let start = Instant::now();
    let after = |ms| start + Duration::from_millis(ms);
    let (low, high) = (Stage::Low.height(), Stage::High.height());
    let mut slide = Slide::resting(low);
    assert_eq!(slide.follow(low, true, start), (low, false));
    assert_eq!(slide.follow(high, true, start), (low, true));
    let (half, moves) = slide.follow(high, true, after(100));
    assert!(moves && half > low && half < high, "{half}");
    // Back before it has arrived: it does not jump.
    assert_eq!(slide.follow(low, true, after(100)), (half, true));
    assert_eq!(slide.follow(low, true, after(1_000)), (low, false));
    // Reduce Motion, or a window that is not in front.
    assert_eq!(slide.follow(high, false, after(1_000)), (high, false));
    assert_eq!(slide.follow(high, true, after(1_001)), (high, false));
}

/// Every hint is read out by itself and does not interrupt. What is there
/// from the start is not.
#[gpui::test]
fn hints_are_read_out_politely(cx: &mut TestAppContext) {
    let heard = of(cx, |_, _| {
        div()
            .child(Hint::good("a", "The link points to a file."))
            .child(Hint::attention_to(
                "b",
                "That would be guessed quickly.",
                Some("Too short.".into()),
            ))
            .child(Hint::danger("c", "The third word was a different one.").then("Look again."))
            .child(Hint::known(
                "d",
                FpIcon::Security,
                "The password is not printed.",
            ))
            .child(Hint::plain("e", "Nothing has been\ncreated yet."))
            .into_any_element()
    });
    assert_eq!(
        read_out(&heard),
        [
            ("The link points to a file.", Live::Polite),
            ("That would be guessed quickly. Too short.", Live::Polite),
            (
                "The third word was a different one. Look again.",
                Live::Polite
            ),
        ]
    );
    let quiet: Vec<&str> = (heard.iter())
        .filter(|node| node.live.is_none())
        .map(|node| node.value.as_str())
        .collect();
    assert_eq!(
        quiet,
        [
            "The password is not printed.",
            "Nothing has been created yet."
        ]
    );
}

/// The words are one text and not ten, and they go into the tree only while
/// something reads it.
#[gpui::test]
fn the_words_reach_voiceover_only_while_it_runs(cx: &mut TestAppContext) {
    for assistive in [false, true] {
        let heard = of(cx, move |_, _| {
            let side = SideCell::roll("roll", "Roll again", |_, _, _| {});
            div()
                .child(
                    WordTiles::new("Your master password", secrets(&WORDS), side)
                        .assistive(assistive),
                )
                .child(
                    WrittenPassword::new("Master password", Zeroizing::new("rain tuba".into()))
                        .assistive(assistive),
                )
                .into_any_element()
        });
        let said: Vec<(&str, &str)> = with_role(&heard, Role::Label)
            .iter()
            .map(|node| (node.name.as_str(), node.value.as_str()))
            .collect();
        let (words, password) = match assistive {
            true => ("ofen kurve anker fahne tal", "rain tuba"),
            false => ("", ""),
        };
        assert_eq!(
            said,
            [
                ("Your master password", words),
                ("Master password", password)
            ]
        );
        let leaks = (heard.iter())
            .flat_map(Heard::texts)
            .filter(|text| text.contains("ofen") || text.contains("rain"))
            .count();
        assert_eq!(leaks, if assistive { 2 } else { 0 }, "{heard:?}");
    }
}

fn fields(window: &mut Window, cx: &mut App) -> Vec<Slot> {
    let focus = window.use_keyed_state("slots", cx, |_, cx| {
        std::array::from_fn::<_, 5, _>(|_| cx.focus_handle())
    });
    let focus = focus.read(cx).clone();
    (focus.into_iter().enumerate())
        .map(|(n, focus)| Slot {
            name: format!("Word {} of 5", n + 1).into(),
            word: Zeroizing::new(if n < 3 {
                WORDS[n].into()
            } else {
                String::new()
            }),
            mark: match n {
                0 | 1 => SlotMark::Right,
                2 => SlotMark::Wrong,
                _ => SlotMark::None,
            },
            focus,
            wrong: (n == 2).then(|| "A different one".into()),
        })
        .collect()
}

/// Each word is a field with a name of its own, and what was wrong with one
/// belongs to it.
#[gpui::test]
fn the_fields_for_the_words_have_names(cx: &mut TestAppContext) {
    for assistive in [false, true] {
        let heard = of(cx, move |window, cx| {
            let side = SideCell::look("look", "Look again", |_, _, _| {});
            WordSlots::new(fields(window, cx), side, |_, _, _, _| {})
                .assistive(assistive)
                .into_any_element()
        });
        let fields = with_role(&heard, Role::TextInput);
        let said: Vec<(&str, &str, &str)> = (fields.iter())
            .map(|node| {
                (
                    node.name.as_str(),
                    node.value.as_str(),
                    node.description.as_str(),
                )
            })
            .collect();
        let word = |n: usize| if assistive { WORDS[n] } else { "" };
        assert_eq!(
            said,
            [
                ("Word 1 of 5", word(0), ""),
                ("Word 2 of 5", word(1), ""),
                ("Word 3 of 5", word(2), "A different one"),
                ("Word 4 of 5", "", ""),
                ("Word 5 of 5", "", ""),
            ]
        );
        assert_eq!(with_role(&heard, Role::Button)[0].name, "Look again");
    }
}

/// Only the field with the focus asks for text, and only that one has a
/// caret. Tab goes through all five and then to the eye.
#[gpui::test]
fn text_goes_to_the_field_with_the_focus(cx: &mut TestAppContext) {
    let asked = Rc::new(Cell::new(0));
    let looked = Rc::new(Cell::new(0));
    let (count, look) = (asked.clone(), looked.clone());
    let cx = probe::window(cx, move |window, cx| {
        let (count, look) = (count.clone(), look.clone());
        let side = SideCell::look("look", "Look again", move |_, _, _| {
            look.set(look.get() + 1)
        });
        let slots = WordSlots::new(fields(window, cx), side, move |_, focus, window, _| {
            assert!(focus.is_focused(window));
            count.set(count.get() + 1);
        });
        slots.into_any_element()
    });
    assert_eq!(asked.get(), 0, "nothing has the focus yet");
    assert_eq!(cx.debug_bounds("fp-slot-caret"), None);
    for n in 0..5 {
        cx.update(|window, cx| window.focus_next(cx));
        cx.run_until_parked();
        let slot = [
            "fp-slot-0",
            "fp-slot-1",
            "fp-slot-2",
            "fp-slot-3",
            "fp-slot-4",
        ][n];
        let caret = cx.debug_bounds("fp-slot-caret").expect("a caret");
        let slot = cx.debug_bounds(slot).expect("the field");
        assert!(slot.contains(&caret.center()), "word {}", n + 1);
    }
    assert!(asked.get() >= 5);
    cx.update(|window, cx| window.focus_next(cx));
    press(cx, "space");
    assert_eq!(looked.get(), 1);
}

/// The die asks for other words with each press. A click on it does the same
/// as Space.
#[gpui::test]
fn the_die_asks_for_other_words(cx: &mut TestAppContext) {
    let rolled = Rc::new(Cell::new(0));
    let count = rolled.clone();
    let cx = probe::window(cx, move |_, _| {
        let count = count.clone();
        let side = SideCell::roll("roll", "Roll again", move |_, _, _| {
            count.set(count.get() + 1)
        });
        WordTiles::new("Your master password", secrets(&WORDS), side).into_any_element()
    });
    click(cx, "fp-side-cell");
    assert_eq!(rolled.get(), 1);
    press(cx, "space");
    assert_eq!(rolled.get(), 2);
}

/// The ways say what they are and which digit does the same.
#[gpui::test]
fn the_ways_have_names_and_digits(cx: &mut TestAppContext) {
    let taken = Rc::new(RefCell::new(Vec::new()));
    let ways = |log: &Rc<RefCell<Vec<u8>>>| {
        let take = |n: u8| {
            let log = log.clone();
            move |_: &gpui::ClickEvent, _: &mut Window, _: &mut App| log.borrow_mut().push(n)
        };
        div()
            .child(
                div()
                    .flex()
                    .child(Door::new(
                        1,
                        DoorSign::Chest,
                        "New vault",
                        "Three minutes.",
                        take(1),
                    ))
                    .child(Door::new(2, DoorSign::File, "Open", "KeePass.", take(2))),
            )
            .child(Ways::new([Way::new(3, "Join", take(3))]))
            .into_any_element()
    };
    let log = taken.clone();
    let heard = of(cx, move |_, _| ways(&log));
    let said: Vec<(&str, &str, bool)> = (heard.iter())
        .map(|node| (node.name.as_str(), node.keys.as_str(), node.pressable))
        .collect();
    assert_eq!(
        said,
        [
            ("New vault. Three minutes.", "1", true),
            ("Open. KeePass.", "2", true),
            ("Join", "3", true)
        ]
    );
    let log = taken.clone();
    let cx = probe::window(cx, move |_, _| ways(&log));
    for way in ["fp-door-1", "fp-door-2", "fp-way-3"] {
        click(cx, way);
    }
    assert_eq!(*taken.borrow(), [1, 2, 3]);
}

#[gpui::test]
fn the_ways_show_the_keyboard_focus(cx: &mut TestAppContext) {
    let nothing = |_: &gpui::ClickEvent, _: &mut Window, _: &mut App| {};
    let doors = probe::window(cx, move |_, _| {
        div()
            .p_4()
            .gap_4()
            .flex()
            .child(Door::new(1, DoorSign::Chest, "New", "Text", nothing))
            .child(Door::new(2, DoorSign::File, "Open", "Text", nothing))
            .into_any_element()
    });
    probe::assert_keyboard_focus_ring(doors, "fp-door-1");
    let back = probe::window(cx, move |_, _| {
        let page = StartPage::new("Title").other(QuietVerb::new("later", "Later"));
        div()
            .size_full()
            .child(StartFrame::new(Stage::Low, page).back("Back", nothing))
            .child(QuietVerb::new("after", "After").on_click(nothing))
            .into_any_element()
    });
    // The ground has a color of its own for it.
    back.simulate_keystrokes("tab");
    back.update(|window, cx| window.focus_next(cx));
    back.update(|window, cx| window.draw(cx).clear(cx));
    let bounds = back.debug_bounds(BACK).expect("the way back");
    let ring = back.debug_bounds("fp-focus-ring").expect("a ring");
    assert_eq!(ring, bounds.dilate(px(3.)));
}

/// The places are radio buttons, the vaults a list. A click chooses.
#[gpui::test]
fn one_of_several_is_chosen(cx: &mut TestAppContext) {
    let chosen = Rc::new(RefCell::new(Vec::new()));
    let both = |log: &Rc<RefCell<Vec<(char, usize)>>>, cx: &mut App| {
        let (places, vaults) = (log.clone(), log.clone());
        let vault = |name: &'static str, saved: Option<&'static str>| VaultRow {
            name: name.into(),
            place: "Documents".into(),
            saved: saved.map(Into::into),
        };
        div()
            .child(
                Choices::new("Place", cx.focus_handle(), Some(1), move |n, _, _| {
                    places.borrow_mut().push(('p', n))
                })
                .choice(FpIcon::Mac, "On this Mac", "Home folder, FerrisPass")
                .choice(
                    FpIcon::Cloud,
                    "In iCloud Drive",
                    "On your other devices too",
                ),
            )
            .child(VaultRows::new(
                "vaults",
                "Which vault?",
                vec![vault("Team", Some("today")), vault("Harbor", None)],
                0,
                &ScrollHandle::new(),
                move |n, _, _| vaults.borrow_mut().push(('v', n)),
            ))
            .into_any_element()
    };
    let log = chosen.clone();
    let heard = of(cx, move |_, cx| both(&log, cx));
    let places: Vec<_> = with_role(&heard, Role::RadioButton)
        .iter()
        .map(|node| (node.name.clone(), node.toggled, node.place))
        .collect();
    assert_eq!(
        places,
        [
            (
                "On this Mac".to_string(),
                Some(Toggled::False),
                Some((1, 2))
            ),
            (
                "In iCloud Drive".to_string(),
                Some(Toggled::True),
                Some((2, 2))
            ),
        ]
    );
    assert_eq!(with_role(&heard, Role::RadioGroup)[0].name, "Place");
    let vaults: Vec<_> = with_role(&heard, Role::ListBoxOption)
        .iter()
        .map(|node| (node.name.clone(), node.description.clone(), node.selected))
        .collect();
    assert_eq!(
        vaults,
        [
            (
                "Team".to_string(),
                "Documents, today".to_string(),
                Some(true)
            ),
            ("Harbor".to_string(), "Documents".to_string(), Some(false)),
        ]
    );
    let log = chosen.clone();
    let cx = probe::window(cx, move |_, cx| both(&log, cx));
    for row in ["fp-choice-0", "fp-vault-1"] {
        click(cx, row);
    }
    assert_eq!(*chosen.borrow(), [('p', 0), ('v', 1)]);
}

/// A code is read letter by letter: as a word nobody could type it. While it
/// is on its way there are empty keys, and nothing is spelled.
#[gpui::test]
fn the_code_is_spelled(cx: &mut TestAppContext) {
    let heard = of(cx, |_, _| {
        div()
            .child(CodeKeys::new("Code for Microsoft", "H7KM-2QWP"))
            .child(CodeKeys::new("Code for Microsoft", ""))
            .child(BigKeys::new(
                "Control, Option, Command, P",
                [(Some("⌃".into()), "Control".into()), (None, "P".into())],
            ))
            .into_any_element()
    });
    assert!(heard.iter().all(|node| node.role == Role::Image));
    assert_eq!(
        names(&heard),
        [
            "Code for Microsoft: H, 7, K, M, 2, Q, W, P",
            "Code for Microsoft",
            "Control, Option, Command, P"
        ]
    );
}

/// A row says its two lines once, and what stands at its end has a name of
/// its own. The time that runs down is not read out each minute.
#[gpui::test]
fn rows_and_lines_say_what_they_are(cx: &mut TestAppContext) {
    let heard = of(cx, |_, _| {
        div()
            .child(StartRow::verb(
                FpIcon::Eye,
                "The five words",
                "Only here",
                QuietVerb::new("show", "Show").on_click(|_, _, _| {}),
            ))
            .child(StartRow::switch(
                FpIcon::Mac,
                "Start with the Mac",
                "Ready and locked",
                Switch::new("login", "Start with the Mac"),
            ))
            .child(WaitingLine::new("Waiting for you", "14 minutes left"))
            .child(
                StartFacts::new()
                    .fact("iCloud Drive\nDropbox", "Both show up in Finder.")
                    .fact("Organization", "nordhafen.example")
                    .attention("Not yours"),
            )
            .into_any_element()
    });
    let said: Vec<(&str, &str)> = (heard.iter())
        .map(|node| (node.name.as_str(), node.value.as_str()))
        .collect();
    for line in [
        ("The five words", "Only here"),
        ("Show", ""),
        ("Start with the Mac", "Ready and locked"),
        ("iCloud Drive Dropbox", "Both show up in Finder."),
        ("Organization", "nordhafen.example. Not yours"),
        ("", "14 minutes left"),
    ] {
        assert!(said.contains(&line), "{line:?} in {said:?}");
    }
    assert_eq!(read_out(&heard), [("Waiting for you", Live::Polite)]);
}

/// Nothing on a page leaves it: a long name is cut, a long sentence breaks.
#[gpui::test]
fn long_names_stay_on_the_page(cx: &mut TestAppContext) {
    let long: SharedString = "Zugänge für alle Standorte und Baustellen im Norden".into();
    let cx = probe::window(cx, move |_, cx| {
        let page = StartPage::new(long.clone())
            .lead(long.clone())
            .child(
                Choices::new("Place", cx.focus_handle(), Some(0), |_, _, _| {}).choice(
                    FpIcon::Mac,
                    long.clone(),
                    long.clone(),
                ),
            )
            .child(StartRow::verb(
                FpIcon::Eye,
                long.clone(),
                long.clone(),
                QuietVerb::new("show", "Show").on_click(|_, _, _| {}),
            ))
            .action(go());
        div()
            .w(px(460.))
            .h(px(580.))
            .child(StartFrame::new(Stage::Low, page))
            .into_any_element()
    });
    cx.simulate_resize(size(px(460.), px(580.)));
    cx.run_until_parked();
    let page = cx.debug_bounds("fp-start-page").expect("the page");
    for part in [
        "fp-start-title",
        "fp-start-lead",
        "fp-choice-0",
        "fp-start-row",
        "fp-main-action",
    ] {
        let bounds = cx.debug_bounds(part).expect(part);
        assert!(
            bounds.left() >= page.left() && bounds.right() <= page.right(),
            "{part}: {bounds:?} in {page:?}"
        );
    }
}
