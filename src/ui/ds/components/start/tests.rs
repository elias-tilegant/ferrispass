//! What the parts of the first start promise: what VoiceOver hears, that a
//! secret reaches it only while it runs, what a key and a click do, and that
//! nothing moves where nothing may.

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, InteractiveElement as _, IntoElement as _, Modifiers, ParentElement as _,
    Role, ScrollHandle, SharedString, Styled as _, TestAppContext, VisualTestContext, Window,
    accesskit::{Live, Toggled},
    div, px, size,
};
use zeroize::Zeroizing;

use super::super::main_window::nodes::heard::{Heard, names, of, press, read_out};
use super::super::main_window::{EntryShape, GONE_ROWS, MainAction, QuietVerb};
use super::super::{Snag, Switch, probe};
use super::frame::Slide;
use super::page::find;
use super::*;
use crate::ui::ds::icons::FpIcon;
use crate::ui::ds::tokens::{TEXT_SIZE_LARGE, TEXT_SIZE_STANDARD};
use crate::ui::ds::typography::TextStyle;

mod gives_way;
mod room;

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
        let name = path.strip_prefix(&folder).expect("in it").to_string_lossy();
        if name.starts_with("tests") {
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
                "That would not take long to guess.",
                Some("Too short.".into()),
            ))
            .child(Hint::danger("c", "The third word was different.").then("Look again."))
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
            (
                "That would not take long to guess. Too short.",
                Live::Polite
            ),
            ("The third word was different. Look again.", Live::Polite),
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
            says: match n {
                0 | 1 => Some("This word is right".into()),
                2 => Some("A different one".into()),
                _ => None,
            },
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
                ("Word 1 of 5", word(0), "This word is right"),
                ("Word 2 of 5", word(1), "This word is right"),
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

