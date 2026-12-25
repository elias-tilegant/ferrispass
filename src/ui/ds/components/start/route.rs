//! The way of a file: this Mac, the place in between, and the other Macs, with
//! a line from each to the next.
//!
//! It is one picture for VoiceOver, with the names and the state in words. No
//! state is told by motion or color alone: a line that is being connected is
//! brighter, a good one is whole and has a check, an interrupted one the sign
//! for attention.

use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    RenderOnce, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, canvas,
    div, fill, point, prelude::FluentBuilder as _, px, size,
};

use super::super::main_window::nodes::spoken;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::motion;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{MEDIUM, TextStyle, TextStyled as _, u};

/// Each place has a square of this size, in points, and a name below it.
const SQUARE: f32 = 52.;
const RADIUS: f32 = 14.;
/// The name can be wider than the square.
const PLACE: f32 = 96.;
/// A line ends this far from both squares.
const GAP: f32 = 9.;
const TWO_LINES: f32 = 84.;
const ONE_LINE: f32 = 122.;
const BELOW: f32 = 18.;

/// The dashes, in pixels: 2 thick, 4 long, with gaps of 5.
const THICK: f32 = 2.;
const DASH: f32 = 4.;
const PERIOD: f32 = 9.;
/// While something runs, they move on by two of them in this time.
const ROUND: Duration = Duration::from_millis(600);

/// One line of the way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leg {
    /// Not connected yet.
    Open,
    Runs,
    Connected,
    Interrupted,
    /// The way is there, and FerrisPass knows no more about it.
    Plain,
}

#[derive(IntoElement)]
pub struct Route {
    says: SharedString,
    from: SharedString,
    first: Leg,
    place: Option<SharedString>,
    is_there: bool,
    others: Option<(Leg, SharedString)>,
}

impl Route {
    /// From `from` to a place that nobody has chosen yet. `says` is the whole
    /// picture in words.
    pub fn new(says: impl Into<SharedString>, from: impl Into<SharedString>, first: Leg) -> Self {
        Self {
            says: says.into(),
            from: from.into(),
            first,
            place: None,
            is_there: false,
            others: None,
        }
    }

    /// Without a file there, its square has an edge of dashes.
    pub fn place(mut self, name: impl Into<SharedString>, is_there: bool) -> Self {
        self.place = Some(name.into());
        self.is_there = is_there;
        self
    }

    pub fn others(mut self, leg: Leg, name: impl Into<SharedString>) -> Self {
        self.others = Some((leg, name.into()));
        self
    }
}

/// How a square is drawn.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Square {
    Lit,
    Quiet,
    /// Nothing is there yet.
    Dashed,
}

fn square(
    name: SharedString,
    icon: Option<FpIcon>,
    square: Square,
    selector: &'static str,
    cx: &App,
) -> impl IntoElement {
    let colors = cx.ds().colors;
    let quiet = colors.ground_text_secondary.hsla;
    let (ink, words) = match square {
        Square::Lit => (colors.ground_selected_text.hsla, colors.ground_text.hsla),
        Square::Quiet | Square::Dashed => (quiet, quiet),
    };
    div()
        .flex_none()
        .w(u(PLACE))
        .flex()
        .flex_col()
        .items_center()
        .gap(u(dimension::SPACE_8))
        .child(
            div()
                .debug_selector(move || selector.into())
                .flex()
                .items_center()
                .justify_center()
                .size(u(SQUARE))
                .rounded(px(RADIUS))
                .map(|this| match square {
                    Square::Lit => this.bg(colors.ground_selected.hsla),
                    Square::Quiet => this.bg(colors.ground_hover.hsla),
                    Square::Dashed => this.border(px(1.5)).border_dashed().border_color(quiet),
                })
                .children(icon.map(|icon| glyph(icon, IconSize::Words24).text_color(ink))),
        )
        .child(
            div()
                .h(u(TextStyle::Caption.line_height()))
                .whitespace_nowrap()
                .text_style(TextStyle::Caption)
                .font_weight(MEDIUM)
                .text_color(words)
                .child(name),
        )
}

