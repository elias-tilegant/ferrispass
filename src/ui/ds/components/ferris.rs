//! Ferris, asleep on the treasure chest: the figure of the lock screen, and
//! small and still that of the locked panel.
//!
//! The figure is drawn from one-colored sprites under `assets/brand/ferris/`,
//! bottom to top, each a mask that GPUI fills with a color token: the
//! `brand.ferris.*` tokens, and `text.secondary` for the Zzz. No sprite and
//! no line here names a color, so the figure follows all four modes.
//! Everything that moves on its own is a sprite of its own, with its pivot
//! in the middle of its `viewBox`: GPUI turns and scales an SVG around the
//! middle of its element and nowhere else.
//!
//! It has two frames and two ways to move:
//!
//! - [`Ferris::asleep`], with closed eyes and the Zzz, and
//!   [`Ferris::awake`], with open eyes, 24 units higher and the claws up.
//! - [`Ferris::waking`] is a point in the 320 ms between the two.
//!   [`WakeUp`] plays it once as the lock screen leaves. It begins with the
//!   frame of the breath that was drawn last, which it finds in a
//!   [`BreathPhase`]: a Z that was not there does not come up to leave.
//! - [`Ferris::breathing`] is the asleep frame with a slow breath and a Zzz
//!   that comes and goes. It takes a step at most
//!   [`TIMER_FERRIS_HZ`](motion::TIMER_FERRIS_HZ) times a second and only in
//!   the window in front. The step is a timer that drawing the figure
//!   starts, so a window that macOS does not draw, because it is hidden or
//!   covered, asks for no further step. With Reduce Motion the figure is the
//!   asleep frame.
//!
//! Ferris is decoration. The figure has no element id, no role and no name,
//! so GPUI writes no node for it, and every state it shows also stands on
//! the screen as text. A click on it does nothing.

use std::cell::Cell;
use std::f32::consts::TAU;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Context, Div, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, SharedString, Styled as _, Svg, Task, Transformation, Window,
    div, point, prelude::FluentBuilder as _, px, radians, size, svg,
};

use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::motion::{self, Input, Moment, Occasion};
use crate::ui::ds::tokens::ColorSet;
use crate::ui::ds::typography::u;

/// How wide the figure is on the lock screen, in points at text size 13.
pub const LOCK_SCREEN_WIDTH: f32 = 120.0;

/// The canvas the sprites are drawn on, in units.
const CANVAS: (f32, f32) = (1000.0, 800.0);

/// How long waking up takes.
pub const WAKE: Duration = motion::Token::Long.base();

/// One breath, in and out.
const BREATH: Duration = Duration::from_millis(4800);

/// How much higher the body stands at the top of a breath, as a share of
/// its height: about one point at the lock screen's size.
const BREATH_RISE: f32 = 0.030;
/// How much wider it gets.
const BREATH_SPREAD: f32 = 0.008;

/// Where the body rests on the chest, in units. A breath lifts it from
/// here, so its lower edge stays where it is.
const RESTS_AT: (f32, f32) = (500.0, 462.0);

/// How far below its place a Z starts when it comes up, in units.
const Z_RISE: f32 = 14.0;

/// The token a sprite is filled with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Paint {
    Chest,
    Metal,
    Claw,
    Shell,
    Cheek,
    Eye,
    Glint,
    Zzz,
}

impl Paint {
    fn color(self, colors: &ColorSet) -> Hsla {
        match self {
            Self::Chest => colors.brand_ferris_chest,
            Self::Metal => colors.brand_ferris_metal,
            Self::Claw => colors.brand_ferris_claw,
            Self::Shell => colors.brand_ferris_shell,
            Self::Cheek => colors.brand_ferris_cheek,
            Self::Eye => colors.brand_ferris_eye,
            Self::Glint => colors.brand_ferris_glint,
            Self::Zzz => colors.text_secondary,
        }
        .hsla
    }
}

macro_rules! sprites {
    ($($variant:ident => $name:literal, $paint:ident, $square:expr;)*) => {
        /// The sprites of the figure, in the order they are drawn, bottom
        /// to top.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum Sprite {
            $($variant,)*
        }

        impl Sprite {
            const ALL: &'static [Sprite] = &[$(Sprite::$variant,)*];

            fn asset(self) -> SharedString {
                SharedString::new_static(match self {
                    $(Self::$variant => concat!("brand/ferris/", $name, ".svg"),)*
                })
            }

            fn paint(self) -> Paint {
                match self {
                    $(Self::$variant => Paint::$paint,)*
                }
            }

            /// Left, top and side of the sprite's square, in units, or
            /// `None` for one that covers the whole canvas.
            fn square(self) -> Option<(f32, f32, f32)> {
                match self {
                    $(Self::$variant => $square,)*
                }
            }
        }
    };
}

