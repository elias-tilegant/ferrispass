//! The moments Ferris has: pages that would be empty without him, and pages
//! about something that is missing or did not work, each with one thing he
//! does.
//!
//! | Page | He | What sets him off |
//! |---|---|---|
//! | nothing is selected | sits on his chest and holds the kind of thing used last | his eyes follow the pointer, a click makes him wave |
//! | the same, late in the evening | sleeps | the pointer near him: one eye has a look |
//! | a search without a result | holds the empty chest upside down over his head | the pointer on him: he shakes it, and a moth flies its loop |
//! | the same beside a locked vault | sleeps on a chest that is shut | the pointer near him |
//! | "Security" has nothing to do | sits on his chest with the key | his eyes follow the pointer, a click makes him wave |
//! | a new, empty vault | has put his things outside and holds the key | once by himself, then the pointer on him: he waves |
//! | no favorites | balances a starfish on his head | the pointer on him: it wobbles |
//! | the welcome | sits on his chest with the key | once by himself, then the pointer on him: he waves |
//! | a vault was made or opened | laughs, both claws up | once by himself: he hops twice |
//! | a version that has moved things, or an app that has to move | carries his chest over his head | a click: he lifts it |
//! | a version with small corrections, or one that was not installed | holds a broom | a click: he sweeps |
//! | "About FerrisPass" | sits on his chest with the key | his eyes follow the pointer, a click turns the key |
//! | nothing is there, [`Snag::Nothing`] | as after a search without a result | the pointer on him |
//! | nobody answers, [`Snag::NoConnection`] | looks at the end of a plug | the pointer on him: he tries it twice |
//! | a file does not open, [`Snag::Shut`] | pulls at the lid of his chest | the pointer on him: he pulls, and it stays shut |
//! | somebody may not, [`Snag::NoAccess`] | looks at a key that does not fit | the pointer on him: he turns it over |
//!
//! Where he may stand beside something that went wrong, and where never, is in
//! the [module above](super).
//!
//! A new moment takes these steps:
//!
//! 1. Write the words. The page has to say all of it without him.
//! 2. Take the sprites that are there. A new one is one color, with its pivot
//!    in the middle of a square `viewBox`, and has a line in `sprites!`.
//! 3. Write the pose in `poses`, as a function of the time: zero and the last
//!    millisecond are the still picture. Its time is a
//!    [`figure_time`](motion::figure_time).
//! 4. Add it to [`Scene`] and give it a constructor or a [`Snag`].
//! 5. Add it to the lists in the tests of both files. They hold that it ends
//!    where it began, that nothing jumps, and that it costs nothing at rest.
//! 6. Look at it in the design gallery, at the smallest size there is a place
//!    for, light and dark.
//!
//! Every moment has a still picture, and that is what stands there almost
//! all the time. Nothing is drawn while nothing moves: he watches the
//! pointer through the window's mouse events and asks for the next frame
//! only while a motion runs. A motion ends at once, with the still picture,
//! when a key is pressed, the window goes to the back, a dialog comes up or
//! Reduce Motion is on, and what sets him off during a motion does not begin
//! another one.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, Context, DispatchPhase, ElementId, Entity, Global, HitboxBehavior, IntoElement,
    MouseButton, MouseDownEvent, MouseExitEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _,
    Pixels, Point, RenderOnce, Styled as _, Task, Window, canvas,
};

use super::poses::{self, AHEAD, Holds, Look, Peek, Side, WAVE};
use super::sprites::{Before, Part, View};
use crate::ui::ds::motion::{self, Input, Token, ease_out};

/// How long the eyes take to turn, and an eye to open or shut.
const GLANCE: Duration = Token::Micro.base();
/// The eyes follow once the pointer has moved this far, as a share of how
/// far they go. Less than that would be a twitch.
const NOTICES: f32 = 0.15;
/// How long the one eye stays open in the evening.
const PEEKS: Duration = Duration::from_millis(1500);
/// How long he then wants to be left alone.
const RESTS: Duration = Duration::from_secs(5);
/// How long a new vault stands there before he waves by himself.
const GREETS_AFTER: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scene {
    Waiting,
    Sleeping,
    UpsideDown,
    MadeRoom,
    StarIsTaken,
    Welcome,
    Glad,
    MovedHouse,
    Swept,
    AtHome,
    TriesThePlug,
    PullsAtTheLid,
    LooksAtTheKey,
}

/// What is missing or did not work, as far as a picture can say it. Which page
/// has which is decided beside its words, in `ui::vm`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Snag {
    /// A file that is gone, a list without anything on it.
    Nothing,
    /// Nobody answers at the other end.
    NoConnection,
    /// A file that does not open, whoever tries.
    Shut,
    /// Somebody may not, or what they have does not fit.
    NoAccess,
}

impl Snag {
    pub const ALL: [Self; 4] = [
        Self::Nothing,
        Self::NoConnection,
        Self::Shut,
        Self::NoAccess,
    ];

    fn scene(self) -> Scene {
        match self {
            Self::Nothing => Scene::UpsideDown,
            Self::NoConnection => Scene::TriesThePlug,
            Self::Shut => Scene::PullsAtTheLid,
            Self::NoAccess => Scene::LooksAtTheKey,
        }
    }
}

impl Scene {
    fn view(self) -> View {
        match self {
            Self::MadeRoom => poses::WITH_HIS_THINGS,
            Self::Swept => poses::WITH_THE_BROOM,
            _ => poses::ALONE,
        }
    }

    /// The width in the main window, in points at text size 13.
    fn width(self) -> f32 {
        match self {
            Self::Waiting | Self::Sleeping => 90.0,
            Self::UpsideDown
            | Self::MovedHouse
            | Self::TriesThePlug
            | Self::PullsAtTheLid
            | Self::LooksAtTheKey => 108.0,
            Self::Swept => 116.0,
            Self::MadeRoom => 286.0,
            Self::StarIsTaken => 140.0,
            Self::Welcome | Self::AtHome => 180.0,
            Self::Glad => 220.0,
        }
    }

