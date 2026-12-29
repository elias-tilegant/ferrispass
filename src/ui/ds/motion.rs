//! Motion: how long a change takes on screen, and whether anything moves.
//!
//! The app's own animations take their time from [`duration`], with one of
//! five [`Token`]s and the kind of [`Input`] that caused it. Two rules sit on
//! top of the tokens:
//!
//! - After a key press every duration is zero. Someone at the keyboard
//!   waits for nothing. The exceptions answer the key itself: [`Shake`], for a
//!   password that does not fit, the `No` that Ferris says to the same one, and
//!   the very first star, see `FirstStar`.
//! - With Reduce Motion on in macOS, a transition is at most a fade of
//!   [`REDUCED_FADE`], and nothing changes place: no springs, no sliding.
//!   [`springs_allowed`] says whether a spring or any move may run.
//!
//! A figure has a limit of its own. Ferris may move for up to
//! [`FIGURE_LIMIT`] where nobody waits for him, and only after a click or
//! the pointer: [`figure`] decides. The limit is his alone. A control takes a
//! token, the die that turns next to "Roll" included.
//!
//! A copy is confirmed by a color that switches and switches back,
//! [`HOLD_COPY_FLASH`] later. It is no motion, so it shows after a key press
//! and with Reduce Motion as well.
//!
//! Rings and threads that count time keep running either way: they are
//! information, and their timers are not durations.
//!
//! Reduce Motion is read from `cx.reduce_motion()`. `ds::apply` sets it from
//! [`A11yPrefs`](super::A11yPrefs) every time it runs, since gpui-base reads
//! the macOS setting only once, at startup.
//!
//! Outside `src/ui/ds/` no code calls `with_animation` or `with_spring`, so
//! the app's own animations there come through here; a test holds the rest
//! of `src/` to that. The test does not look inside `src/ui/ds/`: a component
//! there could animate with a fixed time and pass it.
//!
//! The Kit's components animate on their own and never ask [`duration`].
//! Those that read the theme's motion values follow the same steps, since
//! `kit_theme` puts the values there; dialogs, sheets, popovers and tooltips
//! keep fixed times of their own. The keyboard rule reaches none of them: a
//! Kit control animates after a key press too.

use std::collections::HashSet;
use std::f32::consts::TAU;
use std::time::{Duration, Instant};

use gpui::{App, ClickEvent, Global, Window};
use gpui_base::Spring;
use gpui_component::{Root, WindowExt as _};

/// The steps of the motion scale.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Token {
    /// Selection, hover, filtering, the quick access panel: no motion.
    Instant,
    /// A copy by click, the lid of the lock button, the eyes of Ferris.
    Micro,
    /// Popovers, the HUD, a one-time code changing digits.
    Short,
    /// Unlocking, a version sliding into the history, the shell closing.
    Medium,
    /// Onboarding, Ferris waking up after an unlock, the die that rolls a
    /// new password.
    Long,
}

impl Token {
    pub const ALL: [Token; 5] = [
        Token::Instant,
        Token::Micro,
        Token::Short,
        Token::Medium,
        Token::Long,
    ];

    /// The time of the step, before input and Reduce Motion have a say.
    pub const fn base(self) -> Duration {
        Duration::from_millis(match self {
            Token::Instant => 0,
            Token::Micro => 120,
            Token::Short => 180,
            Token::Medium => 240,
            Token::Long => 320,
        })
    }
}

/// What caused a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Input {
    /// A key press, typed text and shortcuts alike.
    Keyboard,
    /// A click, a scroll or the pointer moving.
    Pointer,
    /// Nothing the user did in the window: a timer, the app starting, a
    /// Touch ID prompt that succeeded.
    System,
}

/// The longest a transition takes with Reduce Motion on. It fades, it does
/// not move.
pub const REDUCED_FADE: Duration = Duration::from_millis(120);

