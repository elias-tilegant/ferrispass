//! Where a file from Finder is let go.
//!
//! On the page for an existing vault the area says what to do. While a file
//! is held over the window it covers any page that has no vault yet, and says
//! what letting go does and to which file.

use gpui::{
    App, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, SharedString,
    Styled as _, Window, div, px,
};

use super::super::main_window::nodes::spoken;
use super::page::text;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// The dashed edge at rest, in pixels.
const DASHED: f32 = 1.5;

#[derive(IntoElement)]
pub struct DropArea {
    title: SharedString,
    text: Option<SharedString>,
    held: bool,
}

impl DropArea {
    pub fn new(title: impl Into<SharedString>, text: Option<impl Into<SharedString>>) -> Self {
        Self {
            title: title.into(),
            text: text.map(Into::into),
            held: false,
        }
    }

    /// A file is held over it.
    pub fn held(mut self) -> Self {
        self.held = true;
        self
    }
}

impl RenderOnce for DropArea {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let says = match &self.text {
            Some(text) => format!("{}. {text}", self.title).into(),
            None => self.title.clone(),
        };
        let area = spoken(text("start-drop", &says))
            .debug_selector(|| "fp-drop-area".into())
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .rounded(px(dimension::RADIUS_LG))
            .px(u(dimension::SPACE_16))
            .text_center();
        let area = if self.held {
            area.border_2()
                .border_color(colors.focus_ring.hsla)
                .bg(colors.bg_selected.hsla)
        } else {
            area.border(px(DASHED))
                .border_dashed()
                .border_color(colors.border_control.hsla)
        };
        let ink = if self.held {
            colors.text_primary.hsla
        } else {
            colors.text_secondary.hsla
        };
        area.child(glyph(FpIcon::File, IconSize::Drop32).text_color(ink))
            .child(
                div()
                    .mt(u(dimension::SPACE_12))
                    .text_style(TextStyle::Headline)
                    .child(self.title),
            )
            .children(self.text.map(|text| {
                div()
                    .mt(u(dimension::SPACE_4))
                    .w_full()
                    .truncate()
                    .text_style(TextStyle::Callout)
                    .text_color(colors.text_secondary.hsla)
                    .child(text)
            }))
    }
}