    /// How long he moves once he was set off. Asleep he does not.
    fn takes(self) -> Duration {
        match self {
            Self::Waiting | Self::MadeRoom | Self::Welcome => WAVE,
            Self::Sleeping => Duration::ZERO,
            Self::UpsideDown => poses::SHAKE_OUT,
            Self::StarIsTaken => poses::WOBBLE,
            Self::Glad => poses::HOPS,
            Self::MovedHouse => poses::LIFT,
            Self::Swept => poses::SWEEP,
            Self::AtHome => poses::TURN,
            Self::TriesThePlug => poses::TRY,
            Self::PullsAtTheLid => poses::HEAVE,
            Self::LooksAtTheKey => poses::TURN_OVER,
        }
    }

    /// Where he looks while nobody points anywhere, if his eyes can turn.
    fn looks(self) -> Look {
        match self {
            Self::AtHome => poses::AT_THE_PAGE,
            _ => AHEAD,
        }
    }

    /// Whether his eyes follow the pointer.
    fn watches(self) -> bool {
        matches!(self, Self::Waiting | Self::AtHome)
    }

    /// Whether a click on him sets him off, and not the pointer alone.
    fn wants_a_click(self) -> bool {
        self.watches() || matches!(self, Self::MovedHouse | Self::Swept)
    }

    fn picture(self, holds: Holds, look: Look, peek: Option<Peek>, at: Duration) -> Vec<Part> {
        let at = at.as_secs_f32() * 1000.0;
        match self {
            Self::Waiting => poses::waiting(holds, look, at),
            Self::Sleeping => poses::sleeping(peek),
            Self::UpsideDown => poses::upside_down(at),
            Self::MadeRoom => poses::made_room(at),
            Self::StarIsTaken => poses::star_is_taken(at),
            Self::Welcome => poses::waiting(Holds::Key, poses::AT_THE_PAGE, at),
            Self::Glad => poses::glad(at),
            Self::MovedHouse => poses::moved_house(at),
            Self::Swept => poses::sweeps(at),
            Self::AtHome => poses::turns_the_key(look, at),
            Self::TriesThePlug => poses::tries_the_plug(at),
            Self::PullsAtTheLid => poses::pulls_at_the_lid(at),
            Self::LooksAtTheKey => poses::looks_at_the_key(at),
        }
    }

    /// The first start and "About FerrisPass" have him on the ground of their
    /// window.
    fn before(self) -> Before {
        match self {
            Self::Welcome | Self::Glad | Self::AtHome => Before::Ground,
            _ => Before::Page,
        }
    }

    /// What he does by himself, once for each id: when `input` is the last
    /// one there was, how long after the page is there.
    fn greets(self, input: Input) -> Option<Duration> {
        match self {
            Self::MadeRoom => (input == Input::Pointer).then_some(GREETS_AFTER),
            // Nobody has done anything yet when the app has just started.
            Self::Welcome => (input != Input::Keyboard).then_some(GREETS_AFTER),
            // The click that led here is over.
            Self::Glad => (input == Input::Pointer).then_some(Duration::ZERO),
            _ => None,
        }
    }
}

/// One of the moments, on a page of the main window. It stands on the line
/// its lower edge lies on.
///
/// `id` keeps what he is doing between two frames and reaches no node.
#[derive(IntoElement)]
pub struct FerrisMoment {
    id: ElementId,
    scene: Scene,
    holds: Holds,
    width: f32,
    before: Before,
    covered: bool,
    /// A picture that stays as it is: how far into the motion, and where he
    /// looks.
    frame: Option<(Duration, Option<Look>)>,
}

impl FerrisMoment {
    fn new(id: impl Into<ElementId>, scene: Scene) -> Self {
        Self {
            id: id.into(),
            scene,
            holds: Holds::Key,
            width: scene.width(),
            before: scene.before(),
            covered: false,
            frame: None,
        }
    }

    /// Nothing is selected: he sits on his chest with the kind of thing used
    /// last in his claw. It stays the same for as long as the page stands,
    /// whatever `holds` says later.
    ///
    /// His eyes follow the pointer over the area he is clipped to, which is
    /// the sheet the page is on, and look ahead when it is anywhere else.
    pub fn back_to_where_you_were(id: impl Into<ElementId>, holds: Holds) -> Self {
        Self {
            holds,
            ..Self::new(id, Scene::Waiting)
        }
    }

    /// The same page while it is late, see [`is_late`](super::evening::is_late).
    /// And a search without a match while a vault is locked.
    pub fn turned_in(id: impl Into<ElementId>) -> Self {
        Self::new(id, Scene::Sleeping)
    }

    /// A search found nothing, and every vault is open. With a locked one he
    /// has not looked everywhere: then he is [asleep](Self::turned_in) on a
    /// chest that is shut.
    pub fn upside_down(id: impl Into<ElementId>) -> Self {
        Self::new(id, Scene::UpsideDown)
    }

    /// A new vault without an entry. `id` names the vault: he waves by
    /// himself once for each, and only when a click led to the page.
    pub fn made_room(id: impl Into<ElementId>) -> Self {
        Self::new(id, Scene::MadeRoom)
    }

    /// There are no favorites yet.
    pub fn star_is_taken(id: impl Into<ElementId>) -> Self {
        Self::new(id, Scene::StarIsTaken)
    }

    /// The welcome of the first start, on the ground of its window. He waves
    /// by himself once, half a second after the window has come to the front.
    pub fn welcome(id: impl Into<ElementId>) -> Self {
        Self::new(id, Scene::Welcome)
    }

    /// The vault is there. He hops once for each `id`, and only when a click
    /// led to the page.
    pub fn glad(id: impl Into<ElementId>) -> Self {
        Self::new(id, Scene::Glad)
    }

    /// The page about a version that has moved things, for somebody who has
    /// nothing to do and has lost nothing.
    pub fn moved_house(id: impl Into<ElementId>) -> Self {
        Self::new(id, Scene::MovedHouse)
    }

    /// The page about a version with small corrections, on the same terms.
    pub fn swept(id: impl Into<ElementId>) -> Self {
        Self::new(id, Scene::Swept)
    }

    /// "About FerrisPass", on the ground of its window. He does nothing by
    /// himself.
    pub fn at_home(id: impl Into<ElementId>) -> Self {
        Self::new(id, Scene::AtHome)
    }

