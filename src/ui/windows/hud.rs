//! The small display that floats over another app and says what became of
//! typing into it, or what is left to do there. The main window is behind that
//! app then.
//!
//! 1. It never takes the keyboard and never makes FerrisPass the active app.
//!    It is a panel that does not activate its app, opened without the focus
//!    ([`window_options`]), and `platform::floating` keeps a click from making
//!    it key. A window for which that cannot be done is closed unseen. It has
//!    no keys: Escape stays with the app in front.
//! 2. There is at most one. Each typing is a [`Run`]: [`begin`] takes away what
//!    the display says about the one before, and what an older run still has to
//!    say is not shown any more. A timer of an older one changes nothing.
//! 3. A success goes by itself. A failure stays until a click or the next
//!    typing, until quick access opens or a window of FerrisPass comes to the
//!    front, which is what most of them ask for ([`put_away`]), or until a
//!    lock, which takes it away at once ([`close`]).
//! 4. A click counts only if the press began [`QUESTION_RESTS`] after the words
//!    were on the screen. Before that it was meant for the app below.
//! 5. A countdown types only while it is the newest run ([`is_newest`]). So its
//!    button calls all of it off, and so do the next typing and a lock. A click
//!    that comes once the typing has begun does nothing: half a password in a
//!    field is worse than all of it, and what became of it is said.
//! 6. While the main window is in front, what became of typing is said there.
//!    A countdown moves here as soon as another window is in front.
//! 7. What it says is a [`Said`], which has no room for anything out of a
//!    vault or for the title of a window.
//! 8. What is left to do stays until it can't be done any more, or until a
//!    click ([`password_to_paste`]). The app it is about takes a while to start, and a
//!    window of FerrisPass may be in front until then, so none of them takes
//!    it away.
//!
//! [`QUESTION_RESTS`]: crate::ui::vm::question::QUESTION_RESTS

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, App, AppContext as _, Bounds, ClickEvent, Context, Global,
    InteractiveElement as _, IntoElement, MouseDownEvent, ParentElement as _, Pixels, Render,
    SharedString, Size, Styled as _, WeakEntity, Window, WindowBackgroundAppearance, WindowBounds,
    WindowKind, WindowOptions, div, px, size,
};
use gpui_component::Root;

use crate::app::actions;
use crate::app::services::clipboard::ClipboardService;
use crate::app::services::settings::SettingsStore;
use crate::autotype::CancellationToken;
use crate::platform::floating;
use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::components::hud::Hud;
use crate::ui::ds::motion::HOLD_HUD_SUCCESS;
use crate::ui::ds::tokens::{TEXT_SIZE_STANDARD, dimension};
use crate::ui::vm::hud::{Help, Said};
use crate::ui::vm::question::Question;
use crate::ui::vm::settings::Page;
use crate::ui::windows::in_turn::in_turn;
use crate::ui::windows::input;
use crate::ui::windows::panel;
use crate::ui::windows::press::Presses;
use crate::ui::windows::settings::{self, Place};

mod sheet;
#[cfg(test)]
mod tests;

pub use sheet::{HudSheet, Press};

/// How far it stands above the Dock, in points.
const ABOVE: f32 = dimension::SPACE_24;

/// The room it is laid out in, in points at text size 13, before anybody knows
/// how much it takes.
const ROOM: (f32, f32) = (dimension::WIDTH_PANEL, 320.);

/// How often a countdown looks at the time, and at which window is in front.
const TICK: Duration = Duration::from_millis(100);

/// One typing, from the shortcut to its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run(u64);

#[derive(Default)]
struct Display {
    newest: u64,
    /// The run of the last countdown there was.
    counted: u64,
    /// When that one ends, or has ended.
    counts_until: Option<Instant>,
    /// What a window that is still to come will say. It takes the words as it
    /// is made, so these are the newest until then.
    coming: Option<(Run, Said)>,
    /// How often a window was asked for.
    asked: u64,
    shown: Option<Shown>,
}

struct Shown {
    window: AnyWindowHandle,
    view: WeakEntity<HudView>,
}

impl Global for Display {}

/// Somebody wants something typed. What the display says about an older run
/// goes, and nothing more is heard of that one.
pub fn begin(cx: &mut App) -> Run {
    close(cx);
    Run(cx.global::<Display>().newest)
}

