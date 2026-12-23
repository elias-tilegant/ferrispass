//! The field that has a shortcut and listens for another one.
//!
//! A click, Space or Return on it makes it listen. It does not hear the keys
//! itself: while it listens, whoever keeps the shortcuts takes every key
//! before the window sees it, Escape and Cmd-W as well, and tells the field
//! what to show.

use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, ElementId, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div, prelude::FluentBuilder as _, px,
};

use super::super::AccessibilityId;
use super::super::button::{ClickHandler, PRESSED_OPACITY};
use super::super::main_window::{Announcement, Press, Tool, outside_ring, spoken};
use super::KeyCaps;
use super::row::OptionControl;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::FpIcon;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// The least width of a field that listens, in points, so that it does not
/// jump with the words.
const LISTENS: f32 = 166.;

/// What the field shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecorderShows {
    /// The keys that hold.
    Keys(Vec<SharedString>),
    /// It waits for keys and says so: "Press the new keys".
    Listening(SharedString),
    /// Keys it does not take. It still listens.
    Refused(Vec<SharedString>),
    /// There is none: "No shortcut".
    Nothing(SharedString),
}

/// A shortcut in a field.
#[derive(IntoElement)]
pub struct Recorder {
    press: Press,
    shows: RecorderShows,
    remove: Option<(SharedString, ClickHandler)>,
    ringed: bool,
}

impl Recorder {
    /// `name` is what VoiceOver reads, with the keys as words: "Change
    /// shortcut, Control Option Command P".
    pub fn new(
        id: impl Into<ElementId>,
        shows: RecorderShows,
        name: impl Into<SharedString>,
    ) -> Self {
        Self {
            press: Press::new(id, name),
            shows,
            remove: None,
            ringed: false,
        }
    }

    /// Runs when somebody wants another shortcut, or none after all while the
    /// field listens.
    pub fn on_record(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.press.handler = Some(Rc::new(handler));
        self
    }

    /// A tool at the end that takes the shortcut away, with its name.
    pub fn on_remove(
        mut self,
        name: impl Into<SharedString>,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.remove = Some((name.into(), Rc::new(handler)));
        self
    }

    /// See [`Toggle::focus_handle`](super::Toggle::focus_handle).
    pub fn focus_handle(mut self, focus: FocusHandle) -> Self {
        self.press = self.press.focus(Some(focus));
        self
    }

    /// Draws the focus ring without the focus, for a picture of it.
    pub fn ringed(mut self, ringed: bool) -> Self {
        self.ringed = ringed;
        self
    }

    pub fn accessibility_id(mut self, id: AccessibilityId) -> Self {
        self.press = self.press.identified(id);
        self
    }
}

impl OptionControl for Recorder {
    const LINE: f32 = dimension::HEIGHT_CONTROL_LG;

    fn called(mut self, _: &SharedString, about: Option<&SharedString>) -> Self {
        self.press.description = about.cloned();
        self
    }
}

impl RenderOnce for Recorder {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let id = self.press.id.clone();
        let hover = colors.bg_entry_hover.hsla;
        let presses = self.press.handler.is_some();
        // Under what the field shows and beside its tool: VoiceOver finds no
        // button inside of another.
        let surface = div()
            .absolute()
            .inset_0()
            .rounded(px(dimension::RADIUS_MD - 1.))
            .when(presses, |this| this.hover(move |style| style.bg(hover)));
        let (surface, focused) = self.press.make(surface, window, cx);
        let surface = spoken(surface).when(presses, |this| {
            this.active(|style| style.opacity(PRESSED_OPACITY))
        });
        let words = |words: SharedString| {
            div()
                .text_color(colors.text_secondary.hsla)
                .child(words)
                .into_any_element()
        };
        let caps = |keys: Vec<SharedString>| KeyCaps::new(keys).into_any_element();
        let (left, right) = (5., if self.remove.is_some() { 4. } else { 5. });
        // The padding is measured from the edge, and the border is inside of it.
        type Look = (Vec<AnyElement>, f32, f32, bool, bool);
        let (shows, left, right, listens, refused): Look = match self.shows {
            RecorderShows::Keys(keys) => (vec![caps(keys)], left, right, false, false),
            RecorderShows::Nothing(says) => (vec![words(says)], 11., 11., false, false),
            RecorderShows::Listening(says) => {
                let heard = Announcement::new((id.clone(), "listens"), says.clone());
                let shown = vec![words(says), heard.into_any_element()];
                (shown, 11., 11., true, false)
            }
            RecorderShows::Refused(keys) => {
                let caret = div()
                    .debug_selector(|| "fp-recorder-caret".into())
                    .flex_none()
                    .w(px(1.5))
                    .h(u(18.))
                    .bg(colors.text_primary.hsla);
                let shown = vec![caps(keys), caret.into_any_element()];
                (shown, 5., 9., true, true)
            }
        };
        let remove = self.remove.filter(|_| !listens).map(|(name, handler)| {
            Tool::new((id, "remove"), FpIcon::Close, name)
                .in_field()
                .on_click(move |event, window, cx| handler(event, window, cx))
        });
        let ring = if refused {
            Some(colors.status_danger_text.hsla)
        } else {
            (listens || focused || self.ringed).then_some(colors.focus_ring.hsla)
        };
        div()
            .debug_selector(|| "fp-recorder".into())
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .h(u(dimension::HEIGHT_CONTROL_LG))
            .when(listens && !refused, |this| this.min_w(u(LISTENS)))
            .rounded(px(dimension::RADIUS_MD))
            .border_1()
            .border_color(if listens {
                colors.border_control.hsla.opacity(0.)
            } else {
                colors.border_control.hsla
            })
            .bg(colors.bg_entry.hsla)
            .whitespace_nowrap()
            .text_style(TextStyle::Body)
            .child(surface)
            .child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .pl(u(left - 1.))
                    .pr(u(right - 1.))
                    .gap(u(dimension::SPACE_4))
                    .children(shows)
                    .children(remove.map(|tool| div().ml(u(dimension::SPACE_2)).child(tool))),
            )
            .children(ring.map(|color| {
                // The border is inside of the field and the ring around it.
                div()
                    .absolute()
                    .top(px(-1.))
                    .left(px(-1.))
                    .right(px(-1.))
                    .bottom(px(-1.))
                    .child(outside_ring(color, Some(dimension::RADIUS_MD)))
            }))
    }
}
