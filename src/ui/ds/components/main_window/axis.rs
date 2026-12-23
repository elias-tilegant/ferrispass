//! The axis of the entry and the column that hangs on it.
//!
//! Everything about an entry hangs on one vertical line: what a value is
//! called ends 20 before it, the value and the hairline over it start on it.
//! [`line`] is that row of two; the parts of the entry are made of it, and
//! none of them sets a label or a value any other way. In a stacked entry the
//! label stands above its value instead.

use gpui::{
    AnyElement, App, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, Role, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div, prelude::FluentBuilder as _, px,
};

use super::EntryShape;
use super::fold::{fold, more_below};
use super::list_head::ZONE;
use super::nodes::spoken;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// What the pointer and the focus reach beyond the column on either side, in
/// pixels.
pub(super) const REACH: f32 = dimension::SPACE_8;

/// Whether a line opens a group, with a hairline over it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Hairline {
    #[default]
    None,
    Above,
}

/// A label and its value on the axis. `top` is where the label starts below
/// the top of the line, in points, so that its text stands level with the
/// value beside it.
pub(super) fn line(
    shape: EntryShape,
    label: Option<Div>,
    top: f32,
    value: Div,
    hairline: Hairline,
    cx: &App,
) -> Div {
    let colors = cx.ds().colors;
    let lined = hairline == Hairline::Above;
    let styled = |label: Div| label.text_style(TextStyle::Callout).whitespace_nowrap();
    if shape.stacked() {
        return div()
            .flex()
            .flex_col()
            .w_full()
            .when(lined, |this| {
                this.border_t_1()
                    .border_color(colors.entry_line.hsla)
                    .pt(u(10.))
            })
            .children(
                label.map(|label| styled(label).flex().text_color(colors.text_secondary.hsla)),
            )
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
                .w(u(shape.label()))
                .pt(u(top))
                .text_color(colors.text_secondary.hsla)
                .children(label.map(styled)),
        )
        .child(value.flex_1().min_w(px(0.)).when(lined, |this| {
            this.border_t_1().border_color(colors.entry_line.hsla)
        }))
}

/// Two thirds for the main thing and the rest for a second one, as the first
/// step and the main action have it. The two are 8 apart; a verb in the
/// second starts its word another 8 in, which is where the third column of a
/// system line starts.
pub(super) fn thirds(first: impl IntoElement, second: Option<AnyElement>) -> Div {
    div()
        .flex()
        .items_center()
        .w_full()
        .child(
            div()
                .flex_none()
                .flex()
                .w(gpui::relative(2. / 3.))
                // Two thirds less 16. The padding keeps the 16 free, since a
                // share and points do not add up in one width.
                .pr(u(dimension::SPACE_16))
                .child(first),
        )
        .children(second.map(|second| {
            div()
                .flex()
                .flex_1()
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
        let body = div()
            .id("body")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .child(
                column()
                    .debug_selector(|| "fp-entry-body".into())
                    .pt(u(dimension::SPACE_8))
                    .pb(u(dimension::SPACE_24))
                    .children(self.children),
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
                .child(body)
                .child(fold(colors.bg_entry.hsla, move || more_below(&scroll))),
        )
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::super::super::probe;
    use super::*;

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
