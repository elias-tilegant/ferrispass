//! A page of settings: its title, then groups of options on one axis.

use gpui::{
    AnyElement, App, Bounds, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, div, fill, linear_color_stop,
    linear_gradient, point, px, size,
};

use super::super::main_window::{VaultMark, fold, more_below, spoken, wrapped};
use super::row::follow;
use super::{OptionRow, RowNote};
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// The width of a word before the axis, in points, and the space between it
/// and the axis.
const LABEL: f32 = 116.;
const GAP: f32 = 20.;

/// Between the column and the edges of the sheet.
const RIM: f32 = dimension::SPACE_32;

/// From the hairline of a group to the top of its first line, in points.
const TO_LINE: f32 = 3. + 9.;

/// How far the options fade under the title, in points.
pub(super) const FADE: f32 = 12.;

/// Something in a group.
enum Part {
    Row(Box<OptionRow>),
    Other(AnyElement),
}

/// Options that belong together, with a word for them before the axis.
#[derive(IntoElement)]
pub struct OptionGroup {
    id: ElementId,
    label: SharedString,
    /// The height of the first line, in points.
    line: Option<f32>,
    parts: Vec<Part>,
    /// The page it is on.
    page: Option<ScrollHandle>,
}

impl OptionGroup {
    /// `label` may be empty, for a group that needs no word.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            line: None,
            parts: Vec::new(),
            page: None,
        }
    }

    pub fn row(mut self, row: OptionRow) -> Self {
        self.line.get_or_insert(row.line());
        self.parts.push(Part::Row(Box::new(row)));
        self
    }

    /// Something else on the axis, such as the three looks.
    pub fn part(mut self, part: impl IntoElement) -> Self {
        self.line.get_or_insert(18.);
        self.parts.push(Part::Other(part.into_any_element()));
        self
    }
}

impl RenderOnce for OptionGroup {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        // A line of a label is 16 high.
        let level = TO_LINE + (self.line.unwrap_or(18.) - 16.) / 2.;
        let label = div()
            .debug_selector(|| "fp-option-label".into())
            .flex_none()
            .w(u(LABEL))
            .pt(u(level))
            .mt(px(1.))
            .text_right()
            .text_style(TextStyle::Callout)
            .text_color(colors.text_secondary.hsla)
            .child(wrapped(self.label.clone()).debug_selector(|| "fp-option-word".into()));
        let page = self.page;
        let parts: Vec<_> = self
            .parts
            .into_iter()
            .enumerate()
            .map(|(at, part)| match (part, &page) {
                (Part::Row(row), None) => row.into_any_element(),
                (Part::Row(row), Some(page)) => row.on_page(page).into_any_element(),
                (Part::Other(part), None) => part,
                (Part::Other(part), Some(page)) => {
                    let id = (self.id.clone(), SharedString::from(at.to_string()));
                    let (inside, follows) = follow(id.into(), page.clone(), false, window, cx);
                    let part = div().relative().track_focus(&inside).child(part);
                    part.child(follows).into_any_element()
                }
            })
            .collect();
        let options = div()
            .debug_selector(|| "fp-options".into())
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(0.))
            .border_t_1()
            .border_color(colors.entry_line.hsla)
            .pt(u(3.))
            .pb(u(9.))
            .children(parts);
        let group = div().id(self.id);
        let group = if self.label.is_empty() {
            group
        } else {
            spoken(group.role(Role::Group).aria_label(self.label))
        };
        group
            .flex()
            .flex_none()
            .w_full()
            .gap(u(GAP))
            .child(label)
            .child(options)
    }
}

/// A page on the sheet, as wide as the sheet. When it is longer, the options
/// scroll under the title. What Tab goes to comes into view.
#[derive(IntoElement)]
pub struct OptionPage {
    id: ElementId,
    title: SharedString,
    under: Option<(Option<VaultMark>, SharedString)>,
    note: Option<RowNote>,
    groups: Vec<OptionGroup>,
    scroll: ScrollHandle,
}

impl OptionPage {
    /// The window keeps `scroll`, one for each page.
    pub fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        scroll: &ScrollHandle,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            under: None,
            note: None,
            groups: Vec::new(),
            scroll: scroll.clone(),
        }
    }

    /// The line under the title: "187 entries", with the mark of the vault.
    pub fn under(mut self, mark: Option<VaultMark>, words: impl Into<SharedString>) -> Self {
        self.under = Some((mark, words.into()));
        self
    }

    /// Something about all options, under the title.
    pub fn note(mut self, note: Option<RowNote>) -> Self {
        self.note = note;
        self
    }

    pub fn group(mut self, mut group: OptionGroup) -> Self {
        group.page = Some(self.scroll.clone());
        self.groups.push(group);
        self
    }
}

/// The hairline of the first group, which stays under the title while the
/// options go on above it. They fade into `surface` there.
fn edge_above(line: Hsla, surface: Hsla, scroll: ScrollHandle) -> impl IntoElement {
    let fade = linear_gradient(
        180.,
        linear_color_stop(surface, 0.),
        linear_color_stop(surface.opacity(0.), 1.),
    );
    canvas(
        // Back at the top the offset may be -0, which is less than 0 here.
        move |_, _, _| scroll.offset().y < px(-0.5),
        move |bounds, more, window, _| {
            if more {
                window.paint_quad(fill(bounds, fade));
                let left = px(RIM) + u(LABEL + GAP).to_pixels(window.rem_size());
                let from = bounds.origin + point(left, px(0.));
                let width = bounds.size.width - left - px(RIM);
                window.paint_quad(fill(Bounds::new(from, size(width, px(1.))), line));
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .right_0()
    .h(u(FADE))
}

impl RenderOnce for OptionPage {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let title = div()
            .id((self.id.clone(), "title"))
            .debug_selector(|| "fp-option-title".into())
            .role(Role::Heading)
            .aria_level(1)
            .aria_label(self.title.clone())
            .text_style(TextStyle::Title1)
            .child(wrapped(self.title));
        let title = spoken(title);
        let under = self.under.map(|(mark, words)| {
            let text = div()
                .id((self.id.clone(), "under"))
                .role(Role::Label)
                .aria_value(words.clone());
            spoken(text)
                .flex()
                .items_center()
                .pt(u(dimension::SPACE_4))
                .gap(u(7.))
                .text_style(TextStyle::Callout)
                .text_color(colors.text_secondary.hsla)
                .children(mark)
                .child(words)
        });
        let head = div().flex_none().pt(u(26.)).pb(u(18.)).px(px(RIM)).child(
            div()
                .pl(u(LABEL + GAP))
                .child(title)
                .children(under)
                .children(self.note),
        );
        let (above, below) = (self.scroll.clone(), self.scroll.clone());
        let options = div()
            .id(self.id)
            .debug_selector(|| "fp-option-scroll".into())
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .pb(u(dimension::SPACE_24))
                    .px(px(RIM))
                    .children(self.groups),
            );
        div()
            .size_full()
            .flex()
            .flex_col()
            .text_color(colors.text_primary.hsla)
            .child(head)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h(px(0.))
                    .child(options)
                    .child(edge_above(
                        colors.entry_line.hsla,
                        colors.bg_entry.hsla,
                        above,
                    ))
                    .child(fold(colors.bg_entry.hsla, move || more_below(&below))),
            )
    }
}
