//! What Ferris does on a page, and how he falls asleep on the lock screen and
//! says no there: every picture is a function of the time since it began.
//!
//! The numbers are those the scenes were drawn with. Lengths are units of
//! the canvas, angles are degrees, clockwise, and times are milliseconds. A
//! motion begins and ends with the same picture, the still one, except for
//! the ride on the lid, which ends asleep, and his "no", which begins asleep
//! and ends with one eye open.

use std::f32::consts::{PI, TAU};
use std::time::Duration;

use super::sprites::{Part, Place, Sprite, View};
use crate::ui::ds::motion::{self, between, ease_in, ease_in_out, ease_out};

/// Two waves with the claw.
pub(super) const WAVE: Duration = motion::figure_time(640);
/// The chest is shaken and the moth flies its loop.
pub(super) const SHAKE_OUT: Duration = motion::figure_time(1200);
/// The starfish wobbles.
pub(super) const WOBBLE: Duration = motion::figure_time(640);
/// Two small hops, because it is done.
pub(super) const HOPS: Duration = motion::figure_time(900);
/// He lifts the chest over his head once.
pub(super) const LIFT: Duration = motion::figure_time(640);
/// Two strokes with the broom.
pub(super) const SWEEP: Duration = motion::figure_time(640);
/// The key goes round in his claw.
pub(super) const TURN: Duration = motion::figure_time(720);
/// He tries the plug twice.
pub(super) const TRY: Duration = motion::figure_time(640);
/// He turns the key over and back.
pub(super) const TURN_OVER: Duration = motion::figure_time(720);
/// He pulls at the lid twice.
pub(super) const HEAVE: Duration = motion::figure_time(820);
/// He opens one eye and shakes his head. The field below him shakes as long.
pub(super) const NO: Duration = motion::figure_time(320);
/// He rides the lid down, sits and falls asleep.
pub(super) const RIDE: Duration = motion::figure_time(640);

/// The lowest edge of the chest and of his feet. A figure in the main window
/// ends here, so that it stands on the line its picture ends at.
const GROUND: f32 = 778.0;

/// How much of the canvas he and his chest take up.
pub(super) const ALONE: View = View {
    left: 0.0,
    width: 1000.0,
    height: GROUND,
};
/// The same with his things on the left and the open chest on the right.
pub(super) const WITH_HIS_THINGS: View = View {
    left: -680.0,
    width: 2600.0,
    height: GROUND,
};

/// The same with the broom, which he holds out to the right.
pub(super) const WITH_THE_BROOM: View = View {
    left: 52.0,
    width: 980.0,
    height: GROUND,
};

/// To and fro `times` times in `whole`, dying down, from -1 to 1.
fn swing(at: f32, times: f32, whole: f32) -> f32 {
    if at <= 0.0 || at >= whole {
        return 0.0;
    }
    (TAU * times * at / whole).sin() * (1.0 - at / whole)
}

fn turned(x: f32, y: f32, degrees: f32) -> (f32, f32) {
    let (sin, cos) = degrees.to_radians().sin_cos();
    (x * cos - y * sin, x * sin + y * cos)
}

/// How several sprites move as one: scaled and turned around `around`, then
/// moved.
#[derive(Clone, Copy)]
struct Together {
    x: f32,
    y: f32,
    turn: f32,
    scale: f32,
    around: (f32, f32),
}

impl Together {
    const REST: Self = Self {
        x: 0.0,
        y: 0.0,
        turn: 0.0,
        scale: 1.0,
        around: (500.0, 400.0),
    };