/// A digit stands on a cap, as the key it is. It ends where the page does, and
/// on a door it is as far from the top as from the side.
#[gpui::test]
fn the_digits_are_keys(cx: &mut TestAppContext) {
    let quiet = |_: &gpui::ClickEvent, _: &mut Window, _: &mut App| {};
    for door in [false, true] {
        let cx = probe::window(cx, move |_, _| {
            let way = match door {
                true => Door::new(1, DoorSign::File, "Open", "KeePass.", quiet).into_any_element(),
                false => Ways::new([Way::new(3, "Join", quiet)]).into_any_element(),
            };
            div()
                .debug_selector(|| "page".into())
                .w(px(300.))
                .flex()
                .child(way)
                .into_any_element()
        });
        let mut at = |part| cx.debug_bounds(part).expect(part);
        let (page, cap) = (at("page"), at("fp-keycap"));
        let to_the_edge = page.right() - cap.right();
        match door {
            true => assert_eq!(to_the_edge, cap.top() - page.top()),
            false => assert_eq!(to_the_edge, px(0.)),
        }
    }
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

/// What a way leads to can take two lines, and none of it is cut.
#[gpui::test]
fn the_text_of_a_way_takes_a_second_line(cx: &mut TestAppContext) {
    let nothing = |_: &gpui::ClickEvent, _: &mut Window, _: &mut App| {};
    let cx = probe::window(cx, move |_, _| {
        let long = "One word after the other, until a line is full. ".repeat(3);
        let ways = [
            Way::new(1, "Short", nothing).text("One line."),
            Way::new(2, "Long", nothing).text(long),
            Way::new(3, "Alone", nothing),
        ];
        div().w(px(700.)).child(Ways::new(ways)).into_any_element()
    });
    let mut high = |way: &'static str| cx.debug_bounds(way).expect("a way").size.height;
    let (short, long, alone) = (high("fp-way-1"), high("fp-way-2"), high("fp-way-3"));
    assert!(alone < short && short < long, "{alone} {short} {long}");
}

/// One line under the title or two: the titles of two doors begin at the same
/// height, and the doors are as high as they always are.
#[gpui::test]
fn the_titles_of_two_doors_are_in_line(cx: &mut TestAppContext) {
    let nothing = |_: &gpui::ClickEvent, _: &mut Window, _: &mut App| {};
    let cx = probe::window(cx, move |window, _| {
        window.set_rem_size(px(TEXT_SIZE_STANDARD));
        div()
            .w(px(380.))
            .gap(px(12.))
            .flex()
            .child(Door::new(1, DoorSign::Chest, "New", "Short.", nothing))
            .child(Door::new(
                2,
                DoorSign::File,
                "Open",
                "Words in two lines, not more.",
                nothing,
            ))
            .into_any_element()
    });
    let mut at = |part: &'static str| cx.debug_bounds(part).expect(part);
    let [short, long] = ["fp-door-title-1", "fp-door-title-2"].map(&mut at);
    assert_eq!(short.top(), long.top());
    // What stands under the longer one takes two lines.
    let [first, second] = ["fp-door-1", "fp-door-2"].map(&mut at);
    let under = f32::from(second.bottom() - long.bottom()) - 14.;
    assert!((under - 2. - 32.).abs() < 1.5, "{under}");
    assert_eq!(first.size.height, px(126.));
    assert_eq!(second.size.height, px(126.));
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
                StartPage::new("Title").facts(
                    StartFacts::new()
                        .fact("iCloud Drive\nDropbox", "Both show up in Finder.")
                        .fact("Organization", "nordhafen.example")
                        .attention("Not yours"),
                ),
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
    let read = [("Waiting for you", Live::Polite), ("Title", Live::Polite)];
    assert_eq!(read_out(&heard), read);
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

/// On a small display the air above a picture goes first, and then the chest
/// goes down behind the sheet. Over a sheet that reaches to the top there is
/// neither.
#[test]
fn a_low_window_takes_the_air_away() {
    for (stage, least) in [
        (Stage::Low, 44.),
        (Stage::Welcome, 198.),
        (Stage::Slip, 198.),
        (Stage::High, 198.),
        (Stage::Keys, 198.),
        (Stage::Code, 198.),
        (Stage::Asleep, 194.),
        (Stage::Glad, 190.),
    ] {
        assert_eq!(stage.height_in(WINDOW.1), stage.height());
        assert_eq!(stage.height_in(2_000.), stage.height());
        assert_eq!(stage.height_in(300.), least);
        let a_little = stage.height_in(WINDOW.1 - 10.);
        assert_eq!(a_little, (stage.height() - 10.).max(least));
    }
    // His picture is as high as it was.
    let picture = |window| Stage::Glad.height_in(window) + Stage::Glad.sinks_in(window);
    assert_eq!(picture(WINDOW.1), 268.);
    assert_eq!(picture(WINDOW.1 - 28.), 240.);
    assert_eq!(picture(WINDOW.1 - 60.), 240.);
    assert_eq!(picture(300.), 240.);
    assert_eq!(
        Stage::Asleep.sinks_in(300.),
        Stage::Asleep.sinks_in(WINDOW.1)
    );
}

/// Ferris beside what went wrong takes room that nobody needs. In a low window,
/// and over a page that is long, he is gone as a whole, and the page is where it
/// is without him.
#[gpui::test]
fn he_is_there_whole_or_not_at_all(cx: &mut TestAppContext) {
    let higher = Rc::new(Cell::new(0.));
    let last = higher.clone();
    let cx = probe::window(cx, move |window, _| {
        window.set_rem_size(px(TEXT_SIZE_STANDARD));
        let part = div().flex_none().h(px(last.get()));
        let page = StartPage::new("Title").child(part).action(go());
        Stage::beside("him", Snag::NoAccess, page).into_any_element()
    });
    let mut look = |high: f32, part: f32| {
        higher.set(part);
        cx.simulate_resize(size(px(WINDOW.0), px(high)));
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        let sheet = cx.debug_bounds("fp-start-sheet").expect("the sheet");
        let him = cx.debug_bounds("fp-start-beside").expect("he");
        let is_there = him.left() < px(WINDOW.0);
        if is_there {
            assert_eq!(him.center().x, px(WINDOW.0 / 2.));
            assert!((him.bottom() - sheet.top()).abs() < px(1.), "his feet");
            assert!(him.top() > px(44.), "{him:?} is in the first line");
        }
        (is_there, f32::from(sheet.top()))
    };
    assert_eq!(look(WINDOW.1, 10.), (true, 156.));
    assert_eq!(look(569., 10.), (true, 146.));
    assert_eq!(look(540., 10.), (true, 146.));
    assert_eq!(look(539., 10.), (false, 44.), "a low window");
    assert_eq!(look(WINDOW.1, 10.), (true, 156.));
    let (is_there, edge) = look(WINDOW.1, 330.);
    assert!(!is_there && edge < 146., "a long page: {edge}");
    assert_eq!(look(WINDOW.1, 900.), (false, 44.), "one that scrolls");
}

/// Somebody clicks, and the next page says that something went wrong: its
/// sheet is there at once.
#[gpui::test]
fn the_sheet_does_not_slide_beside_an_error(cx: &mut TestAppContext) {
    for still in [false, true] {
        let stage = Rc::new(Cell::new(Stage::High));
        let shown = stage.clone();
        let cx = probe::window(cx, move |window, _| {
            window.set_rem_size(px(TEXT_SIZE_STANDARD));
            let frame = StartFrame::new(shown.get(), StartPage::new("Title"));
            div()
                .size_full()
                .child(frame.still(still))
                .into_any_element()
        });
        cx.update(|window, _| window.activate_window());
        cx.simulate_resize(size(px(460.), px(580.)));
        let top = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
            cx.debug_bounds("fp-start-sheet").expect("the sheet").top()
        };
        assert_eq!(top(cx), px(212.));
        cx.simulate_click(gpui::point(px(5.), px(5.)), Modifiers::default());
        stage.set(Stage::Low);
        assert_eq!(top(cx), px(if still { 44. } else { 212. }));
    }
}

/// Nothing of the page is left for Tab and VoiceOver under a file that is
/// held over it, and no password either.
#[gpui::test]
fn a_held_file_takes_the_place_of_the_page(cx: &mut TestAppContext) {
    let heard = of(cx, |_, _| {
        let side = SideCell::roll("roll", "Roll again", |_, _, _| {});
        let page = StartPage::new("Your master password")
            .child(WordTiles::new("Your master password", secrets(&WORDS), side).assistive(true))
            .action(go());
        StartFrame::new(Stage::Low, page)
            .instead(Some(DropArea::new("Let go", Some("Team.kdbx")).held()))
            .into_any_element()
    });
    let values: Vec<&str> = heard.iter().map(|node| node.value.as_str()).collect();
    assert_eq!(values, ["Let go. Team.kdbx"], "{heard:?}");
}

/// In a step and in a fact the last word takes the one before it along. A name
/// stays as somebody wrote it.
#[gpui::test]
fn the_last_word_of_a_step_and_of_a_fact_is_not_alone(cx: &mut TestAppContext) {
    // Room for twelve letters. In tests each is as wide as 0.6 of the size.
    let room = 12.1 * 0.6 * TextStyle::Body.size();
    let lines = |cx: &mut TestAppContext, says: &'static str, of_a_step: bool| {
        let (name, beside) = match of_a_step {
            true => ("fp-step-0", 12. + 12.),
            false => ("fp-start-fact-0", 96. + 16.),
        };
        let cx = probe::window(cx, move |window, _| {
            window.set_rem_size(px(TEXT_SIZE_STANDARD));
            let page = StartPage::new("Title");
            let page = match of_a_step {
                true => page.steps(Steps::new().step(says)),
                false => page.facts(StartFacts::new().fact("Here", says)),
            };
            let sides = 2. * 32.;
            div()
                .w(px(sides + beside + room))
                .child(page)
                .into_any_element()
        });
        let height = cx.debug_bounds(name).expect(name).size.height;
        (height / px(TextStyle::Body.line_height())).round()
    };
    let sentence = "Move 3 plants into their place.";
    // Move | 3 plants | into | their place.
    assert_eq!(lines(cx, sentence, true), 4.);
    assert_eq!(lines(cx, sentence, false), 4.);
    // Move 3 | plants into | their place
    assert_eq!(lines(cx, "Move 3 plants into their place", false), 3.);
}

