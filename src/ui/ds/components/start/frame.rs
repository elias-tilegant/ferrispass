//! The window itself: the ground, the sheet on it, and what stands in the
//! first line beside the buttons of macOS.
//!
//! The sheet slides when the next page has another height above it. What is
//! on it changes at once, so nobody waits for a picture to end. After a key
//! and with Reduce Motion it is simply there.
//!
//! The way back is drawn last. It stands at the top, but Tab and VoiceOver
//! come to the content of a page first and to the way out of it at the end.

use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, BoxShadow, ClickEvent, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, RenderOnce, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, point, prelude::FluentBuilder as _, px,
};

use super::super::main_window::GROUND_MARGIN;
use super::super::main_window::control::{Press, outside_ring};
use super::super::main_window::nodes::spoken;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::motion::{self, Token, between, ease_out};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// The window, in points at text size 13. macOS makes it lower where the menu
/// bar and the Dock leave less room.
pub const WINDOW: (f32, f32) = (460., 580.);

/// The first line of the window, in points: the buttons of macOS, the way
/// back and the dots have the same middle.
pub(super) const BAR: f32 = 44.;

/// Where the way back begins, in pixels. macOS draws its buttons at the same
/// size whatever the text is.
const BACK_LEFT: f32 = 80.;

/// How far the last dot ends from the edge of the window, in points.
const DOTS_RIGHT: f32 = 24.;
const DOT: f32 = 6.;
const DOT_NOW: f32 = 18.;

/// How many steps a new vault takes.
pub const STEPS: usize = 4;

/// The way back, for the window to press it with Escape in a test.
pub const BACK: &str = "fp-start-back";

/// How much of the ground shows above the sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// The first line and nothing else.
    Low,
    /// Ferris at the welcome, the emergency sheet, the code, the large keys.
    High,
    /// Ferris asleep over the field for the password.
    Asleep,
    /// Ferris glad, with his claws up.
    Glad,
    /// Ferris on his chest in the smaller window "About FerrisPass".
    About,
}

impl Stage {
    /// In points at text size 13.
    pub const fn height(self) -> f32 {
        match self {
            Self::Low => BAR,
            Self::High => 212.,
            Self::Asleep => 264.,
            Self::Glad => 268.,
            Self::About => 196.,
        }
    }

    /// How high the window is that it was drawn for.
    const fn window(self) -> f32 {
        match self {
            Self::About => super::super::about::WINDOW.1,
            _ => WINDOW.1,
        }
    }

    /// How much of that is air, which nobody misses on a small display.
    const fn air(self) -> f32 {
        match self {
            Self::Low => 0.,
            // The words on the ground need the rest.
            Self::High => 14.,
            Self::Asleep => 70.,
            Self::Glad => 28.,
            Self::About => 8.,
        }
    }

    /// How far his chest can go down behind the sheet after that. The page
    /// under it has the most to say of those with a picture and a foot.
    const fn hides(self) -> f32 {
        match self {
            Self::Glad => 50.,
            Self::About => 56.,
            _ => 0.,
        }
    }

    /// The height in a window that is `window` points high.
    pub(super) fn height_in(self, window: f32) -> f32 {
        self.height() - (self.window() - window).clamp(0., self.air() + self.hides())
    }

    /// How far what stands on the sheet reaches behind it in such a window.
    /// The picture of Ferris asleep has a little air under his chest.
    pub(super) fn sinks_in(self, window: f32) -> f32 {
        let hidden = (self.height() - self.air() - self.height_in(window)).max(0.);
        match self {
            Self::Asleep => 5. + hidden,
            // His chest stands behind the sheet by its lowest line.
            Self::About => 4. + hidden,
            _ => hidden,
        }
    }
}

/// Where the edge of the sheet is while it slides.
pub(super) struct Slide {
    from: f32,
    to: f32,
    began: Option<Instant>,
}

const SLIDES: Duration = Token::Long.base();

impl Slide {
    pub fn resting(at: f32) -> Self {
        Self {
            from: at,
            to: at,
            began: None,
        }
    }

