//! The copper thread: how long the copy FerrisPass made is still on the
//! clipboard.
//!
//! A line of 2 points under a search field. Its width is the share of the
//! time that is left, from the left, in `clipboard_thread`. Once the copy is
//! cleared the whole line stands in `clipboard_thread_end` for a moment, and
//! without a copy there is nothing. In the quick panel it lies on the line
//! that closes the search off, so nothing under it moves.
//!
//! The thread only draws what it is told, [`ThreadState`]. The time comes
//! from `CopyClock` in `src/app/services/copy_clock.rs`, which also keeps the
//! number of redraws down. The end color switches and does not fade: a fade
//! would draw at the rate of the display.
//!
//! The line never stands alone: the bar says the seconds in words and has
//! the button that clears the copy. A click on the thread clears it too, in
//! a strip a little higher than the line. For VoiceOver the running thread
//! is a button named with the seconds left; it is no stop for Tab, since the
//! button in the bar is.

use std::rc::Rc;

use gpui::{
    App, ClickEvent, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, Role, Stateful, StatefulInteractiveElement as _, Styled as _, Window, accesskit,
    div, prelude::FluentBuilder as _, px, relative,
};

use super::button::{ClickHandler, voiceover_press};
use crate::tp;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::aid::AidAction as _;
use crate::ui::ds::tokens::dimension;

/// How far the strip that takes a click reaches above and below the line,
/// in pixels.
const REACH: f32 = 3.0;

/// What the thread shows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum ThreadState {
    /// Nothing copied, or nothing that will be cleared.
    #[default]
    Idle,
    /// A copy counts down: the share of its time that is left, from 1 down
    /// to 0, and the seconds, rounded up.
    Running { share: f32, seconds: u64 },
    /// The copy was just cleared.
    Cleared,
}

/// The line that shows the time a copy has left.
#[derive(IntoElement)]
pub struct CopyThread {
    id: ElementId,
    state: ThreadState,
    on_clear: Option<ClickHandler>,
}

impl CopyThread {
    pub fn new(id: impl Into<ElementId>, state: ThreadState) -> Self {
        Self {
            id: id.into(),
            state,
            on_clear: None,
        }
    }

    /// Runs for a click on the running thread and for VoiceOver's press. The
    /// handler clears the copy; the thread does not.
    pub fn on_clear(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_clear = Some(Rc::new(handler));
        self
    }

    /// The strip around the line that takes the click, the one node of the
    /// thread.
    pub(super) fn strip(&self) -> Option<Stateful<Div>> {
        let ThreadState::Running { seconds, .. } = self.state else {
            return None;
        };
        let handler = self.on_clear.clone()?;
        let seconds = usize::try_from(seconds).unwrap_or(usize::MAX);
        Some(
            div()
                .id(self.id.clone())
                .debug_selector(|| "fp-copy-thread-strip".into())
                .role(Role::Button)
                .aria_label(tp!("a11y.copy_thread", seconds))
                .absolute()
                .left_0()
                .right_0()
                .top(px(-REACH))
                .bottom(px(-REACH))
                .cursor_pointer()
                .on_aid_action(accesskit::Action::Click, voiceover_press(handler.clone()))
                .on_click(move |event, window, cx| handler(event, window, cx)),
        )
    }
}

impl RenderOnce for CopyThread {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let line = match self.state {
            ThreadState::Idle => None,
            ThreadState::Running { share, .. } => {
                Some((share.clamp(0., 1.), colors.clipboard_thread.hsla))
            }
            ThreadState::Cleared => Some((1., colors.clipboard_thread_end.hsla)),
        };
        div()
            .debug_selector(|| "fp-copy-thread".into())
            .relative()
            .flex_none()
            .w_full()
            .h(px(dimension::STROKE_THREAD))
            .when_some(line, |this, (share, color)| {
                this.child(
                    div()
                        .debug_selector(|| "fp-copy-thread-line".into())
                        .h_full()
                        .w(relative(share))
                        .bg(color),
                )
            })
            .children(self.strip())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use gpui::{Modifiers, TestAppContext};