/// A name stands level with what it stands for, below a hairline too.
#[gpui::test]
fn a_name_is_level_with_its_fact(cx: &mut TestAppContext) {
    let cx = probe::window(cx, |_, _| {
        let facts = StartFacts::new().fact("Here", "One").fact("There", "Two");
        let facts = facts.is_a_file().fact("Elsewhere", "Three");
        StartPage::new("Title").facts(facts).into_any_element()
    });
    for n in 0..3 {
        let [name, fact] = ["name", "says"].map(|part| {
            let part = format!("fp-start-{part}-{n}").leak();
            cx.debug_bounds(part).expect("a line").top()
        });
        assert_eq!(name, fact, "line {n}");
    }
}

/// A name that is a part of another word is not what stands out.
#[test]
fn the_name_that_stands_out_is_the_quoted_one() {
    let found = |text: &str, name: &str| find(text, name).map(|at| at.start);
    let text = "Your vault “our” is on this Mac.";
    assert_eq!(found(text, "our"), text.find("our”"));
    let text = "Dein Tresor „ein“ liegt auf diesem Mac.";
    assert_eq!(found(text, "ein"), text.find("ein“"));
    assert_eq!(found("142 entries in 9 folders.", "142 entries"), Some(0));
    assert_eq!(found("Your vault is on this Mac.", ""), None);
    assert_eq!(found("Your vault is on this Mac.", "Team"), None);
}