    /// The edge at `now`, and whether it still moves.
    fn at(&self, now: Instant) -> (f32, bool) {
        let elapsed = self.began.map(|began| now.saturating_duration_since(began));
        match elapsed {
            Some(elapsed) if elapsed < SLIDES => {
                let done = between(elapsed.as_secs_f32(), 0., SLIDES.as_secs_f32());
                (self.from + (self.to - self.from) * ease_out(done), true)
            }
            _ => (self.to, false),
        }
    }

    /// The edge at `now` on its way to `to`. Where nothing may move it is
    /// there at once.
    pub fn follow(&mut self, to: f32, may_move: bool, now: Instant) -> (f32, bool) {
        if to != self.to {
            *self = Self {
                from: self.at(now).0,
                to,
                began: Some(now),
            };
        }
        if !may_move {
            self.began = None;
        }
        self.at(now)
    }
}

type Handler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// The ground with the sheet on it. It fills the window.
#[derive(IntoElement)]
pub struct StartFrame {
    stage: Stage,
    sheet: AnyElement,
    radius: Pixels,
    scene: Option<AnyElement>,
    lies_over: bool,
    behind: Option<AnyElement>,
    instead: Option<AnyElement>,
    still: bool,
    step: Option<(usize, SharedString)>,
    back: Option<(SharedString, Handler)>,
}

impl StartFrame {
    pub fn new(stage: Stage, sheet: impl IntoElement) -> Self {
        Self {
            stage,
            sheet: sheet.into_any_element(),
            radius: px(dimension::RADIUS_LG),
            scene: None,
            lies_over: false,
            behind: None,
            instead: None,
            still: false,
            step: None,
            back: None,
        }
    }

    /// The radius of the sheet, from
    /// [`sheet_radius`](super::super::main_window::sheet_radius).
    pub fn radius(mut self, radius: Pixels) -> Self {
        self.radius = radius;
        self
    }

    /// What stands on the ground, in the middle, with its feet on the edge
    /// of the sheet.
    pub fn scene(mut self, scene: impl IntoElement) -> Self {
        self.scene = Some(scene.into_any_element());
        self
    }

    /// The scene goes on behind the sheet, which throws a shadow on it.
    pub fn over_the_scene(mut self) -> Self {
        self.lies_over = true;
        self
    }

    /// What lies behind everything, such as the strip that moves the window.
    pub fn behind(mut self, behind: impl IntoElement) -> Self {
        self.behind = Some(behind.into_any_element());
        self
    }

    /// The area for a file that is held over the window. It takes the place
    /// of the page, so nothing of that is left for Tab and VoiceOver.
    pub fn instead(mut self, instead: Option<impl IntoElement>) -> Self {
        self.instead = instead.map(IntoElement::into_any_element);
        self
    }

    /// Something went wrong, and nothing moves next to that.
    pub fn still(mut self, still: bool) -> Self {
        self.still = still;
        self
    }

    /// The dots, with the lit one from 1 to [`STEPS`]. VoiceOver reads `says`.
    pub fn step(mut self, step: usize, says: impl Into<SharedString>) -> Self {
        self.step = Some((step, says.into()));
        self
    }

    pub fn back(
        mut self,
        label: impl Into<SharedString>,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.back = Some((label.into(), Rc::new(handler)));
        self
    }
}

/// How high `window` is, in points.
pub(super) fn height_of(window: &Window) -> f32 {
    window.viewport_size().height / u(1.).to_pixels(window.rem_size())
}

/// One picture for VoiceOver: what is done, where one is, what comes.
fn dots(now: usize, says: SharedString, cx: &App) -> impl IntoElement {
    let colors = cx.ds().colors;
    let (lit, quiet) = (colors.ground_text.hsla, colors.ground_text_secondary.hsla);
    let dots = (1..=STEPS).map(|n| {
        div()
            .flex_none()
            .h(u(DOT))
            .w(u(if n == now { DOT_NOW } else { DOT }))
            .rounded_full()
            .map(|dot| {
                if n == now {
                    dot.bg(lit)
                } else if n < now {
                    dot.bg(quiet)
                } else {
                    dot.border_1().border_color(quiet)
                }
            })
    });
    spoken(
        div()
            .id("start-step")
            .debug_selector(|| "fp-start-dots".into())
            .role(Role::Image)
            .aria_label(says)
            .absolute()
            .top_0()
            .right(u(DOTS_RIGHT))
            .h(u(BAR))
            .flex()
            .items_center()
            .gap(u(dimension::SPACE_6))
            .children(dots),
    )
}