/// Says `said` about `run`, in the place of what is there. Nothing happens if
/// another run has begun since, or everything was locked.
pub fn say(run: Run, said: Said, cx: &mut App) {
    if !is_newest(run, cx) {
        return;
    }
    let goes_by_itself = !said.is_a_failure();
    show(run, said, cx);
    if goes_by_itself {
        cx.spawn(async move |cx| {
            cx.background_executor().timer(HOLD_HUD_SUCCESS).await;
            cx.update(|cx| close_after(run, cx));
        })
        .detach();
    }
}

/// A password that SAP GUI asks for was just copied. That is said over SAP GUI,
/// which comes to the front, for as long as a launch file with a password would
/// be there, and no longer than that copy is: ⌘V would paste another one.
pub fn password_to_paste(cx: &mut App) {
    let settings = SettingsStore::handle(cx).read(cx).get();
    let lasts = Duration::from_secs(settings.launch_cleanup_secs_clamped().into());
    let service = ClipboardService::handle(cx);
    let copy = service.read(cx).mark();
    let is_there = move |cx: &App| {
        let service = service.read(cx);
        service.copy_is_current() && !service.copied_since(copy)
    };
    remind(Said::PasswordToPaste, lasts, is_there, cx);
}

/// Another sign-in begins. ⌘V is not for that one.
pub fn nothing_to_paste(cx: &mut App) {
    if says(cx) == Some(Said::PasswordToPaste) {
        close(cx);
    }
}

/// What the display says, or will as soon as it is there.
fn says(cx: &mut App) -> Option<Said> {
    let display = cx.default_global::<Display>();
    if let Some((_, said)) = &display.coming {
        return Some(said.clone());
    }
    let view = display.shown.as_ref()?.view.upgrade()?;
    Some(view.read(cx).said.clone())
}

/// Says what is left to do in another app, for `lasts` and only while `holds`.
/// What is said about a typing before it goes.
fn remind(said: Said, lasts: Duration, holds: impl Fn(&App) -> bool + 'static, cx: &mut App) {
    let run = begin(cx);
    let ends = cx.background_executor().now() + lasts;
    show(run, said, cx);
    cx.spawn(async move |cx| {
        while cx.update(|cx| {
            let is_said = is_newest(run, cx) && says(cx).is_some();
            let goes_on = is_said && cx.background_executor().now() < ends && holds(cx);
            if !goes_on {
                close_after(run, cx);
            }
            goes_on
        }) {
            cx.background_executor().timer(TICK).await;
        }
    })
    .detach();
}

/// Counts down to a typing that begins in `lasts`, unless `cancellation` ends
/// it. Whoever types then asks [`is_newest`] first. The display is there only
/// while the main window is not in front, which has said the same as the
/// countdown began.
pub fn count_down(lasts: Duration, cancellation: CancellationToken, cx: &mut App) -> Run {
    let run = begin(cx);
    let ends = cx.background_executor().now() + lasts;
    let display = cx.global_mut::<Display>();
    display.counted = run.0;
    display.counts_until = Some(ends);
    cx.spawn(async move |cx| {
        while cx.update(|cx| counts(run, ends, &cancellation, cx)) {
            cx.background_executor().timer(TICK).await;
        }
    })
    .detach();
    run
}

/// One look at the time. False once there is nothing more to count.
fn counts(run: Run, ends: Instant, cancellation: &CancellationToken, cx: &mut App) -> bool {
    if !is_newest(run, cx) {
        return false;
    }
    let left = ends.saturating_duration_since(cx.background_executor().now());
    if left.is_zero() || cancellation.is_cancelled() {
        // It is still the newest: what became of it is said next.
        put_away(cx);
        return false;
    }
    if the_main_window_is_in_front(cx) {
        put_away(cx);
        return true;
    }
    let said = Said::Starts(left.as_secs() + u64::from(left.subsec_nanos() > 0));
    let display = cx.global_mut::<Display>();
    if let Some((_, words)) = &mut display.coming {
        // One more would call this one off, and a window that takes longer than
        // a tick would never come.
        *words = said;
        return true;
    }
    match display.shown.as_ref().map(|shown| shown.view.clone()) {
        Some(view) => {
            let _ = view.update(cx, |view, cx| {
                if view.said != said {
                    view.said = said;
                    cx.notify();
                }
            });
        }
        None => show(run, said, cx),
    }
    true
}