/// Three rows that can have the keyboard, in a window with room for one.
fn too_much(window: &mut Window, _: &mut App) -> AnyElement {
    window.set_rem_size(px(TEXT_SIZE_STANDARD));
    StartFrame::new(Stage::Low, three_rows()).into_any_element()
}

fn three_rows() -> StartPage {
    let nothing = |_: &gpui::ClickEvent, _: &mut Window, _: &mut App| {};
    let rows = [("Show", "a"), ("Look", "b"), ("Hide", "c")].map(|(word, id)| {
        div()
            .debug_selector(move || format!("row-{id}"))
            .flex_none()
            .pb(px(90.))
            .child(StartRow::verb(
                FpIcon::Eye,
                word,
                "Text",
                QuietVerb::new(id, word).on_click(nothing),
            ))
    });
    StartPage::new("Title")
        .lead("A sentence.")
        .children(rows)
        .action(go())
}

/// What has no room between the title and the main action scrolls, and those
/// two stay. Tab scrolls to where it leads, and does so once.
#[gpui::test]
fn the_middle_of_a_page_scrolls(cx: &mut TestAppContext) {
    let cx = probe::window(cx, too_much);
    cx.simulate_resize(size(px(460.), px(400.)));
    let at = |cx: &mut VisualTestContext, what| {
        // The one that scrolls, and the one after it.
        for _ in 0..2 {
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
        }
        cx.debug_bounds(what).unwrap_or_else(|| panic!("{what}"))
    };
    let title = at(cx, "fp-start-title");
    let foot = at(cx, "fp-start-foot");
    let middle = at(cx, "fp-start-middle");
    assert!(title.bottom() <= middle.top() && middle.bottom() <= foot.top());
    assert!(foot.bottom() <= px(400.), "{foot:?}");
    assert!(at(cx, "row-c").top() > middle.bottom(), "it has no room");

    let first = at(cx, "row-a").top();
    let tab = |cx: &mut VisualTestContext| {
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
    };
    cx.update(|window, cx| window.focus_next(cx));
    assert_eq!(at(cx, "row-a").top(), first, "that one was there");
    tab(cx);
    tab(cx);
    let ring = at(cx, "fp-focus-ring");
    let last = at(cx, "row-c");
    assert!(last.contains(&ring.center()), "{ring:?} in {last:?}");
    assert!(ring.bottom() <= middle.bottom() && ring.top() >= middle.top());
    assert_eq!(at(cx, "fp-start-title"), title);
    assert_eq!(at(cx, "fp-start-foot"), foot);

    // Whoever scrolls away stays there.
    let scrolled = last.top();
    cx.simulate_event(gpui::ScrollEvent {
        position: middle.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(500.))),
        ..Default::default()
    });
    assert!(at(cx, "row-c").top() > scrolled);
    assert_eq!(at(cx, "row-a").top(), first);
}

