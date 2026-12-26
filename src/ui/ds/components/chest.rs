//! The small chest: the one sign for open and shut in the main window.
//!
//! [`LockButton`] stands at the foot of the sidebar. Its lid is open while
//! FerrisPass is unlocked and shuts under the pointer, which is what a click
//! does to everything in it. A vault that is locked carries the shut chest,
//! [`FpIcon::ChestShut`], at the end of its row; the row says so in words,
//! since a sign alone says nothing to VoiceOver.
//!
//! [`Chest`] is the drawing by itself, for a control that brings its own
//! surface and focus ring. It has no node.
//!
//! The lid is a control and not a figure: it takes 120 ms, and after a key,
//! in the background, under a dialog and with Reduce Motion it is open.

use std::time::{Duration, Instant};

use gpui::{
    App, ClickEvent, DispatchPhase, Div, ElementId, Entity, Hitbox, HitboxBehavior, Hsla,
    InteractiveElement as _, IntoElement, MouseExitEvent, MouseMoveEvent, ParentElement as _,
    RenderOnce, SharedString, StatefulInteractiveElement as _, Styled as _, Window, canvas, div,
};
use gpui_component::tooltip::Tooltip;

use super::AccessibilityId;
use super::keycap::{keys_text, parse_keys};
use super::picture_button::PictureButton;
use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, Turned, glyph, glyph_turned};
use crate::ui::ds::motion::{self, Token, ease_out};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::u;

/// How far the lid stands open, in degrees.
const OPEN: f32 = 22.0;
/// Where it hangs, on the grid of the glyph.
const HINGE: (f32, f32) = (2.0, 8.25);
/// How long the lid takes, down and up again.
const SHUTS: Duration = Token::Micro.base();

/// Where the lid is, and where it goes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Lid {
    /// Whether the pointer is over it.
    over: bool,
    /// Whether it is shut, or on its way there.
    shut: bool,
    /// How far it was shut when it began to move.
    from: f32,
    began: Option<Instant>,
}

impl Lid {
    /// How far it is shut at `now`, from 0 to 1, and whether it moves.
    fn at(&self, now: Instant) -> (f32, bool) {
        let to = if self.shut { 1.0 } else { 0.0 };
        let elapsed = self.began.map(|began| now.saturating_duration_since(began));
        match elapsed {
            Some(elapsed) if elapsed < SHUTS => {
                let done = ease_out(elapsed.as_secs_f32() / SHUTS.as_secs_f32());
                (self.from + (to - self.from) * done, true)
            }
            _ => (to, false),
        }
    }

    /// Follows the pointer for the frame at `now`, from wherever it is.
    /// Where nothing may move it is open.
    fn follow(&mut self, may_move: bool, now: Instant) -> (f32, bool) {
        let shut = self.over && may_move;
        if shut != self.shut {
            self.from = self.at(now).0;
            self.shut = shut;
            self.began = Some(now);
        }
        if !may_move {
            self.began = None;
        }
        self.at(now)
    }
}

/// The chest at 16 points in the middle of a square of 28, the size of the
/// control it goes into. The pointer anywhere on that square shuts the lid.
///
/// `id` keeps where the lid is between two frames and reaches no node.
#[derive(IntoElement)]
pub struct Chest {
    id: ElementId,
    inks: Option<(Hsla, Hsla)>,
    frame: Option<f32>,
}

impl Chest {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            inks: None,
            frame: None,
        }
    }

    /// The colors at rest and under the pointer, for a surface on which the
    /// text of a quiet button does not read.
    pub fn inks(mut self, rest: Hsla, over: Hsla) -> Self {
        self.inks = Some((rest, over));
        self
    }

    /// The picture with the lid `shut` this far, from 0 to 1, which stays as
    /// it is.
    pub fn frame(mut self, shut: f32) -> Self {
        self.frame = Some(shut);
        self
    }
}

/// The chest with its lid open, as a sign for a new vault.
pub(super) fn open_chest(size: IconSize, ink: Hsla, window: &Window) -> Div {
    drawing(0.0, size, ink, window)
}

/// The two parts of the chest, the lid `shut` this far.
fn drawing(shut: f32, size: IconSize, ink: Hsla, window: &Window) -> Div {
    let lid = Turned {
        degrees: -OPEN * (1.0 - shut),
        around: HINGE,
        lift: 0.0,
    };
    div()
        .relative()
        .flex_none()
        .size(u(size.points()))
        .child(glyph(FpIcon::ChestBase, size).text_color(ink))
        .child(
            glyph_turned(FpIcon::ChestLid, size, lid, window)
                .absolute()
                .top_0()
                .left_0()
                .text_color(ink),
        )
}

