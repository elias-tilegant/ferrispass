//! The keys of the calendar, the pointer, and what VoiceOver hears.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::accesskit::Live;
use gpui::{
    AppContext as _, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, MouseButton, MouseDownEvent,
    MouseUpEvent, Pixels, Point, TestAppContext, VisualTestContext,
};

use super::super::super::main_window::EntryStep;
use super::super::super::main_window::nodes::heard;
use super::super::super::probe;
use super::*;
use crate::i18n::calendar::in_region;
use crate::i18n::fmt::days_written;
use crate::i18n::shown_in;

fn date(year: i32, month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(year, month, day).expect("a date")
}

actions!(around_a_calendar, [Around]);

struct Days {
    field: Entity<DayField>,
    /// The day the window hands to the field.
    day: Rc<Cell<Option<NaiveDate>>>,
    picked: Rc<RefCell<Vec<Option<NaiveDate>>>>,
    /// How often a key went to the window around the calendar.
    around: Rc<Cell<usize>>,
    /// Something else in the window that can have the keyboard.
    elsewhere: FocusHandle,
}

/// A window with one day row, which has a key binding of its own for every
/// key of the calendar, as the main window does. Like that one it lets a key
/// go on that is not meant for it.
fn days(
    cx: &mut TestAppContext,
    day: Option<NaiveDate>,
    shape: EntryShape,
) -> (Days, &mut VisualTestContext) {
    cx.update(|cx| {
        bind_keys(cx);
        let keys = [
            "up", "down", "left", "right", "enter", "escape", "pageup", "space",
        ];
        cx.bind_keys(keys.map(|key| KeyBinding::new(key, Around, Some("Window"))));
    });
    let field = cx.new(DayField::new);
    let picked = Rc::new(RefCell::new(Vec::new()));
    let around = Rc::new(Cell::new(0));
    let day = Rc::new(Cell::new(day));
    let elsewhere = cx.update(|cx| cx.focus_handle());
    cx.update(|cx: &mut App| {
        let picked = picked.clone();
        cx.subscribe(&field, move |_, event: &DayPicked, _| {
            picked.borrow_mut().push(event.0);
        })
        .detach();
    });
    let days = Days {
        field: field.clone(),
        day: day.clone(),
        picked,
        around: around.clone(),
        elsewhere: elsewhere.clone(),
    };
    let cx = probe::window(cx, move |_, _| {
        let around = around.clone();
        div()
            .size_full()
            .key_context("Window")
            .on_action(move |_: &Around, _, cx| {
                around.set(around.get() + 1);
                cx.propagate();
            })
            .child(DayRow::new(
                "note",
                shape,
                &field,
                DayShown {
                    label: "Last day".into(),
                    day: day.get(),
                    today: date(2026, 12, 23),
                    text: "Choose the day".into(),
                    note: "FerrisPass remembers only the day.".into(),
                    remove: "Remove the day".into(),
                },
            ))
            .child(div().track_focus(&elsewhere).size_4())
            .into_any_element()
    });
    cx.update(|window, _| window.activate_window());
    settle(cx);
    (days, cx)
}

impl Days {
    fn is_open(&self, cx: &mut VisualTestContext) -> bool {
        self.field.read_with(cx, |field, _| field.is_open())
    }

    fn picked(&self) -> Vec<Option<NaiveDate>> {
        self.picked.take()
    }
}

/// What has the focus: a part of the calendar, with the day the mark is at,
/// or the field.
fn focused(days: &Days, cx: &mut VisualTestContext) -> String {
    cx.update(|window, cx| {
        let field = days.field.read(cx);
        let parts = &field.parts;
        let names = [
            (&days.elsewhere, "elsewhere"),
            (&field.field, "field"),
            (&parts.remove, "remove"),
            (&parts.before, "before"),
            (&parts.after, "after"),
        ];
        if parts.days.is_focused(window) {
            return field.open.as_ref().expect("open").at.to_string();
        }
        let has = names.iter().find(|(part, _)| part.is_focused(window));
        has.map(|(_, name)| (*name).to_string()).unwrap_or_default()
    })
}