sprites! {
    Chest => "lock-chest", Chest, None;
    Metal => "lock-metal", Metal, None;
    Legs => "lock-legs", Claw, None;
    LegLeft => "lock-leg-left", Claw, Some((179.2, 210.58, 358.0));
    LegRight => "lock-leg-right", Claw, Some((462.8, 210.58, 358.0));
    ArmLeft => "lock-arm-left", Claw, Some((59.42, 193.49, 428.0));
    ArmRight => "lock-arm-right", Claw, Some((512.58, 193.49, 428.0));
    Shell => "lock-shell", Shell, None;
    Cheeks => "lock-cheeks", Cheek, None;
    Mouth => "lock-mouth", Eye, None;
    EyeClosedLeft => "lock-eye-closed-left", Eye, Some((296.58, 230.13, 148.0));
    EyeClosedRight => "lock-eye-closed-right", Eye, Some((551.4, 216.79, 148.0));
    EyeOpenLeft => "lock-eye-open-left", Eye, Some((296.58, 230.13, 148.0));
    EyeOpenRight => "lock-eye-open-right", Eye, Some((551.4, 216.79, 148.0));
    GlintLeft => "lock-glint-left", Glint, Some((296.58, 230.13, 148.0));
    GlintRight => "lock-glint-right", Glint, Some((551.4, 216.79, 148.0));
    FirstZ => "lock-zzz-1", Zzz, None;
    SecondZ => "lock-zzz-2", Zzz, None;
    ThirdZ => "lock-zzz-3", Zzz, None;
}

impl Sprite {
    /// Left, top, width and height, in units.
    fn frame(self) -> (f32, f32, f32, f32) {
        match self.square() {
            Some((left, top, side)) => (left, top, side, side),
            None => (0.0, 0.0, CANVAS.0, CANVAS.1),
        }
    }

    fn middle(self) -> (f32, f32) {
        let (left, top, width, height) = self.frame();
        (left + width / 2.0, top + height / 2.0)
    }

    /// Which Z this is, counted from the lowest.
    fn z(self) -> Option<usize> {
        match self {
            Self::FirstZ => Some(0),
            Self::SecondZ => Some(1),
            Self::ThirdZ => Some(2),
            _ => None,
        }
    }

    /// Whether the sprite belongs to the body that breathes. The legs hold
    /// on to the chest and rest.
    fn breathes(self) -> bool {
        matches!(
            self,
            Self::ArmLeft
                | Self::ArmRight
                | Self::Shell
                | Self::Cheeks
                | Self::Mouth
                | Self::EyeClosedLeft
                | Self::EyeClosedRight
        )
    }
}

/// How a sprite stands in one frame: scaled and turned around its middle,
/// then moved. Lengths are units, the angle is degrees, clockwise.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    x: f32,
    y: f32,
    turn: f32,
    scale: (f32, f32),
    opacity: f32,
}

impl Place {
    const REST: Self = Self {
        x: 0.0,
        y: 0.0,
        turn: 0.0,
        scale: (1.0, 1.0),
        opacity: 1.0,
    };

    fn lifted(y: f32) -> Self {
        Self { y, ..Self::REST }
    }
}

/// What the figure shows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pose {
    Asleep,
    /// Asleep, `0.0..1.0` of the way through a breath. Zero is the asleep
    /// frame.
    Breath(f32),
    /// `elapsed` after waking up began, out of the breath at the phase
    /// `from`. Zero is the frame of that breath, [`WAKE`] the awake frame.
    Waking {
        elapsed: Duration,
        from: f32,
    },
}

/// How far `at` is between `from` and `to`, all in milliseconds.
fn between(at: f32, from: f32, to: f32) -> f32 {
    ((at - from) / (to - from)).clamp(0.0, 1.0)
}

fn ease_out(x: f32) -> f32 {
    1.0 - (1.0 - x).powi(3)
}

fn ease_in(x: f32) -> f32 {
    x * x
}

fn ease_in_out(x: f32) -> f32 {
    if x < 0.5 {
        4.0 * x.powi(3)
    } else {
        1.0 - (-2.0 * x + 2.0).powi(3) / 2.0
    }
}

/// From 0 to 1 along half a wave, as lungs fill.
fn swell(x: f32) -> f32 {
    (1.0 - (x * TAU / 2.0).cos()) / 2.0
}

/// How full the lungs are at `phase` of a breath: in, out more slowly, and
/// a rest.
fn lungs(phase: f32) -> f32 {
    if phase < 0.40 {
        swell(phase / 0.40)
    } else {
        1.0 - swell(between(phase, 0.40, 0.92))
    }
}

/// How much of the Z with this number shows at `phase` of a breath. All
/// three fade as Ferris breathes in and come up one after the other as he
/// breathes out, so a breath begins and ends with the asleep frame.
fn z_shows(z: usize, phase: f32) -> f32 {
    let delay = z as f32 * 0.13;
    if phase < 0.40 {
        1.0 - swell(between(phase, 0.02, 0.34))
    } else {
        swell(between(phase, 0.46 + delay, 0.66 + delay))
    }
}

impl Pose {
    const AWAKE: Self = Self::Waking {
        elapsed: WAKE,
        from: 0.0,
    };

    /// Where `sprite` stands, or `None` while it is not drawn.
    fn place(self, sprite: Sprite) -> Option<Place> {
        match self {
            Self::Asleep => Self::Breath(0.0).place(sprite),
            Self::Breath(phase) => Self::breathing(sprite, phase),
            Self::Waking { elapsed, from } => {
                Self::waking(sprite, elapsed.as_secs_f32() * 1000.0, from)
            }
        }
    }