/// The line above says what went wrong while the keyboard is far below it, or
/// just goes there. The page goes up to the line and stays. It follows the
/// keyboard again once that goes on.
#[gpui::test]
fn what_went_wrong_above_stays_in_view(cx: &mut TestAppContext) {
    for goes_there in [false, true] {
        let wrong = Rc::new(Cell::new(false));
        let is_wrong = wrong.clone();
        let cx = probe::window(cx, move |window, _| {
            window.set_rem_size(px(TEXT_SIZE_STANDARD));
            let line = match is_wrong.get() {
                true => Hint::danger("line", "It was not saved."),
                false => Hint::known("line", FpIcon::Security, "Nothing is saved yet."),
            };
            StartFrame::new(Stage::Low, three_rows().line(line)).into_any_element()
        });
        cx.simulate_resize(size(px(460.), px(400.)));
        let frames = |cx: &mut VisualTestContext, many| {
            for _ in 0..many {
                cx.update(|window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                });
            }
        };
        // Clear of the fade above.
        let in_view = |cx: &mut VisualTestContext, what| {
            let [middle, what] = ["fp-start-middle", what].map(|it| cx.debug_bounds(it).expect(it));
            middle.top() + px(GONE_ROWS - 1.) <= what.top()
                && what.bottom() <= middle.bottom() + px(1.)
        };
        cx.update(|window, cx| window.focus_next(cx));
        frames(cx, 2);
        cx.simulate_keystrokes("tab");
        frames(cx, 2);
        if !goes_there {
            cx.simulate_keystrokes("tab");
            frames(cx, 2);
            assert!(in_view(cx, "fp-focus-ring"));
            assert!(!in_view(cx, "fp-start-hint"), "the test needs them apart");
        }

        wrong.set(true);
        if goes_there {
            cx.simulate_keystrokes("tab");
        }
        // The first frame knows where the line is.
        frames(cx, 1);
        for n in 0..4 {
            frames(cx, 1);
            assert!(in_view(cx, "fp-start-hint"), "{goes_there}, frame {n}");
        }
        assert!(!in_view(cx, "fp-focus-ring"), "the test needs them apart");
        cx.simulate_keystrokes("shift-tab");
        frames(cx, 2);
        assert!(in_view(cx, "fp-focus-ring"), "{goes_there}");
    }
}

/// What went wrong stands at the end. It is in view as soon as it is there,
/// and again when it is something else. Until then the page stays where
/// somebody has scrolled to.
#[gpui::test]
fn what_went_wrong_comes_into_view(cx: &mut TestAppContext) {
    let wrong = Rc::new(Cell::new(None::<&str>));
    let says = wrong.clone();
    let cx = probe::window(cx, move |window, _| {
        window.set_rem_size(px(TEXT_SIZE_STANDARD));
        let part = |name: &'static str, height| {
            div()
                .debug_selector(move || name.into())
                .flex_none()
                .h(px(height))
        };
        let page = StartPage::new("Title")
            .child(part("begins", 400.))
            .child(part("ends", 30.))
            .went_wrong(says.get().map(Into::into))
            .action(go());
        StartFrame::new(Stage::Low, page).into_any_element()
    });
    cx.simulate_resize(size(px(460.), px(400.)));
    let mut ends_in_view = |now: Option<&'static str>, scrolls_up: bool| {
        wrong.set(now);
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let middle = cx.debug_bounds("fp-start-middle").expect("the middle");
        let end = cx.debug_bounds("ends").expect("the end").bottom();
        if scrolls_up {
            cx.simulate_event(gpui::ScrollEvent {
                position: middle.center(),
                delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(500.))),
                ..Default::default()
            });
        }
        end <= middle.bottom()
    };
    assert!(!ends_in_view(None, false));
    assert!(ends_in_view(Some("No room"), true));
    assert!(!ends_in_view(Some("No room"), false), "it was read");
    assert!(ends_in_view(Some("Not allowed"), true));
    assert!(!ends_in_view(None, false));
    assert!(ends_in_view(Some("Not allowed"), false));
}

