//! The rows on a page that stands in the place of an empty list. Each leads on
//! to somewhere else, such as to another vault with the same search.
//!
//! The keyboard stays in the search field above, as it does with the rows of a
//! result list. The arrows move the row that is selected and Return takes it,
//! which the window does. That row has the color of a selected result and says
//! that it is the active descendant, so the page has to be in the search group.
//!
//! While something lies over the page the rows are not drawn, and their room
//! stays, so that nothing else moves.

use std::rc::Rc;

use gpui::{
    App, ClickEvent, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, Role, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Window,
    accesskit, canvas, div, prelude::FluentBuilder as _, px,
};

use super::button::{ClickHandler, voiceover_press};
use super::{FittedText, GivesWay, ResultsDrawn};
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::aid::AidAction as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::{ColorSet, dimension};
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// How wide the rows are, in points. All of them are as wide as this, whatever
/// their words are.
const WIDTH: f32 = 320.;

/// One of them.
pub struct PageRow {
    /// Made from what the row leads to and not from its place, so that a click
    /// that began on one row does not end on another.
    pub id: ElementId,
    pub icon: FpIcon,
    pub label: SharedString,
    /// What of the label gets shorter where the room ends.
    pub gives: Vec<GivesWay>,
}

type Press = Rc<dyn Fn(usize, &ClickEvent, &mut Window, &mut App)>;

/// See the module.
#[derive(IntoElement)]
pub struct PageRows {
    id: ElementId,
    name: SharedString,
    rows: Vec<PageRow>,
    selected: Option<usize>,
    description: SharedString,
    covered: bool,
    drawn: ResultsDrawn,
    on_press: Press,
}

impl PageRows {
    /// `name` is what VoiceOver calls all of them. `on_press` gets the place of
    /// the row that was clicked, or pressed by VoiceOver.
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        rows: Vec<PageRow>,
        on_press: impl Fn(usize, &ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            rows,
            selected: None,
            description: SharedString::default(),
            covered: false,
            drawn: ResultsDrawn::default(),
            on_press: Rc::new(on_press),
        }
    }

    /// The row that Return takes. VoiceOver reads `description` after it, which
    /// says why there are such rows.
    pub fn selected(mut self, row: Option<usize>, description: impl Into<SharedString>) -> Self {
        self.selected = row;
        self.description = description.into();
        self
    }

    /// Something lies over the page.
    pub fn covered(mut self, covered: bool) -> Self {
        self.covered = covered;
        self
    }

    /// Notes when they were there first, as a result list does.
    pub fn report_drawn(mut self, drawn: &ResultsDrawn) -> Self {
        self.drawn = drawn.clone();
        self
    }

    /// The rows themselves, each with what VoiceOver reads of it.
    fn lines(&self, colors: &ColorSet) -> Vec<Stateful<Div>> {
        let hover = colors.bg_hover.hsla;
        // As on a selected result: with increased contrast it has an edge, and
        // its color is transparent otherwise.
        let edge = colors.row_selected_border.hsla;
        let count = self.rows.len();
        let line = |(at, row): (usize, &PageRow)| {
            let selected = self.selected == Some(at);
            let press = self.on_press.clone();
            let press: ClickHandler = Rc::new(move |click, window, cx| {
                press(at, click, window, cx);
            });
            div()
                .id(row.id.clone())
                .debug_selector(move || format!("fp-page-row-{at}"))
                .role(Role::ListBoxOption)
                .aria_label(row.label.clone())
                .aria_selected(selected)
                .aria_position_in_set(at + 1)
                .aria_size_of_set(count)
                .when(selected, |this| {
                    this.aria_active_descendant()
                        .aria_description(self.description.clone())
                        .bg(colors.row_selected_bg.hsla)
                })
                .when(!selected, |this| this.hover(move |style| style.bg(hover)))
                .cursor_pointer()
                .on_aid_action(accesskit::Action::Click, voiceover_press(press.clone()))
                .on_click(move |click, window, cx| press(click, window, cx))
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .gap(u(dimension::SPACE_8))
                .h(u(dimension::HEIGHT_ROW_COMPACT))
                .px(u(dimension::SPACE_8))
                .rounded(px(dimension::RADIUS_SM))
                .when(selected && !edge.is_transparent(), |this| {
                    this.child(
                        div()
                            .absolute()
                            .inset_0()
                            .border_1()
                            .border_color(edge)
                            .rounded(px(dimension::RADIUS_SM)),
                    )
                })
                .child(
                    glyph(row.icon, IconSize::Standard16).text_color(if selected {
                        colors.text_primary.hsla
                    } else {
                        colors.text_secondary.hsla
                    }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .text_style(TextStyle::Body)
                        .text_color(colors.text_primary.hsla)
                        .child(FittedText::new(row.label.clone(), row.gives.clone())),
                )
        };
        self.rows.iter().enumerate().map(line).collect()
    }

    /// What VoiceOver gets of each row.
    #[cfg(test)]
    pub(crate) fn nodes(&self, cx: &App) -> Vec<accesskit::Node> {
        let lines = self.lines(cx.ds().colors).into_iter();
        lines.map(|line| super::probe::node(line).1).collect()
    }
}

impl RenderOnce for PageRows {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let count = self.rows.len();
        let room = div()
            .debug_selector(|| "fp-page-rows".into())
            .flex_none()
            .w(u(WIDTH))
            .max_w_full()
            .h(u(dimension::HEIGHT_ROW_COMPACT * count as f32));
        if self.covered {
            return room.into_any_element();
        }
        let rows = self.lines(colors);
        let drawn = self.drawn;
        room.id(self.id)
            .role(Role::ListBox)
            .aria_label(self.name)
            .flex()
            .flex_col()
            .children(rows)
            .child(
                canvas(
                    move |_, _, cx| drawn.note(cx.background_executor().now()),
                    |_, (), _, _| {},
                )
                .absolute()
                .size_0(),
            )
            .into_any_element()
    }
}