/// How far the dashes have moved after `elapsed`, in pixels.
pub(super) fn moved(elapsed: Duration) -> f32 {
    let round = ROUND.as_secs_f32();
    (elapsed.as_secs_f32() % round) / round * 2. * PERIOD
}

fn paint(line: Bounds<Pixels>, dashed: bool, moved: f32, color: Hsla, window: &mut Window) {
    let top = line.center().y - px(THICK / 2.);
    let mut piece = |from: Pixels, to: Pixels| {
        let (from, to) = (from.max(line.left()), to.min(line.right()));
        if to > from {
            let piece = Bounds::new(point(from, top), size(to - from, px(THICK)));
            window.paint_quad(fill(piece, color).corner_radii(px(1.)));
        }
    };
    if !dashed {
        piece(line.left(), line.right());
        return;
    }
    let mut at = line.left() + px(moved - 2. * PERIOD);
    while at < line.right() {
        piece(at, at + px(DASH));
        at += px(PERIOD);
    }
}

fn leg(leg: Leg, long: f32, moved: f32, cx: &App) -> impl IntoElement {
    let colors = cx.ds().colors;
    let (color, sign) = match leg {
        Leg::Open => (colors.ground_text_secondary.hsla.opacity(0.75), None),
        Leg::Plain => (colors.ground_text_secondary.hsla.opacity(0.7), None),
        Leg::Runs => (colors.ground_text.hsla, None),
        Leg::Connected => (
            colors.ground_ok.hsla,
            Some((FpIcon::Check, colors.ground_ok.hsla)),
        ),
        Leg::Interrupted => (
            colors.ground_text_secondary.hsla.opacity(0.75),
            Some((FpIcon::StatusAttention, colors.ground_attention.hsla)),
        ),
    };
    let dashed = !matches!(leg, Leg::Connected | Leg::Plain);
    let moved = if leg == Leg::Runs { moved } else { 0. };
    // The names are wider than the squares, and the line reaches between them.
    let overlap = GAP - (PLACE - SQUARE) / 2.;
    div()
        .relative()
        .flex_none()
        .w(u(long))
        .h(u(SQUARE))
        .mx(u(overlap))
        .flex()
        .items_center()
        .justify_center()
        .child(
            canvas(
                |_, _, _| {},
                move |line, (), window, _| paint(line, dashed, moved, color, window),
            )
            .absolute()
            .inset_0(),
        )
        .children(sign.map(|(icon, color)| {
            div()
                .relative()
                .px(u(5.))
                .bg(colors.ground_bg.hsla)
                .child(glyph(icon, IconSize::Standard16).text_color(color))
        }))
}

impl RenderOnce for Route {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let runs = self.first == Leg::Runs;
        let moves = runs && motion::springs_allowed(cx) && window.is_window_active();
        let now = cx.background_executor().now();
        let began = window.use_keyed_state("fp-route", cx, |_, _| None::<Instant>);
        let began = began.update(cx, |began, _| {
            *began = moves.then(|| began.unwrap_or(now));
            *began
        });
        if moves {
            window.request_animation_frame();
        }
        let moved = began.map_or(0., |began| moved(now.saturating_duration_since(began)));
        let long = if self.others.is_some() {
            TWO_LINES
        } else {
            ONE_LINE
        };
        let place = match (&self.place, self.is_there) {
            (Some(_), true) => Square::Lit,
            _ => Square::Dashed,
        };
        let icon = self.place.is_some().then_some(FpIcon::Cloud);
        let picture = spoken(
            div()
                .id("start-route")
                .role(Role::Image)
                .aria_label(self.says),
        );
        picture
            .debug_selector(|| "fp-route".into())
            .flex()
            .flex_none()
            .mb(u(BELOW))
            .child(square(
                self.from,
                Some(FpIcon::Mac),
                Square::Lit,
                "fp-route-from",
                cx,
            ))
            .child(leg(self.first, long, moved, cx))
            .child(square(
                self.place.unwrap_or_default(),
                icon,
                place,
                "fp-route-place",
                cx,
            ))
            .when_some(self.others, |this, (second, name)| {
                this.child(leg(second, long, 0., cx)).child(square(
                    name,
                    Some(FpIcon::Mac),
                    Square::Quiet,
                    "fp-route-others",
                    cx,
                ))
            })
    }
}
