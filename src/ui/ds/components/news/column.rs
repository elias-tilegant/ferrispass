//! The sheet of the page: the way back on top, and everything else in a
//! column that scrolls under it.

use gpui::{
    AnyElement, App, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, Role, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div, prelude::FluentBuilder as _, px,
};

use super::super::main_window::nodes::spoken;
use super::super::main_window::{
    EntryShape, GONE, QuietVerb, fold, fold_above, gone_above, more_below,
};
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// The title zone of a page that stands alone in the window, in points. The
/// lock screen has none, so nothing has to stay level with it.
const ZONE_ALONE: f32 = 60.;

/// The page, as the main region of the window.
#[derive(IntoElement)]
pub struct NewsColumn {
    id: ElementId,
    name: SharedString,
    shape: EntryShape,
    alone: bool,
    back: Option<QuietVerb>,
    scroll: ScrollHandle,
    children: Vec<AnyElement>,
}

impl NewsColumn {
    /// `name` is what VoiceOver reads for the region: the title of the page.
    /// Panics on an empty name, in every build.
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        shape: EntryShape,
        scroll: &ScrollHandle,
    ) -> Self {
        let name = name.into();
        assert!(!name.is_empty(), "a region needs a name");
        Self {
            id: id.into(),
            name,
            shape,
            alone: false,
            back: None,
            scroll: scroll.clone(),
            children: Vec::new(),
        }
    }

    /// It has the whole window, in the one tone the lock screen has.
    pub fn alone(mut self, alone: bool) -> Self {
        self.alone = alone;
        self
    }

    /// The way back. Its last letter stands where the column ends.
    pub fn back(mut self, verb: QuietVerb) -> Self {
        self.back = Some(verb);
        self
    }

    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_any_element());
        self
    }

    pub fn children<E: IntoElement>(mut self, children: impl IntoIterator<Item = E>) -> Self {
        let children = children.into_iter().map(IntoElement::into_any_element);
        self.children.extend(children);
        self
    }
}

impl RenderOnce for NewsColumn {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let (shape, alone, scroll) = (self.shape, self.alone, self.scroll);
        let surface = if alone {
            colors.bg_window.hsla
        } else {
            colors.bg_entry.hsla
        };
        // The column grows with the text, its side margins do not.
        let (points, pixels) = shape.column_max();
        let widest = u(points).to_pixels(window.rem_size()) + px(pixels);
        let column = move || -> Div { div().ml(shape.left()).max_w(widest).px(px(shape.margin())) };
        let zone = column().flex_none().child(
            div()
                .debug_selector(|| "fp-news-zone".into())
                .flex()
                .items_center()
                .justify_end()
                .h(u(if alone {
                    ZONE_ALONE
                } else {
                    dimension::HEIGHT_TITLEZONE
                }))
                .mr(u(-QuietVerb::PADDING))
                .children(
                    self.back
                        .map(|back| back.ends_at_edge())
                        .map(|back| div().debug_selector(|| "fp-news-back".into()).child(back)),
                ),
        );
        let body = div()
            .id("news-scroll")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .child(
                column()
                    .debug_selector(|| "fp-news-body".into())
                    .when(!alone, |body| body.pt(u(dimension::SPACE_8)))
                    .pb(u(dimension::SPACE_24))
                    .children(self.children),
            );
        let below = scroll.clone();
        spoken(
            div()
                .id(self.id)
                .debug_selector(|| "fp-news".into())
                .role(Role::Main)
                .aria_label(self.name)
                .flex()
                .flex_col()
                .size_full()
                .bg(surface)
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
                .child(fold_above(surface, GONE, move || gone_above(&scroll)))
                .child(fold(surface, move || more_below(&below))),
        )
    }
}