/// A list takes the room there is and scrolls on its own, down to three rows.
/// In a window that is lower still the page scrolls.
#[gpui::test]
fn a_list_keeps_the_page_still(cx: &mut TestAppContext) {
    let scroll = ScrollHandle::new();
    let list = scroll.clone();
    let cx = probe::window(cx, move |window, _| {
        window.set_rem_size(px(TEXT_SIZE_STANDARD));
        let rows = (0..12).map(|n| VaultRow {
            name: format!("Vault {n}").into(),
            place: "Documents".into(),
            saved: None,
        });
        let rows = VaultRows::new("vaults", "Which?", rows.collect(), 0, &list, |_, _, _| {});
        let page = StartPage::new("Title")
            .with_a_list()
            .lead("A sentence.")
            .child(rows)
            .child(div().debug_selector(|| "below".into()).h(px(20.)))
            .action(go());
        StartFrame::new(Stage::Low, page).into_any_element()
    });
    for height in [580., 460.] {
        cx.simulate_resize(size(px(460.), px(height)));
        cx.run_until_parked();
        let middle = cx.debug_bounds("fp-start-middle").expect("the middle");
        let below = cx.debug_bounds("below").expect("what is below the list");
        assert!(below.bottom() <= middle.bottom(), "at {height}");
        assert!(scroll.max_offset().y > px(0.));
        assert!(scroll.bounds().size.height >= px(3. * 46.), "at {height}");
    }
}

/// "Organization" is longer than the names before it, and what they stand for
/// begins at one edge all the same, in both text sizes.
#[gpui::test]
fn what_the_names_of_a_letter_stand_for_begins_at_one_edge(cx: &mut TestAppContext) {
    for text_size in [TEXT_SIZE_STANDARD, TEXT_SIZE_LARGE] {
        for names in [["Name", "Organization"], ["Name", "Kind"]] {
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(text_size));
                let facts = names.map(|name| (name.into(), "What it is".into()));
                Letter::new("Title", "Text", facts).into_any_element()
            });
            let [first, second] = ["fp-letter-fact-0", "fp-letter-fact-1"]
                .map(|fact| cx.debug_bounds(fact).expect("a fact").left());
            assert_eq!(first, second, "{names:?} at {text_size}");
        }
    }
}

/// A row without a place has no comma where it would be, and a group in which
/// nothing is chosen shows that it has the keyboard.
#[gpui::test]
fn what_is_missing_in_a_choice_leaves_no_hole(cx: &mut TestAppContext) {
    let heard = of(cx, |_, _| {
        let row = |place: &'static str, saved: Option<&'static str>| VaultRow {
            name: "Team".into(),
            place: place.into(),
            saved: saved.map(Into::into),
        };
        let rows = vec![
            row("", Some("today")),
            row("Documents", None),
            row("", None),
            row("Documents", Some("today")),
        ];
        VaultRows::new(
            "vaults",
            "Which?",
            rows,
            0,
            &ScrollHandle::new(),
            |_, _, _| {},
        )
        .into_any_element()
    });
    let said: Vec<_> = with_role(&heard, Role::ListBoxOption)
        .iter()
        .map(|node| node.description.as_str())
        .collect();
    assert_eq!(said, ["today", "Documents", "", "Documents, today"]);

    let cx = probe::window(cx, |window, cx| {
        let focus = window
            .use_keyed_state("focus", cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        div()
            .p_4()
            .child(
                Choices::new("Place", focus, None, |_, _, _| {})
                    .choice(FpIcon::Mac, "On this Mac", "Text")
                    .choice(FpIcon::Folder, "Another folder", "Text"),
            )
            .into_any_element()
    });
    assert_eq!(cx.debug_bounds("fp-focus-ring-inside"), None);
    cx.simulate_keystrokes("tab");
    cx.update(|window, cx| window.focus_next(cx));
    cx.run_until_parked();
    let ring = cx.debug_bounds("fp-focus-ring-inside").expect("a ring");
    for row in ["fp-choice-0", "fp-choice-1"] {
        let row = cx.debug_bounds(row).expect("a row");
        assert!(ring.contains(&row.center()));
    }
}

/// The arrows move a choice while something else has the keyboard: the group,
/// or the field for the search. VoiceOver follows the chosen row, and only
/// then.
#[test]
fn voiceover_goes_along_with_the_arrows() {
    let calls = probe::calls_in("start/choice.rs", "aria_active_descendant(");
    assert_eq!(calls.len(), 2);
    let source = include_str!("choice.rs");
    for when in [
        ".when(chosen && has_keyboard,",
        ".when(chosen && self.has_keyboard,",
    ] {
        assert!(source.contains(when), "{when}");
    }
}
