//! The axis of the entry and the column that hangs on it.
//!
//! Everything about an entry hangs on one vertical line: what a value is
//! called ends 20 before it, the value and the hairline over it start on it.
//! [`line`] is that row of two; the parts of the entry are made of it, and
//! none of them sets a label or a value any other way. In a stacked entry the
//! label stands above its value instead.
//!
//! A label may be a word of somebody's own, or a long German one. [`label`]
//! gives it up to three lines, and the row grows with them.

use gpui::{
    AnyElement, App, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, RenderOnce, Role, ScrollHandle, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, canvas, div, prelude::FluentBuilder as _, px, relative,
};

use super::EntryShape;
use super::drop_list::HangRoom;
use super::fold::{fold_under, more_below};
use super::held::Edge;
use super::label::{LINES, LabelLines};
use super::list_head::ZONE;
use super::name::CutValue;
use super::nodes::spoken;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// What the pointer and the focus reach beyond the column on either side, in
/// pixels.
pub(super) const REACH: f32 = dimension::SPACE_8;

/// The part of a row with this factor gets smaller before any other does.
const GIVES_WAY: f32 = 1_000_000.;

/// What the first part of [`thirds`] keeps however long the second one is.
const LEAST_SHARE: f32 = 0.6;

/// Whether a line opens a group, with a hairline over it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::ui::ds::components) enum Hairline {
    #[default]
    None,
    Above,
}

/// How far a label reaches into the margin before its last word goes to the
/// next line, in points: "Vertragsnummer" is a little wider than the column
/// of a narrow entry, whose margin is 20.
pub(super) const SPILL: f32 = 8.;

/// What a value is called, in the room `shape` has for it: up to three lines,
/// set from the axis, or from the left in a stacked entry. The row around it
/// says all of it.
pub(in crate::ui::ds::components) fn label(
    shape: EntryShape,
    words: impl Into<SharedString>,
) -> Div {
    let words = words.into();
    let lines = if shape.stacked() {
        let line = u(TextStyle::Callout.line_height());
        CutValue::in_lines(words.clone(), LINES, line).into_any_element()
    } else {
        let lines = LabelLines {
            words: words.clone(),
            room: shape.label() + SPILL,
        };
        lines.into_any_element()
    };
    div()
        .debug_selector(move || format!("fp-label {words}"))
        .min_w(px(0.))
        .max_w_full()
        .text_style(TextStyle::Callout)
        .child(lines)
}

/// The room between a hairline and the label under it, where labels stand over
/// their values, in points.
pub(super) const UNDER_A_HAIRLINE: f32 = 10.;

/// A label and its value on the axis. `before` is what [`label`] returns, or
/// a tile or a glyph in its place. `top` is where the label starts below
/// the top of the line, in points, so that its text stands level with the
/// value beside it.
pub(in crate::ui::ds::components) fn line(
    shape: EntryShape,
    before: Option<Div>,
    top: f32,
    value: Div,
    hairline: Hairline,
    cx: &App,
) -> Div {
    let colors = cx.ds().colors;
    let lined = hairline == Hairline::Above;
    if shape.stacked() {
        return div()
            .flex()
            .flex_col()
            .w_full()
            .when(lined, |this| {
                this.border_t_1()
                    .border_color(colors.entry_line.hsla)
                    .pt(u(UNDER_A_HAIRLINE))
            })
            .children(before.map(|before| {
                div()
                    .flex()
                    .text_color(colors.text_secondary.hsla)
                    .child(before)
            }))
            .child(value.w_full());
    }
    div()
        .flex()
        .w_full()
        .gap(u(shape.gap()))
        .child(
            div()
                .flex()
                .flex_none()
                .justify_end()
                .ml(u(-SPILL))
                .w(u(shape.label() + SPILL))
                .pt(u(top))
                .text_color(colors.text_secondary.hsla)
                .children(before),
        )
        .child(value.flex_1().min_w(px(0.)).when(lined, |this| {
            this.border_t_1().border_color(colors.entry_line.hsla)
        }))
}

/// Two thirds for the main thing and the rest for a second one, as the first
/// step and the main action have it. The two are 8 apart; a verb in the
/// second starts its word another 8 in, which is where the third column of a
/// system line starts.
///
/// With `wide` the first is that many points wide instead, and gives some of
/// it to the second when the words there need more.
pub(super) fn thirds(
    first: impl IntoElement,
    second: Option<AnyElement>,
    wide: Option<f32>,
) -> Div {
    div()
        .flex()
        .items_center()
        .w_full()
        .child(
            div()
                .flex()
                .map(|mut this| match wide {
                    None => this.flex_none().w(relative(2. / 3.)),
                    Some(wide) => {
                        this.style().flex_shrink = Some(GIVES_WAY);
                        this.w(u(wide + dimension::SPACE_16))
                            .min_w(relative(LEAST_SHARE))
                    }
                })
                // Two thirds less 16. The padding keeps the 16 free, since a
                // share and points do not add up in one width.
                .pr(u(dimension::SPACE_16))
                .child(first),
        )
        .children(second.map(|second| {
            div()
                .flex()
                .map(|this| match wide {
                    None => this.flex_1(),
                    Some(_) => this.flex_auto(),
                })
                .min_w(px(0.))
                .ml(u(-dimension::SPACE_8))
                .items_center()
                .child(second)
        }))
}