    use super::super::probe;
    use super::*;

    const HALF: ThreadState = ThreadState::Running {
        share: 0.5,
        seconds: 7,
    };

    fn thread(state: ThreadState) -> CopyThread {
        CopyThread::new("thread", state).on_clear(|_, _, _| {})
    }

    /// The line is 2 pixels high and as wide as the share of the time that
    /// is left; the thread keeps its room in every state, so nothing below
    /// it moves.
    #[gpui::test]
    fn the_line_is_as_long_as_the_time_left(cx: &mut TestAppContext) {
        for (state, share) in [
            (ThreadState::Idle, None),
            (HALF, Some(0.5)),
            (ThreadState::Cleared, Some(1.)),
        ] {
            let cx = probe::window(cx, move |_, _| {
                div().w(px(400.)).child(thread(state)).into_any_element()
            });
            let room = cx.debug_bounds("fp-copy-thread").expect("the thread");
            assert_eq!(room.size.height, px(2.), "{state:?}");
            let line = cx.debug_bounds("fp-copy-thread-line");
            assert_eq!(
                line.map(|line| line.size.width / room.size.width),
                share,
                "{state:?}"
            );
            if let Some(line) = line {
                assert_eq!(line.size.height, px(2.));
                assert_eq!(line.origin, room.origin, "from the left");
            }
        }
    }

    /// While it runs the thread is a button named with the seconds left. In
    /// the other states, and without a handler, it writes no node.
    #[gpui::test]
    fn the_running_thread_is_a_button_that_names_the_seconds(cx: &mut TestAppContext) {
        let (running, last, silent) = probe::in_frame(cx, |_, _| {
            let read = |state| probe::node(thread(state).strip().expect("a button"));
            let silent = [
                thread(ThreadState::Idle).strip().is_none(),
                thread(ThreadState::Cleared).strip().is_none(),
                CopyThread::new("thread", HALF).strip().is_none(),
            ];
            let last = ThreadState::Running {
                share: 0.1,
                seconds: 1,
            };
            (read(HALF), read(last), silent)
        });
        assert_eq!(running.0, Some(Role::Button));
        assert_eq!(
            running.1.label(),
            Some("The clipboard is cleared in 7 seconds. Press to clear it now.")
        );
        assert_eq!(
            last.1.label(),
            Some("The clipboard is cleared in 1 second. Press to clear it now.")
        );
        assert_eq!(silent, [true; 3]);
    }

    /// A click clears the copy, also a little beside the thin line and where
    /// the line has already run out.
    #[gpui::test]
    fn a_click_on_the_thread_clears(cx: &mut TestAppContext) {
        let clears = Rc::new(Cell::new(0));
        let count = clears.clone();
        let cx = probe::window(cx, move |_, _| {
            let count = count.clone();
            div()
                .pt(px(20.))
                .w(px(400.))
                .child(
                    CopyThread::new("thread", HALF)
                        .on_clear(move |_, _, _| count.set(count.get() + 1)),
                )
                .into_any_element()
        });
        let room = cx.debug_bounds("fp-copy-thread").expect("the thread");
        for (x, y) in [(10., 1.), (390., -3.), (390., 4.)] {
            cx.simulate_click(room.origin + gpui::point(px(x), px(y)), Modifiers::none());
        }
        assert_eq!(clears.get(), 3);
        cx.simulate_click(
            room.origin + gpui::point(px(10.), px(12.)),
            Modifiers::none(),
        );
        assert_eq!(clears.get(), 3, "not beyond the strip");
    }

    /// The thread draws what it is told and asks for no frame of its own.
    #[test]
    fn the_thread_animates_nothing() {
        for call in [
            "with_animation(",
            "with_spring(",
            "request_animation_frame(",
            "timer(",
        ] {
            let found = probe::calls_in("copy_thread.rs", call);
            assert!(found.is_empty(), "{found:#?}");
        }
    }
}