/// `key` as macOS sends it, the first time or once more while it is held.
fn key_down(cx: &mut VisualTestContext, key: &str, is_held: bool) {
    key_repeat::fake::set_held(is_held);
    cx.simulate_event(KeyDownEvent {
        keystroke: Keystroke::parse_with_os(key, gpui::OperatingSystem::Mac).expect("a key"),
        is_held,
        prefer_character_input: false,
    });
    key_repeat::fake::set_held(false);
}

fn key_up(cx: &mut VisualTestContext, key: &str) {
    let keystroke = Keystroke::parse_with_os(key, gpui::OperatingSystem::Mac).expect("a key");
    cx.simulate_event(KeyUpEvent { keystroke });
}

fn button_down(cx: &mut VisualTestContext, position: Point<Pixels>) {
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position,
        click_count: 1,
        ..MouseDownEvent::default()
    });
}

fn button_up(cx: &mut VisualTestContext, position: Point<Pixels>) {
    cx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position,
        click_count: 1,
        ..MouseUpEvent::default()
    });
}

/// Draws until the window has heard where the focus went. It hears of that
/// only while it is in front.
fn settle(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
    }
}

fn click(cx: &mut VisualTestContext, name: &'static str) {
    let at = cx.debug_bounds(name).unwrap_or_else(|| panic!("{name}"));
    cx.simulate_click(at.center(), Modifiers::default());
}

#[gpui::test]
fn return_picks_the_day_the_arrows_went_to(cx: &mut TestAppContext) {
    let (days, cx) = days(cx, Some(date(2026, 11, 30)), EntryShape::default());
    for (keys, there) in [
        ("left", date(2026, 11, 29)),
        ("right right", date(2026, 12, 2)),
        ("up", date(2026, 11, 23)),
        ("down down", date(2026, 12, 14)),
        ("pagedown", date(2026, 12, 30)),
        ("pageup pageup", date(2026, 9, 30)),
        ("up home", date(2026, 11, 23)),
        ("up end", date(2026, 11, 29)),
    ] {
        click(cx, "fp-day-field");
        assert!(days.is_open(cx), "{keys}");
        cx.simulate_keystrokes(keys);
        assert_eq!(days.picked(), [], "{keys}: nothing is picked by moving");
        cx.simulate_keystrokes("enter");
        assert_eq!(days.picked(), [Some(there)], "{keys}");
        assert!(!days.is_open(cx), "{keys}");
    }
    assert_eq!(days.around.get(), 0, "the window has heard none of it");
}

/// Space does the same, and so does a click.
#[gpui::test]
fn space_and_a_click_pick_as_well(cx: &mut TestAppContext) {
    let (days, cx) = days(cx, None, EntryShape::default());
    click(cx, "fp-day-field");
    cx.simulate_keystrokes("left space");
    assert_eq!(days.picked(), [Some(date(2026, 12, 22))]);
    click(cx, "fp-day-field");
    click(cx, "fp-day-2026-12-01");
    assert_eq!(days.picked(), [Some(date(2026, 12, 1))]);
    assert!(!days.is_open(cx));
    // The days that fill up the first week belong to the month before.
    click(cx, "fp-day-field");
    click(cx, "fp-day-2026-11-30");
    assert_eq!(days.picked(), [Some(date(2026, 11, 30))]);
}

#[gpui::test]
fn escape_closes_and_gives_the_keyboard_back(cx: &mut TestAppContext) {
    let (days, cx) = days(cx, Some(date(2026, 11, 30)), EntryShape::default());
    click(cx, "fp-day-field");
    assert!(cx.debug_bounds("fp-calendar").is_some());
    cx.simulate_keystrokes("left escape");
    assert!(!days.is_open(cx));
    assert_eq!(days.picked(), []);
    assert_eq!(days.around.get(), 0);
    assert_eq!(focused(&days, cx), "field");
    // The next one is for the window.
    cx.simulate_keystrokes("escape");
    assert_eq!(days.around.get(), 1);
}