    /// A page about something that is missing or did not work. Where he may
    /// stand beside that is in the [module above](super).
    pub fn beside(id: impl Into<ElementId>, snag: Snag) -> Self {
        Self::new(id, snag.scene())
    }

    /// On the ground of a window of the first start.
    pub fn on_the_ground(mut self) -> Self {
        self.before = Before::Ground;
        self
    }

    /// Whether he was drawn last as this moment has him at rest.
    #[cfg(test)]
    pub(crate) fn rests_there(&self) -> bool {
        let still = (self.scene).picture(self.holds, self.scene.looks(), None, Duration::ZERO);
        super::drawings::last() == still
    }

    /// The width in points at text size 13.
    pub fn width(mut self, points: f32) -> Self {
        self.width = points;
        self
    }

    /// Whether something of the app lies over the page, so that he keeps
    /// still. A dialog and a sheet of GPUI Kit he sees himself.
    pub fn covered(mut self, covered: bool) -> Self {
        self.covered = covered;
        self
    }

    /// The picture `elapsed` into the motion, which stays as it is. For the
    /// sleeping Ferris it is the time since the pointer came near.
    pub fn frame(mut self, elapsed: Duration) -> Self {
        self.frame = Some((elapsed, self.frame.and_then(|(_, look)| look)));
        self
    }

    /// The picture with the eyes on a point, which stays as it is: from -1
    /// to 1 to the right and down, as far as they go.
    pub fn looking(mut self, right: f32, down: f32) -> Self {
        let elapsed = self.frame.map_or(Duration::ZERO, |(elapsed, _)| elapsed);
        self.frame = Some((elapsed, Some((right, down))));
        self
    }
}

/// The pages on which he has done something by himself since the app started.
#[derive(Default)]
struct Greeted(HashSet<ElementId>);

impl Global for Greeted {}

/// Where his eyes are, and where they are going.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Gaze {
    from: Look,
    to: Look,
    began: Option<Instant>,
}

impl Gaze {
    const fn resting(look: Look) -> Self {
        Self {
            from: look,
            to: look,
            began: None,
        }
    }

    /// Where he looks at `now`, and whether his eyes still move.
    fn at(&self, now: Instant) -> (Look, bool) {
        let Some(began) = self.began else {
            return (self.to, false);
        };
        let elapsed = now.saturating_duration_since(began);
        if elapsed >= GLANCE {
            return (self.to, false);
        }
        let done = ease_out(elapsed.as_secs_f32() / GLANCE.as_secs_f32());
        let way = |from: f32, to: f32| from + (to - from) * done;
        let look = (way(self.from.0, self.to.0), way(self.from.1, self.to.1));
        (look, true)
    }

    /// Turns his eyes to `look`, from wherever they are, unless that is
    /// where they look or go already.
    fn turn_to(&mut self, look: Look, now: Instant) -> bool {
        if (look.0 - self.to.0).hypot(look.1 - self.to.1) < NOTICES {
            return false;
        }
        *self = Self {
            from: self.at(now).0,
            to: look,
            began: Some(now),
        };
        true
    }
}

/// How far an eye is open `elapsed` after it began to open, or `None` once
/// it is shut again.
fn peeking(elapsed: Duration) -> Option<f32> {
    let glance = GLANCE.as_secs_f32();
    if elapsed < GLANCE {
        Some(elapsed.as_secs_f32() / glance)
    } else if elapsed < GLANCE + PEEKS {
        Some(1.0)
    } else {
        let shuts = (elapsed - GLANCE - PEEKS).as_secs_f32() / glance;
        (shuts < 1.0).then_some(1.0 - shuts)
    }
}

/// What he is doing on one page.
struct Play {
    scene: Scene,
    holds: Holds,
    /// Since when he moves.
    began: Option<Instant>,
    gaze: Gaze,
    /// The eye that is open in the evening: since when, and where it looks.
    peek: Option<(Instant, Look)>,
    rests_until: Option<Instant>,
    /// How long after the window is in front he does something by himself,
    /// and then when that is.
    greets: Option<Duration>,
    greets_at: Option<Instant>,
    /// Whether the pointer was on him when it moved last, and whether a
    /// button went down on him.
    over: bool,
    pressed: bool,
    /// The one timer there may be: it draws the frame in which something
    /// begins later, the eye that shuts or the first wave. At rest there is
    /// none.
    later: Option<Task<()>>,
}

impl Play {
    fn new(id: &ElementId, scene: Scene, holds: Holds, cx: &mut Context<Self>) -> Self {
        let greeted = |cx: &App| {
            cx.try_global::<Greeted>()
                .is_some_and(|greeted| greeted.0.contains(id))
        };
        let greets = scene
            .greets(motion::last_input(cx))
            .filter(|_| !greeted(cx));
        Self {
            scene,
            holds,
            began: None,
            gaze: Gaze::resting(scene.looks()),
            peek: None,
            rests_until: None,
            greets,
            greets_at: None,
            over: false,
            pressed: false,
            later: None,
        }
    }

    /// Back to the still picture, without a way there.
    fn settle(&mut self) {
        self.began = None;
        self.gaze = Gaze::resting(self.scene.looks());
        self.peek = None;
        self.greets_at = None;
        self.later = None;
    }

    /// The picture for the frame that is drawn at `now`, and whether the
    /// next one differs.
    fn picture(
        &mut self,
        id: &ElementId,
        now: Instant,
        cx: &mut Context<Self>,
    ) -> (Vec<Part>, bool) {
        if let Some(greets_at) = self.greets_at {
            if now >= greets_at {
                self.greets_at = None;
                self.began = Some(now);
                cx.default_global::<Greeted>().0.insert(id.clone());
            } else {
                self.draw_again_in(greets_at - now, cx);
            }
        }
        let elapsed = self
            .began
            .map(|began| now.saturating_duration_since(began))
            .filter(|elapsed| *elapsed < self.scene.takes());
        if elapsed.is_none() {
            self.began = None;
        }
        let (look, turning) = self.gaze.at(now);

        let mut lid_moves = false;
        let mut peek = None;
        if let Some((began, look)) = self.peek {
            let elapsed = now.saturating_duration_since(began);
            match peeking(elapsed) {
                Some(open) => {
                    peek = Some(looks_out(look, open));
                    lid_moves = elapsed < GLANCE || elapsed >= GLANCE + PEEKS;
                    if !lid_moves {
                        self.draw_again_in(GLANCE + PEEKS - elapsed, cx);
                    }
                }
                None => {
                    self.peek = None;
                    self.rests_until = Some(now + RESTS);
                }
            }
        }

        let at = elapsed.unwrap_or_default();
        let picture = self.scene.picture(self.holds, look, peek, at);
        (picture, elapsed.is_some() || turning || lid_moves)
    }

