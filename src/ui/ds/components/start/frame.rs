//! The window itself: the ground, the sheet on it, and what stands in the
//! first line beside the buttons of macOS.
//!
//! The sheet slides when the next page has another height above it. What is
//! on it changes at once, so nobody waits for a picture to end. After a key
//! and with Reduce Motion it is simply there.
//!
//! A sheet with more on it than it has room for takes some of the ground, see
//! [`air`](super::air). The slide ends there and not a few points before.
//!
//! The way back is drawn last. It stands at the top, but Tab and VoiceOver
//! come to the content of a page first and to the way out of it at the end.

use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, BoxShadow, ClickEvent, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, RenderOnce, Role, SharedString, Size,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, div, point,
    prelude::FluentBuilder as _, px,
};

use super::super::main_window::control::{Press, outside_ring};
use super::super::main_window::mark::MarkOn;
use super::super::main_window::nodes::spoken;
use super::super::main_window::{GROUND_MARGIN, VaultMark};
use super::super::{FerrisMoment, Snag};
use super::StartPage;
use super::air::{SOONER, air};
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::motion::{self, Token, between, ease_out};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// The window, in points at text size 13. macOS makes it lower where the menu
/// bar and the Dock leave less room.
pub const WINDOW: (f32, f32) = (460., 580.);

/// A window lower than this, in points, is one with the large text on the
/// smallest display.
pub(super) const VERY_LOW: f32 = 500.;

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
    /// Ferris at the welcome.
    Welcome,
    /// The emergency sheet, [`Slip`](super::Slip), half behind the page.
    Slip,
    /// The words or the password to write on it.
    High,
    /// The large keys of the shortcut, [`BigKeys`](super::BigKeys), or the
    /// chest of the menu bar.
    Keys,
    /// The code for the browser, [`CodeKeys`](super::CodeKeys).
    Code,
    /// Ferris asleep over the field for the password.
    Asleep,
    /// Ferris glad, with his claws up.
    Glad,
    /// The way of a file, [`Route`](super::Route).
    Way,
    /// The same on a page without a foot, [`StartPage::ends_with_its_words`].
    /// The sheet is as high as that, and the way stands in the middle of the
    /// rest.
    ///
    /// [`StartPage::ends_with_its_words`]: super::StartPage::ends_with_its_words
    Rest,
    /// Ferris on his chest in the smaller window "About FerrisPass".
    About,
    /// Ferris beside something that is missing or did not work, see
    /// [`Self::beside`]. The page is the same without him: a low window is as
    /// [`Low`](Self::Low), and a page that needs his room gets it.
    Beside,
}

/// The least height of a window with room for [`Stage::Beside`], in points. A
/// lower one needs all of it for the page.
const ROOM_FOR_HIM: f32 = 540.;
/// How wide he is there, in points at text size 13.
const BESIDE_WIDTH: f32 = 130.;

/// The air above and below a picture on the ground, in points: what it has, and
/// what is left of it for a sheet that needs the room. What is free beyond that
/// goes above the picture.
struct Around {
    above: [f32; 2],
    below: [f32; 2],
}

