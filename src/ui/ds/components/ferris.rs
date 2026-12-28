//! Ferris: asleep on the treasure chest, the figure of the lock screen, and
//! small and still that of the locked panel; and the moments he has in the
//! main window, in [`moments`].
//!
//! Every picture is a list of one-colored sprites under
//! `assets/brand/ferris/`, bottom to top, each a mask that GPUI fills with a
//! color token, one of `brand.ferris.*`. No sprite and no line here names a
//! color, so the figure follows all four modes. Everything that moves on its
//! own is a sprite of its own, with its pivot in the middle of its `viewBox`.
//! [`sprites`] holds them and draws a picture, [`poses`] says where each one
//! stands at which time.
//!
//! The sleeping figure has two frames and four ways to move:
//!
//! - [`Ferris::asleep`], with closed eyes and the Zzz, and
//!   [`Ferris::awake`], with open eyes, 24 units higher and the claws up.
//! - [`Ferris::waking`] is a point in the 320 ms between the two.
//!   [`WakeUp`] plays it once as the lock screen leaves. It begins with the
//!   frame of the breath that was drawn last, which it finds in a
//!   [`BreathPhase`]: a Z that was not there does not come up to leave.
//! - [`Ferris::riding`] is a point in the 640 ms of the way back: he rides
//!   the lid of the chest down, sits and falls asleep. A [`Ride`] plays it
//!   after a click on a lock button, on a lock screen that is complete and
//!   in use from its first frame on.
//! - [`Ferris::breathing`] is the asleep frame with a slow breath and a Zzz
//!   that comes and goes. It takes a step at most
//!   [`TIMER_FERRIS_HZ`](motion::TIMER_FERRIS_HZ) times a second and only in
//!   the window in front. The step is a timer that drawing the figure
//!   starts, so a window that macOS does not draw, because it is hidden or
//!   covered, asks for no further step. With Reduce Motion the figure is the
//!   asleep frame.
//! - [`Ferris::says_no`] is what a password that does not fit gets: he opens
//!   one eye, shakes his head once and keeps the eye open until somebody types
//!   again. A [`No`] plays it.
//!
//! Ferris is decoration. No figure has an element id, a role or a name, so
//! GPUI writes no node for it, and every state it shows also stands on the
//! screen as text, in words that need no picture and make no joke.
//!
//! # Where he may stand
//!
//! On a page with room for him: the lock screen, the start and the windows like
//! it, the empty pages of the main window, the page about a version. Also where
//! something is missing or did not work, if one sentence holds: nothing is
//! lost, nobody is to blame, and the way on is right beside him. [`Snag`] has
//! the pictures for that.
//!
//! He is not there
//!
//! - beside a save that failed and beside a vault with changes that are only in
//!   memory, the lock screen that waits for a save included: something can be
//!   lost there. An entry that waits behind the lock for its vault is no such
//!   case, because it comes back by itself. He goes once somebody is told that
//!   it is lost, or that quitting would lose it;
//! - beside a warning about security, such as an update whose signature does
//!   not fit: a picture gets it clicked away;
//! - where somebody decides what cannot be undone, such as deleting for good,
//!   which of two passwords stays, or removing a vault;
//! - where somebody signs in to a production system;
//! - on a line, a slip or a row, which have no room for him.
//!
//! He never makes a page or a window larger, and he is there whole or not at
//! all: where the words need the room, he goes. There is one of him on a page.
//!
//! # When he moves
//!
//! What he is about has happened before he moves, and nothing waits for him.
//! He moves once and stands still again, one motion at a time and none longer
//! than [`FIGURE_LIMIT`](motion::FIGURE_LIMIT). At rest nothing is drawn. The
//! pointer sets him off, and three things that are no pointer: the breath, the
//! very first star, and the password that does not fit. With Reduce Motion, in
//! a window at the back and below a dialog there is the still picture.

pub mod evening;
pub mod moments;
mod poses;
mod sprites;

