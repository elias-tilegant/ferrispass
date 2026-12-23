//! The look of the app, chosen from three small windows.
//!
//! They are drawn from the colors of both looks, and each keeps its own
//! whatever look the app has at the time. The one that follows the Mac shows
//! both, one half of each.

use std::rc::Rc;

use gpui::{
    App, Div, ElementId, FocusHandle, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, SharedString, Styled as _, Window, div,
    prelude::FluentBuilder as _, px, relative,
};

use super::super::AccessibilityId;
use super::super::main_window::outside_ring;
use super::choices::Choices;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::{ColorSet, DARK, LIGHT, dimension};
use crate::ui::ds::typography::{MEDIUM, TextStyle, TextStyled as _, u};

/// A small window, in points: its height, and the corners in pixels.
const HEIGHT: f32 = 74.;
const RADIUS: f32 = 9.;

/// Where the dark half begins in the window that has both, in points: right
/// after the list.
const HALF: f32 = 66.;

/// The ring of the one that holds is this far from it, in pixels.
const AWAY: f32 = 2.;

/// The three looks in their order: as the Mac, light, dark.
#[derive(IntoElement)]
pub struct LookPicker {
    choices: Choices,
}

impl LookPicker {
    /// `name` is what VoiceOver calls the group, `labels` the words under the
    /// windows, and `chosen` the place of the look that holds.
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        labels: [SharedString; 3],
        chosen: usize,
    ) -> Self {
        let mut choices = Choices::new(id);
        choices.name = name.into();
        choices.labels = labels.into();
        choices.chosen = chosen;
        Self { choices }
    }

    /// See [`Toggle::focus_handle`](super::Toggle::focus_handle).
    pub fn focus_handle(mut self, focus: FocusHandle) -> Self {
        self.choices.focus = Some(focus);
        self
    }

    /// Draws the focus ring without the focus, for a picture of it.
    pub fn ringed(mut self, ringed: bool) -> Self {
        self.choices.ringed = ringed;
        self
    }

    pub fn accessibility_id(mut self, id: AccessibilityId) -> Self {
        self.choices.accessibility_id = Some(id);
        self
    }

    /// Runs with the place of the look somebody takes.
    pub fn on_choose(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.choices.on_choose = Some(Rc::new(handler));
        self
    }
}

/// A bar in place of words.
fn bar(height: f32, radius: f32, color: Hsla) -> Div {
    div()
        .flex_none()
        .w_full()
        .h(u(height))
        .rounded(px(radius))
        .bg(color)
}

/// The ground with the sidebar and the list, in `colors`.
fn left(colors: &'static ColorSet, corner: bool) -> [Div; 2] {
    let quiet = if std::ptr::eq(colors, &LIGHT) {
        0.32
    } else {
        0.3
    };
    let place = colors.ground_text_secondary.hsla.opacity(quiet);
    let sidebar = div()
        .flex()
        .flex_col()
        .flex_none()
        .w(u(36.))
        .pt(u(10.))
        .pl(u(6.))
        .pr(u(5.))
        .gap(u(5.))
        .child(bar(4., 2., place).w(relative(0.8)))
        .child(bar(4., 2., colors.ground_selected.hsla))
        .child(bar(4., 2., place).w(relative(0.8)));
    let title = words_in(colors);
    let list = div()
        .flex()
        .flex_col()
        .flex_none()
        .w(u(30.))
        .h_full()
        .px(u(4.))
        .py(u(7.))
        .gap(u(4.))
        .when(corner, |this| this.rounded_l(px(5.)))
        .bg(colors.bg_window.hsla)
        .child(bar(6., 2., title.opacity(0.55)))
        .child(bar(6., 2., colors.bg_selected.hsla))
        .child(bar(6., 2., title.opacity(0.55)))
        .child(bar(6., 2., title.opacity(0.55)));
    [sidebar, list]
}

/// A bar for words on the sheet.
fn words_in(colors: &'static ColorSet) -> Hsla {
    if std::ptr::eq(colors, &LIGHT) {
        colors.keycap_border.hsla
    } else {
        colors.border_control.hsla.opacity(0.45)
    }
}

