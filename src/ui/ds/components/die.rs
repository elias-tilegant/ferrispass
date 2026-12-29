//! The die that rolls a new password: a button in the password field while
//! an entry is edited.
//!
//! A hidden password looks the same before and after. The new side of the
//! die is the only sign that it is a new one, so it always lands on a side
//! that looks clearly different from the one it showed: where nothing moves,
//! one dot more would go unseen. Within that the side is a random number of
//! its own. A [`Die`] never gets to see the password, and what it shows says
//! nothing about it.
//!
//! It hops and turns once in 320 ms after a click, and shows two sides on
//! the way. The password is new in the first frame, and a second click
//! starts at once. After a key, with Reduce Motion and on the entry of a
//! production system the side changes and nothing moves.

use std::cell::Cell;
use std::f32::consts::PI;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    App, ClickEvent, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, SharedString, Styled as _, Window, div,
};
use rand::Rng as _;

use super::AccessibilityId;
use super::picture_button::PictureButton;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, Turned, glyph, glyph_turned};
use crate::ui::ds::motion::{self, Input, Token, between, ease_out};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

const SIDES: [FpIcon; 6] = [
    FpIcon::Dice1,
    FpIcon::Dice2,
    FpIcon::Dice3,
    FpIcon::Dice4,
    FpIcon::Dice5,
    FpIcon::Dice6,
];

/// The dots on each side, in rows of three from the top left.
const DOTS: [u16; 6] = [
    0b000_010_000,
    0b100_000_001,
    0b100_010_001,
    0b101_000_101,
    0b101_010_101,
    0b101_101_101,
];

/// Whether nobody takes one of these sides for the other at 16 points: at
/// least three dots come or go.
const fn differ_clearly(one: usize, other: usize) -> bool {
    (DOTS[one] ^ DOTS[other]).count_ones() >= 3
}

/// How long the die rolls.
const ROLLS: Duration = Token::Long.base();
/// When it shows the second side, and when the one it lands on, in
/// milliseconds.
const TURNS: (f32, f32) = (90.0, 200.0);
/// How high it hops, in points at text size 13, and until when.
const HOP: (f32, f32) = (4.0, 260.0);

#[derive(Clone, Copy, Debug, PartialEq)]
struct Roll {
    /// The side it showed when it was thrown.
    from: usize,
    via: usize,
    began: Instant,
}

/// Which side is up, counted from zero, and the roll that leads there.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Lies {
    side: usize,
    roll: Option<Roll>,
}

impl Roll {
    /// The die `at` milliseconds into the roll that ends on `to`.
    fn picture(from: usize, via: usize, to: usize, at: f32) -> Picture {
        let side = if at < TURNS.0 {
            from
        } else if at < TURNS.1 {
            via
        } else {
            to
        };
        Picture {
            side,
            turn: 360.0 * ease_out(between(at, 0.0, ROLLS.as_millis() as f32)),
            lift: HOP.0 * (PI * between(at, 0.0, HOP.1)).sin(),
        }
    }
}

/// How the die is drawn at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Picture {
    side: usize,
    turn: f32,
    lift: f32,
}

impl Lies {
    fn at(&self, now: Instant) -> (Picture, bool) {
        let rolls = self.roll.and_then(|roll| {
            let elapsed = now.saturating_duration_since(roll.began);
            (elapsed < ROLLS).then_some((roll, elapsed.as_secs_f32() * 1000.0))
        });
        let Some((roll, at)) = rolls else {
            let still = Picture {
                side: self.side,
                turn: 0.0,
                lift: 0.0,
            };
            return (still, false);
        };
        (Roll::picture(roll.from, roll.via, self.side, at), true)
    }
}

/// One of the sides that `fits`, each as likely as the others.
fn a_side(fits: impl Fn(usize) -> bool) -> usize {
    let mut rng = rand::rng();
    loop {
        let side = rng.random_range(0..SIDES.len());
        if fits(side) {
            return side;
        }
    }
}

/// The die on one button. Whoever draws the button keeps it, throws it with
/// [`Die::roll`] and shows it with [`Die::face`].
#[derive(Clone, Debug)]
pub struct Die(Rc<Cell<Lies>>);

impl Default for Die {
    /// With five up, as the glyph `dice` has it.
    fn default() -> Self {
        Self(Rc::new(Cell::new(Lies {
            side: 4,
            roll: None,
        })))
    }
}

impl Die {
    /// Throws the die, also while it still rolls. After anything but a click
    /// it shows its new side at once. The caller draws the next frame.
    pub fn roll(&self, input: Input, cx: &App) {
        let now = cx.background_executor().now();
        let lies = self.0.get();
        let from = lies.at(now).0.side;
        // Another one than it was about to land on, too: two quick clicks
        // are two passwords.
        let side = a_side(|side| differ_clearly(from, side) && side != lies.side);
        let moves = input == Input::Pointer && motion::springs_allowed(cx);
        self.0.set(Lies {
            side,
            roll: moves.then(|| Roll {
                from,
                via: a_side(|via| via != from && via != side),
                began: now,
            }),
        });
    }