    /// GPUI turns a sprite around its own middle, so each one is moved as
    /// well, along the circle its middle is on.
    fn moves(self, picture: Vec<Part>) -> impl Iterator<Item = Part> {
        picture.into_iter().map(move |(sprite, place)| {
            let (middle_x, middle_y) = sprite.middle();
            let (x, y) = turned(
                (middle_x + place.x - self.around.0) * self.scale,
                (middle_y + place.y - self.around.1) * self.scale,
                self.turn,
            );
            let place = Place {
                x: self.around.0 + x + self.x - middle_x,
                y: self.around.1 + y + self.y - middle_y,
                turn: place.turn + self.turn,
                scale: (place.scale.0 * self.scale, place.scale.1 * self.scale),
                ..place
            };
            (sprite, place)
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Side {
    Left,
    Right,
}

/// Where the arms begin, with the body where it rests on the chest.
const SHOULDER_LEFT: (f32, f32) = (250.3, 301.1);
const SHOULDER_RIGHT: (f32, f32) = (749.7, 301.1);

/// An arm whose shoulder is at `x` and `y`, turned from hanging down.
fn arm(side: Side, x: f32, y: f32, turn: f32) -> Part {
    let (sprite, shoulder) = match side {
        Side::Left => (Sprite::ArmLeft, (174.6, -13.5)),
        Side::Right => (Sprite::ArmRight, (-174.6, -13.5)),
    };
    let (middle_x, middle_y) = sprite.middle();
    let (dx, dy) = turned(shoulder.0, shoulder.1, turn);
    let place = Place::at(x - dx - middle_x, y - dy - middle_y).turned(turn);
    (sprite, place)
}

/// What he has in his claw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holds {
    /// The plug of a cable, for a VPN and any other remote access.
    Plug,
    /// The globe, for a website.
    Globe,
    /// The key, for everything else.
    Key,
}

impl Holds {
    /// The sprite, and how far its middle is from the middle of the claw,
    /// the way the claw opens.
    fn grip(self) -> (Sprite, f32) {
        match self {
            Self::Key => (Sprite::Key, 45.0),
            Self::Plug => (Sprite::Plug, 10.0),
            Self::Globe => (Sprite::Globe, -20.0),
        }
    }
}

/// A thing in the claw of the right arm, which is where [`arm`] puts it with
/// the same numbers. The arm is drawn over it.
fn held(thing: Holds, x: f32, y: f32, turn: f32) -> Part {
    let (sprite, reach) = thing.grip();
    let (claw_x, claw_y) = turned(75.7, 162.0, turn);
    let opens = 42.0 + turn;
    let (dx, dy) = turned(reach, 0.0, opens);
    let (middle_x, middle_y) = sprite.middle();
    let place = Place::at(x + claw_x + dx - middle_x, y + claw_y + dy - middle_y);
    (sprite, place.turned(opens + 90.0))
}

/// Where he looks, from -1 to 1 each way, as far as his eyes go.
pub(super) type Look = (f32, f32);

/// The face, `open` for how far the eyes are, or `None` for closed ones.
fn face(look: Look, open: Option<f32>) -> [Option<Part>; 6] {
    let (x, y) = (look.0 * 26.0, look.1 * 15.0);
    let glint = Place::at(x + look.0 * 15.0, y + look.1 * 13.0);
    let eyes = Place::at(x, y);
    let cheeks = (Sprite::Cheeks, Place::at(x * 0.9, y * 0.9));
    let mouth = (Sprite::Mouth, eyes);
    match open {
        Some(open) => [
            Some(cheeks),
            Some(mouth),
            Some((Sprite::EyeOpenLeft, eyes.scaled(1.0, open))),
            Some((Sprite::GlintLeft, glint.scaled(1.0, open))),
            Some((Sprite::EyeOpenRight, eyes.scaled(1.0, open))),
            Some((Sprite::GlintRight, glint.scaled(1.0, open))),
        ],
        None => [
            Some(cheeks),
            Some(mouth),
            Some((Sprite::EyeClosedLeft, eyes)),
            Some((Sprite::EyeClosedRight, eyes)),
            None,
            None,
        ],
    }
}

/// The shell and the face, moved as one.
fn head(x: f32, y: f32, look: Look) -> impl Iterator<Item = Part> {
    let face = face(look, Some(1.0)).into_iter().flatten();
    std::iter::once((Sprite::Shell, Place::REST))
        .chain(face)
        .map(move |(sprite, place)| {
            let place = Place {
                x: place.x + x,
                y: place.y + y,
                ..place
            };
            (sprite, place)
        })
}

/// The middle of his mouth. Its sprite is as large as the canvas.
const MOUTH: (f32, f32) = (500.0, 352.0);

/// Gives the face in `picture` another mouth than the smile: scaled and turned
/// around its own middle.
fn mouth(mut picture: Vec<Part>, scale: (f32, f32), turn: f32) -> Vec<Part> {
    for (sprite, place) in &mut picture {
        if *sprite != Sprite::Mouth {
            continue;
        }
        let (x, y) = sprite.middle();
        let away = (MOUTH.0 - x, MOUTH.1 - y);
        let (dx, dy) = turned(away.0 * scale.0, away.1 * scale.1, turn);
        *place = Place {
            x: place.x + away.0 - dx,
            y: place.y + away.1 - dy,
            turn,
            scale,
            ..*place
        };
    }
    picture
}

/// He does not get on and wonders why.
fn puzzled(picture: Vec<Part>) -> Vec<Part> {
    mouth(picture, (0.9, -0.6), -14.0)
}

/// How far down he stands when there is no chest under him.
const FLOOR: f32 = 270.0;
/// How far up his body is on the chest, with his eyes open.
const UPRIGHT: f32 = -24.0;
/// How far his inner legs turn out as he stands up.
const LEGS_OUT: f32 = 8.11;

fn standing() -> [Part; 3] {
    [
        (Sprite::Legs, Place::lifted(FLOOR)),
        (Sprite::LegLeft, Place::lifted(FLOOR).turned(-LEGS_OUT)),
        (Sprite::LegRight, Place::lifted(FLOOR).turned(LEGS_OUT)),
    ]
}

const CHEST: [Part; 4] = [
    (Sprite::ChestBase, Place::REST),
    (Sprite::MetalBase, Place::REST),
    (Sprite::ChestLid, Place::REST),
    (Sprite::MetalLid, Place::REST),
];

/// The lid from inside, standing `open` times as high as it lies.
fn lid_up(open: f32) -> [Part; 3] {
    let place = Place::lifted(606.0 - (400.0 + 193.7 * open)).scaled(0.955, open);
    [
        (Sprite::ChestLid, place),
        (Sprite::BandsLid, place),
        (Sprite::LidHollow, place),
    ]
}

fn wave(at: f32) -> f32 {
    let whole = WAVE.as_millis() as f32;
    if at <= 0.0 || at >= whole {
        return 0.0;
    }
    32.0 * (TAU * at / whole).sin().powi(2)
}

/// Where he looks while nobody points anywhere: to the right, at the list
/// beside him.
pub(super) const AHEAD: Look = (0.45, 0.35);

/// Where the one eye looks in a picture that nobody points at.
pub(super) const PEEKS_AT: Look = (-0.7, 0.4);

/// The chest, and his legs as he sits on it with his eyes open.
fn on_the_chest() -> Vec<Part> {
    let mut picture = CHEST.to_vec();
    picture.extend([
        (Sprite::Legs, Place::REST),
        (Sprite::LegLeft, Place::lifted(UPRIGHT).turned(-LEGS_OUT)),
        (Sprite::LegRight, Place::lifted(UPRIGHT).turned(LEGS_OUT)),
    ]);
    picture
}

/// He sits on his chest and holds what was used last.
pub(super) fn waiting(holds: Holds, look: Look, at: f32) -> Vec<Part> {
    let (left, right) = (SHOULDER_LEFT, SHOULDER_RIGHT);
    let mut picture = on_the_chest();
    picture.extend([
        arm(Side::Left, left.0, left.1 + UPRIGHT, 102.0 + wave(at)),
        held(holds, right.0, right.1 + UPRIGHT, -102.0),
        arm(Side::Right, right.0, right.1 + UPRIGHT, -102.0),
    ]);
    picture.extend(head(0.0, UPRIGHT, look));
    picture
}

/// Where he looks at the welcome: ahead, and a little down at the page.
pub(super) const AT_THE_PAGE: Look = (0.1, 0.25);

/// He sits on his chest and turns the key around his claw once.
pub(super) fn turns_the_key(look: Look, at: f32) -> Vec<Part> {
    let whole = TURN.as_millis() as f32;
    let round = if at < whole {
        360.0 * ease_in_out(between(at, 0.0, whole))
    } else {
        0.0
    };
    let (claw_x, claw_y) = turned(75.7, 162.0, -102.0);
    let turning = Together {
        turn: round,
        around: (
            SHOULDER_RIGHT.0 + claw_x,
            SHOULDER_RIGHT.1 + UPRIGHT + claw_y,
        ),
        ..Together::REST
    };
    let mut picture = waiting(Holds::Key, look, 0.0);
    if round > 0.0
        && let Some(key) = picture
            .iter_mut()
            .find(|(sprite, _)| *sprite == Sprite::Key)
    {
        *key = turning.moves(vec![*key]).next().unwrap_or(*key);
    }
    picture
}

/// He has moved house and carries his chest over his head, the right way up.
pub(super) fn moved_house(at: f32) -> Vec<Part> {
    // He stretches, and the chest goes up a little more than he does.
    let up = hop(at, 0.0, 440.0);
    let settles = swing(at - 440.0, 1.0, LIFT.as_millis() as f32 - 440.0);
    let body = -30.0 * up;
    let small = Together {
        y: -372.0 - 52.0 * up,
        scale: 0.74,
        around: (500.0, 600.0),
        ..Together::REST
    };
    let steady = Together {
        turn: 2.5 * settles,
        around: (500.0, 330.0),
        ..Together::REST
    };
    let mut picture = vec![
        (Sprite::Legs, Place::lifted(FLOOR + body * 0.5)),
        (
            Sprite::LegLeft,
            Place::lifted(FLOOR + body * 0.5).turned(-LEGS_OUT),
        ),
        (
            Sprite::LegRight,
            Place::lifted(FLOOR + body * 0.5).turned(LEGS_OUT),
        ),
    ];
    picture.extend(steady.moves(small.moves(CHEST.to_vec()).collect()));
    picture.extend([
        arm(Side::Left, 256.0, 520.0 + body, 130.0 + 7.0 * up),
        arm(Side::Right, 744.0, 520.0 + body, -130.0 - 7.0 * up),
    ]);
    picture.extend(head(0.0, FLOOR + body, AHEAD));
    picture
}

/// How far the broom leans to him.
const LEANS: f32 = -13.0;

/// The size of the broom beside him.
const BROOM: f32 = 0.88;
/// Where its bristles end on the left and on the right.
const BRISTLES: [(f32, f32); 2] = [(303.0, 741.0), (485.0, 782.0)];

/// He has swept, and looks at where.
pub(super) fn sweeps(at: f32) -> Vec<Part> {
    let stroke = 9.0 * swing(at, 2.0, SWEEP.as_millis() as f32);
    let (x, y, turn) = (SHOULDER_RIGHT.0, 560.0, -96.0 + stroke);
    let (claw_x, claw_y) = turned(75.7, 162.0, turn);
    let (claw_x, claw_y) = (x + claw_x, y + claw_y);
    let (middle_x, middle_y) = Sprite::BroomStick.middle();
    // The stick slides through his claw, so that the bristles stay on the
    // floor however far it leans.
    let leans = LEANS + 1.6 * stroke;
    let reaches = BRISTLES
        .map(|(x, y)| turned((x - middle_x) * BROOM, (y - middle_y) * BROOM, leans).1)
        .into_iter()
        .fold(f32::MIN, f32::max);
    let (sin, cos) = leans.to_radians().sin_cos();
    let slides = (GROUND - claw_y - reaches) / cos;
    let broom = Place::at(
        claw_x - slides * sin - middle_x,
        claw_y + slides * cos - middle_y,
    )
    .turned(leans)
    .scaled(BROOM, BROOM);
    let mut picture = standing().to_vec();
    picture.extend([
        arm(Side::Left, SHOULDER_LEFT.0, 571.0, 112.0),
        (Sprite::BroomStick, broom),
        (Sprite::BroomHead, broom),
        (Sprite::BroomBand, broom),
        arm(Side::Right, x, y, turn),
    ]);
    picture.extend(head(0.0, FLOOR, (0.75, 0.5)));
    picture
}

/// How far up he is `at` milliseconds into a hop that lasts from `begins` to
/// `ends`, from 0 to 1.
fn hop(at: f32, begins: f32, ends: f32) -> f32 {
    (PI * between(at, begins, ends)).sin().max(0.0)
}

/// He is glad: both claws up with the key in one, and eyes that laugh. He
/// hops twice on his chest, the second time less high.
pub(super) fn glad(at: f32) -> Vec<Part> {
    let whole = HOPS.as_millis() as f32;
    let up = 70.0 * hop(at, 60.0, 340.0) + 34.0 * hop(at, 380.0, 620.0);
    let y = UPRIGHT - up;
    let waves = 9.0 * swing(at, whole / 300.0, whole);
    let (left, right) = (SHOULDER_LEFT, SHOULDER_RIGHT);
    let mut picture = CHEST.to_vec();
    picture.extend([
        (Sprite::Legs, Place::lifted(-up * 0.5)),
        (Sprite::LegLeft, Place::lifted(y).turned(-LEGS_OUT)),
        (Sprite::LegRight, Place::lifted(y).turned(LEGS_OUT)),
        arm(Side::Left, left.0, left.1 + y, 128.0 + waves),
        held(Holds::Key, right.0, right.1 + y, -118.0 + waves),
        arm(Side::Right, right.0, right.1 + y, -118.0 + waves),
        (Sprite::Shell, Place::lifted(y)),
        (Sprite::Cheeks, Place::lifted(y)),
        (Sprite::Mouth, Place::lifted(y)),
        // The sleeping eyes the other way up.
        (
            Sprite::EyeClosedLeft,
            Place::lifted(y - 6.0).scaled(1.0, -1.0),
        ),
        (
            Sprite::EyeClosedRight,
            Place::lifted(y - 6.0).scaled(1.0, -1.0),
        ),
    ]);
    picture
}

/// One eye of the sleeping Ferris that has a look: which, how far it is
/// open, and where it looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Peek {
    pub(super) side: Side,
    pub(super) open: f32,
    pub(super) look: Look,
}

/// Late in the evening he sleeps, and at most one eye is open.
pub(super) fn sleeping(peek: Option<Peek>) -> Vec<Part> {
    let mut picture = CHEST.to_vec();
    picture.extend(
        [
            Sprite::Legs,
            Sprite::LegLeft,
            Sprite::LegRight,
            Sprite::ArmLeft,
            Sprite::ArmRight,
            Sprite::Shell,
            Sprite::Cheeks,
            Sprite::Mouth,
        ]
        .map(|sprite| (sprite, Place::REST)),
    );
    for (side, closed, open, glint) in [
        (
            Side::Left,
            Sprite::EyeClosedLeft,
            Sprite::EyeOpenLeft,
            Sprite::GlintLeft,
        ),
        (
            Side::Right,
            Sprite::EyeClosedRight,
            Sprite::EyeOpenRight,
            Sprite::GlintRight,
        ),
    ] {
        match peek.filter(|peek| peek.side == side && peek.open > 0.0) {
            Some(peek) => {
                let lid = 0.1 + 0.9 * ease_out(peek.open);
                let looks = Place::at(peek.look.0 * 24.0, peek.look.1 * 20.0);
                picture.push((open, Place::REST.scaled(1.0, lid)));
                picture.push((glint, looks.scaled(1.0, lid)));
            }
            None => picture.push((closed, Place::REST)),
        }
    }
    picture.extend(
        [Sprite::FirstZ, Sprite::SecondZ, Sprite::ThirdZ].map(|sprite| (sprite, Place::REST)),
    );
    picture
}

/// He holds the empty chest upside down over his head, and a moth is all
/// that comes out.
pub(super) fn upside_down(at: f32) -> Vec<Part> {
    let whole = SHAKE_OUT.as_millis() as f32;
    let at = if at < whole { at } else { 0.0 };
    let shake = 7.0 * swing(at, 3.0, 480.0);
    let over = |parts: Vec<Part>| {
        let overturned = Together {
            y: -290.0,
            turn: 180.0,
            scale: 0.84,
            around: (500.0, 600.0),
            ..Together::REST
        };
        let shaken = Together {
            turn: shake,
            around: (500.0, 300.0),
            ..Together::REST
        };
        shaken.moves(overturned.moves(parts).collect())
    };

    let flies = at > 120.0;
    let loop_at = TAU * ease_in_out(between(at, 120.0, whole));
    let moth = (
        850.0 - 330.0 * (1.0 - loop_at.cos()) / 2.0 + 70.0 * loop_at.sin(),
        96.0 - 150.0 * (loop_at / 2.0).sin().powi(2) + 30.0 * (2.0 * loop_at).sin(),
    );
    // The wings take twelve steps a second, whatever the display does.
    let folded = flies && (at * 12.0 / 1000.0) as u32 % 2 == 1;
    let lean = 24.0 - if flies { 40.0 * loop_at.sin() } else { 0.0 };
    let moth_at = Place::at(moth.0, moth.1).turned(lean);

    // His eyes follow it.
    let gaze = (moth.0 + 100.0 - 500.0, moth.1 + 100.0 - 560.0);
    let far = gaze.0.hypot(gaze.1).max(420.0);

    let [lid, _, hollow] = lid_up(1.35);
    let mut picture: Vec<Part> = over(vec![lid, hollow]).collect();
    picture.extend(standing());
    picture.extend(over(vec![
        (Sprite::ChestBase, Place::REST),
        (Sprite::MetalBase, Place::REST),
    ]));
    picture.extend([
        arm(Side::Left, 256.0, 520.0 + shake * 3.0, 124.0 + shake),
        arm(Side::Right, 744.0, 520.0 - shake * 3.0, -124.0 + shake),
    ]);
    picture.extend(head(0.0, FLOOR, (gaze.0 / far, gaze.1 / far)));
    picture.extend([
        (
            Sprite::MothWings,
            moth_at.scaled(if folded { 0.5 } else { 1.0 }, 1.0),
        ),
        (Sprite::MothBody, moth_at),
    ]);
    picture
}

/// He sits on his chest with a plug that is in no socket, and looks at its
/// end. He tries it twice.
pub(super) fn tries_the_plug(at: f32) -> Vec<Part> {
    let (left, right) = (SHOULDER_LEFT, SHOULDER_RIGHT);
    let reaches = hop(at, 40.0, 280.0) + 0.8 * hop(at, 270.0, 540.0);
    let turn = -102.0 - 13.0 * reaches;
    let mut picture = on_the_chest();
    picture.extend([
        arm(Side::Left, left.0, left.1 + UPRIGHT, 102.0),
        held(Holds::Plug, right.0, right.1 + UPRIGHT, turn),
        arm(Side::Right, right.0, right.1 + UPRIGHT, turn),
    ]);
    picture.extend(head(0.0, UPRIGHT, (1.0, -0.5)));
    puzzled(picture)
}

/// The hole of the key, where he holds the one that does not fit.
const BOW: (f32, f32) = (200.0, 110.0);

/// He sits on the chest that stays shut, scratches his head and looks at the
/// teeth of a key that does not fit. He turns it over and back.
pub(super) fn looks_at_the_key(at: f32) -> Vec<Part> {
    let whole = TURN_OVER.as_millis() as f32;
    let (left, right) = (SHOULDER_LEFT, SHOULDER_RIGHT);
    let turn = -80.0;
    // Around its long side, so it is narrow as the edge comes to the front.
    let over = (TAU * ease_in_out(between(at, 0.0, whole))).cos();
    let scratches = 8.0 * swing(at, 3.0, whole);
    let (claw_x, claw_y) = turned(75.7, 162.0, turn);
    let (reach_x, reach_y) = turned(10.0, 0.0, 42.0 + turn);
    let (middle_x, middle_y) = Sprite::Key.middle();
    // With its teeth up, and leaning to him.
    let upside = 175.0;
    let (dx, dy) = turned(BOW.0 - middle_x, BOW.1 - middle_y, upside);
    let key = Place::at(
        right.0 + claw_x + reach_x - dx - middle_x,
        right.1 + UPRIGHT + claw_y + reach_y - dy - middle_y,
    );
    let mut picture = on_the_chest();
    picture.extend([
        arm(Side::Left, left.0, left.1 + UPRIGHT, 135.0 + scratches),
        (Sprite::Key, key.turned(upside).scaled(over, 1.0)),
        arm(Side::Right, right.0, right.1 + UPRIGHT, turn),
    ]);
    picture.extend(head(0.0, UPRIGHT, (1.0, -0.8)));
    puzzled(picture)
}

/// How far from the middle of an arm its claw closes, down the arm.
const CLAW: f32 = 148.5;

/// He pulls at the lid with both claws, his eyes shut, and it does not come
/// up. He pulls twice, and nothing of the chest moves.
pub(super) fn pulls_at_the_lid(at: f32) -> Vec<Part> {
    let pulls = hop(at, 40.0, 360.0) + 0.8 * hop(at, 400.0, 740.0);
    let y = -54.0 - 30.0 * pulls;
    // The claws stay at the edge of the lid, and the arms get longer.
    let long = 1.14 + 0.1 * pulls;
    let holds = |x| Place::at(x, CLAW * (1.05 - long)).scaled(1.0, long);
    let mut picture = CHEST.to_vec();
    picture.extend([
        (Sprite::Legs, Place::REST),
        (Sprite::LegLeft, Place::lifted(y).turned(-LEGS_OUT)),
        (Sprite::LegRight, Place::lifted(y).turned(LEGS_OUT)),
        (Sprite::ArmLeft, holds(-52.0)),
        (Sprite::ArmRight, holds(52.0)),
        (Sprite::Shell, Place::lifted(y)),
    ]);
    let shut = face((0.0, 0.6), None).into_iter().flatten();
    picture.extend(shut.map(|(sprite, place)| {
        let place = Place {
            y: place.y + y,
            ..place
        };
        (sprite, place)
    }));
    mouth(picture, (1.0, -1.0), 0.0)
}

/// The eye that opens as he says no, and where it looks: ahead, and a little
/// down at the field.
const SEES: Look = (0.0, 0.3);

/// Asleep on the chest, he opens one eye and shakes his head, once and short.
/// The eye stays open: from [`NO`] on this is the still picture.
pub(super) fn says_no(at: f32) -> Vec<Part> {
    let shakes = swing(at, 2.0, NO.as_millis() as f32);
    let open = between(at, 0.0, 110.0);
    let picture = sleeping(Some(Peek {
        side: Side::Left,
        open,
        look: SEES,
    }));
    // The face goes further than the shell, as that of a head that turns.
    let along = |sprite| match sprite {
        Sprite::Shell => 7.0,
        Sprite::Cheeks => 27.0,
        Sprite::Mouth
        | Sprite::EyeClosedLeft
        | Sprite::EyeClosedRight
        | Sprite::EyeOpenLeft
        | Sprite::GlintLeft => 30.0,
        _ => 0.0,
    };
    let picture = picture.into_iter().map(|(sprite, place)| {
        let x = place.x + along(sprite) * shakes;
        (sprite, Place { x, ..place })
    });
    picture.collect()
}

/// His pillow and his mug stand outside, the chest is open and empty, and he
/// holds the key to it.
pub(super) fn made_room(at: f32) -> Vec<Part> {
    let (left, right) = (SHOULDER_LEFT.0, SHOULDER_RIGHT.0);
    let mug = Together {
        x: -672.0,
        y: 536.0,
        scale: 0.9,
        around: (150.0, 150.0),
        ..Together::REST
    };
    let pillow = Together {
        x: -430.0,
        y: 424.0,
        scale: 0.96,
        around: (200.0, 200.0),
        ..Together::REST
    };
    let chest = Together {
        x: 1010.0,
        ..Together::REST
    };
    let mut open = lid_up(1.5).to_vec();
    open.extend([
        (Sprite::ChestBase, Place::REST),
        (Sprite::MetalBase, Place::REST),
    ]);

    let mut picture: Vec<Part> = mug.moves(vec![(Sprite::Mug, Place::REST)]).collect();
    picture.extend(pillow.moves(vec![
        (Sprite::Pillow, Place::REST),
        (Sprite::PillowStripes, Place::REST),
    ]));
    picture.extend(standing());
    picture.extend([
        arm(Side::Left, left, 571.0, 112.0 + wave(at)),
        held(Holds::Key, right, 560.0, -104.0),
        arm(Side::Right, right, 560.0, -104.0),
    ]);
    picture.extend(head(0.0, FLOOR, (0.2, 0.1)));
    picture.extend(chest.moves(open));
    picture
}

/// He balances a starfish on his head.
pub(super) fn star_is_taken(at: f32) -> Vec<Part> {
    let whole = WOBBLE.as_millis() as f32;
    let wobble = swing(at, 2.0, whole);
    // He steps after it a moment later.
    let step = 26.0 * swing(at - 60.0, 2.0, whole - 60.0);
    let star = Together {
        x: step,
        turn: 11.0 * wobble,
        around: (500.0, 345.0),
        ..Together::REST
    };
    let mut picture = standing().to_vec();
    picture.extend([
        arm(Side::Left, 262.0 + step, 545.0, 124.0 + 6.0 * wobble),
        arm(Side::Right, 738.0 + step, 545.0, -124.0 + 6.0 * wobble),
    ]);
    picture.extend(star.moves(vec![
        (Sprite::Star, Place::at(300.0, -16.0)),
        (Sprite::StarFace, Place::at(300.0, -16.0)),
    ]));
    picture.extend(head(step, FLOOR, (0.5 * wobble, -1.0)));
    picture
}

/// The part of the canvas a starfish without him takes up.
pub(super) const STAR: View = View {
    left: 0.0,
    width: 400.0,
    height: 400.0,
};

/// The same starfish without him, for the first star somebody gives. It
/// stands on its own feet.
pub(super) fn first_star(at: f32) -> Vec<Part> {
    let star = Together {
        turn: 11.0 * swing(at, 2.0, WOBBLE.as_millis() as f32),
        around: (200.0, 361.0),
        ..Together::REST
    };
    star.moves(vec![
        (Sprite::Star, Place::REST),
        (Sprite::StarFace, Place::REST),
    ])
    .collect()
}

/// How far the lid is up as the ride begins.
const LID_UP: f32 = 9.0;

/// `at` milliseconds into the ride on the lid, before [`RIDE`]: it comes
/// down (0 to 180), he dips (180 to 340), lays his claws down (280 to 500)
/// and shuts his eyes (390 to 460), and the three Z come up (460 to 640).
/// What follows is the asleep frame.
pub(super) fn riding(at: f32) -> Vec<Part> {
    let up = 1.0 - ease_in(between(at, 0.0, 180.0));
    let dip = if at < 180.0 {
        0.0
    } else if at < 240.0 {
        ease_out(between(at, 180.0, 240.0))
    } else {
        1.0 - ease_in_out(between(at, 240.0, 340.0))
    };
    let awake = 1.0 - ease_out(between(at, 180.0, 500.0));
    let y = UPRIGHT * awake + 12.0 * dip;
    let claws = 102.0 * (1.0 - ease_in_out(between(at, 280.0, 500.0)));
    // The claws come down behind the belly, as they went up.
    let back = -280.0 * (1.0 - ease_out(between(at, 380.0, 500.0)));
    let eyes = (at < 460.0).then(|| 1.0 - 0.9 * ease_in(between(at, 390.0, 460.0)));

    let lid = Together {
        turn: -LID_UP * up,
        // The left end of the lid, where the hinge is.
        around: (136.0, 594.0),
        ..Together::REST
    };

    let mut picture = Vec::new();
    if up > 0.0 {
        // The wedge is drawn for the lid as it stands at first. It turns on
        // with it and sinks behind the chest, so that the lid touches it all
        // the way, and it fades as the line between lid and chest is left.
        let wedge = Together {
            turn: LID_UP * (1.0 - up),
            ..lid
        };
        let opacity = between(up, 0.0, 0.25);
        picture.extend(wedge.moves(vec![(
            Sprite::Gap,
            Place {
                opacity,
                ..Place::REST
            },
        )]));
    }
    picture.extend([
        (Sprite::ChestBase, Place::REST),
        (Sprite::MetalBase, Place::REST),
    ]);
    let mut on_the_lid = vec![
        (Sprite::ChestLid, Place::REST),
        (Sprite::MetalLid, Place::REST),
        (Sprite::Legs, Place::REST),
        (Sprite::LegLeft, Place::lifted(y).turned(-LEGS_OUT * awake)),
        (Sprite::LegRight, Place::lifted(y).turned(LEGS_OUT * awake)),
        (Sprite::ArmLeft, Place::lifted(y + back).turned(claws)),
        (Sprite::ArmRight, Place::lifted(y + back).turned(-claws)),
        (
            Sprite::Shell,
            Place::lifted(y).scaled(1.0, 1.0 - 0.05 * dip),
        ),
    ];
    on_the_lid.extend(
        face((0.0, 0.0), eyes)
            .into_iter()
            .flatten()
            .map(|(sprite, place)| {
                (
                    sprite,
                    Place {
                        y: place.y + y,
                        ..place
                    },
                )
            }),
    );
    picture.extend(lid.moves(on_the_lid));
    for (number, sprite) in [Sprite::FirstZ, Sprite::SecondZ, Sprite::ThirdZ]
        .into_iter()
        .enumerate()
    {
        let begins = 460.0 + 50.0 * number as f32;
        let opacity = between(at, begins, begins + 80.0);
        if opacity > 0.0 {
            picture.push((
                sprite,
                Place {
                    opacity,
                    ..Place::REST
                },
            ));
        }
    }
    picture
}

#[cfg(test)]
mod tests {
    use super::*;

    type Motion = (&'static str, Duration, fn(f32) -> Vec<Part>);

    /// Every motion that begins and ends with the still picture.
    const MOTIONS: [Motion; 13] = [
        ("moved house", LIFT, moved_house),
        ("sweeps", SWEEP, sweeps),
        ("turns the key", TURN, |at| turns_the_key(AT_THE_PAGE, at)),
        ("with a plug", WAVE, |at| waiting(Holds::Plug, AHEAD, at)),
        ("with a globe", WAVE, |at| waiting(Holds::Globe, AHEAD, at)),
        ("with a key", WAVE, |at| waiting(Holds::Key, AHEAD, at)),
        ("upside down", SHAKE_OUT, upside_down),
        ("made room", WAVE, made_room),
        ("star", WOBBLE, star_is_taken),
        ("glad", HOPS, glad),
        ("tries the plug", TRY, tries_the_plug),
        ("looks at the key", TURN_OVER, looks_at_the_key),
        ("pulls at the lid", HEAVE, pulls_at_the_lid),
    ];

    /// The one without him.
    const FIRST_STAR: Motion = ("first star", WOBBLE, first_star);

    fn whole(time: Duration) -> f32 {
        time.as_millis() as f32
    }

    /// Where `point` of a sprite is once the sprite stands in its place.
    fn seen((sprite, place): Part, point: (f32, f32)) -> (f32, f32) {
        let (middle_x, middle_y) = sprite.middle();
        let (x, y) = turned(
            (point.0 - middle_x) * place.scale.0,
            (point.1 - middle_y) * place.scale.1,
            place.turn,
        );
        (middle_x + place.x + x, middle_y + place.y + y)
    }

    fn apart(a: (f32, f32), b: (f32, f32)) -> f32 {
        (a.0 - b.0).hypot(a.1 - b.1)
    }

    fn part(picture: &[Part], sprite: Sprite) -> Part {
        let found = picture.iter().find(|(own, _)| *own == sprite);
        *found.unwrap_or_else(|| panic!("no {sprite:?}"))
    }

    /// How far any corner of a sprite moves from one picture to the next.
    fn step(before: Part, after: Part) -> f32 {
        let (left, top, width, height) = before.0.frame();
        [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)]
            .map(|(x, y)| (left + x * width, top + y * height))
            .map(|corner| apart(seen(before, corner), seen(after, corner)))
            .into_iter()
            .fold(0.0, f32::max)
    }

    #[test]
    fn every_motion_begins_and_ends_with_the_still_picture() {
        for (name, time, picture) in MOTIONS.into_iter().chain([FIRST_STAR]) {
            let still = picture(0.0);
            assert_eq!(picture(whole(time)), still, "{name}");
            assert_eq!(picture(whole(time) + 500.0), still, "{name}");
            assert_ne!(picture(whole(time) * 0.3), still, "{name} moves");
        }
    }

    /// A millisecond before the end nothing is left to jump, and a
    /// millisecond after the beginning nothing has jumped.
    #[test]
    fn nothing_jumps_from_one_moment_to_the_next() {
        // In units per millisecond. The fastest thing there is are the claws
        // as they are drawn back, behind the belly, where they are hidden.
        const FASTEST: f32 = 13.5;
        let mut motions = MOTIONS.to_vec();
        motions.push(FIRST_STAR);
        motions.push(("the ride", RIDE - Duration::from_millis(1), riding));
        motions.push(("no", NO, says_no));
        for (name, time, picture) in motions {
            for at in 0..time.as_millis() as u32 + 2 {
                let before = picture(at as f32);
                for after in picture(at as f32 + 1.0) {
                    let sprite = after.0;
                    // Two wings that beat, and an eye that is shut or open.
                    if matches!(sprite, Sprite::MothWings) {
                        continue;
                    }
                    match before.iter().find(|(own, _)| *own == sprite) {
                        Some(&before) => {
                            let moved = step(before, after);
                            assert!(moved < FASTEST, "{name}: {sprite:?} at {at}: {moved}");
                            let faded = (before.1.opacity - after.1.opacity).abs();
                            assert!(faded < 0.05, "{name}: {sprite:?} at {at}: {faded}");
                        }
                        None => assert!(
                            after.1.opacity < 0.05
                                || matches!(sprite, Sprite::EyeClosedLeft | Sprite::EyeClosedRight)
                                // The eye begins to open.
                                || (name == "no" && at == 0),
                            "{name}: {sprite:?} comes out of nowhere at {at}"
                        ),
                    }
                }
            }
        }
    }

    /// The wings beat twelve times a second and no faster.
    #[test]
    fn the_wings_of_the_moth_take_twelve_steps_a_second() {
        let folded = |at: u32| part(&upside_down(at as f32), Sprite::MothWings).1.scale.0 < 1.0;
        let steps = (0..1200).filter(|at| folded(*at) != folded(at + 1)).count();
        assert!((10..=14).contains(&steps), "{steps} in 1200 ms");
        // The body does not beat.
        for at in 0..1200 {
            let body = part(&upside_down(at as f32), Sprite::MothBody);
            assert_eq!(body.1.scale, (1.0, 1.0));
        }
    }

    /// An arm hangs on the shell, whatever the claw does.
    #[test]
    fn arms_stay_at_the_shoulders() {
        let shoulder = |picture: &[Part], side| {
            let (sprite, x) = match side {
                Side::Left => (Sprite::ArmLeft, 174.6),
                Side::Right => (Sprite::ArmRight, -174.6),
            };
            let (middle_x, middle_y) = sprite.middle();
            let shell = part(picture, Sprite::Shell).1;
            let at = seen(part(picture, sprite), (middle_x + x, middle_y - 13.5));
            (at.0 - shell.x, at.1 - shell.y)
        };
        for (name, time, picture) in MOTIONS {
            for side in [Side::Left, Side::Right] {
                let still = shoulder(&picture(0.0), side);
                for at in (0..time.as_millis() as u32).step_by(5) {
                    let moved = apart(shoulder(&picture(at as f32), side), still);
                    // Shaking the chest lifts and drops his shoulders, by
                    // less than the arm reaches behind the shell.
                    // As he pulls, his arms get longer under the shell.
                    let gives = match name {
                        "upside down" => 21.5,
                        "pulls at the lid" => 35.0,
                        _ => 0.1,
                    };
                    assert!(moved < gives, "{name}, {side:?} at {at}: {moved}");
                }
            }
        }
    }

    /// What he holds stays in the claw: its grip is where the claw closes.
    #[test]
    fn the_thing_stays_in_the_claw() {
        for holds in [Holds::Plug, Holds::Globe, Holds::Key] {
            let picture = waiting(holds, AHEAD, 0.0);
            let (thing, reach) = holds.grip();
            let claw = part(&picture, Sprite::ArmRight);
            let (middle_x, middle_y) = Sprite::ArmRight.middle();
            // From the middle of the arm to its claw, over the shoulder.
            let closes = seen(claw, (middle_x - 174.6 + 75.7, middle_y - 13.5 + 162.0));
            let grip = seen(part(&picture, thing), thing.middle());
            let away = apart(closes, grip);
            assert!((away - reach.abs()).abs() < 0.5, "{holds:?}: {away}");
        }
    }

    /// So does the plug while he tries it, and the key while he turns it over.
    #[test]
    fn what_does_not_work_stays_in_the_claw_too() {
        let (middle_x, middle_y) = Sprite::ArmRight.middle();
        let closes = (middle_x - 174.6 + 75.7, middle_y - 13.5 + 162.0);
        let cases: [(Motion, Sprite, (f32, f32)); 2] = [
            (("plug", TRY, tries_the_plug), Sprite::Plug, (200.0, 200.0)),
            (("key", TURN_OVER, looks_at_the_key), Sprite::Key, BOW),
        ];
        for ((name, time, picture), thing, grip) in cases {
            for at in 0..time.as_millis() as u32 {
                let picture = picture(at as f32);
                let claw = seen(part(&picture, Sprite::ArmRight), closes);
                let away = apart(claw, seen(part(&picture, thing), grip));
                assert!((away - 10.0).abs() < 0.1, "{name} at {at}: {away}");
            }
        }
    }

    /// He pulls, and the chest stays shut: nothing of it moves, his claws stay
    /// where they hold it, and his arms never end below the shell.
    #[test]
    fn the_lid_does_not_come_up() {
        let still = pulls_at_the_lid(0.0);
        let (middle_x, middle_y) = Sprite::ArmRight.middle();
        for at in 0..HEAVE.as_millis() as u32 {
            let picture = pulls_at_the_lid(at as f32);
            for chest in CHEST {
                assert_eq!(part(&picture, chest.0), chest, "at {at}");
            }
            for sprite in [Sprite::ArmLeft, Sprite::ArmRight] {
                let claw = (sprite.middle().0, middle_y + CLAW);
                let moved = apart(
                    seen(part(&picture, sprite), claw),
                    seen(part(&still, sprite), claw),
                );
                assert!(moved < 0.01, "{sprite:?} at {at}: {moved}");
            }
            // Where the arm ends above, and the lower edge of the shell there.
            let arm = seen(
                part(&picture, Sprite::ArmRight),
                (middle_x - 174.6, middle_y - 13.5),
            );
            let shell = part(&picture, Sprite::Shell).1.y + 448.0;
            assert!(arm.1 < shell, "at {at}: {} and {shell}", arm.1);
        }
    }

    /// He begins asleep, and one eye stays open. It is a short no: he comes
    /// back to the middle, and nothing but his face and his shell moves.
    #[test]
    fn he_says_no_once_and_keeps_one_eye_open() {
        assert!(NO < Duration::from_millis(500), "well under half a second");
        assert_eq!(says_no(0.0), sleeping(None));
        let still = says_no(whole(NO));
        assert_eq!(says_no(whole(NO) + 5000.0), still);
        let open = Peek {
            side: Side::Left,
            open: 1.0,
            look: SEES,
        };
        assert_eq!(still, sleeping(Some(open)));
        for at in 0..NO.as_millis() as u32 {
            let picture = says_no(at as f32);
            for sprite in [
                Sprite::ChestLid,
                Sprite::Legs,
                Sprite::ArmLeft,
                Sprite::FirstZ,
            ] {
                assert_eq!(part(&picture, sprite).1, Place::REST, "{sprite:?} at {at}");
            }
        }
        // To both sides.
        let mouth = |at: f32| part(&says_no(at), Sprite::Mouth).1.x;
        assert!(mouth(40.0) > 20.0 && mouth(115.0) < -15.0);
    }

    /// The key goes round where the claw holds it.
    #[test]
    fn the_key_turns_around_the_claw() {
        let grip = |at: f32| {
            let picture = turns_the_key(AT_THE_PAGE, at);
            let (middle_x, middle_y) = Sprite::Key.middle();
            // The claw closes a little below the middle of the key.
            seen(part(&picture, Sprite::Key), (middle_x, middle_y + 45.0))
        };
        let held = grip(0.0);
        for at in 0..TURN.as_millis() as u32 {
            let away = apart(grip(at as f32), held);
            assert!(away < 0.1, "at {at}: {away}");
        }
        let half = turns_the_key(AT_THE_PAGE, TURN.as_millis() as f32 / 2.0);
        let still = turns_the_key(AT_THE_PAGE, 0.0);
        let turn = part(&half, Sprite::Key).1.turn - part(&still, Sprite::Key).1.turn;
        assert!((turn - 180.0).abs() < 1.0, "{turn}");
    }

    /// The four parts of the chest stay one chest, the right way up, and it
    /// never comes down on his eyes.
    #[test]
    fn he_carries_one_chest() {
        for at in 0..LIFT.as_millis() as u32 {
            let picture = moved_house(at as f32);
            let base = part(&picture, Sprite::ChestBase).1;
            assert!(base.turn.abs() < 3.0, "at {at}: {}", base.turn);
            for sprite in [Sprite::MetalBase, Sprite::ChestLid, Sprite::MetalLid] {
                assert_eq!(part(&picture, sprite).1, base, "{sprite:?} at {at}");
            }
            let (x, y) = seen(part(&picture, Sprite::ChestBase), (500.0, 778.0));
            assert!((x - 500.0).abs() < 8.0, "at {at}: {x}");
            let eyes = seen(part(&picture, Sprite::EyeOpenLeft), (370.0, 230.0)).1;
            assert!(
                y < eyes,
                "at {at}: the chest ends at {y}, the eyes at {eyes}"
            );
        }
    }

    /// The stick goes through his claw and the bristles stay on the floor, at
    /// rest and all the way: never through the line he stands on.
    #[test]
    fn the_broom_is_in_the_claw_and_on_the_floor() {
        for at in 0..SWEEP.as_millis() as u32 {
            let picture = sweeps(at as f32);
            let (middle_x, middle_y) = Sprite::ArmRight.middle();
            let closes = (middle_x - 174.6 + 75.7, middle_y - 13.5 + 162.0);
            let claw = seen(part(&picture, Sprite::ArmRight), closes);
            let stick = part(&picture, Sprite::BroomStick);
            let (top, end) = (seen(stick, (400.0, 87.0)), seen(stick, (400.0, 610.0)));
            let whole = apart(top, end);
            let around = apart(top, claw) + apart(claw, end) - whole;
            assert!(around < 0.1, "at {at}: {around} beside the claw");
            for sprite in [Sprite::BroomHead, Sprite::BroomBand] {
                assert_eq!(part(&picture, sprite).1, stick.1, "{sprite:?} at {at}");
            }
            let ends = [(306.5, 742.0), (383.0, 759.5), (480.0, 782.0)];
            let ends = ends.map(|end| seen(part(&picture, Sprite::BroomHead), end).1);
            let lowest = ends.into_iter().fold(f32::MIN, f32::max);
            assert!((lowest - GROUND).abs() < 5.0, "at {at}: {lowest}");
            if at == 0 {
                let flat = ends.into_iter().all(|y| (y - GROUND).abs() < 10.0);
                assert!(flat, "at rest: {ends:?}");
            }
        }
    }

    /// The lid turns around its hinge, the dark wedge touches it all the
    /// way, and he goes along with it.
    #[test]
    fn the_ride_leaves_no_gap() {
        const HINGE: (f32, f32) = (136.0, 594.0);
        for at in 0..180 {
            let picture = riding(at as f32);
            let lid = part(&picture, Sprite::ChestLid);
            assert!(apart(seen(lid, HINGE), HINGE) < 0.01, "at {at}");
            // Drawn for a lid that is nine degrees up, the wedge has turned
            // as far as the lid since then.
            let wedge = part(&picture, Sprite::Gap);
            let turned = wedge.1.turn - lid.1.turn;
            assert!((turned - LID_UP).abs() < 0.01, "at {at}: {turned}");
            assert!(apart(seen(wedge, HINGE), HINGE) < 0.01, "at {at}");
            // The legs stand on the lid, and the body on the legs.
            for sprite in [Sprite::MetalLid, Sprite::Legs] {
                assert_eq!(part(&picture, sprite).1, lid.1, "{sprite:?} at {at}");
            }
        }
        // The body and the inner legs go up and down together.
        for at in 180..640 {
            let picture = riding(at as f32);
            let up = |sprite| part(&picture, sprite).1.y;
            assert_eq!(up(Sprite::Shell), up(Sprite::LegLeft), "at {at}");
            assert_eq!(up(Sprite::Shell), up(Sprite::Mouth), "at {at}");
        }
    }

    /// The ride begins with his eyes open and ends with the asleep frame.
    #[test]
    fn the_ride_leads_from_awake_to_asleep() {
        let begins = riding(0.0);
        part(&begins, Sprite::EyeOpenLeft);
        assert!(!begins.iter().any(|(sprite, _)| *sprite == Sprite::FirstZ));
        let ends = riding(whole(RIDE) - 1.0);
        for asleep in super::super::Pose::Asleep.picture() {
            let last = part(&ends, asleep.0);
            assert!(step(last, asleep) < 1.0, "{:?}", asleep.0);
            assert!((last.1.opacity - 1.0).abs() < 0.05, "{:?}", asleep.0);
        }
        for at in 455..465 {
            let eyes = riding(at as f32);
            let open = eyes.iter().any(|(own, _)| *own == Sprite::EyeOpenLeft);
            let shut = eyes.iter().any(|(own, _)| *own == Sprite::EyeClosedLeft);
            assert!(open != shut, "one of the two");
        }
    }

    /// His eyes do not leave the shell, wherever he looks.
    #[test]
    fn eyes_stay_in_the_face() {
        for look in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0), AHEAD] {
            let picture = waiting(Holds::Key, look, 0.0);
            let eye = part(&picture, Sprite::EyeOpenLeft).1;
            let glint = part(&picture, Sprite::GlintLeft).1;
            assert!(eye.x.abs() <= 26.0 && (eye.y - UPRIGHT).abs() <= 15.0);
            // The glint goes further than the eye and stays inside it.
            assert!((glint.x - eye.x).hypot(glint.y - eye.y) <= 15.0);
        }
    }

    /// One eye has a look, the other one sleeps on.
    #[test]
    fn asleep_one_eye_at_most_is_open() {
        let has = |picture: &[Part], sprite| picture.iter().any(|(own, _)| *own == sprite);
        let still = sleeping(None);
        assert!(!has(&still, Sprite::EyeOpenLeft) && !has(&still, Sprite::EyeOpenRight));
        for (side, open, shut) in [
            (Side::Left, Sprite::EyeOpenLeft, Sprite::EyeClosedRight),
            (Side::Right, Sprite::EyeOpenRight, Sprite::EyeClosedLeft),
        ] {
            let look = (0.5, 0.5);
            let peeks = sleeping(Some(Peek {
                side,
                open: 1.0,
                look,
            }));
            assert!(has(&peeks, open) && has(&peeks, shut), "{side:?}");
            assert_eq!(peeks.len(), still.len() + 1, "and a glint");
            let shut_again = sleeping(Some(Peek {
                side,
                open: 0.0,
                look,
            }));
            assert_eq!(shut_again, still);
        }
    }
}