use std::cell::Cell;
use std::f32::consts::TAU;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Context, Div, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, Styled as _, Task, Window, canvas, div,
};

use self::poses::{NO, RIDE};
use self::sprites::{Before, Part, Place, Sprite, View, paint};
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::motion::{
    self, Input, Moment, Occasion, between, ease_in, ease_in_out, ease_out,
};
use crate::ui::ds::tokens::ColorSet;
use crate::ui::ds::typography::u;

pub use self::moments::{FerrisMoment, Snag};
pub use self::poses::Holds;

/// How wide the figure is on the lock screen, in points at text size 13.
pub const LOCK_SCREEN_WIDTH: f32 = 120.0;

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

/// The sprites of the sleeping figure, in the order they are drawn, bottom
/// to top.
const FIGURE: [Sprite; 21] = [
    Sprite::ChestBase,
    Sprite::MetalBase,
    Sprite::ChestLid,
    Sprite::MetalLid,
    Sprite::Legs,
    Sprite::LegLeft,
    Sprite::LegRight,
    Sprite::ArmLeft,
    Sprite::ArmRight,
    Sprite::Shell,
    Sprite::Cheeks,
    Sprite::Mouth,
    Sprite::EyeClosedLeft,
    Sprite::EyeClosedRight,
    Sprite::EyeOpenLeft,
    Sprite::EyeOpenRight,
    Sprite::GlintLeft,
    Sprite::GlintRight,
    Sprite::FirstZ,
    Sprite::SecondZ,
    Sprite::ThirdZ,
];

impl Sprite {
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
    /// `elapsed` into the ride on the lid; from [`RIDE`] on the asleep
    /// frame.
    Riding(Duration),
    /// `elapsed` into his "no"; from [`NO`] on he lies there with one eye
    /// open.
    No(Duration),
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

    fn picture(self) -> Vec<Part> {
        let of = |place: &dyn Fn(Sprite) -> Option<Place>| {
            FIGURE
                .into_iter()
                .filter_map(|sprite| Some((sprite, place(sprite)?)))
                .collect()
        };
        match self {
            Self::Asleep => Self::Breath(0.0).picture(),
            Self::Breath(phase) => of(&|sprite| Self::breathing(sprite, phase)),
            Self::Waking { elapsed, from } => {
                let at = elapsed.as_secs_f32() * 1000.0;
                of(&|sprite| Self::waking(sprite, at, from))
            }
            Self::Riding(elapsed) if elapsed >= RIDE => Self::Asleep.picture(),
            Self::Riding(elapsed) => poses::riding(elapsed.as_secs_f32() * 1000.0),
            Self::No(elapsed) => poses::says_no(elapsed.as_secs_f32() * 1000.0),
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
            // The chest and the legs on it rest, and nothing else is drawn.
            _ => Some(Place::REST),
        }
    }
}

/// `picture` on a figure `width` points wide at text size 13, as high as its
/// `view` makes it. Nothing here cuts it off: a raised claw reaches outside.
fn figure(picture: Vec<Part>, view: View, before: Before, width: f32) -> Div {
    #[cfg(test)]
    drawings::note(&picture);
    div()
        .debug_selector(|| "fp-ferris".into())
        .relative()
        .flex_none()
        .w(u(width))
        .h(u(width * view.height / view.width))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, cx| {
                    let colors = cx.ds().colors;
                    paint(&picture, view, before, bounds, colors, window, cx);
                },
            )
            .size_full(),
        )
}

/// The starfish from the page without favorites, in the place of the star
/// somebody just gave. It wobbles once, for the very first star, and then the
/// star stands there. Whoever sees to it that it comes only once begins it.
///
/// It answers a key as well as a click: that page says to press ⌘D. Nothing
/// waits for it, and with Reduce Motion there is none.
#[derive(Clone, Copy, Debug)]
pub struct FirstStar(Instant);

impl FirstStar {
    /// The width that fits into a tool, in points at text size 13.
    const WIDTH: f32 = 22.0;