    pub fn face(&self) -> DieFace {
        DieFace {
            die: self.clone(),
            frame: None,
            size: IconSize::Standard16,
        }
    }
}

/// The die as it lies or rolls, 16 by 16, in the text color around it. It
/// has no node.
#[derive(IntoElement)]
pub struct DieFace {
    die: Die,
    frame: Option<Picture>,
    size: IconSize,
}

impl DieFace {
    /// The picture `elapsed` into a roll that shows these three sides, from
    /// 1 to 6, one after the other. It stays as it is.
    pub fn frame(sides: [usize; 3], elapsed: Duration) -> Self {
        let [from, via, to] = sides.map(|side| side.clamp(1, SIDES.len()) - 1);
        let at = elapsed.min(ROLLS).as_secs_f32() * 1000.0;
        Self {
            die: Die::default(),
            frame: Some(Roll::picture(from, via, to, at)),
            size: IconSize::Standard16,
        }
    }

    /// 24 by 24, beside the five words of the first start.
    pub fn large(mut self) -> Self {
        self.size = IconSize::Words24;
        self
    }

    /// How the die is drawn now, and whether it still rolls.
    fn now(&self, window: &mut Window, cx: &mut App) -> (Picture, bool) {
        let die = &self.die.0;
        if !motion::may_move(window, cx) {
            die.set(Lies {
                roll: None,
                ..die.get()
            });
        }
        let (picture, rolls) = die.get().at(cx.background_executor().now());
        if rolls {
            window.request_animation_frame();
        }
        #[cfg(test)]
        tests::note(picture);
        (picture, rolls)
    }
}

impl RenderOnce for DieFace {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (picture, turned) = match self.frame {
            Some(picture) => (picture, true),
            None => self.now(window, cx),
        };
        let ink = window.text_style().color;
        let icon = SIDES[picture.side];
        let size = self.size;
        div()
            .debug_selector(|| "fp-die".into())
            .flex_none()
            .size(u(size.points()))
            .child(if turned {
                let place = Turned {
                    degrees: picture.turn,
                    around: (8.0, 8.0),
                    lift: picture.lift,
                };
                glyph_turned(icon, size, place, window).text_color(ink)
            } else {
                glyph(icon, size).text_color(ink)
            })
    }
}

/// The button with the die and a word beside it, as wide as they are. Its
/// name says more than its label: what is rolled.
#[derive(IntoElement)]
pub struct RollButton {
    button: PictureButton,
    label: SharedString,
    still: bool,
}

impl RollButton {
    /// `label` is what the button shows, such as "Roll", and `name` what
    /// VoiceOver reads, such as "Roll a new password".
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        name: impl Into<SharedString>,
    ) -> Self {
        Self {
            button: PictureButton::new(id.into(), name.into()),
            label: label.into(),
            still: false,
        }
    }

    /// For the entry of a production system, where nothing plays: the side
    /// changes and does not roll.
    pub fn still(mut self, still: bool) -> Self {
        self.still = still;
        self
    }

    pub fn accessibility_id(mut self, id: AccessibilityId) -> Self {
        self.button.accessibility_id = Some(id);
        self
    }

    /// `handler` makes the new password. It runs before the die is thrown.
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.button.handles(handler);
        self
    }

    fn into_base(mut self, window: &mut Window, cx: &mut App) -> gpui_base::Button {
        let id = (self.button.id.clone(), "die");
        let die = window.use_keyed_state(id, cx, |_, _| Die::default());
        let face = die.read(cx).face();
        if let Some(handler) = self.button.on_click.take() {
            let still = self.still;
            self.button.handles(move |click, window, cx| {
                handler(click, window, cx);
                let input = if still {
                    Input::Keyboard
                } else {
                    motion::input_of(click)
                };
                die.update(cx, |die, cx| {
                    die.roll(input, cx);
                    cx.notify();
                });
            });
        }
        let text = cx.ds().colors.button_quiet_text.hsla;
        self.button
            .base(window, cx)
            .px(u(dimension::SPACE_12))
            .gap(u(dimension::SPACE_8))
            .text_style(TextStyle::Headline)
            .text_color(text)
            .child(face)
            .child(self.label)
    }
}