/// How long the HUD shows a success.
pub const HOLD_HUD_SUCCESS: Duration = Duration::from_millis(1500);
/// How long the row or the field card a value was copied from keeps the
/// color of the flash. The color switches there and back and nothing moves,
/// so this is a hold time and no transition: it does not go through
/// [`duration`] and is the same after a key press and with Reduce Motion.
pub const HOLD_COPY_FLASH: Duration = Duration::from_millis(120);
/// How long a copy button shows its check mark.
pub const HOLD_COPY_CHECK: Duration = Duration::from_millis(1200);
/// How long work runs before a spinner or a progress bar appears.
pub const DELAY_PROGRESS: Duration = Duration::from_millis(400);
/// How long the copper thread stays in its end color once the copy is
/// cleared.
pub const HOLD_THREAD_END: Duration = Duration::from_millis(1500);
/// Frames per second of the copper thread that counts down a copied secret.
pub const TIMER_THREAD_HZ: u32 = 12;
/// Updates per second of the one-time code ring.
pub const TIMER_OTP_HZ: u32 = 10;
/// Updates per second of the menu bar fill.
pub const TIMER_MENUBAR_HZ: u32 = 1;
/// Steps per second of the breath Ferris takes on the lock screen. The
/// limit is 12 redraws; the caret of the password field needs two of them.
pub const TIMER_FERRIS_HZ: u32 = 10;

/// How long a change of `token` takes when `input` caused it: zero after a
/// key press, at most [`REDUCED_FADE`] with Reduce Motion, the token's time
/// otherwise.
pub fn duration(token: Token, input: Input, cx: &App) -> Duration {
    if input == Input::Keyboard {
        return Duration::ZERO;
    }
    if cx.reduce_motion() {
        return token.base().min(REDUCED_FADE);
    }
    token.base()
}

/// The longest a figure moves in one go. No control may take this long, and
/// nothing may wait for it: what the figure is about has happened before it
/// begins to move.
pub const FIGURE_LIMIT: Duration = Duration::from_millis(1200);

/// The time a motion of a figure is drawn for. It does not compile as a
/// constant beyond [`FIGURE_LIMIT`].
pub const fn figure_time(milliseconds: u64) -> Duration {
    let time = Duration::from_millis(milliseconds);
    assert!(
        time.as_millis() <= FIGURE_LIMIT.as_millis(),
        "a figure moves for 1200 ms at most"
    );
    time
}

/// How long a figure moves for `time` when `input` set it off, or `None`
/// when it shows its still picture instead: after a key press, after
/// something the person did not do, and with Reduce Motion.
pub fn figure(time: Duration, input: Input, cx: &App) -> Option<Duration> {
    (input == Input::Pointer && springs_allowed(cx)).then(|| time.min(FIGURE_LIMIT))
}

/// Whether something that moves for the pointer may move in `window` right
/// now: the window is in front, no dialog or sheet of GPUI Kit lies over it,
/// the last input was no key, and Reduce Motion is off. Asked in every frame,
/// so that a motion under way ends with whatever comes in between.
pub fn may_move(window: &mut Window, cx: &mut App) -> bool {
    !window.last_input_was_keyboard() && may_answer(window, cx)
}

/// The same for what answers a key: that the last input was one is why it is
/// there.
pub fn may_answer(window: &mut Window, cx: &mut App) -> bool {
    let covered = window.root::<Root>().flatten().is_some()
        && (window.has_active_dialog(cx) || window.has_active_sheet(cx));
    !covered && window.is_window_active() && springs_allowed(cx)
}

/// How far `at` is between `from` and `to`, from 0 to 1.
pub(in crate::ui::ds) fn between(at: f32, from: f32, to: f32) -> f32 {
    ((at - from) / (to - from)).clamp(0.0, 1.0)
}

/// Fast at first, then settling.
pub(in crate::ui::ds) fn ease_out(x: f32) -> f32 {
    1.0 - (1.0 - x).powi(3)
}

/// Slow at first, as something that falls.
pub(in crate::ui::ds) fn ease_in(x: f32) -> f32 {
    x * x
}

/// Slow at both ends.
pub(in crate::ui::ds) fn ease_in_out(x: f32) -> f32 {
    if x < 0.5 {
        4.0 * x.powi(3)
    } else {
        1.0 - (-2.0 * x + 2.0).powi(3) / 2.0
    }
}