    /// Begins now, or not at all with Reduce Motion.
    pub fn begin(cx: &App) -> Option<Self> {
        motion::springs_allowed(cx).then(|| Self(cx.background_executor().now()))
    }

    /// The starfish as it stands now, or `None` once it is done. It asks for
    /// the next frame until then.
    pub fn figure(self, window: &Window, cx: &App) -> Option<Div> {
        let elapsed = cx.background_executor().now().duration_since(self.0);
        if elapsed >= poses::WOBBLE || !motion::springs_allowed(cx) {
            return None;
        }
        window.request_animation_frame();
        let picture = poses::first_star(elapsed.as_secs_f32() * 1000.0);
        Some(figure(picture, poses::STAR, Before::Page, Self::WIDTH))
    }
}

/// How far through its breath a figure was when it was drawn last, from 0 to
/// 1, for the [`WakeUp`] that follows it.
#[derive(Clone, Debug, Default)]
pub struct BreathPhase(Rc<Cell<f32>>);

/// The ride on the lid of the chest, for the lock screen that comes up after
/// a click on a lock button. Whoever locks begins it and the figure plays it.
///
/// It is a picture on top of a screen that is there already: the vault is
/// locked before it begins, and nothing on the screen waits for it. A key, a
/// window that goes to the back and Reduce Motion end it, and the figure is
/// asleep at once; so does a dialog, over which the caller shows the still
/// [`Ferris::asleep`]. A [`No`] ends it as well. What has ended does not come
/// back.
#[derive(Clone, Debug, Default)]
pub struct Ride(Rc<Cell<Option<Instant>>>);

impl Ride {
    /// Begins the ride if `input` was a click, unless one is under way.
    /// After anything else he is asleep from the first frame on.
    pub fn begin(&self, input: Input, cx: &App) {
        let now = cx.background_executor().now();
        let under_way = |began: &Instant| now.saturating_duration_since(*began) < RIDE;
        if self.0.get().filter(under_way).is_none() {
            self.0.set(motion::figure(RIDE, input, cx).map(|_| now));
        }
    }

    pub fn end(&self) {
        self.0.set(None);
    }

    /// How far into the ride he is in the frame that is drawn now, or `None`
    /// once it is over, for whatever reason.
    fn elapsed(&self, window: &mut Window, cx: &mut App) -> Option<Duration> {
        let elapsed = cx
            .background_executor()
            .now()
            .saturating_duration_since(self.0.get()?);
        let goes_on = elapsed < RIDE && motion::may_move(window, cx);
        if !goes_on {
            self.end();
        }
        goes_on.then_some(elapsed)
    }
}

/// What he answers to a password that does not fit: he opens one eye and shakes
/// his head, and the eye stays open.
///
/// Whoever finds out that the password is wrong begins it, each time anew, and
/// drops it as soon as somebody types again: then he is asleep at once. The
/// answer is the same however often it comes. The sentence, the field and the
/// caret are there before he moves and never look at this.
///
/// It answers Return, as the [`Shake`](motion::Shake) of the field does. Where
/// nothing may move, the eye is open from the first frame on. What was cut off
/// does not go on later: all clones are the same one.
#[derive(Clone, Debug)]
pub struct No(
    /// `None` once he only keeps the eye open.
    Rc<Cell<Option<Instant>>>,
);

impl No {
    pub fn begin(cx: &App) -> Self {
        Self(Rc::new(Cell::new(Some(cx.background_executor().now()))))
    }

    /// The open eye alone from here on, for the caller that lays something over
    /// the figure.
    pub fn end(&self) {
        self.0.set(None);
    }

    /// How far into it he is in the frame that is drawn now, [`NO`] at most.
    fn elapsed(&self, window: &mut Window, cx: &mut App) -> Duration {
        let Some(began) = self.0.get() else {
            return NO;
        };
        let now = cx.background_executor().now();
        let elapsed = now.saturating_duration_since(began);
        if elapsed >= NO || !motion::may_answer(window, cx) {
            self.end();
            return NO;
        }
        elapsed
    }
}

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
    before: Before,
    phase: BreathPhase,
    ride: Option<Ride>,
    no: Option<No>,
}