    fn breathing(sprite: Sprite, phase: f32) -> Option<Place> {
        use Sprite::*;
        if matches!(sprite, EyeOpenLeft | EyeOpenRight | GlintLeft | GlintRight) {
            return None;
        }
        if let Some(z) = sprite.z() {
            let shows = z_shows(z, phase);
            return Some(Place {
                y: if phase < 0.40 {
                    0.0
                } else {
                    Z_RISE * (1.0 - shows)
                },
                opacity: shows,
                ..Place::REST
            });
        }
        Some(if sprite.breathes() {
            Self::body(sprite, lungs(phase))
        } else {
            Place::REST
        })
    }

    /// Where a sprite of the body stands with the lungs this `full`.
    fn body(sprite: Sprite, full: f32) -> Place {
        use Sprite::*;
        let scale = (1.0 + BREATH_SPREAD * full, 1.0 + BREATH_RISE * full);
        // GPUI scales around the sprite's own middle; moving the middle as
        // well makes it a scale around the point the body rests on.
        let (x, y) = sprite.middle();
        Place {
            x: (x - RESTS_AT.0) * (scale.0 - 1.0),
            y: (y - RESTS_AT.1) * (scale.1 - 1.0),
            // The claws lie on the chest: they go along and keep their size.
            scale: if matches!(sprite, ArmLeft | ArmRight) {
                (1.0, 1.0)
            } else {
                scale
            },
            ..Place::REST
        }
    }

    /// `at` milliseconds into waking up. The tracks and their numbers are
    /// those the figure was drawn with: the body and the inner legs hop, the
    /// claws draw back behind the belly before they swing up, so that they
    /// never merge with the legs, and the eyes blink open. The rest of the
    /// breath leaves with the hop.
    fn waking(sprite: Sprite, at: f32, from: f32) -> Option<Place> {
        use Sprite::*;
        let hop = ease_out(between(at, 0.0, 240.0));
        let lift = -24.0 * hop;
        let blink = at < 60.0;
        let body = || {
            let place = Self::body(sprite, lungs(from) * (1.0 - hop));
            Place {
                y: place.y + lift,
                ..place
            }
        };
        let eye = |open: f32| {
            let place = body();
            Place {
                scale: (place.scale.0, place.scale.1 * open),
                ..place
            }
        };
        let arm = |turn: f32| {
            let back = -280.0 * ease_out(between(at, 0.0, 120.0));
            let swing = ease_in_out(between(at, 80.0, 320.0));
            let place = body();
            Some(Place {
                turn: turn * swing,
                y: place.y + back,
                ..place
            })
        };
        let leg = |turn: f32| {
            Some(Place {
                turn: turn * hop,
                ..Place::lifted(lift)
            })
        };
        match sprite {
            Chest | Metal | Legs => Some(Place::REST),
            LegLeft => leg(-8.11),
            LegRight => leg(8.11),
            ArmLeft => arm(102.0),
            ArmRight => arm(-102.0),
            Shell | Cheeks | Mouth => Some(body()),
            EyeClosedLeft | EyeClosedRight => {
                blink.then(|| eye(1.0 - 0.75 * ease_in(between(at, 0.0, 60.0))))
            }
            EyeOpenLeft | EyeOpenRight | GlintLeft | GlintRight => {
                (!blink).then(|| eye(0.1 + 0.9 * ease_out(between(at, 60.0, 200.0))))
            }
            FirstZ | SecondZ | ThirdZ => {
                let place = Self::breathing(sprite, from)?;
                (at < 150.0).then(|| Place {
                    opacity: place.opacity * (1.0 - ease_out(between(at, 0.0, 150.0))),
                    ..place
                })
            }
        }
    }
}

/// `sprite` in its place, on a canvas `width` pixels wide.
fn draw(sprite: Sprite, place: Place, width: f32, colors: &ColorSet) -> Svg {
    let unit = width / CANVAS.0;
    let (left, top, wide, high) = sprite.frame();
    svg()
        .path(sprite.asset())
        .absolute()
        .left(px(left * unit))
        .top(px(top * unit))
        .w(px(wide * unit))
        .h(px(high * unit))
        .text_color(sprite.paint().color(colors))
        .when(place.opacity < 1.0, |this| this.opacity(place.opacity))
        .with_transformation(
            Transformation::rotate(radians(place.turn.to_radians()))
                .with_scaling(size(place.scale.0, place.scale.1))
                .with_translation(point(px(place.x * unit), px(place.y * unit))),
        )
}

/// How far through its breath a figure was when it was drawn last, from 0 to
/// 1, for the [`WakeUp`] that follows it.
#[derive(Clone, Debug, Default)]
pub struct BreathPhase(Rc<Cell<f32>>);

enum Show {
    Still(Pose),
    /// The breath, whose steps are kept under this id.
    Breathing(ElementId),
}

/// The figure, [`LOCK_SCREEN_WIDTH`] wide unless [`Ferris::width`] says
/// otherwise, five to four. It grows with the text size.
#[derive(IntoElement)]
pub struct Ferris {
    show: Show,
    width: f32,
    phase: BreathPhase,
}

impl Ferris {
    fn still(pose: Pose) -> Self {
        Self::new(Show::Still(pose))
    }

