//! The right side of the window while no entry is shown: nothing is
//! selected, a search found nothing, a place has no entries, a vault is new.
//!
//! These pages hang on the axis of an entry, so that nothing moves sideways
//! when an entry takes their place. Only the page of a new vault stands in
//! the middle: it has no list beside it and no line under it.

use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, ParentElement as _, Pixels, RenderOnce, Role,
    SharedString, Style, Styled as _, Window, div, point, prelude::*, px, relative, size,
};

use super::axis::{Hairline, line};
use super::control::QuietVerb;
use super::main_action::MainAction;
use super::measure::EntryShape;
use super::nodes::spoken;
use super::prose::in_company;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// The head of a page: what it says, and a quieter line under it.
#[derive(IntoElement)]
pub struct BlankTitle {
    id: ElementId,
    title: SharedString,
    text: Option<SharedString>,
    size: TextStyle,
    centered: bool,
}

impl BlankTitle {
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            text: None,
            size: TextStyle::Title1,
            centered: false,
        }
    }

    pub fn text(mut self, text: impl Into<SharedString>) -> Self {
        self.text = Some(text.into());
        self
    }

    /// The title of a page that stands in the middle, which is larger.
    fn centered(mut self) -> Self {
        self.centered = true;
        self.large()
    }

    fn large(mut self) -> Self {
        self.size = TextStyle::Display;
        self
    }
}

impl RenderOnce for BlankTitle {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let (title, centered) = (self.title.clone(), self.centered);
        // Word by word, since the text system may begin a line with the mark
        // that closes a quotation.
        let words: Vec<SharedString> = self
            .title
            .split_inclusive(' ')
            .map(|word| SharedString::from(word.to_string()))
            .collect();
        div()
            .w_full()
            .when(centered, |this| {
                this.flex().flex_col().items_center().text_center()
            })
            .child(spoken(
                div()
                    .id(self.id)
                    .debug_selector(|| "fp-blank-title".into())
                    .role(Role::Heading)
                    .aria_level(1)
                    .aria_label(title)
                    .text_style(self.size)
                    .text_color(colors.text_primary.hsla)
                    .flex()
                    .flex_wrap()
                    .when(centered, |this| this.justify_center())
                    .children(
                        words
                            .into_iter()
                            .map(|word| div().max_w_full().truncate().child(word)),
                    ),
            ))
            .children(self.text.map(|text| {
                div()
                    .debug_selector(|| "fp-blank-text".into())
                    .text_style(TextStyle::Body)
                    .text_color(colors.text_secondary.hsla)
                    .when(centered, |this| {
                        this.mt(u(dimension::SPACE_6)).max_w(u(400.))
                    })
                    .child(in_company(&text))
            }))
    }
}

/// The room over the words of a page and between them and the line that
/// follows, in points.
const ABOVE_WORDS: f32 = 2.;
const BELOW_WORDS: f32 = 14.;

/// The head of a page with somebody on it: he sits on the line under the
/// head, where the labels are, and the words stand on the axis. Where the
/// labels stand over their values, he stands over the words.
#[derive(IntoElement)]
pub struct Shelf {
    shape: EntryShape,
    figure: AnyElement,
    title: BlankTitle,
}

impl Shelf {
    /// How wide the figure is, in points. In a wide window it and the title
    /// are larger, so that the free room around them looks intended.
    pub fn figure_width(shape: EntryShape) -> f32 {
        if shape.roomy() {
            120.
        } else if shape.narrow() {
            80.
        } else {
            90.
        }
    }

    pub fn new(shape: EntryShape, figure: impl IntoElement, title: BlankTitle) -> Self {
        Self {
            shape,
            figure: figure.into_any_element(),
            title: if shape.roomy() { title.large() } else { title },
        }
    }
}

impl RenderOnce for Shelf {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let shape = self.shape;
        let shelf = div()
            .debug_selector(|| "fp-shelf".into())
            .flex()
            .border_b_1()
            .border_color(cx.ds().colors.entry_line.hsla);
        if shape.stacked() {
            return shelf
                .flex_col()
                .items_start()
                .gap(u(dimension::SPACE_8))
                .pb(u(BELOW_WORDS))
                .child(self.figure)
                .child(div().w_full().child(self.title));
        }
        // The figure is wider than a label. What it has more of stands out to
        // the left, and the words stay on the axis.
        let out = if shape.roomy() {
            46.
        } else if shape.narrow() {
            10.
        } else {
            16.
        };
        shelf
            .items_end()
            .ml(u(-out))
            .gap(u(shape.gap()))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .justify_end()
                    .w(u(shape.label() + out))
                    // He sits on the line and not over it.
                    .mb(u(-1.))
                    .child(self.figure),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .pt(u(ABOVE_WORDS))
                    .pb(u(BELOW_WORDS))
                    .child(self.title),
            )
    }
}