    fn draw_again_in(&mut self, time: Duration, cx: &mut Context<Self>) {
        if self.later.is_some() {
            return;
        }
        self.later = Some(cx.spawn(async move |play, cx| {
            cx.background_executor().timer(time).await;
            let _ = play.update(cx, |play, cx| {
                play.later = None;
                cx.notify();
            });
        }));
    }

    /// Sets him off, unless he moves already.
    fn set_off(&mut self, now: Instant, cx: &mut Context<Self>) {
        let moves = self
            .began
            .is_some_and(|began| now.saturating_duration_since(began) < self.scene.takes());
        if !moves && motion::figure(self.scene.takes(), Input::Pointer, cx).is_some() {
            self.greets_at = None;
            self.later = None;
            self.began = Some(now);
            cx.notify();
        }
    }

    /// The pointer moved to `at`, or left the window.
    fn pointer_moved(&mut self, at: Option<Pointer>, may_move: bool, cx: &mut Context<Self>) {
        let over = at.is_some_and(|at| at.over);
        let was_over = std::mem::replace(&mut self.over, over);
        if !may_move {
            return;
        }
        let now = cx.background_executor().now();
        match self.scene {
            Scene::Waiting | Scene::AtHome => {
                let look = at.and_then(|at| at.watched);
                let look = look.unwrap_or(self.scene.looks());
                if self.gaze.turn_to(look, now) {
                    cx.notify();
                }
            }
            Scene::Sleeping => {
                let near = at.filter(|at| at.near).and_then(|at| at.watched);
                let rested = self.rests_until.is_none_or(|until| now >= until);
                if let (Some(look), None, true) = (near, self.peek, rested) {
                    self.peek = Some((now, look));
                    cx.notify();
                }
            }
            Scene::UpsideDown
            | Scene::MadeRoom
            | Scene::StarIsTaken
            | Scene::Welcome
            | Scene::TriesThePlug
            | Scene::PullsAtTheLid
            | Scene::LooksAtTheKey => {
                if over && !was_over {
                    self.set_off(now, cx);
                }
            }
            // Once is enough, or a click is what he waits for.
            Scene::Glad | Scene::MovedHouse | Scene::Swept => {}
        }
    }
}

/// The eye on the side he looks to.
fn looks_out(look: Look, open: f32) -> Peek {
    Peek {
        side: if look.0 < 0.0 {
            Side::Left
        } else {
            Side::Right
        },
        open,
        look,
    }
}

/// The pointer as he sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pointer {
    /// On him, with nothing in between.
    over: bool,
    /// Not further away than one and a half times his width.
    near: bool,
    /// Where his eyes go to look at it, or `None` when it is not over the
    /// sheet he is on.
    watched: Option<Look>,
}

impl Pointer {
    fn seen(at: Point<Pixels>, him: Bounds<Pixels>, sheet: Bounds<Pixels>, over: bool) -> Self {
        let width = f32::from(him.size.width);
        // His face is a third of the way down.
        let right = f32::from(at.x - him.center().x);
        let down = f32::from(at.y - him.top()) - f32::from(him.size.height) * 0.33;
        let away = right.hypot(down);
        // His eyes go as far as they can for anything beyond this.
        let far = away.max(width * 1.45);
        Self {
            over,
            near: away <= width * 1.5,
            watched: sheet.contains(&at).then_some((right / far, down / far)),
        }
    }
}

/// Whether he may move in `window` right now, on a page that nothing of the
/// app covers.
fn may_move(covered: bool, window: &mut Window, cx: &mut App) -> bool {
    !covered && motion::may_move(window, cx)
}

/// Listens to the pointer while `play` is on the screen. The listeners
/// belong to the window and to no element, so there is none for VoiceOver to
/// find.
fn listen(play: &Entity<Play>, him: gpui::Hitbox, covered: bool, window: &mut Window) {
    let sheet = window.content_mask().bounds;
    window.on_mouse_event({
        let (play, him) = (play.clone(), him.clone());
        move |event: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Capture {
                return;
            }
            let over = him.is_hovered(window);
            let pointer = Pointer::seen(event.position, him.bounds, sheet, over);
            let may_move = may_move(covered, window, cx);
            play.update(cx, |play, cx| {
                play.pointer_moved(Some(pointer), may_move, cx);
            });
        }
    });
    window.on_mouse_event({
        let play = play.clone();
        move |_: &MouseExitEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture {
                let may_move = may_move(covered, window, cx);
                play.update(cx, |play, cx| play.pointer_moved(None, may_move, cx));
            }
        }
    });
    window.on_mouse_event({
        let (play, him) = (play.clone(), him.clone());
        move |event: &MouseDownEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture {
                let on_him = event.button == MouseButton::Left && him.is_hovered(window);
                play.update(cx, |play, _| play.pressed = on_him);
            }
        }
    });
    window.on_mouse_event({
        let play = play.clone();
        move |event: &MouseUpEvent, phase, window, cx| {
            if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
                return;
            }
            let clicked = him.is_hovered(window) && may_move(covered, window, cx);
            play.update(cx, |play, cx| {
                let clicked = std::mem::take(&mut play.pressed) && clicked;
                if clicked && play.scene.wants_a_click() {
                    let now = cx.background_executor().now();
                    play.set_off(now, cx);
                }
            });
        }
    });
}