fn the_main_window_is_in_front(cx: &mut App) -> bool {
    actions::real_main_window(cx).is_some_and(|main| {
        main.update(cx, |_, window, _| window.is_window_active())
            .unwrap_or(false)
    })
}

/// Takes the display away, and nothing more is heard of any run there was.
/// A lock comes here.
pub(crate) fn close(cx: &mut App) {
    put_away(cx);
    cx.default_global::<Display>().newest += 1;
}

/// A click on a button of the display, for the tests of whoever uses it.
#[cfg(test)]
pub(crate) fn press_for_test(press: Press, cx: &mut App) {
    let run = Run(cx.default_global::<Display>().newest);
    carry_out(run, press, cx);
}

/// What the display says, for the tests of whoever has it say something.
#[cfg(test)]
pub(crate) fn said_for_test(cx: &App) -> Option<Said> {
    let shown = cx.try_global::<Display>()?.shown.as_ref()?;
    Some(shown.view.upgrade()?.read(cx).said.clone())
}

fn close_after(run: Run, cx: &mut App) {
    if is_newest(run, cx) {
        close(cx);
    }
}

/// Whether nothing has taken the place of `run` and nobody has ended it.
pub fn is_newest(run: Run, cx: &App) -> bool {
    cx.try_global::<Display>()
        .is_some_and(|display| display.newest == run.0)
}

/// Whether no other countdown has begun since `run`, which was one. Then what
/// the main window says about a countdown is still about this one.
pub fn is_the_last_countdown(run: Run, cx: &App) -> bool {
    cx.try_global::<Display>()
        .is_some_and(|display| display.counted == run.0)
}

/// Whether a countdown runs that nobody has called off. So long the shortcut
/// means something without an entry too: a press of it ends the countdown.
pub fn counts_down(cx: &App) -> bool {
    let now = cx.background_executor().now();
    cx.try_global::<Display>().is_some_and(|display| {
        display.newest == display.counted && display.counts_until.is_some_and(|ends| now < ends)
    })
}

/// Takes the display away. What it was about goes on, and can still be told
/// how it ended.
pub(crate) fn put_away(cx: &mut App) {
    let display = cx.default_global::<Display>();
    display.coming = None;
    if let Some(shown) = display.shown.take() {
        remove(shown.window, cx);
    }
}

/// Somebody went to a window of FerrisPass: to do what the display asks for, or
/// they see there what it says. A countdown stays beside a window that tells
/// nothing about it, with its button, and what is left to do in another app
/// beside every one.
pub(crate) fn a_window_came_to_the_front(cx: &mut App) {
    let stays = match says(cx) {
        Some(Said::Starts(_)) => !the_main_window_is_in_front(cx),
        Some(Said::PasswordToPaste) => true,
        Some(Said::Typed | Said::Not(_)) | None => false,
    };
    if !stays {
        put_away(cx);
    }
}

/// Closes a window for good. The next one must not be mistaken for it.
fn remove(window: AnyWindowHandle, cx: &mut App) {
    let _ = window.update(cx, |_, window, _| {
        floating::name(window, "");
        window.remove_window();
    });
}

/// A panel over the app in front that takes neither the keyboard nor the
/// focus. It is made off the screen, and AppKit gives it its corners, its
/// hairline and its shadow, as it does for quick access
/// ([`panel::window_options`]).
pub fn window_options(cx: &App) -> WindowOptions {
    let scale = cx.ds().text_size / TEXT_SIZE_STANDARD;
    let room = size(px(ROOM.0 * scale), px(ROOM.1 * scale));
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, room, cx))),
        titlebar: None,
        window_background: WindowBackgroundAppearance::Opaque,
        focus: false,
        show: false,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        ..WindowOptions::default()
    }
}