/// Picking the day that is there already is no change.
#[gpui::test]
fn the_same_day_is_not_picked_again(cx: &mut TestAppContext) {
    let (days, cx) = days(cx, Some(date(2026, 11, 30)), EntryShape::default());
    click(cx, "fp-day-field");
    cx.simulate_keystrokes("enter");
    assert!(!days.is_open(cx));
    assert_eq!(days.picked(), []);
}

/// Tab goes round inside the calendar and never out of it.
#[gpui::test]
fn tab_goes_round_in_the_calendar(cx: &mut TestAppContext) {
    let (days, cx) = days(cx, Some(date(2026, 11, 30)), EntryShape::default());
    click(cx, "fp-day-field");
    let round = ["remove", "before", "after", "2026-11-30"];
    assert_eq!(focused(&days, cx), round[3]);
    for name in round {
        cx.simulate_keystrokes("tab");
        assert_eq!(focused(&days, cx), name);
    }
    cx.simulate_keystrokes("shift-tab");
    assert_eq!(focused(&days, cx), "after");
    // On a tool Return presses the tool. The mark goes along.
    heard::press(cx, "enter");
    assert!(days.is_open(cx));
    assert_eq!(days.picked(), []);
    assert_eq!(focused(&days, cx), "after");
    let month = heard::again(cx);
    assert_eq!(heard::read_out(&month), [("2026-12", Live::Polite)]);
    cx.simulate_keystrokes("tab");
    assert_eq!(focused(&days, cx), "2026-12-30");
    cx.simulate_keystrokes("tab");
    heard::press(cx, "enter");
    assert_eq!(days.picked(), [None]);
    assert!(!days.is_open(cx));
}

/// Without a day there is nothing to remove, and the mark is at today.
#[gpui::test]
fn without_a_day_the_calendar_opens_at_today(cx: &mut TestAppContext) {
    let (days, cx) = days(cx, None, EntryShape::default());
    click(cx, "fp-day-field");
    assert_eq!(focused(&days, cx), "2026-12-23");
    cx.simulate_keystrokes("tab");
    assert_eq!(focused(&days, cx), "before");
    let selected = heard::again(cx)
        .iter()
        .filter(|day| day.selected == Some(true))
        .count();
    assert_eq!(selected, 0);
}

/// A press on the field while the calendar is open closes it, and one beside
/// it does so too and picks nothing.
#[gpui::test]
fn a_press_outside_closes_the_calendar(cx: &mut TestAppContext) {
    let (days, cx) = days(cx, None, EntryShape::default());
    click(cx, "fp-day-field");
    assert!(days.is_open(cx));
    click(cx, "fp-day-field");
    assert!(!days.is_open(cx), "the click does not open it again");
    click(cx, "fp-day-field");
    assert!(days.is_open(cx));
    let calendar = cx.debug_bounds("fp-calendar").expect("the calendar");
    let beside = point(calendar.right() + px(40.), calendar.center().y);
    button_down(cx, beside);
    button_up(cx, beside);
    assert!(!days.is_open(cx));
    assert_eq!(days.picked(), []);
}

/// The calendar has the same size in every month, stays in the window, and
/// stands under its field.
#[gpui::test]
fn the_calendar_keeps_its_place(cx: &mut TestAppContext) {
    for shape in [
        EntryShape::default(),
        EntryShape::of(EntryStep::Narrow),
        EntryShape::of(EntryStep::Stacked),
    ] {
        let (_, cx) = days(cx, Some(date(2026, 11, 30)), shape);
        click(cx, "fp-day-field");
        let field = cx.debug_bounds("fp-day-field").expect("the field");
        let first = cx.debug_bounds("fp-calendar").expect("the calendar");
        assert_eq!(first.left(), field.left());
        assert!(first.top() > field.bottom());
        for _ in 0..14 {
            cx.simulate_keystrokes("pagedown");
            let calendar = cx.debug_bounds("fp-calendar").expect("the calendar");
            assert_eq!(calendar, first);
        }
    }
}