    fn new(show: Show) -> Self {
        Self {
            show,
            width: LOCK_SCREEN_WIDTH,
            phase: BreathPhase::default(),
        }
    }

    /// Asleep with the Zzz, and still.
    pub fn asleep() -> Self {
        Self::still(Pose::Asleep)
    }

    /// Asleep and breathing, while the window is in front and Reduce Motion
    /// is off; the asleep frame otherwise. `id` keeps the breath between
    /// frames and reaches no node.
    pub fn breathing(id: impl Into<ElementId>) -> Self {
        Self::new(Show::Breathing(id.into()))
    }

    /// Notes in `phase` how far through the breath the figure is, each time
    /// it is drawn.
    pub fn noting(mut self, phase: &BreathPhase) -> Self {
        self.phase = phase.clone();
        self
    }

    /// Eyes open and claws up.
    pub fn awake() -> Self {
        Self::still(Pose::AWAKE)
    }

    /// `elapsed` into waking up; from [`WAKE`] on the awake frame.
    pub fn waking(elapsed: Duration) -> Self {
        Self::still(Pose::Waking { elapsed, from: 0.0 })
    }

    /// The width in points at text size 13. The height is four fifths of it.
    pub fn width(mut self, points: f32) -> Self {
        self.width = points;
        self
    }
}

impl RenderOnce for Ferris {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        #[cfg(test)]
        drawings::note();
        let pose = match self.show {
            Show::Still(pose) => pose,
            Show::Breathing(id) => {
                let breath = window.use_keyed_state(id, cx, |_, _| Breath::default());
                breath.update(cx, |breath, cx| {
                    breath.schedule(window, cx);
                    breath.pose(cx)
                })
            }
        };
        self.phase.0.set(match pose {
            Pose::Breath(phase) => phase,
            Pose::Asleep | Pose::Waking { .. } => 0.0,
        });
        let width = u(self.width);
        let height = u(self.width * CANVAS.1 / CANVAS.0);
        let pixels = f32::from(width.to_pixels(window.rem_size()));
        let colors = cx.ds().colors;
        // Nothing here cuts the figure off: awake, its claws reach outside
        // the frame of their sprites.
        div()
            .debug_selector(|| "fp-ferris".into())
            .relative()
            .flex_none()
            .w(width)
            .h(height)
            .children(Sprite::ALL.iter().filter_map(|&sprite| {
                pose.place(sprite)
                    .map(|place| draw(sprite, place, pixels, colors))
            }))
    }
}

/// Where the breath of a figure is.
#[derive(Default)]
struct Breath {
    steps: u32,
    /// The timer for the next step. It goes with the figure.
    step: Option<Task<()>>,
}

impl Breath {
    /// The time from one step to the next.
    const STEP: Duration = Duration::from_millis(1000 / motion::TIMER_FERRIS_HZ as u64);

    fn pose(&self, cx: &App) -> Pose {
        if !motion::springs_allowed(cx) {
            return Pose::Asleep;
        }
        let steps = (BREATH.as_millis() / Self::STEP.as_millis()) as u32;
        Pose::Breath((self.steps % steps) as f32 / steps as f32)
    }

    fn may_run(window: &Window, cx: &App) -> bool {
        window.is_window_active() && motion::springs_allowed(cx)
    }

    /// Sets the timer for the next step, unless one is set or the figure is
    /// to rest. Called when the figure is drawn, so there is one step per
    /// frame at most, and none in a window that is not drawn.
    fn schedule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !Self::may_run(window, cx) {
            // A step that is due in the background would draw a frame there.
            self.step = None;
            return;
        }
        if self.step.is_some() {
            return;
        }
        self.step = Some(cx.spawn_in(window, async move |breath, cx| {
            cx.background_executor().timer(Self::STEP).await;
            let _ = breath.update_in(cx, |breath, window, cx| {
                breath.step = None;
                if Self::may_run(window, cx) {
                    breath.steps = breath.steps.wrapping_add(1);
                    cx.notify();
                }
            });
        }));
    }
}

/// The lock screen on its way out, over the vault that already took its
/// place: Ferris wakes up while it fades.
///
/// Its parts leave one after the other. The text goes while the eyes open,
/// since it says that the app is locked. The background follows, and Ferris
/// stands before the vault until his claws are up: his sprites lie on top of
/// each other and would show through one another all the way otherwise.
///
/// The vault never waits for this. It is drawn and takes clicks and keys from
/// the first frame on; what fades lies on top of it and takes neither.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WakeUp {
    began: Instant,
    /// The phase of the breath he wakes up out of.
    from: f32,
    /// How long the scene stands before it begins to fade.
    holds: Duration,
    /// How long the fade takes.
    fade: Duration,
    /// Whether Ferris moves, or is awake from the first frame.
    moves: bool,
}

