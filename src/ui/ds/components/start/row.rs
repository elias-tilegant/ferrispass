//! A row with something to do at its end, "Show" or a switch, between two
//! hairlines, and the line that says what the window waits for.

use gpui::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, accesskit::Live, div,
    prelude::FluentBuilder as _, px,
};

use super::super::Switch;
use super::super::main_window::QuietVerb;
use super::super::main_window::nodes::{announced, spoken};
use super::choice::{lines, tile};
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::FpIcon;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, tabular_figures, u};

/// Between a row that stands alone and the main action.
const ALONE_BELOW: f32 = 18.;
/// And between one that comes first and the lead, with the room in it.
const FIRST_BELOW: f32 = dimension::SPACE_2;

#[derive(IntoElement)]
pub struct StartRow {
    icon: FpIcon,
    title: SharedString,
    text: SharedString,
    does: AnyElement,
    line_above: bool,
    below: f32,
}

impl StartRow {
    /// A row with a quiet verb, whose word ends where the page does.
    pub fn verb(
        icon: FpIcon,
        title: impl Into<SharedString>,
        text: impl Into<SharedString>,
        verb: QuietVerb,
    ) -> Self {
        let verb = div().mr(u(-QuietVerb::PADDING)).child(verb.ends_at_edge());
        Self::new(icon, title, text, verb)
    }

    /// A row with a switch, which has the same title as its name.
    pub fn switch(
        icon: FpIcon,
        title: impl Into<SharedString>,
        text: impl Into<SharedString>,
        switch: Switch,
    ) -> Self {
        Self::new(icon, title, text, switch.without_words())
    }

    fn new(
        icon: FpIcon,
        title: impl Into<SharedString>,
        text: impl Into<SharedString>,
        does: impl IntoElement,
    ) -> Self {
        Self {
            icon,
            title: title.into(),
            text: text.into(),
            does: does.into_any_element(),
            line_above: true,
            below: 0.,
        }
    }

    /// For a row that stands alone above the main action, and keeps away from
    /// it.
    pub fn alone(mut self) -> Self {
        self.line_above = false;
        self.below = ALONE_BELOW;
        self
    }

    /// For [`StartPage::first`](super::StartPage::first).
    pub fn first(mut self) -> Self {
        self.line_above = false;
        self.below = FIRST_BELOW;
        self
    }
}

impl RenderOnce for StartRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let line = cx.ds().colors.entry_line.hsla;
        let node = spoken(
            div()
                .id((gpui::ElementId::from("start-row"), self.title.clone()))
                .role(Role::Label)
                .aria_label(self.title.clone())
                .aria_value(self.text.clone()),
        )
        .absolute()
        .inset_0();
        div()
            .debug_selector(|| "fp-start-row".into())
            .relative()
            .flex_none()
            .w_full()
            .flex()
            .items_center()
            .gap(u(dimension::SPACE_12))
            .py(u(dimension::SPACE_12))
            .mb(u(self.below))
            .when(self.line_above, |row| row.border_t_1().border_color(line))
            .child(node)
            .child(tile(self.icon, false, cx))
            .child(lines(
                self.title.into_any_element(),
                Some(self.text.into_any_element()),
                cx,
            ))
            .child(div().flex_none().child(self.does))
    }
}

/// "Waiting for your sign-in", with how long it still can at the end.
#[derive(IntoElement)]
pub struct WaitingLine {
    waits: SharedString,
    left: SharedString,
}

impl WaitingLine {
    /// VoiceOver reads `waits` by itself and `left` only when it is moved
    /// there, since that one counts.
    pub fn new(waits: impl Into<SharedString>, left: impl Into<SharedString>) -> Self {
        Self {
            waits: waits.into(),
            left: left.into(),
        }
    }
}

impl RenderOnce for WaitingLine {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let waits = self.waits.clone();
        let left = (!self.left.is_empty()).then(|| {
            spoken(
                div()
                    .id("start-left")
                    .role(Role::Label)
                    .aria_value(self.left.clone()),
            )
            .flex_none()
            .text_style(TextStyle::Callout)
            .font_features(tabular_figures())
            .text_color(colors.text_secondary.hsla)
            .ends_at_edge()
            .child(self.left)
        });
        div()
            .debug_selector(|| "fp-start-waiting".into())
            .flex_none()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(u(dimension::SPACE_12))
            .py(u(dimension::SPACE_12))
            .border_y_1()
            .border_color(colors.entry_line.hsla)
            .child(announced(
                div()
                    .id("start-waits")
                    .flex_1()
                    .min_w(px(0.))
                    .text_style(TextStyle::Body)
                    .child(self.waits),
                waits,
                Live::Polite,
            ))
            .children(left)
    }
}