/// A label with something else than a value on the axis, with a line over it.
#[derive(IntoElement)]
pub struct AxisLine {
    shape: EntryShape,
    label: Option<SharedString>,
    top: f32,
    value: gpui::Div,
    lined: bool,
    under_a_shelf: bool,
}

/// The height of a row of text beside a label, and under one, where it is as
/// far from its label as a value of an entry is, in points.
const TEXT_ROW: (f32, f32) = (28., 26.);

impl AxisLine {
    /// A line of one or more rows of text.
    pub fn new(shape: EntryShape, label: impl Into<SharedString>) -> Self {
        Self {
            shape,
            label: Some(label.into()),
            // The label is smaller than the text beside it and stands on the
            // baseline of its first row.
            top: 14.,
            value: if shape.stacked() {
                div().pb(u(dimension::SPACE_6))
            } else {
                div().py(u(9.))
            },
            lined: true,
            under_a_shelf: false,
        }
    }

    /// Without a label: the title of a page with nobody on it. It is as far
    /// from the line that follows as on a [`Shelf`].
    pub fn bare(shape: EntryShape) -> Self {
        Self {
            shape,
            label: None,
            top: 0.,
            value: div().pt(u(ABOVE_WORDS)).pb(u(BELOW_WORDS)),
            lined: false,
            under_a_shelf: false,
        }
    }

    /// Rows of the list, whose tiles stand on the axis. The label stands on
    /// the baseline of the first line of the first row, which is in the
    /// middle of its tile when the row has no second one.
    pub fn rows(shape: EntryShape, label: impl Into<SharedString>, first_is_alone: bool) -> Self {
        Self {
            top: if first_is_alone { 20.5 } else { 12.5 },
            value: div().py(u(dimension::SPACE_8)),
            ..Self::new(shape, label)
        }
    }

    /// The first line after a [`Shelf`]. The line somebody sits on is the one
    /// over it, and a second one beside that would look like a thicker one.
    pub fn under_a_shelf(mut self) -> Self {
        self.lined = false;
        self.under_a_shelf = true;
        self
    }

    fn row(&self) -> gpui::Div {
        let height = if self.shape.stacked() {
            TEXT_ROW.1
        } else {
            TEXT_ROW.0
        };
        div().flex().items_center().h(u(height))
    }

    /// A row with nothing but what can be done. Its word begins on the axis.
    pub fn verb(mut self, verb: QuietVerb) -> Self {
        let row = self.row().ml(u(-dimension::SPACE_8));
        self.value = self.value.child(row.child(verb));
        self
    }

    /// A row of text with what can be done about it.
    pub fn text(mut self, text: impl Into<SharedString>, verb: Option<QuietVerb>) -> Self {
        let row = self.row();
        self.value = self.value.child(
            row.justify_between()
                .gap(u(dimension::SPACE_12))
                .child(div().min_w(px(0.)).truncate().child(text.into()))
                .children(
                    // The word of a verb ends at the edge, not its box.
                    verb.map(|verb| {
                        div()
                            .flex_none()
                            .mr(u(-dimension::SPACE_8))
                            .child(verb.ends_at_edge())
                    }),
                ),
        );
        self
    }

    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.value = self.value.child(child);
        self
    }
}

impl RenderOnce for AxisLine {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        // Beside its value the label starts lower anyway, over it it does not.
        let needs_room = self.shape.stacked() && self.under_a_shelf;
        let part = if self.lined {
            "fp-axis-line"
        } else {
            "fp-axis-bare"
        };
        line(
            self.shape,
            self.label.map(|label| {
                let label = div().child(label);
                if self.shape.stacked() {
                    label
                } else {
                    label.ends_at_edge()
                }
            }),
            // The hairline is over the value and not over the label.
            self.top + if self.lined { 1. } else { 0. },
            self.value,
            if self.lined {
                Hairline::Above
            } else {
                Hairline::None
            },
            cx,
        )
        .debug_selector(move || part.into())
        .when(needs_room, |this| this.pt(u(10.)))
    }
}

/// The page of a new vault, in the middle: somebody, a few words, the one
/// button and what else there is to begin with.
#[derive(IntoElement)]
pub struct Welcome {
    figure: Option<AnyElement>,
    title: BlankTitle,
    action: Option<MainAction>,
    others: Vec<AnyElement>,
}

impl Welcome {
    pub fn new(figure: impl IntoElement, title: BlankTitle) -> Self {
        Self {
            figure: Some(figure.into_any_element()),
            ..Self::plain(title)
        }
    }

    /// The same page with nobody on it.
    pub fn plain(title: BlankTitle) -> Self {
        Self {
            figure: None,
            title: title.centered(),
            action: None,
            others: Vec::new(),
        }
    }