impl Ferris {
    fn still(pose: Pose) -> Self {
        Self::new(Show::Still(pose))
    }

    fn new(show: Show) -> Self {
        Self {
            show,
            width: LOCK_SCREEN_WIDTH,
            before: Before::Page,
            phase: BreathPhase::default(),
            ride: None,
            no: None,
        }
    }

    /// Asleep with the Zzz, and still.
    pub fn asleep() -> Self {
        Self::still(Pose::Asleep)
    }

    /// The same figure as part of an SVG, `width` wide with its left and top
    /// edge at `at`, for the picture of a locked window that macOS draws in the
    /// Dock. It is on no page, so it has no size of its own.
    pub fn asleep_as_svg(at: (f32, f32), width: f32, colors: &ColorSet) -> String {
        sprites::svg(&Pose::Asleep.picture(), Before::Page, at, width, colors)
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

    /// Lets a figure that breathes play `ride` before it takes its first
    /// breath. On a still one the ride ends.
    pub fn after(mut self, ride: &Ride) -> Self {
        self.ride = Some(ride.clone());
        self
    }

    /// `elapsed` into the ride on the lid; after its 640 ms the asleep
    /// frame.
    pub fn riding(elapsed: Duration) -> Self {
        Self::still(Pose::Riding(elapsed))
    }

    /// Lets the sleeping figure answer a password that did not fit, for as long
    /// as there is a `no`.
    pub fn saying(mut self, no: Option<No>) -> Self {
        self.no = no;
        self
    }

    /// `elapsed` into his "no"; after its 320 ms he lies there with one eye
    /// open.
    pub fn says_no(elapsed: Duration) -> Self {
        Self::still(Pose::No(elapsed))
    }

    /// On the ground of the first start's window, where his Zzz takes the
    /// color of the quiet text there.
    pub fn on_the_ground(mut self) -> Self {
        self.before = Before::Ground;
        self
    }

    /// The width in points at text size 13. The height is four fifths of it.
    pub fn width(mut self, points: f32) -> Self {
        self.width = points;
        self
    }
}

impl RenderOnce for Ferris {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let no = self.no.map(|no| no.elapsed(window, cx));
        if no.is_some_and(|elapsed| elapsed < NO) {
            window.request_animation_frame();
        }
        let pose = match self.show {
            Show::Still(pose) => {
                if let Some(ride) = &self.ride {
                    ride.end();
                }
                no.map_or(pose, Pose::No)
            }
            Show::Breathing(id) => {
                let breath = window.use_keyed_state(id, cx, |_, _| Breath::default());
                if let (Some(ride), true) = (&self.ride, no.is_some()) {
                    ride.end();
                }
                let riding = self.ride.and_then(|ride| ride.elapsed(window, cx));
                if let Some(elapsed) = no {
                    // He sleeps on with a new breath, and none runs meanwhile.
                    breath.update(cx, |breath, _| *breath = Breath::default());
                    Pose::No(elapsed)
                } else if let Some(elapsed) = riding {
                    breath.update(cx, |breath, _| *breath = Breath::just_asleep());
                    window.request_animation_frame();
                    Pose::Riding(elapsed)
                } else {
                    breath.update(cx, |breath, cx| {
                        breath.schedule(window, cx);
                        breath.pose(cx)
                    })
                }
            }
        };
        self.phase.0.set(match pose {
            Pose::Breath(phase) => phase,
            Pose::Asleep | Pose::Waking { .. } | Pose::Riding(_) | Pose::No(_) => 0.0,
        });
        figure(pose.picture(), View::CANVAS, self.before, self.width)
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
    const STEPS: u32 = (BREATH.as_millis() / Self::STEP.as_millis()) as u32;
    /// The first step of the rest at the end of a breath, in which he lies
    /// there as in the asleep frame.
    const RESTS: u32 = 45;