impl WakeUp {
    /// Begins as the vault opens. `input` is what completed the unlock: a
    /// Touch ID success is [`Input::System`], also when a key opened the
    /// prompt, and Return in the password field is [`Input::Keyboard`].
    ///
    /// `breath` is where the sleeping figure of the lock screen left off.
    ///
    /// `None` after a key press: the vault stands there at once and there is
    /// nothing to fade. With Reduce Motion the fade is short and Ferris is
    /// awake from its first frame.
    pub fn begin(
        moment: &mut Moment,
        input: Input,
        breath: &BreathPhase,
        cx: &App,
    ) -> Option<Self> {
        moment.begin_unlock();
        let moves = moment.may_run(Occasion::Wake, input, cx).is_some();
        let fade = motion::duration(motion::Token::Medium, input, cx);
        (!fade.is_zero()).then(|| Self {
            began: cx.background_executor().now(),
            from: breath.0.get(),
            // The fade ends with the wake-up, so that its last frame shows.
            holds: if moves {
                WAKE.saturating_sub(fade)
            } else {
                Duration::ZERO
            },
            fade,
            moves,
        })
    }

    /// How long it takes in all.
    pub fn takes(&self) -> Duration {
        self.holds + self.fade
    }

    fn elapsed(&self, cx: &App) -> Duration {
        cx.background_executor()
            .now()
            .saturating_duration_since(self.began)
    }

    fn pose(&self, cx: &App) -> Pose {
        if self.moves {
            Pose::Waking {
                elapsed: self.elapsed(cx),
                from: self.from,
            }
        } else {
            Pose::AWAKE
        }
    }

    /// The figure at this moment, `width` points wide.
    pub fn figure(&self, width: f32, cx: &App) -> Div {
        div()
            .flex_none()
            .opacity(self.left(self.elapsed(cx)).figure)
            .child(Ferris::still(self.pose(cx)).width(width))
    }

    /// What the lock screen said, as it goes.
    pub fn text(&self, text: Div, cx: &App) -> Div {
        text.opacity(self.left(self.elapsed(cx)).text)
    }

    /// What is left of the lock screen after `elapsed`.
    fn left(&self, elapsed: Duration) -> Left {
        let at = elapsed.as_secs_f32();
        let holds = self.holds.as_secs_f32();
        let end = self.takes().as_secs_f32();
        let ground = 1.0 - ease_in(between(at, holds, end));
        if !self.moves {
            return Left {
                ground,
                text: ground,
                figure: ground,
            };
        }
        Left {
            ground,
            text: 1.0 - ease_out(between(at, 0.0, holds)),
            figure: 1.0 - ease_in(between(at, end - holds, end)),
        }
    }

    /// `scene`, made of [`WakeUp::figure`] and [`WakeUp::text`], on the
    /// fading `ground` and over everything drawn before it. It asks for the
    /// next frame until it is gone, so the caller only has to drop it after
    /// [`WakeUp::takes`].
    pub fn over(
        self,
        ground: Hsla,
        scene: impl IntoElement,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let elapsed = self.elapsed(cx);
        if elapsed < self.takes() {
            window.request_animation_frame();
        }
        let cover = || div().absolute().top_0().left_0().size_full();
        cover()
            .debug_selector(|| "fp-wake-up".into())
            .child(cover().bg(ground).opacity(self.left(elapsed).ground))
            .child(cover().child(scene))
            .into_any_element()
    }
}

/// How much of each part of the lock screen still shows, from 1 to 0.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Left {
    ground: f32,
    text: f32,
    figure: f32,
}

/// How often a figure was drawn on this thread, for the tests that hold how
/// often it may be.
#[cfg(test)]
pub(crate) mod drawings {
    use std::cell::Cell;

    thread_local! {
        static DRAWN: Cell<usize> = const { Cell::new(0) };
    }

    pub(super) fn note() {
        DRAWN.set(DRAWN.get() + 1);
    }