/// The soft spring: sidebar, columns, the strength meter. Critically
/// damped, it settles without passing its target.
pub const fn spring_soft() -> Spring {
    Spring::new(Duration::from_millis(350)).with_damping(1.0)
}

/// The firm spring, for things that snap into place. It passes its target
/// by a little.
pub const fn spring_firm() -> Spring {
    Spring::new(Duration::from_millis(300)).with_damping(0.9)
}

/// Whether a spring or a change of place may run. With Reduce Motion the
/// caller shows the end state at once, or fades to it.
pub fn springs_allowed(cx: &App) -> bool {
    !cx.reduce_motion()
}

/// One shake of a field that did not take what was sent from it, the way
/// macOS turns down a password.
///
/// It answers a key, as only Ferris's `No` above the field and the very first
/// star do besides: Return sends the password, and the shake says "no" faster
/// than the sentence below the field. With Reduce Motion there is none, and the
/// sentence and the field's edge say it alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shake {
    began: Instant,
}

impl Shake {
    /// How far the field goes to either side at first, in points.
    const REACH: f32 = 8.0;
    /// How often it goes there and back.
    const SWINGS: f32 = 3.0;
    const TIME: Duration = Token::Long.base();

    /// Begins now, or not at all with Reduce Motion.
    pub fn begin(cx: &App) -> Option<Self> {
        springs_allowed(cx).then(|| Self {
            began: cx.background_executor().now(),
        })
    }

    /// How far to the right of its place the field is now, in points at
    /// text size 13, or `None` once it rests again.
    pub fn offset(self, cx: &App) -> Option<f32> {
        if !springs_allowed(cx) {
            return None;
        }
        let elapsed = cx
            .background_executor()
            .now()
            .saturating_duration_since(self.began);
        (elapsed < Self::TIME).then(|| {
            let done = elapsed.as_secs_f32() / Self::TIME.as_secs_f32();
            Self::REACH * (1.0 - done) * (done * Self::SWINGS * TAU).sin()
        })
    }
}

/// The kind of input the windows saw last.
#[derive(Clone, Copy)]
struct LastInput(Input);

impl Global for LastInput {}

/// Called by the windows' root handlers for every key press, click, scroll
/// and pointer move. Sets the global only when the kind changes, so a moving
/// pointer does not notify on every event.
pub fn note_input(input: Input, cx: &mut App) {
    if last_input(cx) != input {
        cx.set_global(LastInput(input));
    }
}

/// The kind of input the windows saw last, [`Input::System`] before any.
pub fn last_input(cx: &App) -> Input {
    cx.try_global::<LastInput>()
        .map_or(Input::System, |last| last.0)
}

/// What pressed a button: the mouse, or a key and VoiceOver, for which
/// nothing moves.
pub fn input_of(click: &ClickEvent) -> Input {
    match click {
        ClickEvent::Mouse(_) => Input::Pointer,
        _ => Input::Keyboard,
    }
}

/// The occasions Ferris has a moment for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Occasion {
    /// Ferris waves on the very first start.
    FirstStart,
    /// A small cheer the first time something succeeds.
    Success,
    /// Ferris wakes up on the lock screen as the vault opens.
    Wake,
}

/// Lets each of Ferris's moments run once: the first start and the success
/// once at all, waking up once per unlock.
#[derive(Debug, Default)]
pub struct Moment {
    ran: HashSet<Occasion>,
    unlock: u64,
}

impl Moment {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the moment for `occasion` runs, and for how long. `input` is
    /// what finished the step the moment belongs to: for waking up, the
    /// input that completed the unlock, so a Touch ID success is
    /// [`Input::System`] even when Return opened the prompt, and Return in
    /// the password field is [`Input::Keyboard`].
    ///
    /// Asking uses the occasion up, whether the moment runs or not: after a
    /// key press or with Reduce Motion the answer is `None`, and Ferris
    /// shows the end of the moment at once. Waking up belongs to an unlock,
    /// so before the first [`Self::begin_unlock`] it never runs.
    pub fn may_run(&mut self, occasion: Occasion, input: Input, cx: &App) -> Option<Duration> {
        if occasion == Occasion::Wake && self.unlock == 0 {
            return None;
        }
        if !self.ran.insert(occasion) {
            return None;
        }
        if input == Input::Keyboard || cx.reduce_motion() {
            return None;
        }
        Some(duration(Token::Long, input, cx))
    }

