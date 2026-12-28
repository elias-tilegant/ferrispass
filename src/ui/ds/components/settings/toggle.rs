//! The switch of an option, which is on or off.
//!
//! [`Switch`](super::super::Switch) is the same one with its words beside it.
//! Here they stand at the other end of the row. The track grows with the text.
//! What is off has an edge and a thumb that show on any ground, which the
//! switch of the GPUI Kit has not, so it is drawn here. A switch that is on has
//! the color of text and never copper.

use std::rc::Rc;

use gpui::{
    App, ClickEvent, ElementId, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, accesskit, div, prelude::FluentBuilder as _, px,
};

use gpui_base::TestSupportExt as _;

use super::super::AccessibilityId;
use super::super::button::PRESSED_OPACITY;
use super::super::main_window::{Press, outside_ring, spoken};
use super::described;
use super::moving::{Passage, time};
use super::row::OptionControl;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::motion::{Input, Token, input_of};
use crate::ui::ds::typography::u;

/// The track, in points.
const TRACK: (f32, f32) = (36., 20.);
/// The thumb when it is off and when it is on, and its distance from the
/// edge.
const THUMB: [(f32, f32); 2] = [(14., 3.), (16., 2.)];

/// Opacity of a switch nobody can turn.
const OFF: f32 = 0.45;

type FlipHandler = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// On or off. The page owns the value: the handler gets the one asked for.
#[derive(IntoElement)]
pub struct Toggle {
    id: ElementId,
    name: Option<SharedString>,
    about: Option<SharedString>,
    on: bool,
    focus: Option<FocusHandle>,
    leaves_the_focus: bool,
    ringed: bool,
    accessibility_id: Option<AccessibilityId>,
    on_flip: Option<FlipHandler>,
}

impl Toggle {
    pub fn new(id: impl Into<ElementId>, on: bool) -> Self {
        Self {
            id: id.into(),
            name: None,
            about: None,
            on,
            focus: None,
            leaves_the_focus: false,
            ringed: false,
            accessibility_id: None,
            on_flip: None,
        }
    }

    /// What VoiceOver reads, where the name of the row does not say it alone:
    /// "Touch ID for Personal" beside a row that says "Personal".
    pub fn name(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// The focus handle of the caller, who brings the focus back to it after
    /// something it asked.
    pub fn focus_handle(mut self, focus: FocusHandle) -> Self {
        self.focus = Some(focus);
        self
    }

    /// A click turns the switch and leaves the keyboard where it is: beside a
    /// field, somebody goes on typing after it. Tab comes to the switch all the
    /// same.
    pub fn leaves_the_focus(mut self) -> Self {
        self.leaves_the_focus = true;
        self
    }

    /// Draws the focus ring without the focus, for a picture of it.
    pub fn ringed(mut self, ringed: bool) -> Self {
        self.ringed = ringed;
        self
    }

    pub fn accessibility_id(mut self, id: AccessibilityId) -> Self {
        self.accessibility_id = Some(id);
        self
    }

    /// Gets the value a click, Space, Return or VoiceOver asks for. Without a
    /// handler nobody can turn the switch, and it looks like it.
    pub fn on_flip(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_flip = Some(Rc::new(handler));
        self
    }
}

impl OptionControl for Toggle {
    fn called(mut self, name: &SharedString, about: Option<&SharedString>) -> Self {
        self.name.get_or_insert_with(|| name.clone());
        self.about = about.cloned();
        self
    }
}

impl RenderOnce for Toggle {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let on = self.on;
        let works = self.on_flip.is_some();
        let now = cx.background_executor().now();
        let slides = time(Token::Micro, window, cx);
        let thumb =
            window.use_keyed_state((self.id.clone(), "thumb"), cx, |_, _| Passage::resting(on));
        let (at, moves) = thumb.update(cx, |thumb, _| thumb.follow(on, slides, now));
        if moves {
            window.request_animation_frame();
        }
        let between = |off: f32, on: f32| off + (on - off) * at;
        let [(small, near), (large, far)] = THUMB;
        let side = between(small, large);
        let left = between(near, TRACK.0 - far - large);
        let mut press = Press::new(self.id, self.name.unwrap_or_default()).acts_as(Role::Switch);
        press.description = described(self.about, works);
        press.focus = self.focus;
        press.leaves_the_focus = self.leaves_the_focus;
        let focus = press.focus_or_own(window, cx);
        press.accessibility_id = self.accessibility_id;
        press.handler = self.on_flip.map(|flip| {
            Rc::new(
                move |click: &ClickEvent, window: &mut Window, cx: &mut App| {
                    if input_of(click) == Input::Pointer {
                        thumb.update(cx, |thumb, _| thumb.click());
                    }
                    flip(!on, window, cx)
                },
            ) as Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>
        });
        let (edge, over) = (colors.switch_off_ring.hsla, colors.text_secondary.hsla);
        let group = "fp-toggle";
        let track = div()
            .debug_selector(|| "fp-toggle".into())
            .group(group)
            .relative()
            .flex_none()
            .w(u(TRACK.0))
            .h(u(TRACK.1))
            .rounded_full()
            .map(|this| {
                if on {
                    this.bg(colors.switch_on_bg.hsla)
                } else {
                    this.bg(colors.switch_off_track.hsla).child(
                        div()
                            .debug_selector(|| "fp-switch-edge".into())
                            .absolute()
                            .inset_0()
                            .rounded_full()
                            .border_1()
                            .border_color(edge)
                            .when(works, |this| {
                                this.group_hover(group, move |style| style.border_color(over))
                            }),
                    )
                }
            })
            .child(
                div()
                    .debug_selector(|| "fp-toggle-thumb".into())
                    .absolute()
                    .top(u((TRACK.1 - side) / 2.))
                    .left(u(left))
                    .size(u(side))
                    .rounded_full()
                    .map(|this| {
                        if on {
                            this.bg(colors.switch_thumb.hsla)
                        } else {
                            this.bg(edge).when(works, |this| {
                                this.group_hover(group, move |style| style.bg(over))
                            })
                        }
                    }),
            );
        let (track, ringed) = press.make(track, window, cx);
        spoken(track.aria_toggled(if on {
            accesskit::Toggled::True
        } else {
            accesskit::Toggled::False
        }))
        .when(works, |this| {
            this.active(|style| style.opacity(PRESSED_OPACITY))
        })
        .when(!works, |this| this.opacity(OFF))
        .children((ringed || self.ringed).then(|| outside_ring(colors.focus_ring.hsla, None)))
        .min_w(px(0.))
        // The tests of a screen find the node through this, and whether it has
        // the focus. In the app it is the plain element.
        .test_support()
        .track_focus(&focus.tab_stop(works))
    }
}