    /// The breath after a ride. It begins with the rest: his last Z has just
    /// come up, and breathing in takes all three away.
    fn just_asleep() -> Self {
        Self {
            steps: Self::RESTS,
            step: None,
        }
    }

    fn pose(&self, cx: &App) -> Pose {
        if !motion::springs_allowed(cx) {
            return Pose::Asleep;
        }
        Pose::Breath((self.steps % Self::STEPS) as f32 / Self::STEPS as f32)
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

    /// The color of the ground, for what is painted with it over the scene. It
    /// goes when the ground does.
    pub fn ground(&self, ground: Hsla, cx: &App) -> Hsla {
        ground.opacity(self.left(self.elapsed(cx)).ground)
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

/// How often a figure was drawn on this thread and what it showed last, for
/// the tests that hold how often it may be and when it stands still.
#[cfg(test)]
pub(crate) mod drawings {
    use std::cell::{Cell, RefCell};

    use super::{Part, Pose, Sprite};

    thread_local! {
        static DRAWN: Cell<usize> = const { Cell::new(0) };
        static LAST: RefCell<Vec<Part>> = const { RefCell::new(Vec::new()) };
    }

    pub(super) fn note(picture: &[Part]) {
        DRAWN.set(DRAWN.get() + 1);
        LAST.replace(picture.to_vec());
    }

    /// The drawings since the last call.
    pub(crate) fn take() -> usize {
        DRAWN.replace(0)
    }

    /// The picture that was drawn last.
    pub(super) fn last() -> Vec<Part> {
        LAST.with_borrow(Clone::clone)
    }

    /// Whether his eyes were open in it, or the left one. On the lock screen
    /// that is the ride or his "no".
    pub(crate) fn eyes_open() -> bool {
        last()
            .iter()
            .any(|(sprite, _)| *sprite == Sprite::EyeOpenLeft)
    }

    /// Whether he had just the one eye open in it, `NO` or later into his "no".
    pub(crate) fn has_said_no() -> bool {
        last() == Pose::No(super::NO).picture()
    }

    /// Whether it was the sleeping Ferris as he lies there without a breath.
    pub(crate) fn asleep() -> bool {
        last() == Pose::Asleep.picture()
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Render, StatefulInteractiveElement as _, TestAppContext, VisualTestContext};

    use super::super::probe;
    use super::*;

    fn shown(pose: Pose) -> Vec<Part> {
        pose.picture()
    }

    fn place_of(pose: Pose, sprite: Sprite) -> Option<Place> {
        let picture = pose.picture();
        let found = picture.into_iter().find(|(own, _)| *own == sprite);
        found.map(|(_, place)| place)
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.001
    }

    /// The picture for the Dock has every part that the lock screen has, in the
    /// same order. A sprite that is not embedded would be missing in silence.
    #[test]
    fn the_svg_for_the_dock_is_the_figure_of_the_lock_screen() {
        let colors = crate::ui::ds::Mode::Light.colors();
        let svg = Ferris::asleep_as_svg((0.0, 0.0), 1000.0, colors);
        let parts = shown(Pose::Asleep);
        assert_eq!(svg.matches("<g opacity").count(), parts.len());
        let mut rest = svg.as_str();
        for (sprite, _) in parts {
            let (left, top, ..) = sprite.frame();
            let frame = format!("<svg x=\"{left}\" y=\"{top}\"");
            let at = rest.find(&frame).unwrap_or_else(|| panic!("no {sprite:?}"));
            rest = &rest[at + frame.len()..];
        }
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
            (Sprite::ChestBase, true, true),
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
                Sprite::ChestLid
                | Sprite::ChestBase
                | Sprite::MetalLid
                | Sprite::MetalBase
                | Sprite::Legs => (0.0, 0.0),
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
        let at = |ms: u64, sprite: Sprite| place_of(waking(ms, 0.0), sprite);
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
        let place = place_of(Pose::Breath(0.40), top).unwrap();
        let rise = (RESTS_AT.1 - 150.0) * (place.scale.1 - 1.0) * LOCK_SCREEN_WIDTH / 1000.0;
        assert!((0.5..=1.5).contains(&rise), "{rise} points");
        // The Zzz leave and come back one after the other.
        for z in [Sprite::FirstZ, Sprite::SecondZ, Sprite::ThirdZ] {
            assert!(near(place_of(Pose::Breath(0.40), z).unwrap().opacity, 0.0));
        }
        let half = |z| place_of(Pose::Breath(0.60), z).unwrap().opacity;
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

    struct GoodNight {
        ride: Ride,
        no: Option<No>,
        /// Whether a dialog lies over the lock screen.
        covered: bool,
    }

    impl Render for GoodNight {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            if self.covered {
                Ferris::asleep()
            } else {
                Ferris::breathing("breath")
            }
            .after(&self.ride)
            .saying(self.no.clone())
        }
    }

    /// The lock screen `input` led to, in its first frame.
    fn good_night(
        cx: &mut TestAppContext,
        input: Input,
    ) -> (Ride, gpui::Entity<GoodNight>, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_component::init(cx);
            cx.set_reduce_motion(false);
        });
        let ride = Ride::default();
        let (view, cx) = cx.add_window_view(|window, _| {
            window.activate_window();
            GoodNight {
                ride: Ride::default(),
                no: None,
                covered: false,
            }
        });
        cx.run_until_parked();
        assert!(!drawings::eyes_open(), "without a ride he is asleep");
        cx.update(|_, cx| {
            ride.begin(input, cx);
            view.update(cx, |view, cx| {
                view.ride = ride.clone();
                cx.notify();
            });
        });
        cx.run_until_parked();
        (ride, view, cx)
    }

    /// The next frame of the display, `later`: how many asked for it.
    fn next_frame(cx: &mut VisualTestContext, later: u64) -> usize {
        cx.background_executor
            .advance_clock(Duration::from_millis(later));
        cx.run_until_parked();
        let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        asked
    }

    /// Every frame shows him where the clock says. Then he sleeps with all
    /// three Z for a moment before he breathes in.
    #[gpui::test]
    fn the_ride_follows_the_clock(cx: &mut TestAppContext) {
        let (ride, _, cx) = good_night(cx, Input::Pointer);
        for frame in 0..80 {
            let at = Duration::from_millis(frame * 8);
            assert_eq!(drawings::last(), shown(Pose::Riding(at)), "{at:?}");
            assert!(next_frame(cx, 8) > 0, "{at:?}");
        }
        assert_eq!(drawings::last(), shown(Pose::Asleep));
        assert_eq!(ride.0.get(), None, "and it is over");
        assert_eq!(next_frame(cx, 1), 0, "nothing asks for another frame");
        for step in 0..3 {
            for (sprite, place) in drawings::last() {
                let rests = near(place.x, 0.0)
                    && near(place.y, 0.0)
                    && near(place.scale.1, 1.0)
                    && near(place.opacity, 1.0);
                assert!(rests, "{sprite:?} moves in step {step}: {place:?}");
            }
            cx.background_executor.advance_clock(Breath::STEP);
            cx.run_until_parked();
        }
        assert_eq!(drawings::last(), shown(Pose::Asleep), "a breath begins");
        drawings::take();
        let breath = drawn_in(cx, 5);
        assert!((40..=60).contains(&breath), "{breath} drawings in 5 s");
    }

    #[gpui::test]
    fn a_ride_needs_a_click(cx: &mut TestAppContext) {
        for input in [Input::Keyboard, Input::System] {
            let (ride, _, cx) = good_night(cx, input);
            assert_eq!(drawings::last(), shown(Pose::Asleep), "{input:?}");
            assert_eq!(ride.0.get(), None);
            assert_eq!(next_frame(cx, 8), 0);
            cx.deactivate_window();
        }
    }

    #[gpui::test]
    fn a_click_during_a_ride_does_not_begin_another(cx: &mut TestAppContext) {
        let (ride, _, cx) = good_night(cx, Input::Pointer);
        next_frame(cx, 400);
        cx.update(|_, cx| ride.begin(Input::Pointer, cx));
        next_frame(cx, 100);
        let at = Duration::from_millis(500);
        assert_eq!(drawings::last(), shown(Pose::Riding(at)));
        next_frame(cx, 140);
        assert_eq!(drawings::last(), shown(Pose::Asleep));
        // The next lock is another ride.
        cx.update(|_, cx| ride.begin(Input::Pointer, cx));
        assert!(ride.0.get().is_some());
    }

    /// A key, another window, a dialog and Reduce Motion end the ride with
    /// the sleeping picture, and once they are gone it does not go on.
    #[gpui::test]
    fn everything_else_ends_the_ride(cx: &mut TestAppContext) {
        for what in ["a key", "the background", "a dialog", "Reduce Motion"] {
            let (ride, view, cx) = good_night(cx, Input::Pointer);
            next_frame(cx, 100);
            assert!(drawings::eyes_open(), "{what}");
            let cover = |covered: bool, cx: &mut VisualTestContext| {
                view.update(cx, |view, cx| {
                    view.covered = covered;
                    cx.notify();
                });
            };
            match what {
                "a key" => cx.simulate_keystrokes("a"),
                "the background" => cx.deactivate_window(),
                "a dialog" => cover(true, cx),
                _ => cx.update(|_, cx| cx.set_reduce_motion(true)),
            }
            next_frame(cx, 1);
            assert_eq!(drawings::last(), shown(Pose::Asleep), "{what}");
            assert_eq!(ride.0.get(), None, "{what}");
            match what {
                "a key" => {
                    let somewhere = gpui::point(gpui::px(9.0), gpui::px(9.0));
                    cx.simulate_mouse_move(somewhere, None, gpui::Modifiers::default());
                }
                "the background" => cx.update(|window, _| window.activate_window()),
                "a dialog" => cover(false, cx),
                _ => cx.update(|_, cx| cx.set_reduce_motion(false)),
            }
            cx.run_until_parked();
            next_frame(cx, 1);
            assert!(!drawings::eyes_open(), "after {what} it goes on");
            cx.deactivate_window();
        }
    }

    /// The lock screen after a password that does not fit, sent with Return.
    fn turned_down(cx: &mut TestAppContext) -> (gpui::Entity<GoodNight>, &mut VisualTestContext) {
        let (_, view, cx) = good_night(cx, Input::System);
        // In the middle of a breath.
        next_frame(cx, 900);
        cx.simulate_keystrokes("enter");
        says(&view, true, cx);
        (view, cx)
    }

    fn says(view: &gpui::Entity<GoodNight>, no: bool, cx: &mut VisualTestContext) {
        view.update(cx, |view, cx| {
            view.no = no.then(|| No::begin(cx));
            cx.notify();
        });
        cx.run_until_parked();
    }

    /// Return is a key, and he answers it all the same. The eye that is open
    /// then costs nothing, and he does not breathe with it.
    #[gpui::test]
    fn his_no_follows_the_clock_after_a_key(cx: &mut TestAppContext) {
        let (view, cx) = turned_down(cx);
        for _ in 0..3 {
            for frame in 0..40 {
                let at = Duration::from_millis(frame * 8);
                assert_eq!(drawings::last(), shown(Pose::No(at)), "{at:?}");
                assert!(next_frame(cx, 8) > 0, "{at:?}");
            }
            assert!(drawings::has_said_no());
            assert_eq!(next_frame(cx, 1), 0, "nothing asks for another frame");
            drawings::take();
            assert_eq!(drawn_in(cx, 60), 0, "at rest nothing is drawn");
            assert!(drawings::has_said_no(), "and the eye stays open");
            // The next one gets the same answer.
            says(&view, true, cx);
        }
    }

    /// Somebody types: he is asleep in that frame, and goes on with a breath
    /// from its beginning.
    #[gpui::test]
    fn his_no_ends_at_once_and_he_sleeps_on(cx: &mut TestAppContext) {
        for after in [0, 40, 160, 5000] {
            let (view, cx) = turned_down(cx);
            next_frame(cx, after);
            says(&view, false, cx);
            assert_eq!(drawings::last(), shown(Pose::Asleep), "after {after} ms");
            // The one that he had asked for before.
            next_frame(cx, 1);
            assert_eq!(drawings::last(), shown(Pose::Asleep), "after {after} ms");
            assert_eq!(next_frame(cx, 1), 0, "after {after} ms");
            drawings::take();
            assert!(drawn_in(cx, 2) > 10, "he breathes");
            cx.deactivate_window();
        }
    }

    /// Where nothing may move the eye is open at once. The window at the back
    /// and the one below a dialog show no motion that goes on later.
    #[gpui::test]
    fn his_no_is_a_picture_where_nothing_may_move(cx: &mut TestAppContext) {
        for what in ["the background", "Reduce Motion"] {
            let (_, cx) = turned_down(cx);
            next_frame(cx, 40);
            assert!(!drawings::has_said_no(), "{what}: he moves");
            match what {
                "the background" => cx.deactivate_window(),
                _ => cx.update(|_, cx| cx.set_reduce_motion(true)),
            }
            next_frame(cx, 1);
            assert!(drawings::has_said_no(), "{what}");
            // Before it would have been over.
            is_gone_again(what, cx);
            assert!(drawings::has_said_no(), "after {what} it goes on");
            assert_eq!(next_frame(cx, 8), 0, "after {what}");
            cx.deactivate_window();
        }
        // One that begins there is over as well.
        for what in ["the background", "Reduce Motion"] {
            let (view, cx) = turned_down(cx);
            next_frame(cx, 400);
            match what {
                "the background" => cx.deactivate_window(),
                _ => cx.update(|_, cx| cx.set_reduce_motion(true)),
            }
            says(&view, true, cx);
            assert!(drawings::has_said_no(), "{what}, from the first frame on");
            is_gone_again(what, cx);
            assert!(drawings::has_said_no(), "after {what} it begins");
            assert_eq!(next_frame(cx, 8), 0, "after {what}");
            cx.deactivate_window();
        }

        // Below something of the app, which the caller knows of.
        let (view, cx) = turned_down(cx);
        view.update(cx, |view, cx| {
            view.no.as_ref().expect("his no").end();
            cx.notify();
        });
        cx.run_until_parked();
        assert!(drawings::has_said_no());
        // The one that he had asked for before.
        next_frame(cx, 1);
        assert_eq!(next_frame(cx, 1), 0);
        assert!(drawings::has_said_no());
    }

    fn is_gone_again(what: &str, cx: &mut VisualTestContext) {
        match what {
            "the background" => cx.update(|window, _| window.activate_window()),
            _ => cx.update(|_, cx| cx.set_reduce_motion(false)),
        }
        cx.run_until_parked();
        next_frame(cx, 1);
    }

    /// The first password after a click on a lock button can be wrong before he
    /// has sat down. Somebody types again, and he is asleep and not back on the
    /// lid.
    #[gpui::test]
    fn his_no_ends_the_ride(cx: &mut TestAppContext) {
        let (ride, view, cx) = good_night(cx, Input::Pointer);
        next_frame(cx, 100);
        assert!(ride.0.get().is_some());
        says(&view, true, cx);
        assert_eq!(drawings::last(), shown(Pose::No(Duration::ZERO)));
        next_frame(cx, 100);
        says(&view, false, cx);
        assert_eq!(drawings::last(), shown(Pose::Asleep));
        next_frame(cx, 1);
        assert!(!drawings::eyes_open(), "he rides on");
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
