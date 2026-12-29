//! What the two buttons whose picture moves share: the chest that locks and
//! the die that rolls. They look and behave like the quiet kind of
//! [`Button`](super::Button), which takes a glyph that lies still.

use std::rc::Rc;

use gpui::{
    App, ClickEvent, ElementId, InteractiveElement as _, Keystroke, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, accesskit,
    prelude::FluentBuilder as _, px,
};

use super::AccessibilityId;
use super::button::{ClickHandler, PRESSED_OPACITY, voiceover_press};
use super::focus_ring::{Outline, keyboard_focus_ring};
use super::keycap::keys_text;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::aid::AidAction as _;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::u;

pub(super) struct PictureButton {
    pub(super) id: ElementId,
    /// What VoiceOver reads. The picture says nothing.
    pub(super) name: SharedString,
    pub(super) keys: Vec<Keystroke>,
    pub(super) accessibility_id: Option<AccessibilityId>,
    pub(super) on_click: Option<ClickHandler>,
}

impl PictureButton {
    /// Panics on an empty name, in every build, as the button does.
    pub(super) fn new(id: ElementId, name: SharedString) -> Self {
        assert!(!name.is_empty(), "a button needs a name");
        Self {
            id,
            name,
            keys: Vec::new(),
            accessibility_id: None,
            on_click: None,
        }
    }

    pub(super) fn handles(
        &mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) {
        self.on_click = Some(Rc::new(handler));
    }

    /// The button without its content: 28 high, and as wide as that is.
    pub(super) fn base(self, window: &mut Window, cx: &mut App) -> gpui_base::Button {
        let focus = window
            .use_keyed_state((self.id.clone(), "focus"), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let ring = keyboard_focus_ring(focus.is_focused(window), Outline::Rounded, window, cx);
        let colors = cx.ds().colors;
        let (text, hover) = (
            colors.button_quiet_text.hsla,
            colors.button_quiet_hover_bg.hsla,
        );
        let keys = (!self.keys.is_empty()).then(|| keys_text(&self.keys));
        gpui_base::Button::new(self.id)
            .role(Role::Button)
            .accessibility_label(self.name)
            .track_focus(&focus)
            .when_some(self.accessibility_id, |this, id| id.apply(this))
            .when_some(keys, |this, keys| this.aria_keyshortcuts(keys))
            .when_some(self.on_click, |this, handler| {
                this.on_aid_action(accesskit::Action::Click, voiceover_press(handler.clone()))
                    .on_click(move |event, window, cx| handler(event, window, cx))
            })
            .relative()
            .flex_none()
            .h(u(dimension::HEIGHT_CONTROL))
            .rounded(px(dimension::RADIUS_MD))
            .text_color(text)
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .active(|style| style.opacity(PRESSED_OPACITY))
            .children(ring)
    }
}