/// Tells `lid` whether the pointer is on the square. The listeners belong to
/// the window, so the drawing has no element that GPUI writes a node for.
fn listen(lid: &Entity<Lid>, square: Hitbox, window: &mut Window) {
    let points = |lid: &Entity<Lid>, over: bool, cx: &mut App| {
        if lid.read(cx).over != over {
            lid.update(cx, |lid, cx| {
                lid.over = over;
                cx.notify();
            });
        }
    };
    window.on_mouse_event({
        let lid = lid.clone();
        move |_: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture {
                points(&lid, square.is_hovered(window), cx);
            }
        }
    });
    window.on_mouse_event({
        let lid = lid.clone();
        move |_: &MouseExitEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture {
                points(&lid, false, cx);
            }
        }
    });
}

impl RenderOnce for Chest {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let quiet = cx.ds().colors.button_quiet_text.hsla;
        let (rest, over) = self.inks.unwrap_or((quiet, quiet));
        let square = div()
            .debug_selector(|| "fp-chest".into())
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(u(dimension::HEIGHT_CONTROL));
        if let Some(shut) = self.frame {
            return square.child(drawing(shut, IconSize::Standard16, rest, window));
        }
        let lid = window.use_keyed_state((self.id, "lid"), cx, |_, _| Lid::default());
        let may_move = motion::may_move(window, cx);
        let now = cx.background_executor().now();
        let (shut, moves) = lid.update(cx, |lid, _| lid.follow(may_move, now));
        if moves {
            window.request_animation_frame();
        }
        #[cfg(test)]
        tests::note(shut);
        let ink = if lid.read(cx).shut { over } else { rest };
        square
            .child(drawing(shut, IconSize::Standard16, ink, window))
            .child(
                canvas(
                    |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |_, square, window, _| listen(&lid, square, window),
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
    }
}

/// The button that locks everything: the chest, 28 by 28. Its name is always
/// the same, so it is not for any other purpose.
#[derive(IntoElement)]
pub struct LockButton {
    button: PictureButton,
    inks: Option<(Hsla, Hsla)>,
    frame: Option<f32>,
}

impl LockButton {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            button: PictureButton::new(id.into(), tr!("action.lock_all.label")),
            inks: None,
            frame: None,
        }
    }

    /// The keys that do the same, a GPUI key string such as `cmd-l`. The
    /// tooltip shows them; the binding lives with the window.
    pub fn shortcut(mut self, keys: &str) -> Self {
        self.button.keys = parse_keys(keys);
        self
    }

    /// See [`Chest::inks`].
    pub fn inks(mut self, rest: Hsla, over: Hsla) -> Self {
        self.inks = Some((rest, over));
        self
    }

    /// See [`Chest::frame`].
    pub fn frame(mut self, shut: f32) -> Self {
        self.frame = Some(shut);
        self
    }

    pub fn accessibility_id(mut self, id: AccessibilityId) -> Self {
        self.button.accessibility_id = Some(id);
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.button.handles(handler);
        self
    }

    fn into_base(self, window: &mut Window, cx: &mut App) -> gpui_base::Button {
        let chest = Chest {
            id: self.button.id.clone(),
            inks: self.inks,
            frame: self.frame,
        };
        let tip = tip(&self.button);
        self.button
            .base(window, cx)
            .w(u(dimension::HEIGHT_CONTROL))
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .child(chest)
    }
}

/// The name and the keys behind it, as the tooltip says them.
fn tip(button: &PictureButton) -> SharedString {
    if button.keys.is_empty() {
        return button.name.clone();
    }
    format!("{} {}", button.name, keys_text(&button.keys)).into()
}