impl Stage {
    /// In points at text size 13.
    pub const fn height(self) -> f32 {
        match self {
            Self::Low => BAR,
            Self::Welcome | Self::Slip | Self::High | Self::Keys | Self::Code => 212.,
            Self::Asleep => 264.,
            Self::Glad => 268.,
            Self::Way | Self::Rest | Self::Beside => 156.,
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
            Self::Welcome | Self::Slip | Self::High | Self::Keys | Self::Code => 14.,
            Self::Asleep => 70.,
            Self::Glad => 28.,
            // The way has 18 below it and what the first line leaves above.
            Self::Way | Self::Rest => 12.,
            // What is above him.
            Self::Beside => 10.,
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

    /// The air around those pictures that have some on both sides. Ferris
    /// stands on the sheet, and the words to write down need all they have.
    const fn around(self) -> Option<Around> {
        let (above, below) = match self {
            Self::Keys => ([52., 8.], [44., 10.]),
            Self::Code => ([60., 8.], [52., 10.]),
            Self::Way | Self::Rest => ([0., 4.], [18., 10.]),
            _ => return None,
        };
        Some(Around { above, below })
    }

    /// The least height in such a window, for a sheet that needs the room.
    pub(super) fn least_in(self, window: f32) -> f32 {
        match self {
            Self::Keys => 134.,
            Self::Code => 118.,
            Self::Way | Self::Rest => 132.,
            // Nothing is above him there, so he goes up with the sheet.
            Self::Welcome => self.height_in(window) - 28.,
            // The empty box for the password goes behind the page, and a little
            // of it stays where there is room for that.
            Self::Slip if window < VERY_LOW => self.height_in(window) - 52.,
            Self::Slip => self.height_in(window) - 22.,
            Self::Beside => BAR,
            _ => self.height_in(window),
        }
    }

    /// The height in a window that is `window` points high.
    pub(super) fn height_in(self, window: f32) -> f32 {
        if self == Self::Beside && window < ROOM_FOR_HIM {
            return BAR;
        }
        self.height() - (self.window() - window).clamp(0., self.air() + self.hides())
    }

    /// Whether the picture can stay over `sheet` without that anything on it has
    /// to scroll. Steps to follow are of more use than a picture, so a page that
    /// has some goes on with [`Stage::Low`] where this says no.
    pub fn has_room_over(self, sheet: StartPage, window: &mut Window, cx: &mut App) -> bool {
        let margin = px(GROUND_MARGIN);
        let room = window.viewport_size();
        let ground = u(self.least_in(height_of(window))).to_pixels(window.rem_size());
        let sheet = sheet.least_height(room.width - margin * 2., window, cx);
        ground + sheet + margin <= room.height + px(0.5)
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
    /// Where the edge was in the last frame. A sheet can lie higher than it
    /// was asked to.
    drawn: Option<f32>,
}

const SLIDES: Duration = Token::Long.base();

impl Slide {
    pub fn resting(at: f32) -> Self {
        Self {
            from: at,
            to: at,
            began: None,
            drawn: None,
        }
    }

    /// The sheet is as high as what is on it, and its edge is here.
    fn lies(&mut self, at: f32) {
        *self = Self::resting(at);
    }

    /// How much of the way is done at `now`, if it still moves.
    fn done(&self, now: Instant) -> Option<f32> {
        let elapsed = now.saturating_duration_since(self.began?);
        (elapsed < SLIDES)
            .then(|| ease_out(between(elapsed.as_secs_f32(), 0., SLIDES.as_secs_f32())))
    }

    /// Where something is at `now` that moves along and ends at `to`.
    pub fn on_the_way(&self, to: f32, now: Instant) -> f32 {
        (self.done(now)).map_or(to, |done| self.from + (to - self.from) * done)
    }

    /// The edge at `now`, and whether it still moves.
    fn at(&self, now: Instant) -> (f32, bool) {
        (self.on_the_way(self.to, now), self.done(now).is_some())
    }

    /// The edge at `now` on its way to `to`. Where nothing may move it is
    /// there at once.
    pub fn follow(&mut self, to: f32, may_move: bool, now: Instant) -> (f32, bool) {
        if to != self.to {
            *self = Self {
                from: self.drawn.unwrap_or(self.at(now).0),
                to,
                began: Some(now),
                drawn: None,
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
    about: Option<(VaultMark, SharedString)>,
    back: Option<WayBack>,
}

/// What leads away from a page.
struct WayBack {
    label: SharedString,
    handler: Handler,
    /// It leads to the page before this one.
    has_chevron: bool,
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
            about: None,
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
        self.back = Some(WayBack {
            label: label.into(),
            handler: Rc::new(handler),
            has_chevron: true,
        });
        self
    }

    /// The same place for what ends it all.
    pub fn cancel(
        self,
        label: impl Into<SharedString>,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        let mut frame = self.back(label, handler);
        if let Some(back) = &mut frame.back {
            back.has_chevron = false;
        }
        frame
    }

    /// The vault it is all about, at the end of the first line.
    pub fn about(mut self, mark: VaultMark, vault: impl Into<SharedString>) -> Self {
        self.about = Some((mark, vault.into()));
        self
    }
}

impl Stage {
    /// The frame for a page about `snag`, with its picture on the ground. Which
    /// pages have one is decided in `ui::vm`.
    pub fn beside(id: &'static str, snag: Snag, sheet: impl IntoElement) -> StartFrame {
        let him = div()
            .debug_selector(|| "fp-start-beside".into())
            .flex_none()
            .child(
                FerrisMoment::beside(id, snag)
                    .on_the_ground()
                    .width(BESIDE_WIDTH),
            );
        StartFrame::new(Self::Beside, sheet).scene(him)
    }

    /// The `scene` on the ground, with its feet on the edge of the sheet or with
    /// air around it, in a window that is `window` points high. The edge would
    /// be at `edge` if the sheet did not need more room.
    fn with_a_scene(self, scene: AnyElement, edge: f32, window: f32) -> impl IntoElement {
        let ground = div()
            .debug_selector(|| "fp-start-scene".into())
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .flex()
            .flex_col()
            .items_center();
        if self == Self::Beside {
            // Whole or not at all. The column has a line as wide as the window
            // and then him. Where both do not fit below each other, he wraps into
            // a second column, which begins at the edge of the window.
            let line = div().flex_none().w_full().h(px(1.));
            return ground
                .bottom_0()
                .pt(u(BAR))
                .overflow_hidden()
                .flex_wrap()
                .justify_end()
                .child(line)
                .child(scene);
        }
        let Some(Around { above, below }) = self.around() else {
            let ground = match self {
                // It stays, and the sheet goes up over it.
                Self::Slip => ground.h(u(edge)),
                _ => ground.bottom(u(-self.sinks_in(window))),
            };
            return ground.justify_end().child(scene);
        };
        // A low window takes it from above. Only a sheet that needs the room
        // takes from both sides.
        let lower = self.height() - self.height_in(window);
        let usual = (above[0] - lower).max(0.);
        ground
            .bottom_0()
            .pt(u(BAR))
            .child(air(usual, above[1]).flex_grow(1.))
            .child(div().flex_none().child(scene))
            .child(
                air(below[0], below[1])
                    // In the middle of what is below the first line.
                    .when(self == Self::Rest, |below| below.flex_grow(1.)),
            )
    }
}

/// How large `window` is, in points.
pub(super) fn size_of(window: &Window) -> Size<f32> {
    let point = u(1.).to_pixels(window.rem_size());
    window.viewport_size().map(|side| side / point)
}

pub(super) fn height_of(window: &Window) -> f32 {
    size_of(window).height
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

/// How much of the first line the name of a vault can take, in points.
const NAME: f32 = 200.;

fn vault_name(mark: VaultMark, name: SharedString, cx: &App) -> impl IntoElement {
    spoken(
        div()
            .id("start-about")
            .debug_selector(|| "fp-start-about".into())
            .role(Role::Label)
            .aria_value(name.clone())
            .absolute()
            .top_0()
            .right(u(DOTS_RIGHT))
            .max_w(u(NAME))
            .h(u(BAR))
            .flex()
            .items_center()
            .gap(u(dimension::SPACE_8))
            .text_style(TextStyle::Callout)
            .text_color(cx.ds().colors.ground_text_secondary.hsla)
            .child(mark.on(MarkOn::Ground))
            .child(div().min_w(px(0.)).truncate().child(name)),
    )
}

fn way_back(back: WayBack, window: &mut Window, cx: &mut App) -> impl IntoElement {
    const GROUP: &str = "fp-start-back";
    let WayBack {
        label,
        handler,
        has_chevron,
    } = back;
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
        .children(has_chevron.then(|| {
            div().debug_selector(|| "fp-start-back-sign".into()).child(
                glyph(FpIcon::ChevronLeft, IconSize::Chip12)
                    .text_color(colors.ground_text_secondary.hsla)
                    .group_hover(GROUP, |style| style.text_color(colors.ground_text.hsla)),
            )
        }))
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

/// The next page slides from where this sheet begins. One that `rests` has no
/// other place to be.
fn notes_its_edge(slide: Entity<Slide>, rests: bool) -> impl IntoElement {
    canvas(
        move |sheet, window, cx| {
            let edge = sheet.top() / u(1.).to_pixels(window.rem_size());
            slide.update(cx, |slide, _| match rests {
                true => slide.lies(edge),
                false => slide.drawn = Some(edge),
            });
        },
        |_, (), _, _| {},
    )
    .absolute()
    .inset_0()
}

impl RenderOnce for StartFrame {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let height = height_of(window);
        let to = self.stage.height_in(height);
        let slide = window.use_keyed_state("fp-start-slide", cx, |_, _| Slide::resting(to));
        let may_move = !self.still && motion::may_move(window, cx);
        let now = cx.background_executor().now();
        // Where the sheet has a height of its own, it ends below and is never
        // higher than on a page with a foot. Its edge is known once it is drawn.
        let rests = self.stage == Stage::Rest;
        let (edge, moves) = match rests {
            true => (to, false),
            false => slide.update(cx, |slide, _| slide.follow(to, may_move, now)),
        };
        // How far the sheet may go up on its own. That moves along with the
        // slide, or the sheet would be there at once.
        let least = self.stage.least_in(height).min(to);
        let least = match rests {
            true => least,
            false => slide.read(cx).on_the_way(least, now),
        };
        if moves {
            window.request_animation_frame();
        }
        let margin = px(GROUND_MARGIN);
        let highest =
            window.viewport_size().height - u(least).to_pixels(window.rem_size()) - margin;
        let sheet = div()
            .debug_selector(|| "fp-start-sheet".into())
            .relative()
            .flex()
            .flex_col()
            .mx(margin)
            .mb(margin)
            .map(|sheet| match rests {
                true => sheet.flex_none().max_h(highest),
                // Its height counts only where the ground can give way.
                false if self.stage.least_in(height) < to => sheet.flex_auto().min_h(px(0.)),
                false => sheet.flex_1().min_h(px(0.)),
            })
            .child(notes_its_edge(slide.clone(), rests))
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
            .flex()
            .flex_col()
            .child(
                div()
                    .relative()
                    .w_full()
                    .min_h(u(least))
                    .map(|ground| match rests {
                        true => ground.flex_1(),
                        false => ground.h(u(edge)).flex_shrink(SOONER),
                    })
                    .children(
                        (self.scene).map(|scene| self.stage.with_a_scene(scene, edge, height)),
                    ),
            )
            .child(sheet)
            .children(self.step.map(|(now, says)| dots(now, says, cx)))
            .children(self.about.map(|(mark, name)| vault_name(mark, name, cx)))
            .children(self.back.map(|back| way_back(back, window, cx)))
    }
}