    /// Called as the vault unlocks, before asking for [`Occasion::Wake`]:
    /// waking up may run once more. The first start and the success stay
    /// used up.
    pub fn begin_unlock(&mut self) {
        self.unlock += 1;
        self.ran.remove(&Occasion::Wake);
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use gpui::TestAppContext;

    use super::super::components::probe;
    use super::*;

    const INPUTS: [Input; 3] = [Input::Keyboard, Input::Pointer, Input::System];

    #[gpui::test]
    fn duration_is_zero_after_keyboard_input(cx: &mut TestAppContext) {
        cx.update(|cx| {
            for reduce_motion in [false, true] {
                cx.set_reduce_motion(reduce_motion);
                for token in Token::ALL {
                    assert_eq!(
                        duration(token, Input::Keyboard, cx),
                        Duration::ZERO,
                        "{token:?}, reduce motion {reduce_motion}"
                    );
                }
            }
        });
    }

    #[gpui::test]
    fn duration_is_a_short_fade_with_reduce_motion(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.set_reduce_motion(true);
            for input in [Input::Pointer, Input::System] {
                for token in Token::ALL {
                    let time = duration(token, input, cx);
                    assert!(time <= REDUCED_FADE, "{token:?} after {input:?}: {time:?}");
                }
                assert_eq!(duration(Token::Instant, input, cx), Duration::ZERO);
                assert_eq!(duration(Token::Long, input, cx), REDUCED_FADE);
            }
        });
    }

    #[gpui::test]
    fn duration_follows_the_token_for_pointer_input_without_reduce_motion(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.set_reduce_motion(false);
            for input in [Input::Pointer, Input::System] {
                let times: Vec<u128> = Token::ALL
                    .iter()
                    .map(|&token| duration(token, input, cx).as_millis())
                    .collect();
                assert_eq!(times, [0, 120, 180, 240, 320], "after {input:?}");
            }
        });
    }

    /// A figure moves after a click or the pointer, for 1200 ms at most, and
    /// shows its still picture after everything else.
    #[gpui::test]
    fn a_figure_moves_only_for_the_pointer_and_within_its_limit(cx: &mut TestAppContext) {
        assert_eq!(FIGURE_LIMIT, Duration::from_millis(1200));
        cx.update(|cx| {
            cx.set_reduce_motion(false);
            let time = figure_time(640);
            assert_eq!(figure(time, Input::Pointer, cx), Some(time));
            assert_eq!(figure(time, Input::Keyboard, cx), None);
            assert_eq!(figure(time, Input::System, cx), None);
            let long = Duration::from_secs(3);
            assert_eq!(figure(long, Input::Pointer, cx), Some(FIGURE_LIMIT));
            cx.set_reduce_motion(true);
            for input in INPUTS {
                assert_eq!(figure(time, input, cx), None, "{input:?}");
            }
        });
    }

    #[test]
    #[should_panic(expected = "1200 ms at most")]
    fn no_figure_is_drawn_for_longer() {
        let _ = figure_time(1201);
    }

    /// The longer limit is for Ferris. A control that took it would keep
    /// somebody waiting.
    #[test]
    fn only_ferris_moves_as_a_figure() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut files = Vec::new();
        probe::rust_files(&root.join("src"), &mut files);
        let mut takes_it = false;
        for file in files {
            let source = std::fs::read_to_string(&file).expect("read a source file");
            let code = probe::code_only(&source);
            let uses = [
                concat!("motion::", "figure"),
                concat!("figure_", "time("),
                concat!("FIGURE_", "LIMIT"),
            ]
            .iter()
            .any(|call| code.contains(call));
            let name = file.strip_prefix(root).unwrap().display().to_string();
            let ferris = name.starts_with("src/ui/ds/components/ferris");
            assert!(
                !uses || ferris || name == "src/ui/ds/motion.rs",
                "{name} moves as long as a figure"
            );
            takes_it |= uses && ferris;
        }
        assert!(takes_it, "the scan finds Ferris");
    }

    /// The springs are the ones the design names, and with Reduce Motion
    /// none may run. `Spring` has no accessors for its period and damping,
    /// so they are compared through their debug output.
    #[gpui::test]
    fn springs_are_off_with_reduce_motion(cx: &mut TestAppContext) {
        let soft = format!("{:?}", spring_soft());
        let firm = format!("{:?}", spring_firm());
        assert!(
            soft.contains("350ms") && soft.contains("damping: 1.0"),
            "{soft}"
        );
        assert!(
            firm.contains("300ms") && firm.contains("damping: 0.9"),
            "{firm}"
        );
        cx.update(|cx| {
            cx.set_reduce_motion(false);
            assert!(springs_allowed(cx));
            cx.set_reduce_motion(true);
            assert!(!springs_allowed(cx));
        });
    }

    #[gpui::test]
    fn a_moment_runs_once_per_occasion(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.set_reduce_motion(false);
            let mut moment = Moment::new();
            moment.begin_unlock();
            for occasion in [Occasion::FirstStart, Occasion::Success, Occasion::Wake] {
                assert_eq!(
                    moment.may_run(occasion, Input::Pointer, cx),
                    Some(Token::Long.base()),
                    "{occasion:?} the first time"
                );
                for input in INPUTS {
                    assert_eq!(
                        moment.may_run(occasion, input, cx),
                        None,
                        "{occasion:?} again after {input:?}"
                    );
                }
            }

            // A moment that did not run, after a key press or with Reduce
            // Motion, is used up as well: Ferris showed its end at once.
            let mut moment = Moment::new();
            assert_eq!(
                moment.may_run(Occasion::FirstStart, Input::Keyboard, cx),
                None
            );
            assert_eq!(
                moment.may_run(Occasion::FirstStart, Input::Pointer, cx),
                None
            );
            cx.set_reduce_motion(true);
            assert_eq!(moment.may_run(Occasion::Success, Input::Pointer, cx), None);
            cx.set_reduce_motion(false);
            assert_eq!(moment.may_run(Occasion::Success, Input::Pointer, cx), None);
        });
    }

    #[gpui::test]
    fn the_wake_moment_runs_once_per_unlock(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.set_reduce_motion(false);
            let mut moment = Moment::new();
            assert_eq!(
                moment.may_run(Occasion::Wake, Input::System, cx),
                None,
                "no unlock yet"
            );
            assert!(
                moment
                    .may_run(Occasion::Success, Input::Pointer, cx)
                    .is_some()
            );
            for unlock in 1..=3 {
                moment.begin_unlock();
                assert_eq!(
                    moment.may_run(Occasion::Wake, Input::System, cx),
                    Some(Token::Long.base()),
                    "unlock {unlock}"
                );
                assert_eq!(
                    moment.may_run(Occasion::Wake, Input::System, cx),
                    None,
                    "a second time in unlock {unlock}"
                );
                assert_eq!(
                    moment.may_run(Occasion::Success, Input::Pointer, cx),
                    None,
                    "the success again after unlock {unlock}"
                );
            }
        });
    }

    #[gpui::test]
    fn the_wake_moment_runs_after_touch_id_but_not_after_return_in_the_password_field(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            cx.set_reduce_motion(false);
            let mut moment = Moment::new();
            // Return opened the Touch ID prompt; the unlock ends with the
            // prompt's success, which is no key press.
            moment.begin_unlock();
            assert_eq!(
                moment.may_run(Occasion::Wake, Input::System, cx),
                Some(Token::Long.base())
            );
            // The master password, sent with Return.
            moment.begin_unlock();
            assert_eq!(moment.may_run(Occasion::Wake, Input::Keyboard, cx), None);
            // Touch ID again, with Reduce Motion on.
            moment.begin_unlock();
            cx.set_reduce_motion(true);
            assert_eq!(moment.may_run(Occasion::Wake, Input::System, cx), None);
        });
    }

    #[gpui::test]
    fn a_shake_runs_once_and_ends_where_it_began(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_reduce_motion(false));
        // Also after Return, where other motions stay away.
        let shake = cx.update(|cx| Shake::begin(cx)).expect("a shake");
        let mut reached: Vec<f32> = Vec::new();
        for _ in 0..32 {
            reached.push(cx.update(|cx| shake.offset(cx)).expect("still shaking"));
            cx.executor().advance_clock(Duration::from_millis(10));
        }
        assert_eq!(reached[0], 0.0, "it does not jump");
        let turns = reached
            .windows(2)
            .filter(|pair| pair[0].signum() != pair[1].signum() && pair[1] != 0.0)
            .count();
        assert_eq!(turns, 5, "three swings to each side: {reached:?}");
        let farthest = |part: &[f32]| part.iter().fold(0.0_f32, |far, x| far.max(x.abs()));
        assert!((4.0..=Shake::REACH).contains(&farthest(&reached)));
        assert!(farthest(&reached[20..]) < farthest(&reached[..10]) / 2.0);
        // It rests, and does not begin again.
        for _ in 0..100 {
            assert_eq!(cx.update(|cx| shake.offset(cx)), None);
            cx.executor().advance_clock(Duration::from_millis(50));
        }
    }

    #[gpui::test]
    fn nothing_shakes_with_reduce_motion(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.set_reduce_motion(false);
            let shake = Shake::begin(cx).expect("a shake");
            cx.set_reduce_motion(true);
            assert_eq!(Shake::begin(cx), None);
            assert_eq!(shake.offset(cx), None, "one under way stops");
        });
    }

    /// The two calls that animate, built from pieces so that this file
    /// does not match them.
    const ANIMATIONS: [&str; 2] = [concat!("with_", "animation"), concat!("with_", "spring")];

    /// Each line of `code` that animates, as `file:line: text`.
    fn animations_in(file: &str, code: &str) -> Vec<String> {
        code.lines()
            .enumerate()
            .filter(|(_, line)| ANIMATIONS.iter().any(|call| line.contains(call)))
            .map(|(at, line)| format!("{file}:{}: {}", at + 1, line.trim()))
            .collect()
    }

    /// Outside `src/ui/ds/`, no code in `src/` calls `with_animation` or
    /// `with_spring`; `src/ui/ds/` itself is not scanned. Comments and inline
    /// test modules do not count, and neither do the files that only hold
    /// tests. A test that animates something outside the design system still
    /// goes through here.
    #[test]
    fn no_animation_outside_the_design_system() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let design_system = root.join("src/ui/ds");
        let mut files = Vec::new();
        probe::rust_files(&root.join("src"), &mut files);
        files.sort();
        let outside: Vec<_> = files
            .iter()
            .filter(|file| !file.starts_with(&design_system))
            .filter(|file| {
                let name = file.file_name().unwrap_or_default().to_string_lossy();
                name != "tests.rs" && !name.ends_with("_tests.rs")
            })
            .collect();
        assert!(outside.len() > 50, "the scan found {} files", outside.len());
        let found: Vec<String> = outside
            .iter()
            .flat_map(|file| {
                let source = std::fs::read_to_string(file).expect("read source");
                let name = file
                    .strip_prefix(root)
                    .unwrap_or(file)
                    .display()
                    .to_string();
                animations_in(&name, &probe::code_only(&source))
            })
            .collect();
        assert!(
            found.is_empty(),
            "animate through ui::ds::motion, not in place:\n{}",
            found.join("\n")
        );
        // The scan does see a call.
        let sample = format!("div().{}(id, animation, step)", ANIMATIONS[0]);
        assert_eq!(animations_in("sample.rs", &sample).len(), 1);
    }
}