    /// The drawings since the last call.
    pub(crate) fn take() -> usize {
        DRAWN.replace(0)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use gpui::{
        AssetSource as _, Render, StatefulInteractiveElement as _, TestAppContext,
        VisualTestContext,
    };

    use super::super::probe;
    use super::*;
    use crate::app::assets::AppAssets;
    use crate::ui::ds::tokens::{LIGHT, Mode};

    fn shown(pose: Pose) -> Vec<(Sprite, Place)> {
        Sprite::ALL
            .iter()
            .filter_map(|&sprite| pose.place(sprite).map(|place| (sprite, place)))
            .collect()
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.001
    }

    fn waking(ms: u64, from: f32) -> Pose {
        Pose::Waking {
            elapsed: Duration::from_millis(ms),
            from,
        }
    }

    fn begin(input: Input, cx: &App) -> Option<WakeUp> {
        WakeUp::begin(&mut Moment::new(), input, &BreathPhase::default(), cx)
    }

    #[test]
    fn every_sprite_is_embedded_and_has_no_color_of_its_own() {
        let assets = AppAssets::new();
        let mut files = HashSet::new();
        for sprite in Sprite::ALL {
            let path = sprite.asset();
            let file = assets
                .load(&path)
                .expect("read the assets")
                .unwrap_or_else(|| panic!("{path} is not embedded"));
            let svg = String::from_utf8(file.to_vec()).expect("a text file");
            assert!(svg.contains("currentColor"), "{path}");
            for color in ["#", "rgb", "url("] {
                assert!(!svg.contains(color), "{path} names a color: {color}");
            }
            assert!(files.insert(path), "{sprite:?} is drawn twice");
        }
        assert_eq!(files.len(), 19);
    }

    /// The square of a sprite is also the `viewBox` in its file: GPUI turns
    /// around the middle of the one, and the drawing has its pivot in the
    /// middle of the other.
    #[test]
    fn the_frame_of_a_sprite_is_its_view_box() {
        let assets = AppAssets::new();
        for sprite in Sprite::ALL {
            let file = assets.load(&sprite.asset()).unwrap().unwrap();
            let svg = String::from_utf8(file.to_vec()).unwrap();
            let start = svg.find("viewBox=\"").expect("a viewBox") + 9;
            let numbers: Vec<f32> = svg[start..]
                .split('"')
                .next()
                .unwrap()
                .split_whitespace()
                .map(|number| number.parse().unwrap())
                .collect();
            let (left, top, width, height) = sprite.frame();
            assert_eq!(numbers, [left, top, width, height], "{sprite:?}");
        }
    }

    #[test]
    fn the_figure_takes_its_colors_from_the_tokens_in_all_four_modes() {
        for mode in Mode::ALL {
            let colors = mode.colors();
            for (paint, token) in [
                (Paint::Chest, colors.brand_ferris_chest),
                (Paint::Metal, colors.brand_ferris_metal),
                (Paint::Claw, colors.brand_ferris_claw),
                (Paint::Shell, colors.brand_ferris_shell),
                (Paint::Cheek, colors.brand_ferris_cheek),
                (Paint::Eye, colors.brand_ferris_eye),
                (Paint::Glint, colors.brand_ferris_glint),
                (Paint::Zzz, colors.text_secondary),
            ] {
                assert_eq!(paint.color(colors), token.hsla, "{paint:?} in {mode:?}");
            }
        }
        // The Zzz are the one part that has to follow the mode.
        let zzz: HashSet<String> = Mode::ALL
            .map(|mode| format!("{:?}", Paint::Zzz.color(mode.colors())))
            .into();
        assert_eq!(zzz.len(), 4);
    }

    #[test]
    fn asleep_and_awake_are_two_frames() {
        let asleep = shown(Pose::Asleep);
        let awake = shown(Pose::AWAKE);
        let has = |frame: &[(Sprite, Place)], sprite| frame.iter().any(|(own, _)| *own == sprite);
        for (sprite, sleeps, wakes) in [
            (Sprite::EyeClosedLeft, true, false),
            (Sprite::EyeClosedRight, true, false),
            (Sprite::EyeOpenLeft, false, true),
            (Sprite::GlintRight, false, true),
            (Sprite::FirstZ, true, false),
            (Sprite::ThirdZ, true, false),
            (Sprite::Chest, true, true),
            (Sprite::Mouth, true, true),
        ] {
            assert_eq!(has(&asleep, sprite), sleeps, "{sprite:?} asleep");
            assert_eq!(has(&awake, sprite), wakes, "{sprite:?} awake");
        }
        // Asleep, every sprite is where it was drawn.
        for (sprite, place) in asleep {
            assert_eq!(place, Place::REST, "{sprite:?}");
        }
        // Awake, the body stands 24 units higher and the claws are up.
        for (sprite, place) in awake {
            let (y, turn) = match sprite {
                Sprite::Chest | Sprite::Metal | Sprite::Legs => (0.0, 0.0),
                Sprite::ArmLeft => (-304.0, 102.0),
                Sprite::ArmRight => (-304.0, -102.0),
                Sprite::LegLeft => (-24.0, -8.11),
                Sprite::LegRight => (-24.0, 8.11),
                _ => (-24.0, 0.0),
            };
            assert!(near(place.y, y) && near(place.turn, turn), "{sprite:?}");
            assert!(near(place.scale.1, 1.0), "{sprite:?}");
        }
    }

    /// The numbers of the table the figure was drawn with, at the points
    /// where one track hands over to the next.
    #[test]
    fn waking_up_follows_its_timeline() {
        assert_eq!(WAKE, Duration::from_millis(320));
        let at = |ms: u64, sprite: Sprite| waking(ms, 0.0).place(sprite);
        // The eyes blink open at 60 ms.
        assert!(at(59, Sprite::EyeClosedLeft).is_some());
        assert!(at(59, Sprite::EyeOpenLeft).is_none());
        assert!(at(60, Sprite::EyeClosedLeft).is_none());
        assert!(near(at(60, Sprite::EyeOpenLeft).unwrap().scale.1, 0.1));
        assert!(near(at(200, Sprite::EyeOpenLeft).unwrap().scale.1, 1.0));
        // The Zzz are gone at 150 ms, the hop is done at 240.
        assert!(at(149, Sprite::FirstZ).is_some());
        assert!(at(150, Sprite::FirstZ).is_none());
        assert!(near(at(240, Sprite::Shell).unwrap().y, -24.0));
        // The claws are behind the belly before they swing up.
        assert!(near(at(80, Sprite::ArmLeft).unwrap().turn, 0.0));
        assert!(at(120, Sprite::ArmLeft).unwrap().y < -280.0);
    }

    /// He wakes up out of the breath he was in: the first frame is the one
    /// that was on the screen, and no Z comes up that was not there.
    #[test]
    fn waking_up_begins_with_the_breath_that_was_drawn_last() {
        for step in 0..48 {
            let from = step as f32 / 48.0;
            let before = shown(Pose::Breath(from));
            for (sprite, place) in shown(waking(0, from)) {
                assert!(before.contains(&(sprite, place)), "{sprite:?} at {from}");
            }
            assert_eq!(shown(waking(0, from)).len(), before.len());
            for ms in 0..150 {
                for (sprite, place) in shown(waking(ms, from)) {
                    let Some(z) = sprite.z() else { continue };
                    let showed = z_shows(z, from);
                    assert!(place.opacity <= showed, "{sprite:?} at {from}, {ms} ms");
                }
            }
            assert_eq!(shown(waking(320, from)), shown(Pose::AWAKE), "{from}");
        }
    }

    #[test]
    fn a_breath_begins_and_ends_with_the_asleep_frame() {
        assert_eq!(shown(Pose::Breath(0.0)), shown(Pose::Asleep));
        for (sprite, place) in shown(Pose::Breath(0.9999)) {
            assert!(place.x.abs() < 0.05 && place.y.abs() < 0.05, "{sprite:?}");
            assert!(place.opacity > 0.99, "{sprite:?}");
        }
        // In between it moves: a point at the top of the shell, and no more.
        let top = Sprite::Shell;
        let place = Pose::Breath(0.40).place(top).unwrap();
        let rise = (RESTS_AT.1 - 150.0) * (place.scale.1 - 1.0) * LOCK_SCREEN_WIDTH / CANVAS.0;
        assert!((0.5..=1.5).contains(&rise), "{rise} points");
        // The Zzz leave and come back one after the other.
        for z in [Sprite::FirstZ, Sprite::SecondZ, Sprite::ThirdZ] {
            assert!(near(Pose::Breath(0.40).place(z).unwrap().opacity, 0.0));
        }
        let half = |z| Pose::Breath(0.60).place(z).unwrap().opacity;
        assert!(half(Sprite::FirstZ) > half(Sprite::SecondZ));
        assert!(half(Sprite::SecondZ) > half(Sprite::ThirdZ));
    }

    /// Ferris is decoration. GPUI writes a node only for an element with an
    /// id, and neither the figure nor a sprite in it has one, or a role.
    #[gpui::test]
    fn ferris_is_hidden_from_assistive_technology(cx: &mut TestAppContext) {
        let figures: [fn() -> Ferris; 3] = [Ferris::asleep, Ferris::awake, || {
            Ferris::breathing("breath")
        }];
        for figure in figures {
            let (id, role) = probe::in_frame(cx, move |window, cx| {
                let figure = RenderOnce::render(figure(), window, cx).into_element();
                (gpui::Element::id(&figure), probe::node_of(&figure).0)
            });
            assert_eq!((id, role), (None, None));
        }
        for (sprite, place) in shown(Pose::Asleep) {
            let (id, role) = probe::in_frame(cx, move |_, _| {
                let sprite = draw(sprite, place, 120.0, &LIGHT);
                (gpui::Element::id(&sprite), probe::node_of(&sprite).0)
            });
            assert_eq!((id, role), (None, None), "{sprite:?}");
        }
    }

    struct Scene {
        breathes: bool,
    }

    impl Render for Scene {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            if self.breathes {
                Ferris::breathing("breath")
            } else {
                Ferris::asleep()
            }
        }
    }