impl RenderOnce for FerrisMoment {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (id, scene, holds) = (self.id, self.scene, self.holds);
        let view = scene.view();
        if let Some((elapsed, look)) = self.frame {
            let peek = peeking(elapsed)
                .filter(|open| *open > 0.0)
                .map(|open| looks_out(look.unwrap_or(poses::PEEKS_AT), open));
            let picture = scene.picture(holds, look.unwrap_or(scene.looks()), peek, elapsed);
            return super::figure(picture, view, self.before, self.width);
        }

        let play = window.use_keyed_state(id.clone(), cx, |_, cx| Play::new(&id, scene, holds, cx));
        let may_move = may_move(self.covered, window, cx);
        let in_front = window.is_window_active();
        let now = cx.background_executor().now();
        let (picture, moves) = play.update(cx, |play, cx| {
            if play.scene != scene {
                *play = Play::new(&id, scene, holds, cx);
            }
            // A window that has just opened comes to the front a little later.
            if in_front && let Some(greets) = play.greets.take() {
                play.greets_at = Some(now + greets);
            }
            if !may_move {
                play.settle();
            }
            play.picture(&id, now, cx)
        });
        if moves {
            window.request_animation_frame();
        }
        let covered = self.covered;
        super::figure(picture, view, self.before, self.width).child(
            canvas(
                |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                move |_, him, window, _| listen(&play, him, covered, window),
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
    }
}

#[cfg(test)]
mod tests {
    use gpui::{
        AppContext as _, Modifiers, Render, TestAppContext, VisualTestContext, div, point, px,
    };
    use gpui_component::{Root, WindowExt as _};

    use super::super::drawings;
    use super::super::sprites::Sprite;
    use super::*;
    use crate::ui::ds::components::probe;

