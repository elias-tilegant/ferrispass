//! The search line: the head of the quick panel, a search field over the
//! panel's full width, 54 points high, with a magnifier and no box.
//!
//! The panel is one search with its results, and it opens to be typed into,
//! so its field has neither an edge nor a focus ring: the caret shows where
//! the keyboard is. A line of one pixel closes it off from the results. The
//! copper thread lies on that line while a copy counts down, so it needs no
//! room of its own and nothing moves when it shows.
//!
//! [`search_frame`] is the line without its field. The locked panel puts its
//! own field into the same frame, so that the magnifier, the text and the
//! line stay where they are when the vault opens.

use gpui::{
    App, Div, ElementId, Entity, FocusHandle, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, SharedString, Styled, Window, div, prelude::FluentBuilder as _,
    px,
};
use gpui_component::input::{Input, InputState};
use gpui_component::{FocusableExt as _, Icon};

use super::{AccessibilityId, CopyThread, InputKeys as _, OneLine};
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::FpIcon;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// The size of the magnifier, in points.
const GLYPH: f32 = 18.0;

/// How far the drawing of the magnifier stands inside its own square, in
/// points. The square goes that much further left, so that what one sees
/// begins where the tiles and the bar's text begin.
const GLYPH_INSET: f32 = 1.5;

/// The line that closes the search off, in pixels.
const LINE: f32 = 1.0;

/// `content` in the frame of the search line, after the magnifier, with
/// `thread` on the line under it.
pub fn search_frame(content: impl IntoElement, thread: Option<CopyThread>, cx: &App) -> Div {
    let colors = cx.ds().colors;
    div()
        .debug_selector(|| "fp-search-line".into())
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .gap(u(dimension::SPACE_12))
        .w_full()
        .h(u(dimension::HEIGHT_PANEL_SEARCH))
        .px(u(dimension::SPACE_16))
        .child(
            div()
                .debug_selector(|| "fp-search-line-glyph".into())
                .flex_none()
                .ml(-u(GLYPH_INSET))
                .child(
                    Icon::new(FpIcon::Search)
                        .size(u(GLYPH))
                        .text_color(colors.text_secondary.hsla),
                ),
        )
        .child(
            div()
                .debug_selector(|| "fp-search-line-text".into())
                .flex_1()
                .min_w(px(0.))
                .child(content),
        )
        .child(
            div()
                .debug_selector(|| "fp-search-line-edge".into())
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .h(px(LINE))
                .bg(colors.border_separator.hsla),
        )
        .children(thread.map(|thread| div().absolute().left_0().right_0().bottom_0().child(thread)))
}

/// A search field in the frame of the search line. The text lives in the
/// Kit's `InputState`, which the screen owns.
#[derive(IntoElement)]
pub struct SearchLine {
    id: ElementId,
    state: Entity<InputState>,
    name: SharedString,
    thread: Option<CopyThread>,
    accessibility_id: Option<AccessibilityId>,
}

impl SearchLine {
    /// `name` is the field's name for VoiceOver; nothing on the screen shows
    /// it. Panics if it is empty, in every build.
    pub fn new(
        id: impl Into<ElementId>,
        state: &Entity<InputState>,
        name: impl Into<SharedString>,
    ) -> Self {
        let name = name.into();
        assert!(!name.is_empty(), "a search field needs a name");
        Self {
            id: id.into(),
            state: state.clone(),
            name,
            thread: None,
            accessibility_id: None,
        }
    }

    /// The thread that shows how long a copy is still on the clipboard, on
    /// the line under the field.
    pub fn thread(mut self, thread: CopyThread) -> Self {
        self.thread = Some(thread);
        self
    }

    pub fn accessibility_id(mut self, id: AccessibilityId) -> Self {
        self.accessibility_id = Some(id);
        self
    }