/// Every day says its date, today says that it is, and the chosen one is
/// chosen. The names over the columns are the region's.
#[gpui::test]
fn every_day_has_its_name(cx: &mut TestAppContext) {
    let (_, cx) = days(cx, Some(date(2026, 12, 1)), EntryShape::default());
    click(cx, "fp-day-field");
    let heard = heard::again(cx);
    let days: Vec<_> = heard
        .iter()
        .filter(|node| node.name.contains("day 2"))
        .collect();
    assert_eq!(days.len(), 42);
    assert_eq!(days[0].name, "Monday 2026-11-30");
    let today = days.iter().filter(|day| day.name.ends_with(", today"));
    assert_eq!(today.count(), 1);
    let chosen: Vec<_> = days
        .iter()
        .filter(|day| day.selected == Some(true))
        .collect();
    assert_eq!(chosen.len(), 1);
    assert_eq!(chosen[0].name, "Tuesday 2026-12-01");
    assert!(days.iter().all(|day| day.role == Role::Button));
}

#[gpui::test]
fn the_ring_shows_for_the_keyboard_only(cx: &mut TestAppContext) {
    let (_, cx) = days(cx, None, EntryShape::default());
    click(cx, "fp-day-field");
    assert!(cx.debug_bounds("fp-focus-ring-inside").is_none());
    cx.simulate_keystrokes("right");
    let ring = cx.debug_bounds("fp-focus-ring-inside").expect("a ring");
    let day = cx.debug_bounds("fp-day-2026-12-24").expect("the day");
    assert_eq!(ring, day);
}

/// In a small window it moves over as far as it has to, and not only when it
/// would be cut off.
#[gpui::test]
fn the_calendar_stays_on_the_sheet(cx: &mut TestAppContext) {
    let shape = EntryShape::of(EntryStep::Narrow);
    let (_, cx) = days(cx, Some(date(2026, 11, 30)), shape);
    click(cx, "fp-day-field");
    let calendar = |cx: &mut VisualTestContext| cx.debug_bounds("fp-calendar").expect("open");
    cx.simulate_resize(gpui::size(px(2000.), px(1500.)));
    let free = calendar(cx);
    let room = px(16.);
    for less in [-40., 0., 1., 8., 15., 16., 17., 60.].map(px) {
        let window = gpui::size(free.right() + room - less, free.bottom() + room - less);
        cx.simulate_resize(window);
        let now = calendar(cx);
        assert_eq!(now.size, free.size);
        // It never leaves at the top: there are the days.
        let moved = less.max(px(0.));
        let up = moved.min(free.top());
        assert!(
            (free.left() - now.left() - moved).abs() <= px(0.5),
            "{less:?}"
        );
        assert!((free.top() - now.top() - up).abs() <= px(0.5), "{less:?}");
    }
}

/// Only the day with the mark has the focus. A press on another one that ends
/// beside it has pressed nothing, and the arrows go on from the mark.
#[gpui::test]
fn a_day_without_the_mark_never_has_the_keyboard(cx: &mut TestAppContext) {
    let (days, cx) = days(cx, Some(date(2026, 11, 30)), EntryShape::default());
    click(cx, "fp-day-field");
    let other = cx.debug_bounds("fp-day-2026-11-11").expect("a day");
    button_down(cx, other.center());
    settle(cx);
    assert_eq!(focused(&days, cx), "2026-11-30");
    let month = cx.debug_bounds("fp-calendar-month").expect("the month");
    button_up(cx, month.center());
    assert!(days.is_open(cx));
    assert_eq!(days.picked(), []);
    cx.simulate_keystrokes("right pagedown enter");
    assert_eq!(days.picked(), [Some(date(2027, 1, 1))]);
    // VoiceOver presses them all the same.
    click(cx, "fp-day-field");
    let heard = heard::again(cx);
    let pressable = heard
        .iter()
        .filter(|node| node.name.contains("day 2") && node.pressable);
    assert_eq!(pressable.count(), 42);
}