    /// A sheet at 200, 100 that is 500 wide and 400 high, with him on it.
    struct Page {
        moment: Option<fn() -> FerrisMoment>,
        covered: bool,
    }

    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let moment = self.moment.map(|moment| moment().covered(self.covered));
            div().size_full().child(
                div()
                    .absolute()
                    .left(px(200.0))
                    .top(px(100.0))
                    .w(px(500.0))
                    .h(px(400.0))
                    .overflow_hidden()
                    .child(
                        div()
                            .absolute()
                            .left(px(150.0))
                            .top(px(150.0))
                            .children(moment),
                    ),
            )
        }
    }

    struct Stage<'a> {
        page: Entity<Page>,
        cx: &'a mut VisualTestContext,
    }

    /// The page with `moment` comes up in the window in front, with the
    /// pointer far away and off the sheet.
    fn stage(cx: &mut TestAppContext, moment: fn() -> FerrisMoment) -> Stage<'_> {
        cx.update(|cx| {
            if !cx.has_global::<gpui_component::Theme>() {
                gpui_component::init(cx);
            }
            cx.set_reduce_motion(false);
        });
        let mut page = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            window.activate_window();
            let view = cx.new(|_| Page {
                moment: None,
                covered: false,
            });
            page = Some(view.clone());
            Root::new(view, window, cx)
        });
        let mut stage = Stage {
            page: page.expect("the page"),
            cx,
        };
        stage.point_away();
        stage.show(moment);
        stage
    }

    const AWAY: Point<Pixels> = Point {
        x: px(20.0),
        y: px(20.0),
    };

    impl Stage<'_> {
        fn show(&mut self, moment: fn() -> FerrisMoment) {
            let page = self.page.clone();
            page.update(self.cx, |page, cx| {
                page.moment = Some(moment);
                cx.notify();
            });
            self.cx.run_until_parked();
        }

        fn him(&mut self) -> Bounds<Pixels> {
            self.cx.debug_bounds("fp-ferris").expect("he is there")
        }

        fn point_at(&mut self, at: Point<Pixels>) {
            self.cx.simulate_mouse_move(at, None, Modifiers::default());
            self.cx.run_until_parked();
        }

        fn point_at_him(&mut self) {
            let middle = self.him().center();
            self.point_at(middle);
        }

        fn point_away(&mut self) {
            self.point_at(AWAY);
        }

        fn click_him(&mut self) {
            let middle = self.him().center();
            self.cx.simulate_click(middle, Modifiers::default());
            self.cx.run_until_parked();
        }

        /// The next frame of the display, `later`: how many asked for it.
        fn next_frame(&mut self, later: u64) -> usize {
            self.cx
                .background_executor
                .advance_clock(Duration::from_millis(later));
            self.cx.run_until_parked();
            let asked = self.cx.update(|window, cx| window.simulate_next_frame(cx));
            self.cx.run_until_parked();
            asked
        }

        /// Plays what runs to its end.
        fn settle(&mut self) {
            for _ in 0..200 {
                if self.next_frame(10) == 0 {
                    return;
                }
            }
            panic!("he never stops");
        }

        /// Drawings in the next `seconds`, on a display with 120 Hz.
        fn drawn_in(&mut self, seconds: u64) -> usize {
            drawings::take();
            for _ in 0..seconds * 125 {
                self.next_frame(8);
            }
            drawings::take()
        }

        fn cover(&mut self, covered: bool) {
            let page = self.page.clone();
            page.update(self.cx, |page, cx| {
                page.covered = covered;
                cx.notify();
            });
            self.cx.run_until_parked();
        }

        fn dialog(&mut self, open: bool) {
            self.cx.update(|window, cx| {
                if open {
                    window.open_dialog(cx, |dialog, _, _| dialog);
                } else {
                    window.close_dialog(cx);
                }
            });
            self.cx.run_until_parked();
        }
    }

    fn waiting() -> FerrisMoment {
        FerrisMoment::back_to_where_you_were("him", Holds::Plug)
    }

    fn turned_in() -> FerrisMoment {
        FerrisMoment::turned_in("him")
    }

    fn upside_down() -> FerrisMoment {
        FerrisMoment::upside_down("him")
    }

    fn made_room() -> FerrisMoment {
        FerrisMoment::made_room("him")
    }

    fn star_is_taken() -> FerrisMoment {
        FerrisMoment::star_is_taken("him")
    }

    fn welcome() -> FerrisMoment {
        FerrisMoment::welcome("him")
    }

    fn glad() -> FerrisMoment {
        FerrisMoment::glad("him")
    }

    fn moved_house() -> FerrisMoment {
        FerrisMoment::moved_house("him")
    }

    fn swept() -> FerrisMoment {
        FerrisMoment::swept("him")
    }

    fn at_home() -> FerrisMoment {
        FerrisMoment::at_home("him")
    }

    fn no_connection() -> FerrisMoment {
        FerrisMoment::beside("him", Snag::NoConnection)
    }

    fn shut() -> FerrisMoment {
        FerrisMoment::beside("him", Snag::Shut)
    }

    fn no_access() -> FerrisMoment {
        FerrisMoment::beside("him", Snag::NoAccess)
    }

    /// Every moment with a motion, how it is set off, and its still picture.
    type SetOff = (fn() -> FerrisMoment, fn(&mut Stage), Scene);
    const SET_OFF: [SetOff; 11] = [
        (waiting, |stage| stage.click_him(), Scene::Waiting),
        (moved_house, |stage| stage.click_him(), Scene::MovedHouse),
        (swept, |stage| stage.click_him(), Scene::Swept),
        (at_home, |stage| stage.click_him(), Scene::AtHome),
        (upside_down, |stage| stage.point_at_him(), Scene::UpsideDown),
        (made_room, |stage| stage.point_at_him(), Scene::MadeRoom),
        (
            star_is_taken,
            |stage| stage.point_at_him(),
            Scene::StarIsTaken,
        ),
        (welcome, |stage| stage.point_at_him(), Scene::Welcome),
        (
            no_connection,
            |stage| stage.point_at_him(),
            Scene::TriesThePlug,
        ),
        (shut, |stage| stage.point_at_him(), Scene::PullsAtTheLid),
        (
            no_access,
            |stage| stage.point_at_him(),
            Scene::LooksAtTheKey,
        ),
    ];

    fn still(scene: Scene) -> Vec<Part> {
        scene.picture(Holds::Plug, scene.looks(), None, Duration::ZERO)
    }

    fn at(scene: Scene, look: Look, ms: u64) -> Vec<Part> {
        scene.picture(Holds::Plug, look, None, Duration::from_millis(ms))
    }

    /// Each snag has a picture of its own, and none is one that means that all
    /// is well.
    #[test]
    fn a_snag_is_told_from_the_others_and_from_a_good_day() {
        let good = [Scene::Waiting, Scene::Welcome, Scene::Glad].map(still);
        for (at, snag) in Snag::ALL.into_iter().enumerate() {
            let picture = still(snag.scene());
            assert!(!good.contains(&picture), "{snag:?}");
            for other in &Snag::ALL[at + 1..] {
                assert_ne!(picture, still(other.scene()), "{snag:?}, {other:?}");
            }
        }
    }

    /// "About FerrisPass" has the Ferris of the first start.
    #[test]
    fn at_home_he_looks_as_he_did_at_first() {
        assert_eq!(still(Scene::AtHome), still(Scene::Welcome));
    }

    /// Where his eyes are in the picture drawn last, to the right.
    fn looks_right() -> f32 {
        let picture = drawings::last();
        let eye = picture
            .iter()
            .find(|(sprite, _)| *sprite == Sprite::EyeOpenLeft)
            .expect("an open eye");
        eye.1.x
    }

    fn one_eye_is_open() -> bool {
        let picture = drawings::last();
        let open = |sprite| picture.iter().any(|(own, _)| *own == sprite);
        open(Sprite::EyeOpenLeft) != open(Sprite::EyeOpenRight)
    }

    /// The eyes follow the pointer over the sheet, and nothing is drawn
    /// while it rests: no frame is asked for and no timer runs.
    #[gpui::test]
    fn his_eyes_follow_the_pointer_and_rest_with_it(cx: &mut TestAppContext) {
        let mut stage = stage(cx, waiting);
        assert_eq!(drawings::last(), still(Scene::Waiting));
        assert_eq!(stage.drawn_in(5), 0, "nothing moves by itself");

        stage.point_at(point(px(210.0), px(300.0)));
        assert!(stage.next_frame(60) > 0, "his eyes are on their way");
        let halfway = looks_right();
        stage.settle();
        let left = looks_right();
        assert!(left < halfway && left < -20.0, "{left} after {halfway}");
        assert_eq!(stage.drawn_in(5), 0, "the pointer rests on the left");

        stage.point_at(point(px(690.0), px(300.0)));
        stage.settle();
        assert!(looks_right() > 20.0);
        assert_eq!(stage.drawn_in(5), 0, "the pointer rests on the right");

        // A twitch of the pointer is no reason to look.
        drawings::take();
        stage.point_at(point(px(689.0), px(302.0)));
        assert_eq!(drawings::take(), 0);

        // Outside the sheet he looks ahead again.
        stage.point_away();
        stage.settle();
        assert_eq!(drawings::last(), still(Scene::Waiting));
        assert_eq!(stage.drawn_in(5), 0);
    }

    /// What sets him off begins one motion. The same again while it runs
    /// does not begin a second, and it ends when the first one would have.
    #[gpui::test]
    fn one_motion_at_a_time(cx: &mut TestAppContext) {
        for (moment, set_off, scene) in SET_OFF {
            let mut stage = stage(cx, moment);
            assert_eq!(drawings::last(), still(scene), "{scene:?}");
            set_off(&mut stage);
            let whole = scene.takes().as_millis() as u64;
            assert!(stage.next_frame(300) > 0, "{scene:?} moves");
            let moving = drawings::last();
            assert_ne!(moving, still(scene), "{scene:?} moves");
            // Away and back again, and set off once more.
            stage.point_away();
            set_off(&mut stage);
            stage.next_frame(100);
            if !scene.watches() {
                let now = drawings::last();
                assert_eq!(now, at(scene, AHEAD, 400), "{scene:?} began again");
            }
            stage.next_frame(whole - 400);
            stage.point_away();
            stage.settle();
            assert_eq!(drawings::last(), still(scene), "{scene:?} is over");
            assert_eq!(stage.drawn_in(3), 0, "{scene:?} is still");

            // Another time it moves again.
            set_off(&mut stage);
            stage.next_frame(300);
            assert_ne!(drawings::last(), still(scene), "{scene:?} once more");
            stage.cx.deactivate_window();
        }
    }

    /// While the pointer stays on him he does it once.
    #[gpui::test]
    fn he_does_not_go_on_while_the_pointer_stays(cx: &mut TestAppContext) {
        let mut stage = stage(cx, star_is_taken);
        stage.point_at_him();
        stage.settle();
        let on_him = stage.him().center() + point(px(3.0), px(2.0));
        stage.point_at(on_him);
        assert_eq!(stage.drawn_in(5), 0);
        assert_eq!(drawings::last(), still(Scene::StarIsTaken));
    }

    /// A key, another window in front, a dialog of the Kit, something of the
    /// app over the page and Reduce Motion: each one ends every motion with
    /// the still picture at once, and nothing goes on once it is gone.
    #[gpui::test]
    fn everything_else_ends_a_motion_with_the_still_picture(cx: &mut TestAppContext) {
        const REASONS: [&str; 5] = [
            "a key",
            "another window",
            "a dialog",
            "something over the page",
            "Reduce Motion",
        ];
        for (moment, set_off, scene) in SET_OFF {
            for reason in REASONS {
                let mut stage = stage(cx, moment);
                set_off(&mut stage);
                stage.next_frame(200);
                assert_ne!(drawings::last(), still(scene), "{scene:?}, {reason}");
                match reason {
                    "a key" => stage.cx.simulate_keystrokes("a"),
                    "another window" => stage.cx.deactivate_window(),
                    "a dialog" => stage.dialog(true),
                    "something over the page" => stage.cover(true),
                    _ => stage.cx.update(|_, cx| cx.set_reduce_motion(true)),
                }
                stage.next_frame(1);
                let shows = drawings::last();
                assert_eq!(shows, still(scene), "{scene:?} moves on, {reason}");
                stage.next_frame(1);
                let drawn = stage.drawn_in(2);
                assert_eq!(drawings::last(), still(scene), "{scene:?}, {reason}");
                // The dialog of the Kit fades in by the clock on the wall,
                // which does not go on in a test, and draws the window.
                if reason != "a dialog" {
                    assert_eq!(drawn, 0, "{scene:?}: {reason}");
                }

                // Neither pointer nor click begins anything meanwhile. After
                // a key the pointer is what ends it.
                if reason != "a key" {
                    stage.point_away();
                    set_off(&mut stage);
                    stage.next_frame(100);
                    assert_eq!(drawings::last(), still(scene), "{scene:?}, {reason}");
                }
                stage.point_away();
                match reason {
                    "a key" => {}
                    "another window" => stage.cx.update(|window, _| window.activate_window()),
                    "a dialog" => stage.dialog(false),
                    "something over the page" => stage.cover(false),
                    _ => stage.cx.update(|_, cx| cx.set_reduce_motion(false)),
                }
                stage.next_frame(100);
                stage.settle();
                assert_eq!(drawings::last(), still(scene), "{scene:?} after {reason}");
                stage.cx.deactivate_window();
            }
        }
    }

    /// The same for his eyes: they look ahead when nobody points any more.
    #[gpui::test]
    fn with_a_key_he_looks_ahead(cx: &mut TestAppContext) {
        let mut stage = stage(cx, waiting);
        stage.point_at(point(px(210.0), px(300.0)));
        stage.settle();
        assert_ne!(drawings::last(), still(Scene::Waiting));
        stage.cx.simulate_keystrokes("down");
        assert_eq!(drawings::last(), still(Scene::Waiting));
        assert_eq!(stage.drawn_in(2), 0);
    }

    /// Only a click on him counts, one that began and ended there.
    #[gpui::test]
    fn he_waves_after_a_click_on_him(cx: &mut TestAppContext) {
        let mut stage = stage(cx, waiting);
        let him = stage.him().center();
        let beside = point(px(230.0), px(480.0));
        let none = Modifiers::default();
        let waves = |stage: &mut Stage| {
            stage.next_frame(130);
            let look = AHEAD;
            let picture = drawings::last();
            let claw = |picture: &[Part]| {
                let found = picture.iter().find(|(own, _)| *own == Sprite::ArmLeft);
                found.expect("his arm").1.turn
            };
            (claw(&picture) - claw(&at(Scene::Waiting, look, 0))).abs() > 1.0
        };
        stage
            .cx
            .simulate_mouse_down(beside, MouseButton::Left, none);
        stage.cx.simulate_mouse_up(him, MouseButton::Left, none);
        assert!(!waves(&mut stage), "pressed beside him");
        stage.cx.simulate_mouse_down(him, MouseButton::Left, none);
        stage.cx.simulate_mouse_up(beside, MouseButton::Left, none);
        assert!(!waves(&mut stage), "let go beside him");
        stage.cx.simulate_mouse_down(him, MouseButton::Right, none);
        stage.cx.simulate_mouse_up(him, MouseButton::Right, none);
        assert!(!waves(&mut stage), "the other button");
        stage.click_him();
        assert!(waves(&mut stage));
    }

    /// In the evening one eye opens when the pointer comes near, shuts by
    /// itself, and he wants to be left alone for five seconds. While the eye
    /// is open nothing is drawn.
    #[gpui::test]
    fn late_in_the_evening_one_eye_has_a_look(cx: &mut TestAppContext) {
        let mut stage = stage(cx, turned_in);
        assert_eq!(stage.drawn_in(5), 0, "asleep he needs nothing");
        assert_eq!(drawings::last(), still(Scene::Sleeping));

        let him = stage.him();
        let near = him.center() - point(him.size.width, px(0.0));
        stage.point_at(near);
        stage.next_frame(130);
        assert!(one_eye_is_open());
        stage.next_frame(1);
        drawings::take();
        for _ in 0..130 {
            assert_eq!(stage.next_frame(10), 0, "a timer, and no frames");
        }
        assert_eq!(drawings::take(), 0, "the eye rests");
        stage.next_frame(200);
        stage.settle();
        assert_eq!(drawings::last(), still(Scene::Sleeping), "and shuts");
        assert_eq!(stage.drawn_in(3), 0);

        // Three seconds later he is not in the mood yet.
        stage.point_away();
        stage.point_at(near);
        stage.next_frame(130);
        assert_eq!(drawings::last(), still(Scene::Sleeping));
        assert_eq!(stage.drawn_in(3), 0);
        stage.point_away();
        stage.point_at(near);
        stage.next_frame(130);
        assert!(one_eye_is_open(), "after five seconds he looks again");

        // What ends a motion shuts the eye.
        stage.cx.simulate_keystrokes("a");
        stage.next_frame(1);
        assert_eq!(drawings::last(), still(Scene::Sleeping));
        assert_eq!(stage.drawn_in(3), 0, "no timer is left");
    }

    #[gpui::test]
    fn he_sleeps_on_while_the_pointer_is_far(cx: &mut TestAppContext) {
        let mut stage = stage(cx, turned_in);
        let him = stage.him();
        let far = him.center() + point(him.size.width * 2.0, px(0.0));
        stage.point_at(far);
        stage.next_frame(130);
        assert_eq!(drawings::last(), still(Scene::Sleeping));
    }

    /// He waves at a new vault by himself, once: half a second after a click
    /// led there, and never after a key.
    #[gpui::test]
    fn he_greets_a_new_vault_once(cx: &mut TestAppContext) {
        cx.update(|cx| motion::note_input(Input::Keyboard, cx));
        let mut by_key = stage(cx, made_room);
        assert_eq!(by_key.drawn_in(2), 0, "after a key he stands still");
        by_key.cx.deactivate_window();

        cx.update(|cx| motion::note_input(Input::Pointer, cx));
        let mut by_click = stage(cx, made_room);
        by_click.next_frame(480);
        assert_eq!(drawings::last(), still(Scene::MadeRoom), "not at once");
        by_click.next_frame(40);
        by_click.next_frame(200);
        assert_ne!(drawings::last(), still(Scene::MadeRoom), "he waves");
        by_click.settle();
        assert_eq!(drawings::last(), still(Scene::MadeRoom));
        assert_eq!(by_click.drawn_in(3), 0);
        by_click.cx.deactivate_window();

        let mut again = stage(cx, made_room);
        assert_eq!(again.drawn_in(2), 0, "the page comes up again");
        // The next vault is another one.
        let mut next = stage(cx, || FerrisMoment::made_room("another"));
        next.next_frame(510);
        next.next_frame(200);
        assert_ne!(drawings::last(), still(Scene::MadeRoom));
    }

    /// The app has just started, and nobody has pressed anything. He waves
    /// once the window is in front, and again under the pointer.
    #[gpui::test]
    fn he_waves_at_the_welcome(cx: &mut TestAppContext) {
        let mut first = stage(cx, welcome);
        first.next_frame(510);
        first.next_frame(200);
        assert_ne!(drawings::last(), still(Scene::Welcome), "he waves");
        first.settle();
        assert_eq!(drawings::last(), still(Scene::Welcome));
        assert_eq!(first.drawn_in(3), 0, "once");
        first.point_at_him();
        first.next_frame(200);
        assert_ne!(drawings::last(), still(Scene::Welcome));
        first.cx.deactivate_window();

        cx.update(|cx| motion::note_input(Input::Keyboard, cx));
        let mut by_key = stage(cx, || FerrisMoment::welcome("another"));
        assert_eq!(by_key.drawn_in(2), 0, "after a key he sits still");
    }

    #[gpui::test]
    fn he_hops_once_after_a_click(cx: &mut TestAppContext) {
        cx.update(|cx| motion::note_input(Input::Keyboard, cx));
        let mut by_key = stage(cx, glad);
        assert_eq!(by_key.drawn_in(2), 0);
        by_key.cx.deactivate_window();

        cx.update(|cx| motion::note_input(Input::Pointer, cx));
        let mut by_click = stage(cx, glad);
        by_click.next_frame(200);
        assert_ne!(drawings::last(), still(Scene::Glad));
        by_click.settle();
        assert_eq!(drawings::last(), still(Scene::Glad));
        by_click.point_at_him();
        assert_eq!(by_click.drawn_in(3), 0, "he is glad already");
    }

    /// What he holds does not change under the eyes of the person.
    #[gpui::test]
    fn what_he_holds_stays_while_the_page_stands(cx: &mut TestAppContext) {
        let mut stage = stage(cx, waiting);
        stage.show(|| FerrisMoment::back_to_where_you_were("him", Holds::Globe));
        assert_eq!(drawings::last(), still(Scene::Waiting), "still the plug");
    }

    /// `frame` and `looking` are for a gallery: no timer and no listener.
    #[gpui::test]
    fn a_frame_stays_as_it_is(cx: &mut TestAppContext) {
        fn halfway() -> FerrisMoment {
            star_is_taken().frame(Duration::from_millis(80))
        }
        let mut stage = stage(cx, halfway);
        assert_eq!(drawings::last(), at(Scene::StarIsTaken, AHEAD, 80));
        stage.point_at_him();
        assert_eq!(stage.drawn_in(2), 0);
    }

    /// He is decoration: no element of his has an id or a role, and the
    /// window has no node for him, whatever he does.
    #[gpui::test]
    fn no_moment_has_a_node(cx: &mut TestAppContext) {
        let window = [waiting, turned_in, upside_down, made_room, star_is_taken];
        let others = [welcome, glad, moved_house, swept, at_home];
        let snags = [no_connection, shut, no_access];
        for moment in window.into_iter().chain(others).chain(snags) {
            let (id, role) = probe::in_frame(cx, move |window, cx| {
                let figure = RenderOnce::render(moment(), window, cx).into_element();
                (gpui::Element::id(&figure), probe::node_of(&figure).0)
            });
            assert_eq!((id, role), (None, None));
            let mut stage = stage(cx, moment);
            stage.point_at_him();
            stage.next_frame(100);
            let nodes = stage
                .cx
                .update(|window, _| gpui_base::test_support::snapshots(window));
            assert!(nodes.is_empty(), "{nodes:?}");
            stage.cx.deactivate_window();
        }
    }
}