impl RenderOnce for LockButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.into_base(window, cx)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use gpui::{Modifiers, Role, TestAppContext, VisualTestContext, point, px};
    use gpui_component::WindowExt as _;

    use super::super::probe;
    use super::*;
    use crate::i18n::{Language, shown_in};

    thread_local! {
        /// How far the lid was shut in each frame.
        static DRAWN: RefCell<Vec<f32>> = const { RefCell::new(Vec::new()) };
    }

    pub(super) fn note(shut: f32) {
        DRAWN.with_borrow_mut(|drawn| drawn.push(shut));
    }

    fn drawn() -> Vec<f32> {
        DRAWN.take()
    }

    /// The button in the window in front.
    fn button(cx: &mut TestAppContext, clicks: Rc<Cell<usize>>) -> &mut VisualTestContext {
        cx.update(|cx| cx.set_reduce_motion(false));
        let cx = probe::window(cx, move |_, _| {
            let clicks = clicks.clone();
            LockButton::new("lock")
                .shortcut("cmd-l")
                .on_click(move |_, _, _| clicks.set(clicks.get() + 1))
                .into_any_element()
        });
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        point_at(cx, 300.0);
        drawn();
        cx
    }

    fn point_at(cx: &mut VisualTestContext, x: f32) {
        cx.simulate_mouse_move(point(px(x), px(14.0)), None, Modifiers::default());
        cx.run_until_parked();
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

    #[gpui::test]
    fn the_lid_shuts_under_the_pointer_and_opens_again(cx: &mut TestAppContext) {
        let cx = button(cx, Rc::default());
        point_at(cx, 14.0);
        for _ in 0..12 {
            assert!(next_frame(cx, 10) > 0, "it moves for 120 ms");
        }
        assert_eq!(next_frame(cx, 1), 0, "and then rests");
        let shuts = drawn();
        assert_eq!((shuts[0], shuts.last()), (0.0, Some(&1.0)));
        assert!(shuts.is_sorted(), "{shuts:?}");
        assert!(shuts[4] > 0.6, "fast at first: {shuts:?}");
        // The pointer moves on the button and rests: so does the lid. What
        // is drawn is the tooltip.
        point_at(cx, 16.0);
        for _ in 0..100 {
            assert_eq!(next_frame(cx, 16), 0);
        }
        assert!(drawn().iter().all(|shut| *shut == 1.0));
        // Leaving opens it, from wherever it is.
        point_at(cx, 300.0);
        next_frame(cx, 40);
        let halfway = *drawn().last().unwrap();
        assert!(0.0 < halfway && halfway < 1.0, "{halfway}");
        point_at(cx, 14.0);
        assert_eq!(drawn(), [halfway], "it turns back without a jump");
    }

    /// A key, the background, a dialog and Reduce Motion open the lid at
    /// once, and nothing moves for the pointer meanwhile.
    #[gpui::test]
    fn everything_else_leaves_the_lid_open(cx: &mut TestAppContext) {
        for reason in ["a key", "the background", "a dialog", "Reduce Motion"] {
            let cx = button(cx, Rc::default());
            point_at(cx, 14.0);
            next_frame(cx, 60);
            assert!(*drawn().last().unwrap() > 0.5, "{reason}");
            match reason {
                "a key" => cx.simulate_keystrokes("a"),
                "the background" => cx.deactivate_window(),
                "a dialog" => {
                    cx.update(|window, cx| window.open_dialog(cx, |dialog, _, _| dialog));
                }
                _ => cx.update(|_, cx| cx.set_reduce_motion(true)),
            }
            next_frame(cx, 1);
            assert_eq!(drawn().last(), Some(&0.0), "{reason}");
            if reason != "a key" {
                point_at(cx, 300.0);
                point_at(cx, 14.0);
                next_frame(cx, 60);
                let open = drawn().iter().all(|shut| *shut == 0.0);
                assert!(open, "{reason}");
            }
            cx.deactivate_window();
        }
    }

    /// VoiceOver reads what it does, in both languages, and the keys.
    #[gpui::test]
    fn the_chest_is_called_lock_everything(cx: &mut TestAppContext) {
        let (role, node) = probe::in_frame(cx, |window, cx| {
            let base = LockButton::new("lock")
                .shortcut("cmd-l")
                .accessibility_id(AccessibilityId::new("sidebar", "lock", 0))
                .into_base(window, cx);
            probe::node(RenderOnce::render(base, window, cx))
        });
        assert_eq!(role, Some(Role::Button));
        assert_eq!(node.label(), Some("Lock everything"));
        shown_in::with(Language::German, || {
            let button = LockButton::new("lock").button;
            assert_eq!(button.name, "Alles sperren");
        });
        assert_eq!(node.keyboard_shortcut(), Some("⌘L"));
        assert_eq!(node.author_id(), Some("fp.sidebar.lock.0"));
        let button = LockButton::new("lock").shortcut("cmd-l").button;
        assert_eq!(tip(&button), "Lock everything ⌘L");
    }

    /// The drawing by itself is decoration, and the button around it is the
    /// one node there is.
    #[gpui::test]
    fn the_drawing_has_no_node(cx: &mut TestAppContext) {
        let (id, role) = probe::in_frame(cx, |window, cx| {
            let chest = RenderOnce::render(Chest::new("chest"), window, cx).into_element();
            (gpui::Element::id(&chest), probe::node_of(&chest).0)
        });
        assert_eq!((id, role), (None, None));
        let cx = button(cx, Rc::default());
        let nodes = cx.update(|window, _| gpui_base::test_support::snapshots(window));
        assert_eq!(nodes.len(), 1, "{nodes:?}");
    }

    #[gpui::test]
    fn a_click_locks_once(cx: &mut TestAppContext) {
        let clicks: Rc<Cell<usize>> = Rc::default();
        let cx = button(cx, clicks.clone());
        cx.simulate_click(point(px(14.0), px(14.0)), Modifiers::default());
        assert_eq!(clicks.get(), 1);
        cx.simulate_keystrokes("space");
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse_with_os("space", gpui::OperatingSystem::Mac).unwrap(),
        });
        assert_eq!(clicks.get(), 2, "Space presses it as well");
    }
}