/// A shortcut of the window or VoiceOver takes the keyboard elsewhere. The
/// calendar does not stay behind, where no Escape would close it, and does not
/// take the keyboard back.
#[gpui::test]
fn the_calendar_closes_when_the_keyboard_leaves_it(cx: &mut TestAppContext) {
    let (days, cx) = days(cx, Some(date(2026, 11, 30)), EntryShape::default());
    for tabs in 0..4 {
        click(cx, "fp-day-field");
        for _ in 0..tabs {
            cx.simulate_keystrokes("tab");
            settle(cx);
            assert!(days.is_open(cx), "from part to part it stays");
        }
        let elsewhere = days.elsewhere.clone();
        cx.update(|window, cx| window.focus(&elsewhere, cx));
        settle(cx);
        assert!(!days.is_open(cx), "{tabs}");
        assert_eq!(focused(&days, cx), "elsewhere");
        assert_eq!(days.picked(), []);
    }
}

/// The app goes to the background and comes back. Nothing in it has taken the
/// keyboard meanwhile.
#[gpui::test]
fn the_calendar_stays_while_the_window_is_in_the_background(cx: &mut TestAppContext) {
    let (days, cx) = days(cx, Some(date(2026, 11, 30)), EntryShape::default());
    click(cx, "fp-day-field");
    settle(cx);
    cx.deactivate_window();
    settle(cx);
    assert!(days.is_open(cx));
    cx.update(|window, _| window.activate_window());
    settle(cx);
    assert!(days.is_open(cx));
    assert_eq!(focused(&days, cx), "2026-11-30");
}

/// A held Escape closes the calendar and goes no further.
#[gpui::test]
fn a_held_escape_closes_only_the_calendar(cx: &mut TestAppContext) {
    let (days, cx) = days(cx, Some(date(2026, 11, 30)), EntryShape::default());
    click(cx, "fp-day-field");
    key_down(cx, "escape", false);
    assert!(!days.is_open(cx));
    for _ in 0..3 {
        key_down(cx, "escape", true);
    }
    key_up(cx, "escape");
    assert_eq!(days.around.get(), 0, "the window has heard none of it");
    key_down(cx, "escape", false);
    assert_eq!(days.around.get(), 1, "but it hears the next one");

    // Nor does one that was held before close a calendar that opens.
    click(cx, "fp-day-field");
    key_down(cx, "escape", true);
    assert!(days.is_open(cx));
}

/// A held Return picks one day. It opens the calendar neither again nor for
/// a second day.
#[gpui::test]
fn a_held_return_picks_once(cx: &mut TestAppContext) {
    for key in ["enter", "space"] {
        let (days, cx) = days(cx, Some(date(2026, 11, 30)), EntryShape::default());
        click(cx, "fp-day-field");
        key_down(cx, key, true);
        assert!(days.is_open(cx), "{key}: it was held before");
        assert_eq!(days.picked(), []);
        cx.simulate_keystrokes("right");
        key_down(cx, key, false);
        assert_eq!(days.picked(), [Some(date(2026, 12, 1))], "{key}");
        for _ in 0..3 {
            key_down(cx, key, true);
        }
        key_up(cx, key);
        assert!(!days.is_open(cx), "{key}");
        assert_eq!(days.picked(), []);
        assert_eq!(days.around.get(), 0);
        // A press of its own opens it, and one that is held a little too.
        key_down(cx, key, false);
        key_down(cx, key, true);
        key_up(cx, key);
        assert!(days.is_open(cx), "{key}");
        cx.simulate_keystrokes("escape");
    }
}

/// On a day the focus goes along and VoiceOver reads the day. On anything else
/// it stays, so the month is read out whichever way it came.
#[gpui::test]
fn a_new_month_is_read_out(cx: &mut TestAppContext) {
    let (days, cx) = days(cx, Some(date(2026, 11, 30)), EntryShape::default());
    click(cx, "fp-day-field");
    cx.simulate_keystrokes("pagedown");
    let on_a_day = heard::again(cx);
    assert_eq!(heard::read_out(&on_a_day), []);
    assert_eq!(focused(&days, cx), "2026-12-30");
    for (part, keys, month) in [
        ("remove", "pagedown", "2027-01"),
        ("before", "pageup", "2026-12"),
        ("after", "pagedown", "2027-01"),
    ] {
        cx.simulate_keystrokes("tab");
        assert_eq!(focused(&days, cx), part);
        cx.simulate_keystrokes(keys);
        let heard = heard::again(cx);
        assert_eq!(heard::read_out(&heard), [(month, Live::Polite)], "{part}");
        assert_eq!(focused(&days, cx), part);
    }
}