    fn scene(cx: &mut TestAppContext, breathes: bool, reduce: bool) -> &mut VisualTestContext {
        cx.update(|cx| {
            gpui_component::init(cx);
            cx.set_reduce_motion(reduce);
        });
        let (_, cx) = cx.add_window_view(|_, _| Scene { breathes });
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        drawings::take();
        cx
    }

    /// Drawings in `seconds`, taken in steps of a display with 120 Hz.
    fn drawn_in(cx: &mut VisualTestContext, seconds: u64) -> usize {
        for _ in 0..seconds * 120 {
            cx.background_executor
                .advance_clock(Duration::from_nanos(1_000_000_000 / 120));
            cx.run_until_parked();
        }
        drawings::take()
    }

    #[gpui::test]
    fn ferris_breathes_with_at_most_twelve_drawings_a_second(cx: &mut TestAppContext) {
        let cx = scene(cx, true, false);
        let drawn = drawn_in(cx, 10);
        assert!(drawn >= 80, "he does not breathe: {drawn} drawings in 10 s");
        assert!(drawn <= 120, "{drawn} drawings in 10 s");
    }

    #[gpui::test]
    fn nothing_is_drawn_while_the_window_is_in_the_background(cx: &mut TestAppContext) {
        let cx = scene(cx, true, false);
        assert!(drawn_in(cx, 1) > 0, "he breathes in front");
        cx.deactivate_window();
        cx.run_until_parked();
        drawings::take();
        assert_eq!(drawn_in(cx, 10), 0, "drawings in the background");
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        drawings::take();
        assert!(drawn_in(cx, 1) > 0, "he goes on when it comes back");
    }

    #[gpui::test]
    fn ferris_is_a_still_picture_with_reduce_motion(cx: &mut TestAppContext) {
        let cx = scene(cx, true, true);
        assert_eq!(drawn_in(cx, 10), 0);
        cx.update(|_, cx| {
            let breath = Breath {
                steps: 20,
                step: None,
            };
            assert_eq!(breath.pose(cx), Pose::Asleep, "and it is the asleep frame");
        });
    }