    pub fn action(mut self, action: MainAction) -> Self {
        self.action = Some(action.alone());
        self
    }

    pub fn other(mut self, verb: QuietVerb) -> Self {
        self.others.push(verb.into_any_element());
        self
    }
}

impl RenderOnce for Welcome {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let column = || {
            div()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .px(u(dimension::SPACE_24))
        };
        let figure = self.figure.map(|figure| {
            column()
                .child(
                    div()
                        .flex()
                        .justify_center()
                        .w(u(240.))
                        .mb(u(28.))
                        .border_b_1()
                        .border_color(colors.entry_line.hsla)
                        .child(div().mb(u(-1.)).child(figure)),
                )
                .into_any_element()
        });
        let words = column()
            .debug_selector(|| "fp-welcome".into())
            .child(self.title)
            .children(
                self.action
                    .map(|action| div().w(u(280.)).mt(u(28.)).child(action)),
            )
            .when(!self.others.is_empty(), |this| {
                this.child(
                    div()
                        .flex()
                        .gap(u(dimension::SPACE_12))
                        .mt(u(dimension::SPACE_12))
                        .children(self.others),
                )
            });
        InTheMiddle {
            figure,
            words: words.into_any_element(),
        }
    }
}

/// What a page has under the middle, in points: the middle of what is seen is
/// under the line of the title.
const UNDER_THE_MIDDLE: f32 = 52.;

/// The words of a [`Welcome`] in the middle of the page, with the figure over
/// them. He is there whole or not at all: a low window, large text or a notice
/// under the sheet can leave no room for him.
struct InTheMiddle {
    figure: Option<AnyElement>,
    words: AnyElement,
}

impl Element for InTheMiddle {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let wide = AvailableSpace::Definite(bounds.size.width);
        let mut height_of = |part: &mut AnyElement| {
            let room = size(wide, AvailableSpace::MinContent);
            part.layout_as_root(room, window, cx).height
        };
        let words = height_of(&mut self.words);
        let figure = self.figure.as_mut().map(&mut height_of);
        let room = bounds.size.height - u(UNDER_THE_MIDDLE).to_pixels(window.rem_size());
        let figure = figure.filter(|figure| *figure + words <= room);
        if figure.is_none() {
            self.figure = None;
        }
        let figure = figure.unwrap_or_default();
        let above = ((room - figure - words) / 2.).max(px(0.));
        let mut origin = bounds.origin + point(px(0.), above);
        if let Some(part) = &mut self.figure {
            part.prepaint_at(origin, window, cx);
        }
        origin.y += figure;
        self.words.prepaint_at(origin, window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(figure) = &mut self.figure {
            figure.paint(window, cx);
        }
        self.words.paint(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::super::super::probe;
    use super::super::axis::EntryColumn;
    use super::super::measure::EntryStep;
    use super::*;

    /// Whatever the shape, the words have their room beside or under the
    /// figure, and what follows comes under them.
    #[gpui::test]
    fn nothing_lies_on_the_words_of_a_shelf(cx: &mut TestAppContext) {
        for step in [EntryStep::Full, EntryStep::Narrow, EntryStep::Stacked] {
            let shape = EntryShape::of(step);
            let cx = probe::window(cx, move |_, _| {
                let figure = div()
                    .debug_selector(|| "figure".into())
                    .w(u(Shelf::figure_width(shape)))
                    .h(u(60.));
                let title = BlankTitle::new("title", "Nothing found for \u{201c}harbor\u{201d}")
                    .text("Names, users, addresses, folders and tags were searched.");
                // In the column of a page, whose height is given: there a
                // child without a size of its own gets none.
                let page = EntryColumn::new("page", "Entry", shape)
                    .child(Shelf::new(shape, figure, title))
                    .child(div().debug_selector(|| "next".into()).h(px(10.)).w_full());
                div()
                    .flex()
                    .w(px(400.))
                    .h(px(500.))
                    .child(page)
                    .into_any_element()
            });
            let mut of = |name| cx.debug_bounds(name).expect(name);
            let (figure, title) = (of("figure"), of("fp-blank-title"));
            let (text, next) = (of("fp-blank-text"), of("next"));
            assert!(!figure.intersects(&title), "{step:?}: {figure:?} {title:?}");
            let over = figure.bottom() <= title.top();
            assert_eq!(over, shape.stacked(), "{step:?}: {figure:?} {title:?}");
            assert!(title.bottom() <= text.top(), "{step:?}");
            assert!(text.bottom() <= next.top(), "{step:?}: {text:?} {next:?}");
            assert!(figure.bottom() <= next.top() + px(1.), "{step:?}");
        }
    }
}