/// The day goes away while the focus is on the verb that would remove it. The
/// verb is gone, and the keys of the calendar work on.
#[gpui::test]
fn the_focus_does_not_stay_on_a_verb_that_is_gone(cx: &mut TestAppContext) {
    let (days, cx) = days(cx, Some(date(2026, 11, 30)), EntryShape::default());
    click(cx, "fp-day-field");
    cx.simulate_keystrokes("tab");
    settle(cx);
    assert_eq!(focused(&days, cx), "remove");
    days.day.set(None);
    settle(cx);
    assert_eq!(focused(&days, cx), "2026-11-30");
    cx.simulate_keystrokes("right enter");
    assert_eq!(days.picked(), [Some(date(2026, 12, 1))]);
}

/// Behind a lock nothing is left of the day.
#[gpui::test]
fn the_field_forgets_the_day(cx: &mut TestAppContext) {
    let (days, cx) = days(cx, Some(date(2026, 11, 30)), EntryShape::default());
    for is_open in [false, true] {
        if is_open {
            click(cx, "fp-day-field");
        }
        days.field.update(cx, |field, cx| {
            assert_eq!(field.is_open(), is_open);
            field.forget(cx);
            assert!(field.shown.is_none() && field.open.is_none() && !field.was_open);
        });
    }
}

/// On a Mac every text of a day makes a formatter. The month keeps its 43
/// texts until another one is shown, or they would read differently.
#[gpui::test]
fn the_texts_of_a_month_are_made_once(cx: &mut TestAppContext) {
    let (_, cx) = days(cx, Some(date(2026, 11, 12)), EntryShape::default());
    let mut written = days_written();
    let mut new = || {
        let before = std::mem::replace(&mut written, days_written());
        written - before
    };
    click(cx, "fp-day-field");
    settle(cx);
    assert_eq!(new(), 43);
    cx.simulate_keystrokes("right down home end");
    settle(cx);
    assert_eq!(new(), 0, "the same month");
    cx.simulate_keystrokes("pagedown");
    settle(cx);
    assert_eq!(new(), 43);
    in_region::go_to("en_GB");
    settle(cx);
    assert_eq!(new(), 43);
    shown_in::with(Language::German, || {
        settle(cx);
        settle(cx);
    });
    assert_eq!(new(), 43);
}

/// The first and the last month there are leave the places of other years
/// empty, and a day from there is not where the calendar opens.
#[gpui::test]
fn a_day_outside_the_years_cannot_be_picked(cx: &mut TestAppContext) {
    for (at, beside) in [
        (date(9999, 12, 31), "fp-day-+10000-01-01"),
        (date(1000, 1, 1), "fp-day-0999-12-31"),
    ] {
        let (days, cx) = days(cx, Some(at), EntryShape::default());
        click(cx, "fp-day-field");
        assert_eq!(focused(&days, cx), at.to_string());
        assert!(cx.debug_bounds(beside).is_none());
        let there = heard::again(cx);
        let of_the_month = there.iter().filter(|node| node.name.contains("day "));
        assert!(of_the_month.count() >= 31);
        cx.simulate_keystrokes("escape");
    }
    let outside = date(9999, 12, 31).succ_opt();
    let (days, cx) = days(cx, outside, EntryShape::default());
    click(cx, "fp-day-field");
    assert_eq!(focused(&days, cx), "2026-12-23");
}

/// Neither the day nor the words about it get into a log.
#[test]
fn a_log_does_not_say_which_day() {
    let day = date(2026, 11, 30);
    let shown = DayShown {
        label: "Last day".into(),
        day: Some(day),
        today: date(2026, 12, 23),
        text: "30 November".into(),
        note: "FerrisPass remembers only the day.".into(),
        remove: "Remove the day".into(),
    };
    for text in [
        format!("{shown:?}"),
        format!("{shown:#?}"),
        format!("{:?}", DayPicked(Some(day))),
    ] {
        for part in ["2026", "30", "Nov", "11", "12"] {
            assert!(!text.contains(part), "{text}");
        }
    }
}