    /// The focus handle of the Kit input, which holds keyboard focus while
    /// someone types in the field.
    pub(super) fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.state.focus_handle(cx)
    }

    /// The strip of the thread that takes a click, the one node in the line
    /// besides the Kit input's.
    #[cfg(test)]
    pub(super) fn strip(&self) -> Option<gpui::Stateful<Div>> {
        self.thread.as_ref().and_then(CopyThread::strip)
    }

    /// The Kit input without its box, named and sized for this line.
    fn input(&self) -> Input {
        let input = Input::new(&self.state)
            .id((self.id.clone(), "input"))
            .aria_label(self.name.clone())
            .appearance(false)
            .bordered(false)
            .focus_ring(false)
            .when_some(self.accessibility_id.as_ref(), |input, id| {
                id.apply_to_input(input)
            });
        // `Input::h` sets the height of a multi-line field only; the style
        // sets it for this one. As high as the line, so that a click
        // anywhere in it puts the caret there.
        Styled::h(input, u(dimension::HEIGHT_PANEL_SEARCH))
            .px_0()
            .text_style(TextStyle::Search)
    }
}

impl RenderOnce for SearchLine {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let input = div()
            .keys_of_one_line(&self.state, OneLine::Words)
            .child(self.input());
        search_frame(input, self.thread, cx)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui::{AppContext as _, TestAppContext};

    use super::super::{ThreadState, probe};
    use super::*;
    use crate::ui::ds::tokens::TEXT_SIZE_STANDARD;

    fn text(value: &'static str) -> SharedString {
        SharedString::new_static(value)
    }

    /// The line is 54 points high with the thread and without it, and the
    /// thread lies on its lower edge, over the hairline.
    #[gpui::test]
    fn the_thread_lies_on_the_line_and_takes_no_room(cx: &mut TestAppContext) {
        let running = ThreadState::Running {
            share: 1.,
            seconds: 10,
        };
        for state in [None, Some(ThreadState::Idle), Some(running)] {
            let cx = probe::window(cx, move |window, cx| {
                window.set_rem_size(px(TEXT_SIZE_STANDARD));
                let input = cx.new(|cx| InputState::new(window, cx));
                let line = SearchLine::new("search", &input, text("Search"));
                let line = match state {
                    Some(state) => {
                        line.thread(CopyThread::new("thread", state).on_clear(|_, _, _| {}))
                    }
                    None => line,
                };
                div().w(px(400.)).child(line).into_any_element()
            });
            let line = cx.debug_bounds("fp-search-line").expect("the line");
            assert_eq!(line.size.height, px(dimension::HEIGHT_PANEL_SEARCH));
            let edge = cx.debug_bounds("fp-search-line-edge").expect("the edge");
            assert_eq!(edge.bottom(), line.bottom());
            if state == Some(running) {
                let thread = cx.debug_bounds("fp-copy-thread-line").expect("the thread");
                assert_eq!(thread.bottom(), line.bottom(), "on the line");
                assert_eq!(thread.left(), line.left());
            }
        }
    }

    /// The field has its name, a caret and no box: the frame draws neither an
    /// edge around it nor a ring.
    #[gpui::test]
    fn the_field_takes_the_keyboard_without_a_ring(cx: &mut TestAppContext) {
        let kept: Rc<RefCell<Option<Entity<InputState>>>> = Rc::default();
        let made = kept.clone();
        let cx = probe::window(cx, move |window, cx| {
            let state = made
                .borrow_mut()
                .get_or_insert_with(|| cx.new(|cx| InputState::new(window, cx)))
                .clone();
            div()
                .w(px(400.))
                .child(SearchLine::new("search", &state, text("Search")))
                .into_any_element()
        });
        let state = kept.borrow().clone().expect("drawn");
        cx.simulate_keystrokes("tab");
        cx.update(|window, cx| {
            let focus = state.focus_handle(cx);
            window.focus(&focus, cx);
        });
        cx.simulate_keystrokes("n h p");
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(cx.update(|_, cx| state.read(cx).value()).as_ref(), "nhp");
        assert!(cx.debug_bounds("fp-focus-ring").is_none(), "no ring");
    }

    #[gpui::test]
    #[should_panic(expected = "a search field needs a name")]
    fn a_search_line_needs_a_name_in_every_build(cx: &mut TestAppContext) {
        probe::in_frame(cx, |window, cx| {
            let state = cx.new(|cx| InputState::new(window, cx));
            let _ = SearchLine::new("search", &state, SharedString::default());
        });
    }
}