fn way_back(
    label: SharedString,
    handler: Handler,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    const GROUP: &str = "fp-start-back";
    let colors = cx.ds().colors;
    let button = div()
        .debug_selector(|| BACK.into())
        .relative()
        .group(GROUP)
        .flex()
        .items_center()
        .gap(u(dimension::SPACE_2))
        .h(u(dimension::HEIGHT_CONTROL))
        .px(u(dimension::SPACE_8))
        .rounded(px(dimension::RADIUS_MD))
        .text_style(TextStyle::RowTitle)
        .text_color(colors.ground_text_secondary.hsla)
        .hover(|style| {
            style
                .bg(colors.ground_hover.hsla)
                .text_color(colors.ground_text.hsla)
        })
        .child(
            glyph(FpIcon::ChevronLeft, IconSize::Chip12)
                .text_color(colors.ground_text_secondary.hsla)
                .group_hover(GROUP, |style| style.text_color(colors.ground_text.hsla)),
        )
        .child(label.clone());
    let (button, ringed) =
        (Press::new("start-back", label).handler(Some(handler))).make(button, window, cx);
    div()
        .absolute()
        .top_0()
        .left(px(BACK_LEFT))
        .h(u(BAR))
        .flex()
        .items_center()
        .child(spoken(button).children(
            ringed.then(|| outside_ring(colors.ground_focus.hsla, Some(dimension::RADIUS_MD))),
        ))
}

impl RenderOnce for StartFrame {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let height = height_of(window);
        let to = self.stage.height_in(height);
        let slide = window.use_keyed_state("fp-start-slide", cx, |_, _| Slide::resting(to));
        let may_move = !self.still && motion::may_move(window, cx);
        let now = cx.background_executor().now();
        let (edge, moves) = slide.update(cx, |slide, _| slide.follow(to, may_move, now));
        if moves {
            window.request_animation_frame();
        }
        let margin = px(GROUND_MARGIN);
        let sheet = div()
            .debug_selector(|| "fp-start-sheet".into())
            .absolute()
            .top(u(edge))
            .left(margin)
            .right(margin)
            .bottom(margin)
            .rounded(self.radius)
            .bg(colors.bg_entry.hsla)
            .when(self.lies_over, |sheet| {
                sheet.shadow(vec![BoxShadow {
                    color: gpui::black().opacity(0.2),
                    offset: point(px(0.), px(-6.)),
                    blur_radius: px(18.),
                    spread_radius: px(0.),
                    inset: false,
                }])
            })
            .child(match self.instead {
                None => self.sheet,
                Some(instead) => div()
                    .size_full()
                    .p(u(dimension::SPACE_32))
                    .child(instead)
                    .into_any_element(),
            });
        div()
            .debug_selector(|| "fp-start-frame".into())
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(colors.ground_bg.hsla)
            .text_color(colors.text_primary.hsla)
            .children(
                (self.behind)
                    .map(|behind| div().absolute().top_0().left_0().w_full().child(behind)),
            )
            .children(self.scene.map(|scene| {
                div()
                    .debug_selector(|| "fp-start-scene".into())
                    .absolute()
                    .top_0()
                    .left_0()
                    .w_full()
                    .h(u(edge + self.stage.sinks_in(height)))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_end()
                    .child(scene)
            }))
            .child(sheet)
            .children(self.step.map(|(now, says)| dots(now, says, cx)))
            .children(
                self.back
                    .map(|(label, handler)| way_back(label, handler, window, cx)),
            )
    }
}