fn show(run: Run, said: Said, cx: &mut App) {
    put_away(cx);
    let display = cx.global_mut::<Display>();
    display.coming = Some((run, said));
    display.asked += 1;
    let asked = display.asked;
    in_turn(cx, async move |cx| {
        // It was called off, or a window that was on its way took the words.
        if cx.update(|cx| cx.global::<Display>().coming.is_none()) {
            return;
        }
        let title = tr!("hud.window");
        let named = title.clone();
        let options = cx.update(|cx| window_options(cx));
        let opened = cx.open_window(options, move |window, cx| {
            let Some((run, said)) = cx.global_mut::<Display>().coming.take() else {
                // Called off just now. It goes again unseen, below.
                let nothing = cx.new(|_| gpui::EmptyView);
                return cx.new(|cx| Root::new(nothing, window, cx));
            };
            floating::name(window, &named);
            // The first picture is the one that is measured.
            window.set_rem_size(px(cx.ds().text_size));
            let view = cx.new(|_| HudView::new(run, said));
            cx.global_mut::<Display>().shown = Some(Shown {
                window: window.window_handle(),
                view: view.downgrade(),
            });
            cx.new(|cx| Root::new(view, window, cx))
        });
        let window = match opened.await {
            Ok(window) => AnyWindowHandle::from(window),
            Err(error) => {
                crate::app::did_not_open(&error);
                return cx.update(|cx| {
                    let display = cx.global_mut::<Display>();
                    // Words that came since then have a window of their own.
                    if display.asked == asked {
                        display.coming = None;
                    }
                });
            }
        };
        // AppKit is asked while the app is free.
        let shown = cx.update(|cx| {
            let shown = cx.global::<Display>().shown.as_ref();
            let view = shown.filter(|shown| shown.window == window)?.view.clone();
            let takes = view.upgrade()?.read(cx).takes.get();
            Some((view, takes))
        });
        let Some((view, takes)) = shown else {
            return cx.update(|cx| remove(window, cx));
        };
        let takes = takes.map(|side| f64::from(f32::from(side).ceil()));
        let there = floating::show(&title, takes, f64::from(ABOVE));
        cx.update(|cx| {
            if there {
                let now = cx.background_executor().now();
                let _ = view.update(cx, |view, _| {
                    view.asked.question_drawn(now);
                    view.wide = view.takes.get().width;
                });
            } else {
                // It stays noted, so that a countdown does not try again.
                remove(window, cx);
            }
        });
    });
}

/// Carries out a click on a button about `run`.
fn carry_out(run: Run, press: Press, cx: &mut App) {
    if !is_newest(run, cx) {
        return;
    }
    close(cx);
    match press {
        Press::Ok | Press::Cancel => {}
        // One that is open already stays open.
        Press::Help(Help::QuickAccess) => panel::open(cx),
        Press::Help(Help::Settings) => {
            settings::open(Some(Place::App(Page::Quick)), cx);
        }
    }
}

struct HudView {
    run: Run,
    said: Said,
    /// What VoiceOver hears. A countdown is told once, as it began.
    heard: SharedString,
    /// Since when the words are on the screen. The answer is a click.
    asked: Question<Run>,
    presses: Presses<()>,
    /// How much room the words and the buttons take.
    takes: Rc<Cell<Size<Pixels>>>,
    /// How wide the window is, once it is there. "1 second" takes less room
    /// than "3 seconds", and the button must not move.
    wide: Pixels,
}

impl HudView {
    fn new(run: Run, said: Said) -> Self {
        Self {
            run,
            heard: said.whole(),
            said,
            asked: Question::new(run),
            presses: Presses::default(),
            takes: Rc::default(),
            wide: px(0.),
        }
    }

    fn pressed(&mut self, press: Press, event: &ClickEvent, cx: &mut Context<Self>) {
        let began = self.presses.began(event, cx.background_executor().now());
        let run = self.run;
        if self.asked.is_answered_by(&run, began.at) {
            // The window is not free to be closed while it hears the click.
            cx.defer(move |cx| carry_out(run, press, cx));
        }
    }
}

impl Render for HudView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.weak_entity();
        let sheet = HudSheet::new(self.said.clone(), move |press, event, _, cx| {
            let _ = view.update(cx, |view, cx| view.pressed(press, event, cx));
        });
        let takes = self.takes.clone();
        // Opaque and filled to its edges, as quick access: macOS cuts the
        // corners. What it takes is measured, and the window made as large.
        div()
            .id("display")
            .relative()
            .size_full()
            .bg(Hud::surface(cx))
            .child(input::pointer_activity())
            .capture_any_mouse_down(cx.listener(|view, event: &MouseDownEvent, _, cx| {
                let now = cx.background_executor().now();
                view.presses.mouse_down(event, now, None);
            }))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .min_w(self.wide)
                    .max_w_full()
                    .on_children_prepainted(move |children, _, _| {
                        if let Some(sheet) = children.first() {
                            takes.set(sheet.size);
                        }
                    })
                    .child(sheet.heard(self.heard.clone())),
            )
    }
}