    #[gpui::test]
    fn a_still_ferris_asks_for_nothing(cx: &mut TestAppContext) {
        let cx = scene(cx, false, false);
        assert_eq!(drawn_in(cx, 5), 0);
    }

    #[gpui::test]
    fn waking_up_ends_with_the_awake_frame_and_the_vault_alone(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.set_reduce_motion(false);
            for input in [Input::System, Input::Pointer] {
                let wake_up = begin(input, cx).expect("a wake-up");
                assert_eq!(wake_up.takes(), WAKE);
                let all = Left {
                    ground: 1.0,
                    text: 1.0,
                    figure: 1.0,
                };
                assert_eq!(wake_up.left(Duration::ZERO), all, "nothing jumps");
                // The sentence that says "locked" is gone before the vault
                // shows, and Ferris stands until his eyes are open.
                let middle = wake_up.left(Duration::from_millis(80));
                assert!(near(middle.text, 0.0) && near(middle.ground, 1.0));
                let late = wake_up.left(Duration::from_millis(230));
                assert!(near(late.figure, 1.0) && late.ground < 0.7);
                let end = wake_up.left(WAKE);
                assert!(near(end.ground, 0.0) && near(end.figure, 0.0));
            }
        });
    }

    struct Vault {
        wake_up: WakeUp,
        clicks: usize,
    }

    impl Render for Vault {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let scene = div()
                .size_full()
                .child(self.wake_up.figure(LOCK_SCREEN_WIDTH, cx))
                .child(self.wake_up.text(div().h_4(), cx));
            let over = self
                .wake_up
                .over(cx.ds().colors.bg_window.hsla, scene, window, cx);
            div()
                .size_full()
                .child(
                    div()
                        .id("vault")
                        .size_full()
                        .on_click(cx.listener(|vault, _, _, _| vault.clicks += 1)),
                )
                .child(over)
        }
    }

    /// The vault below takes clicks from the first frame on, also where the
    /// figure stands.
    #[gpui::test]
    fn the_scene_that_fades_takes_no_click(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            cx.set_reduce_motion(false);
        });
        let (view, cx) = cx.add_window_view(|_, cx| Vault {
            wake_up: begin(Input::System, cx).expect("a wake-up"),
            clicks: 0,
        });
        cx.run_until_parked();
        let figure = cx.debug_bounds("fp-ferris").expect("the figure");
        let scene = cx.debug_bounds("fp-wake-up").expect("the scene");
        cx.simulate_click(figure.center(), gpui::Modifiers::default());
        cx.simulate_click(scene.center(), gpui::Modifiers::default());
        assert_eq!(view.read_with(cx, |vault, _| vault.clicks), 2);
    }

    #[gpui::test]
    fn after_a_key_press_there_is_nothing_to_wait_for(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.set_reduce_motion(false);
            assert_eq!(
                begin(Input::Keyboard, cx),
                None,
                "the vault stands there at once"
            );
        });
    }

    #[gpui::test]
    fn with_reduce_motion_ferris_is_awake_at_once(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.set_reduce_motion(true);
            let wake_up = begin(Input::System, cx).expect("a short fade");
            assert_eq!(wake_up.takes(), motion::REDUCED_FADE);
            // From the first frame on, and to the last.
            assert_eq!(wake_up.pose(cx), Pose::AWAKE);
        });
        let wake_up = cx.update(|cx| begin(Input::System, cx).expect("a short fade"));
        cx.executor().advance_clock(motion::REDUCED_FADE / 2);
        cx.update(|cx| assert_eq!(wake_up.pose(cx), Pose::AWAKE, "he stands still"));
        cx.update(|cx| cx.set_reduce_motion(false));
        let wake_up = cx.update(|cx| begin(Input::System, cx).expect("a wake-up"));
        cx.update(|cx| assert_eq!(wake_up.pose(cx), waking(0, 0.0), "and moves otherwise"));
    }

    /// The breath that is drawn is the one the wake-up begins with.
    #[gpui::test]
    fn a_breathing_figure_notes_its_phase(cx: &mut TestAppContext) {
        let phase = BreathPhase::default();
        let noted = phase.clone();
        cx.update(|cx| {
            gpui_component::init(cx);
            cx.set_reduce_motion(false);
        });
        struct Figure(BreathPhase);
        impl Render for Figure {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                Ferris::breathing("breath").noting(&self.0)
            }
        }
        let (_, cx) = cx.add_window_view(|_, _| Figure(phase));
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        drawn_in(cx, 1);
        let at = noted.0.get();
        assert!(at > 0.1 && at < 0.3, "a second into the breath: {at}");
        cx.update(|_, cx| {
            let wake_up = WakeUp::begin(&mut Moment::new(), Input::System, &noted, cx);
            assert_eq!(wake_up.expect("a wake-up").pose(cx), waking(0, at));
        });
        // With Reduce Motion the figure is the asleep frame.
        cx.update(|window, cx| {
            cx.set_reduce_motion(true);
            window.refresh();
        });
        cx.run_until_parked();
        assert_eq!(noted.0.get(), 0.0);
    }
}
