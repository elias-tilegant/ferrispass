//! The small display that floats over another app: a sign, what happened, what
//! helps, and at most two quiet buttons.
//!
//! A success is one line. Everything else has two: what happened in
//! `Headline`, and below it what helps in `Callout`. The sign stands on the
//! first line and the buttons in the middle of the height. The words wrap at
//! `WIDTH_HUD_MAX`, so the display is never wider than the quick access panel,
//! beside which it is seen.
//!
//! It draws no surface, no corner and no shadow, since those are the window's
//! ([`Hud::surface`] says which color). Nothing in it is copper and nothing has
//! a key: the keyboard stays with the app below.
//!
//! For VoiceOver it is an alert or a status, named after all it says. On a Mac
//! neither role is read out by itself, so the words are a live text as well.
//! While it counts down they stay the ones it began with.

use gpui::{
    App, ElementId, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px,
};

use super::Button;
use super::main_window::{Announcement, spoken};
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{MEDIUM, TextStyle, TextStyled as _, tabular_figures, u};

/// What the sign in front of the words stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudSign {
    Done,
    /// FerrisPass is about to type.
    Types,
    Failed,
}

#[derive(IntoElement)]
pub struct Hud {
    id: ElementId,
    sign: HudSign,
    what: SharedString,
    helps: Option<SharedString>,
    says: SharedString,
    buttons: Vec<Button>,
}

impl Hud {
    pub fn new(id: impl Into<ElementId>, sign: HudSign, what: impl Into<SharedString>) -> Self {
        let what = what.into();
        Self {
            id: id.into(),
            sign,
            says: what.clone(),
            what,
            helps: None,
            buttons: Vec::new(),
        }
    }

    /// The second line.
    pub fn helps(mut self, helps: Option<SharedString>) -> Self {
        self.helps = helps;
        self
    }

    /// What VoiceOver reads out by itself. It must not count down, or it is
    /// read again each second.
    pub fn says(mut self, says: impl Into<SharedString>) -> Self {
        self.says = says.into();
        self
    }

    /// One more button after the last. It gets the surface that fits here.
    pub fn button(mut self, button: Button) -> Self {
        self.buttons.push(button.floating());
        self
    }

    /// The color of what it lies on.
    pub fn surface(cx: &App) -> Hsla {
        cx.ds().colors.bg_elevated.hsla
    }
}

impl RenderOnce for Hud {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let (icon, ink) = match self.sign {
            HudSign::Done => (FpIcon::Check, colors.status_ok_text),
            HudSign::Types => (FpIcon::Keyboard, colors.text_secondary),
            HudSign::Failed => (FpIcon::StatusAttention, colors.status_attention_text),
        };
        let heard = Announcement::new("says", self.says);
        let (role, heard) = match self.sign {
            HudSign::Done | HudSign::Types => (Role::Status, heard),
            HudSign::Failed => (Role::Alert, heard.at_once()),
        };
        let name = match &self.helps {
            Some(helps) => format!("{} {helps}", self.what).into(),
            None => self.what.clone(),
        };
        let one_line = self.helps.is_none();
        let what = div()
            .debug_selector(|| "fp-hud-what".into())
            .map(|line| match one_line {
                true => line.text_style(TextStyle::Body).font_weight(MEDIUM),
                false => line.text_style(TextStyle::Headline),
            })
            .font_features(tabular_figures())
            .child(self.what);
        let helps = self.helps.map(|helps| {
            div()
                .debug_selector(|| "fp-hud-helps".into())
                .text_style(TextStyle::Callout)
                .text_color(colors.text_secondary.hsla)
                .child(helps)
        });
        let words = div()
            .debug_selector(|| "fp-hud-words".into())
            .flex()
            .flex_col()
            // The buttons stay where they are when a countdown gets shorter.
            .flex_grow(1.)
            .min_w(px(0.))
            .max_w(u(dimension::WIDTH_HUD_MAX))
            .child(what)
            .children(helps);
        let buttons = (!self.buttons.is_empty()).then(|| {
            div()
                .debug_selector(|| "fp-hud-buttons".into())
                .flex()
                .flex_none()
                .items_center()
                .gap(u(dimension::SPACE_8))
                .ml(u(dimension::SPACE_12))
                .children(self.buttons)
        });
        spoken(div().id(self.id).role(role).aria_label(name))
            .debug_selector(|| "fp-hud".into())
            .relative()
            .flex()
            .items_center()
            .map(|hud| match one_line {
                true => hud.gap(u(10.)).px(u(14.)).py(u(10.)),
                false => hud
                    .gap(u(dimension::SPACE_12))
                    .py(u(dimension::SPACE_12))
                    .pl(u(dimension::SPACE_16))
                    .pr(u(dimension::SPACE_12)),
            })
            .text_color(colors.text_primary.hsla)
            .child(
                div()
                    .debug_selector(|| "fp-hud-sign".into())
                    .flex_none()
                    .when(!one_line, |sign| sign.self_start())
                    .child(glyph(icon, IconSize::Standard16).text_color(ink.hsla)),
            )
            .child(words)
            .children(buttons)
            .child(heard)
    }
}

#[cfg(test)]
mod tests;