impl RenderOnce for RollButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.into_base(window, cx)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use gpui::{Modifiers, Role, TestAppContext, VisualTestContext, point, px};
    use gpui_component::WindowExt as _;

    use super::super::probe;
    use super::*;

    thread_local! {
        static DRAWN: RefCell<Vec<Picture>> = const { RefCell::new(Vec::new()) };
    }

    pub(super) fn note(picture: Picture) {
        DRAWN.with_borrow_mut(|drawn| drawn.push(picture));
    }

    fn drawn() -> Vec<Picture> {
        DRAWN.take()
    }

    fn lies(side: usize) -> Picture {
        Picture {
            side,
            turn: 0.0,
            lift: 0.0,
        }
    }

    fn button(cx: &mut TestAppContext, still: bool) -> &mut VisualTestContext {
        cx.update(|cx| cx.set_reduce_motion(false));
        let cx = probe::window(cx, move |_, _| {
            RollButton::new("roll", "Roll", "Roll a new password")
                .still(still)
                .on_click(|_, _, _| {})
                .into_any_element()
        });
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        assert_eq!(drawn().last(), Some(&lies(4)));
        cx
    }

    fn click(cx: &mut VisualTestContext) {
        cx.simulate_click(point(px(20.0), px(14.0)), Modifiers::default());
        cx.run_until_parked();
    }

    fn next_frame(cx: &mut VisualTestContext, later: u64) -> usize {
        cx.background_executor
            .advance_clock(Duration::from_millis(later));
        cx.run_until_parked();
        let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        asked
    }

    /// It turns once, hops, shows three different sides, and lies still.
    #[gpui::test]
    fn the_die_rolls_once_and_lands_on_another_side(cx: &mut TestAppContext) {
        let cx = button(cx, false);
        click(cx);
        for _ in 0..32 {
            assert!(next_frame(cx, 10) > 0, "it rolls for 320 ms");
        }
        assert_eq!(next_frame(cx, 10), 0, "and then lies");
        let rolled = drawn();
        let mut sides: Vec<usize> = rolled.iter().map(|picture| picture.side).collect();
        sides.dedup();
        let [from, via, to] = sides[..] else {
            panic!("three sides: {sides:?}");
        };
        assert_eq!(from, 4);
        assert!(via != from && via != to && to != from, "{sides:?}");
        assert!(rolled[..32].is_sorted_by(|a, b| a.turn <= b.turn));
        assert!((355.0..360.0).contains(&rolled[31].turn), "a whole turn");
        assert_eq!(rolled.last(), Some(&lies(to)));
        let highest = rolled
            .iter()
            .map(|picture| picture.lift)
            .fold(0.0, f32::max);
        assert!((3.9..=4.0).contains(&highest), "{highest}");
        for _ in 0..100 {
            assert_eq!(next_frame(cx, 16), 0);
        }
        assert!(drawn().is_empty());
    }

    /// Two quick clicks are two passwords: the second throw begins at once,
    /// with the side that shows, and lands on another side than the first.
    #[gpui::test]
    fn a_second_click_throws_again_at_once(cx: &mut TestAppContext) {
        let die = Die::default();
        cx.update(|cx| {
            cx.set_reduce_motion(false);
            die.roll(Input::Pointer, cx);
        });
        let first = die.0.get();
        cx.executor().advance_clock(Duration::from_millis(150));
        cx.update(|cx| die.roll(Input::Pointer, cx));
        let second = die.0.get();
        let roll = second.roll.expect("it rolls");
        assert_eq!(roll.from, first.roll.unwrap().via, "what showed");
        assert_ne!(second.side, first.side);
        cx.update(|cx| {
            let now = cx.background_executor().now();
            assert_eq!(roll.began, now);
        });
    }

    /// After Space, for VoiceOver, on a production entry, and with Reduce
    /// Motion the side is another one in the next frame.
    #[gpui::test]
    fn without_a_click_only_the_side_changes(cx: &mut TestAppContext) {
        for way in ["Space", "production", "Reduce Motion"] {
            let cx = button(cx, way == "production");
            match way {
                "Space" => {
                    cx.update(|window, cx| window.focus_next(cx));
                    cx.simulate_keystrokes("space");
                    cx.simulate_event(gpui::KeyUpEvent {
                        keystroke: gpui::Keystroke::parse_with_os(
                            "space",
                            gpui::OperatingSystem::Mac,
                        )
                        .unwrap(),
                    });
                }
                "production" => click(cx),
                _ => {
                    cx.update(|_, cx| cx.set_reduce_motion(true));
                    click(cx);
                }
            }
            cx.run_until_parked();
            let shows = *drawn().last().unwrap();
            assert_eq!(shows, lies(shows.side), "{way}: it rolls");
            assert_ne!(shows.side, 4, "{way}: the same side");
            assert_eq!(next_frame(cx, 10), 0, "{way}");
            cx.deactivate_window();
        }
    }

    /// Whatever comes in between, it lies there with its new side.
    #[gpui::test]
    fn everything_else_ends_the_roll(cx: &mut TestAppContext) {
        for reason in ["a key", "the background", "a dialog", "Reduce Motion"] {
            let cx = button(cx, false);
            click(cx);
            next_frame(cx, 100);
            assert!(drawn().last().unwrap().turn > 0.0, "{reason}");
            match reason {
                "a key" => cx.simulate_keystrokes("a"),
                "the background" => cx.deactivate_window(),
                "a dialog" => {
                    cx.update(|window, cx| window.open_dialog(cx, |dialog, _, _| dialog));
                }
                _ => cx.update(|_, cx| cx.set_reduce_motion(true)),
            }
            next_frame(cx, 1);
            let shows = *drawn().last().unwrap();
            assert_eq!(shows, lies(shows.side), "{reason}");
            assert_ne!(shows.side, 4, "{reason}: its new side");
            cx.deactivate_window();
        }
    }

    /// The list of dots is what the drawings show.
    #[test]
    fn the_dots_are_those_of_the_drawings() {
        for (side, icon) in SIDES.into_iter().enumerate() {
            let file = format!(
                "{}/assets/icons/fp/{}.svg",
                env!("CARGO_MANIFEST_DIR"),
                icon.name()
            );
            let drawing = std::fs::read_to_string(file).expect("read the glyph");
            let path = drawing.split(" d=\"").nth(1).expect("the dots");
            let path = path.split('"').next().expect("their end");
            let mut dots = 0;
            for dot in path.split('M').skip(1) {
                let place = dot.strip_suffix("h.01").expect("a dot").split_once(' ');
                let (x, y) = place.expect("two numbers");
                // The middle is at 8, and the dots around it 2.3 to 2.9 away.
                let third = |at: &str| match at.parse::<f32>().expect("a number") - 8.0 {
                    off if off < -2.0 => 0,
                    off if off > 2.0 => 2,
                    off => {
                        assert_eq!(off, 0.0, "{side}: {dot}");
                        1
                    }
                };
                dots |= 1 << (third(y) * 3 + third(x));
            }
            assert_eq!(dots, DOTS[side], "the side with {}", side + 1);
            assert_eq!(DOTS[side].count_ones() as usize, side + 1);
        }
    }

    /// At 16 points one or two dots more or less are easy to miss, and after
    /// a key they would be all there is to see. From every side at least two
    /// others are left, so a second click has one that the first had not.
    #[test]
    fn a_new_side_is_never_a_similar_one() {
        let others = |from: usize| -> Vec<usize> {
            (1..=6)
                .filter(|to| differ_clearly(from - 1, to - 1))
                .collect()
        };
        assert_eq!(others(1), [2, 4, 5, 6]);
        assert_eq!(others(2), [1, 5, 6]);
        assert_eq!(others(3), [4, 6]);
        assert_eq!(others(4), [1, 3]);
        assert_eq!(others(5), [1, 2, 6]);
        assert_eq!(others(6), [1, 2, 3, 5]);
    }

    /// The side is a random number of its own: every side that looks clearly
    /// different comes up, about as often as the others, whatever was rolled.
    #[gpui::test]
    fn the_side_is_a_random_number_of_its_own(cx: &mut TestAppContext) {
        let mut came_up = [[0; 6]; 6];
        let die = Die::default();
        cx.update(|cx| {
            for _ in 0..12_000 {
                let from = die.0.get().side;
                die.roll(Input::Keyboard, cx);
                came_up[from][die.0.get().side] += 1;
            }
        });
        for (from, sides) in came_up.iter().enumerate() {
            let (clear, similar): (Vec<usize>, Vec<usize>) =
                (0..6).partition(|to| differ_clearly(from, *to));
            for to in similar {
                assert_eq!(sides[to], 0, "{from} to {to}");
            }
            let fair = sides.iter().sum::<usize>() / clear.len();
            for to in clear {
                let times = sides[to];
                assert!(
                    (fair * 7 / 10..=fair * 13 / 10).contains(&times),
                    "{from} to {to}: {times} times instead of {fair}"
                );
            }
        }
    }

    #[gpui::test]
    fn the_button_says_what_it_rolls(cx: &mut TestAppContext) {
        let (role, node) = probe::in_frame(cx, |window, cx| {
            let base = RollButton::new("roll", "Roll", "Roll a new password")
                .accessibility_id(AccessibilityId::new("edit", "roll", 0))
                .into_base(window, cx);
            probe::node(RenderOnce::render(base, window, cx))
        });
        assert_eq!(role, Some(Role::Button));
        assert_eq!(node.label(), Some("Roll a new password"));
        assert_eq!(node.author_id(), Some("fp.edit.roll.0"));
        // The side that is up is decoration and in no text of the node.
        for text in [node.value(), node.description(), node.tooltip()] {
            assert_eq!(text, None);
        }
    }
}