/// The entry: a region with the verbs of the entry on top and everything else
/// in a column that scrolls.
#[derive(IntoElement)]
pub struct EntryColumn {
    id: ElementId,
    name: SharedString,
    shape: EntryShape,
    bar: Option<AnyElement>,
    verbs: Vec<AnyElement>,
    scroll: Option<ScrollHandle>,
    lists: Option<HangRoom>,
    edge: Option<Edge>,
    children: Vec<AnyElement>,
}

impl EntryColumn {
    /// `name` is what VoiceOver reads for the region, such as "Entry".
    /// Panics on an empty name, in every build.
    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>, shape: EntryShape) -> Self {
        let name = name.into();
        assert!(!name.is_empty(), "a region needs a name");
        Self {
            id: id.into(),
            name,
            shape,
            bar: None,
            verbs: Vec::new(),
            scroll: None,
            lists: None,
            edge: None,
            children: Vec::new(),
        }
    }

    /// The verbs in the title zone: edit, favorite, more. The last one ends
    /// where the column ends.
    pub fn verbs(mut self, verbs: impl IntoIterator<Item = AnyElement>) -> Self {
        self.verbs = verbs.into_iter().collect();
        self
    }

    /// The bar that takes the place of the verbs while the entry is edited:
    /// an [`EditBar`](super::EditBar).
    pub fn bar(mut self, bar: impl IntoElement) -> Self {
        self.bar = Some(bar.into_any_element());
        self
    }

    /// Keeps where the column is scrolled to with the caller, such as to
    /// start at the top for another entry. Without it the column keeps the
    /// place itself. Either way its lower edge fades while more follows.
    pub fn scroll(mut self, scroll: &ScrollHandle) -> Self {
        self.scroll = Some(scroll.clone());
        self
    }

    /// The lists that hang in the entry have this room. One that would end
    /// below the entry brings it up under itself.
    pub fn lists(mut self, room: &HangRoom) -> Self {
        self.lists = Some(room.clone());
        self
    }

    /// A [`HeldBlock`](super::HeldBlock) stands in the column. While it is at
    /// the lower edge, the page fades over the block and not over the edge.
    pub fn edge(mut self, edge: &Edge) -> Self {
        self.edge = Some(edge.clone());
        self
    }

    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_any_element());
        self
    }
}

impl RenderOnce for EntryColumn {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let shape = self.shape;
        let scroll = self.scroll.unwrap_or_else(|| {
            window
                .use_keyed_state((self.id.clone(), "scroll"), cx, |_, _| ScrollHandle::new())
                .read(cx)
                .clone()
        });
        // The column grows with the text, its side margins do not.
        let (points, pixels) = shape.column_max();
        let widest = u(points).to_pixels(window.rem_size()) + px(pixels);
        let column = || div().ml(shape.left()).max_w(widest).px(px(shape.margin()));
        // The ring around the name of an entry that is edited reaches into the
        // room over it, so what scrolls starts that much higher. The name
        // itself stays.
        let edits = self.bar.is_some();
        let zone = column()
            .debug_selector(|| "fp-entry-zone".into())
            .flex_none()
            .child(match self.bar {
                // A bar may need a second line.
                Some(bar) => div().flex().items_center().min_h(u(ZONE)).child(bar),
                None => div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(u(dimension::SPACE_4))
                    .h(u(ZONE))
                    .mr(u(-dimension::SPACE_6))
                    .children(self.verbs),
            });
        let edge = self.edge;
        let more = self.lists.as_ref().map(|room| room.begin(&scroll));
        let holds = self.lists.clone();
        let last = self.lists.map(|room| {
            canvas(move |_, window, _| room.end(window), |_, _, _, _| {})
                .w_full()
                .h(more.unwrap_or_default())
        });
        let body = div()
            .id("body")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .child(
                div()
                    .w_full()
                    .min_h_full()
                    .when_some(holds, |this, room| {
                        this.on_scroll_wheel(move |_, _, cx| {
                            if room.is_open() {
                                cx.stop_propagation();
                            }
                        })
                    })
                    .child(
                        column()
                            .debug_selector(|| "fp-entry-body".into())
                            .pt(u(if edits {
                                dimension::SPACE_16
                            } else {
                                dimension::SPACE_8
                            }))
                            .pb(u(dimension::SPACE_24))
                            .children(self.children)
                            .children(last),
                    ),
            );
        spoken(
            div()
                .id(self.id)
                .debug_selector(|| "fp-entry-column".into())
                .role(Role::Group)
                .aria_label(self.name)
                .flex()
                .flex_col()
                .size_full()
                .text_style(TextStyle::Body)
                .text_color(colors.text_primary.hsla),
        )
        .child(zone)
        .child(
            div()
                .relative()
                .flex_1()
                .min_h(px(0.))
                .when(edits, |this| this.mt(u(-dimension::SPACE_8)))
                .child(body)
                .child(fold_under(colors.bg_entry.hsla, move || {
                    let Some(edge) = &edge else {
                        return more_below(&scroll).then_some(Pixels::MIN);
                    };
                    (more_below(&scroll) && !edge.holds()).then(|| edge.end())
                })),
        )
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::super::super::probe;
    use super::super::drop_list::{Hangs, hang};
    use super::*;

