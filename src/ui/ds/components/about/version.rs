//! The version, which can be copied for a report: as a button under the name,
//! and as a line on the page about reports.
//!
//! "Copied" stands in the place of the words that were pressed for as long as
//! the window says so. It is the same button all the time, so the keyboard
//! stays on it.

use std::rc::Rc;

use gpui::{
    App, ClickEvent, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px,
};

use super::super::button::{ClickHandler, PRESSED_OPACITY};
use super::super::main_window::control::{Press, outside_ring};
use super::super::main_window::nodes::spoken;
use super::super::main_window::{QuietVerb, VerbTone};
use super::row::hairline;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, tabular_figures, u};

/// "Version 1.0" with the sign for copying.
#[derive(IntoElement)]
pub struct VersionButton {
    id: ElementId,
    version: SharedString,
    copies: SharedString,
    copied: Option<SharedString>,
    handler: Option<ClickHandler>,
}

impl VersionButton {
    /// `copies` is what VoiceOver reads after the version: what a press does.
    pub fn new(
        id: impl Into<ElementId>,
        version: impl Into<SharedString>,
        copies: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            version: version.into(),
            copies: copies.into(),
            copied: None,
            handler: None,
        }
    }

    /// Stands there instead of the version while it is something.
    pub fn copied(mut self, copied: Option<SharedString>) -> Self {
        self.copied = copied;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.handler = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for VersionButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let hover = colors.bg_entry_hover.hsla;
        let (words, sign, ink) = match self.copied {
            Some(copied) => (copied, FpIcon::Check, colors.status_ok_text.hsla),
            None => (
                self.version.clone(),
                FpIcon::Copy,
                colors.text_secondary.hsla,
            ),
        };
        let button = div()
            .debug_selector(|| "fp-about-version".into())
            .relative()
            .flex()
            .items_center()
            .gap(u(dimension::SPACE_6))
            .h(u(dimension::HEIGHT_CONTROL))
            .px(u(dimension::SPACE_8))
            .rounded(px(dimension::RADIUS_MD))
            .hover(move |style| style.bg(hover))
            .text_style(TextStyle::RowTitle)
            .font_features(tabular_figures())
            .child(words)
            .child(glyph(sign, IconSize::Standard16).text_color(ink));
        let mut press = Press::new(self.id, self.version).handler(self.handler);
        press.description = Some(self.copies);
        let (button, ringed) = press.make(button, window, cx);
        let ring = colors.focus_ring.hsla;
        spoken(button.active(|style| style.opacity(PRESSED_OPACITY)))
            .children(ringed.then(|| outside_ring(ring, Some(dimension::RADIUS_MD))))
    }
}

/// "FerrisPass 1.0, macOS 27.2" between two hairlines, with what it is good
/// for and the verb that copies it.
#[derive(IntoElement)]
pub struct VersionLine {
    id: ElementId,
    version: SharedString,
    helps: SharedString,
    copy: SharedString,
    copied: Option<SharedString>,
    handler: Option<ClickHandler>,
}

impl VersionLine {
    pub fn new(
        id: impl Into<ElementId>,
        version: impl Into<SharedString>,
        helps: impl Into<SharedString>,
        copy: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            version: version.into(),
            helps: helps.into(),
            copy: copy.into(),
            copied: None,
            handler: None,
        }
    }

    /// Stands there instead of the verb while it is something.
    pub fn copied(mut self, copied: Option<SharedString>) -> Self {
        self.copied = copied;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.handler = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for VersionLine {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let line = colors.entry_line.hsla;
        let verb = match self.copied {
            Some(copied) => QuietVerb::new((self.id.clone(), "copy"), copied).done(),
            None => QuietVerb::new((self.id.clone(), "copy"), self.copy),
        };
        let verb = verb
            .tone(VerbTone::Primary)
            .description(self.version.clone())
            .when_some(self.handler, |verb, handler| {
                verb.on_click(move |click, window, cx| handler(click, window, cx))
            });
        let words = spoken(
            div()
                .id(self.id)
                .role(Role::Label)
                .aria_label(self.version.clone())
                .aria_value(self.helps.clone()),
        )
        .flex_1()
        .min_w(px(0.))
        .child(
            div()
                .debug_selector(|| "fp-about-version-line".into())
                .text_style(TextStyle::Headline)
                .line_height(u(TextStyle::Body.line_height()))
                .font_features(tabular_figures())
                .child(self.version),
        )
        .child(
            div()
                .pt(u(1.))
                .text_style(TextStyle::Callout)
                .text_color(colors.text_secondary.hsla)
                .child(self.helps),
        );
        div()
            .flex_none()
            .pt(u(18.))
            .child(hairline(line))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(10.))
                    .py(u(11.))
                    .child(words)
                    // Its word ends where the hairline does.
                    .child(
                        div()
                            .flex_none()
                            .mr(u(-QuietVerb::PADDING))
                            .child(verb.ends_at_edge()),
                    ),
            )
            .child(hairline(line))
    }
}