/// The entry, in `colors`.
fn entry(colors: &'static ColorSet) -> Div {
    let words = words_in(colors);
    div()
        .flex()
        .flex_col()
        .flex_1()
        .h_full()
        .min_w(px(0.))
        .px(u(7.))
        .py(u(9.))
        .gap(u(6.))
        .rounded_r(px(5.))
        .bg(colors.bg_entry.hsla)
        .child(bar(4., 2., words).w(relative(0.7)))
        .child(bar(9., 4.5, colors.accent_fill.hsla))
        .child(bar(4., 2., words).w(relative(0.7)))
}

/// A small window: its left part in one look and its right part in another.
fn small_window(at: usize) -> Div {
    let (near, far) = match at {
        0 => (&LIGHT, &DARK),
        1 => (&LIGHT, &LIGHT),
        _ => (&DARK, &DARK),
    };
    let frame = div()
        .relative()
        .flex()
        .size_full()
        .rounded(px(RADIUS))
        .bg(near.ground_bg.hsla);
    let other_ground = div()
        .absolute()
        .top_0()
        .bottom_0()
        .right_0()
        .left(u(HALF))
        .rounded_r(px(RADIUS))
        .bg(far.ground_bg.hsla);
    let [sidebar, list] = left(near, true);
    let sheet = div()
        .relative()
        .flex()
        .flex_1()
        .min_w(px(0.))
        .h_full()
        .py(u(5.))
        .pr(u(5.))
        .child(list)
        .child(entry(far));
    frame
        .when(at == 0, |this| this.child(other_ground))
        .child(sidebar)
        .child(sheet)
}

impl RenderOnce for LookPicker {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let mut choices = self.choices;
        let ringed = choices.shows_ring(window, cx);
        let works = choices.works();
        let around = |outset: f32| {
            div()
                .absolute()
                .top(px(-outset))
                .left(px(-outset))
                .right(px(-outset))
                .bottom(px(-outset))
        };
        let looks: Vec<_> = (0..choices.labels.len())
            .map(|at| {
                let holds = at == choices.chosen;
                let group = SharedString::from(format!("fp-look-{at}"));
                let over = colors.border_control.hsla;
                let edge = around(1.)
                    .rounded(px(RADIUS + 1.))
                    .border_1()
                    .border_color(colors.border_separator.hsla)
                    .when(works, |this| {
                        this.group_hover(group.clone(), move |style| style.border_color(over))
                    });
                let ring = around(AWAY + dimension::FOCUS_WIDTH)
                    .rounded(px(RADIUS + AWAY + dimension::FOCUS_WIDTH))
                    .border(px(dimension::FOCUS_WIDTH))
                    .border_color(colors.text_primary.hsla)
                    .children((holds && ringed).then(|| {
                        // Around the ring of the one that holds.
                        let radius = RADIUS + AWAY + dimension::FOCUS_WIDTH;
                        around(dimension::FOCUS_WIDTH)
                            .child(outside_ring(colors.focus_ring.hsla, Some(radius)))
                    }));
                let picture = div()
                    .debug_selector(move || format!("fp-look-{at}"))
                    .relative()
                    .w_full()
                    .h(u(HEIGHT))
                    .child(small_window(at))
                    .child(if holds { ring } else { edge });
                let ink = if holds && works {
                    colors.text_primary.hsla
                } else {
                    colors.text_secondary.hsla
                };
                let primary = colors.text_primary.hsla;
                let label = div()
                    .text_style(TextStyle::Callout)
                    .font_weight(if holds {
                        TextStyle::Headline.weight()
                    } else {
                        MEDIUM
                    })
                    .text_color(ink)
                    .when(works, |this| {
                        this.group_hover(group.clone(), move |style| style.text_color(primary))
                    })
                    .child(choices.labels[at].clone());
                let look = div()
                    .group(group)
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.))
                    .items_center()
                    .gap(u(9.))
                    .child(picture)
                    .child(label);
                choices.choice(at, look, window, cx)
            })
            .collect();
        let row = div()
            .debug_selector(|| "fp-looks".into())
            .flex()
            .w_full()
            .pt(u(11.))
            .pb(u(7.))
            .gap(u(14.))
            .children(looks);
        choices.group(row, window, cx)
    }
}