    /// A word with its list. As with the parts, that hangs once the entry is
    /// drawn.
    #[derive(IntoElement)]
    struct Hung {
        room: HangRoom,
        is_open: bool,
    }

    impl RenderOnce for Hung {
        fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
            let list = div().flex_none().w(px(100.)).h(px(60.));
            let hung = || hang(list, Hangs::Left(0.), 20., Some(&self.room));
            let list = self.is_open.then(hung);
            div().relative().h(px(900.)).children(list)
        }
    }

    /// Nothing scrolls under an open list: it would slide over the bar, away
    /// from its word.
    #[gpui::test]
    fn the_entry_stays_under_an_open_list(cx: &mut TestAppContext) {
        let open = std::rc::Rc::new(std::cell::Cell::new(true));
        let (scroll, room) = (ScrollHandle::new(), HangRoom::default());
        let (kept, shown) = (scroll.clone(), open.clone());
        let cx = probe::window(cx, move |_, _| {
            let word = Hung {
                room: room.clone(),
                is_open: shown.get(),
            };
            let entry = EntryColumn::new("entry", "Entry", EntryShape::default())
                .scroll(&kept)
                .lists(&room)
                .child(word);
            div()
                .w(px(600.))
                .h(px(400.))
                .child(entry)
                .into_any_element()
        });
        let mut scrolled = |is_open: bool| {
            open.set(is_open);
            for _ in 0..2 {
                cx.update(|window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                });
            }
            cx.simulate_event(gpui::ScrollWheelEvent {
                position: gpui::point(px(300.), px(300.)),
                delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-50.))),
                ..Default::default()
            });
            scroll.offset().y
        };
        assert_eq!(scrolled(true), px(0.));
        assert_eq!(scrolled(false), px(-50.));
    }

    /// A label stays in its column however long it is, at the left edge as
    /// well, and the line grows with it. A stacked one has the whole width.
    #[gpui::test]
    fn a_long_label_takes_more_lines(cx: &mut TestAppContext) {
        let words = [
            "Wiederherstellungsschlüssel",
            "Kundennummer (Rechnung) der Verwaltungsgesellschaft Nordhafen",
            "رقم العميل للفاتورة الرئيسية",
        ];
        for width in [320., 350., 521., 601.] {
            for words in words {
                let shape = EntryShape::for_width(px(width), px(13.));
                let cx = probe::window(cx, move |_, cx| {
                    let value = div()
                        .debug_selector(|| "value".into())
                        .child(div().h(u(20.)));
                    let row = line(
                        shape,
                        Some(label(shape, words)),
                        15.,
                        value,
                        Hairline::Above,
                        cx,
                    );
                    div()
                        .debug_selector(|| "whole".into())
                        .ml(px(200.))
                        .w(u(width - 2. * shape.margin()))
                        .child(row)
                        .into_any_element()
                });
                let whole = cx.debug_bounds("whole").expect("the line");
                let label = format!("fp-label {words}").leak();
                let label = cx.debug_bounds(label).expect("the label");
                let value = cx.debug_bounds("value").expect("the value");
                let at = format!("{words} at {width}: {label:?} in {whole:?}");
                let spill = cx.update(|window, _| u(SPILL).to_pixels(window.rem_size()));
                assert!(label.left() >= whole.left() - spill - px(0.5), "{at}");
                assert!(label.right() <= whole.right() + px(0.5), "{at}");
                assert!(label.bottom() <= whole.bottom() + px(0.5), "{at}");
                assert!(!label.intersects(&value), "{at} and {value:?}");
            }
        }
    }

    /// The lower edge of an entry fades while more follows, also when the
    /// caller keeps no scroll handle: the editor and the question on leaving
    /// need none.
    #[gpui::test]
    fn a_column_fades_without_a_handle_of_the_callers(cx: &mut TestAppContext) {
        for (own, height, fades) in [
            (false, 2000., true),
            (false, 100., false),
            (true, 2000., true),
        ] {
            let kept = ScrollHandle::new();
            let cx = probe::window(cx, move |_, _| {
                let column = EntryColumn::new("entry", "Entry", EntryShape::default())
                    .child(div().h(px(height)).w_full());
                let column = if own { column.scroll(&kept) } else { column };
                div().size(px(600.)).child(column).into_any_element()
            });
            // The fade is the one surface with a gradient; nothing else in
            // an empty column is painted.
            let painted = cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
                window.painted_quads().len()
            });
            let empty = probe::window(cx, |_, _| {
                div()
                    .size(px(600.))
                    .child(EntryColumn::new("entry", "Entry", EntryShape::default()))
                    .into_any_element()
            });
            let before = empty.update(|window, _| window.painted_quads().len());
            assert_eq!(
                painted - before,
                usize::from(fades),
                "a handle: {own}, {height} high"
            );
        }
    }
}
