//! A shortcut as keys on their caps.
//!
//! These are larger than a [`Keycap`](super::super::keycap::Keycap) beside a
//! verb, and in the color of text: here the keys are the value and not a hint.
//! A key with a name, such as the space bar, has a wider cap.

use gpui::{
    App, Div, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, SharedString,
    Styled as _, Window, div, px,
};

use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{MEDIUM, TextStyle, TextStyled as _, u};

/// Keys beside each other. They write no node: the field around them says
/// them in words.
#[derive(IntoElement)]
pub struct KeyCaps {
    keys: Vec<SharedString>,
    small: bool,
}

impl KeyCaps {
    /// One text for each cap: "⌃", "P", "Space".
    pub fn new(keys: impl IntoIterator<Item = impl Into<SharedString>>) -> Self {
        Self {
            keys: keys.into_iter().map(Into::into).collect(),
            small: false,
        }
    }

    /// Lower and quieter, for steps that are typed one after the other.
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    fn cap(&self, key: &SharedString, cx: &App) -> Div {
        let colors = cx.ds().colors;
        let (height, ink) = if self.small {
            (20., colors.text_secondary.hsla)
        } else {
            (22., colors.text_primary.hsla)
        };
        let has_a_name = key.chars().nth(1).is_some();
        let cap = div()
            .debug_selector(|| "fp-cap".into())
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .h(u(height))
            .min_w(u(height))
            .px(u(if has_a_name && !self.small {
                dimension::SPACE_8
            } else {
                5.
            }))
            .rounded(px(5.))
            .border_1()
            .border_color(colors.keycap_border.hsla)
            .bg(colors.keycap_bg.hsla)
            .whitespace_nowrap()
            .text_color(ink);
        let cap = if self.small {
            cap.text_style(TextStyle::Caption)
        } else {
            cap.text_style(TextStyle::Callout)
        };
        cap.font_weight(MEDIUM).child(key.clone())
    }
}

impl RenderOnce for KeyCaps {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        div()
            .debug_selector(|| "fp-caps".into())
            .flex()
            .flex_wrap()
            .gap(u(3.))
            .children(self.keys.iter().map(|key| self.cap(key, cx)))
    }
}
