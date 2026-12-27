//! A few choices that all stand there, and one of them holds.
//!
//! Such a group is one stop for Tab. The arrow keys, Home and End take the
//! choice beside the one that holds, and it applies at once, as a click does.
//! At the ends they do nothing, so an arrow may be held. For VoiceOver it is a
//! group of radio buttons, and the one that holds is the focused one.

use std::rc::Rc;

use gpui::{
    App, Div, ElementId, FocusHandle, InteractiveElement as _, KeyDownEvent, Keystroke, Role,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Window, accesskit,
    prelude::FluentBuilder as _,
};

use super::super::AccessibilityId;
use super::super::button::PRESSED_OPACITY;
use super::super::main_window::{keep_press, spoken};
use super::described;
use crate::ui::ds::aid::AidAction as _;

/// Runs with the place of the choice somebody takes.
pub(super) type ChooseHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// Which choice of `count` a key takes while the one at `at` holds.
fn taken(key: &Keystroke, at: usize, count: usize) -> Option<usize> {
    let held = key.modifiers;
    if held.platform || held.control || held.alt || held.shift || held.function {
        return None;
    }
    let last = count.checked_sub(1)?;
    let to = match key.key.as_str() {
        "up" | "left" => at.checked_sub(1)?,
        "down" | "right" => at + 1,
        "home" => 0,
        "end" => last,
        _ => return None,
    };
    (to <= last && to != at).then_some(to)
}

/// What a group of choices knows, whatever it looks like.
pub(super) struct Choices {
    pub id: ElementId,
    /// What is chosen here: "Text size".
    pub name: SharedString,
    pub about: Option<SharedString>,
    pub labels: Vec<SharedString>,
    pub chosen: usize,
    pub focus: Option<FocusHandle>,
    /// Draws the ring without the focus, for a picture of it.
    pub ringed: bool,
    pub accessibility_id: Option<AccessibilityId>,
    pub on_choose: Option<ChooseHandler>,
}

impl Choices {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            name: SharedString::default(),
            about: None,
            labels: Vec::new(),
            chosen: 0,
            focus: None,
            ringed: false,
            accessibility_id: None,
            on_choose: None,
        }
    }

    /// Whether anything can be chosen. A group nobody listens to is off.
    pub fn works(&self) -> bool {
        self.on_choose.is_some()
    }

    fn focus(&mut self, window: &mut Window, cx: &mut App) -> FocusHandle {
        let own = || {
            window
                .use_keyed_state((self.id.clone(), "focus"), cx, |_, cx| cx.focus_handle())
                .read(cx)
                .clone()
        };
        self.focus.get_or_insert_with(own).clone()
    }

    /// Whether the ring shows: for the keyboard only.
    pub fn shows_ring(&mut self, window: &mut Window, cx: &mut App) -> bool {
        let focused = self.focus(window, cx).is_focused(window);
        self.ringed || (focused && window.last_input_was_keyboard())
    }

    /// `body` as the choice at `at`.
    pub fn choice(
        &mut self,
        at: usize,
        body: Div,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<Div> {
        let focus = self.focus(window, cx);
        let holds = at == self.chosen;
        let node = body
            .id((self.id.clone(), SharedString::from(at.to_string())))
            .role(Role::RadioButton)
            .aria_label(self.labels[at].clone())
            .aria_position_in_set(at + 1)
            .aria_size_of_set(self.labels.len())
            .aria_toggled(if holds {
                accesskit::Toggled::True
            } else {
                accesskit::Toggled::False
            })
            .when(holds && focus.is_focused(window), |this| {
                this.aria_active_descendant()
            });
        spoken(node.when_some(self.on_choose.clone(), |this, choose| {
            let pressed = choose.clone();
            keep_press(this, focus)
                .cursor_pointer()
                .active(|style| style.opacity(PRESSED_OPACITY))
                .on_aid_action(accesskit::Action::Click, move |window, cx| {
                    pressed(at, window, cx)
                })
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    choose(at, window, cx)
                })
        }))
    }

    /// `body`, which holds the choices, as the group. Panics without a name,
    /// in every build.
    pub fn group(mut self, body: Div, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        assert!(!self.name.is_empty(), "a group of choices needs a name");
        let focus = self.focus(window, cx);
        let (at, count) = (self.chosen, self.labels.len());
        let node = body
            .id(self.id)
            .role(Role::RadioGroup)
            .aria_label(self.name)
            .when_some(
                described(self.about, self.on_choose.is_some()),
                |this, words| this.aria_description(words),
            )
            .when_some(self.accessibility_id, |this, id| id.apply(this))
            .track_focus(&focus.tab_stop(self.on_choose.is_some()));
        spoken(node).when_some(self.on_choose, |this, choose| {
            this.on_key_down(move |press: &KeyDownEvent, window, cx| {
                if let Some(to) = taken(&press.keystroke, at, count) {
                    cx.stop_propagation();
                    choose(to, window, cx);
                }
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The arrows stop at the ends, both pairs of them work, and a key with a
    /// modifier belongs to the window.
    #[test]
    fn the_arrows_take_the_choice_beside() {
        let to = |key: &str, at| {
            taken(
                &Keystroke::parse_with_os(key, gpui::OperatingSystem::Mac).expect("a key"),
                at,
                3,
            )
        };
        for (back, on) in [("left", "right"), ("up", "down")] {
            assert_eq!(to(on, 0), Some(1));
            assert_eq!(to(on, 2), None, "the end");
            assert_eq!(to(back, 2), Some(1));
            assert_eq!(to(back, 0), None, "the start");
        }
        assert_eq!(to("home", 2), Some(0));
        assert_eq!(to("home", 0), None, "it holds already");
        assert_eq!(to("end", 0), Some(2));
        for other in ["cmd-right", "alt-right", "ctrl-down", "space", "enter", "a"] {
            assert_eq!(to(other, 1), None, "{other}");
        }
        assert_eq!(
            taken(
                &Keystroke::parse_with_os("end", gpui::OperatingSystem::Mac).expect("a key"),
                0,
                0
            ),
            None
        );
    }
}
