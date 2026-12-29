//! A license to read. It scrolls, and a part of it can be selected, over
//! several paragraphs as well.

use std::rc::Rc;

use gpui::{
    App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, Role,
    ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _,
};
use gpui_base::SelectableText;

use super::super::main_window::nodes::spoken;
use super::SIDE;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// More air than such small letters have elsewhere: it is much to read.
const LINE: f32 = 18.;
const BETWEEN: f32 = 10.;

/// Fills what it stands in. The caller keeps the paragraphs, so that nothing is
/// put together anew for a frame.
#[derive(IntoElement)]
pub struct LicenseText {
    id: ElementId,
    paragraphs: Rc<[SharedString]>,
    scroll: ScrollHandle,
}

impl LicenseText {
    pub fn new(
        id: impl Into<ElementId>,
        paragraphs: Rc<[SharedString]>,
        scroll: &ScrollHandle,
    ) -> Self {
        Self {
            id: id.into(),
            paragraphs,
            scroll: scroll.clone(),
        }
    }
}

impl RenderOnce for LicenseText {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let marked = colors.bg_selected.hsla;
        let paragraphs = self.paragraphs.iter().cloned().enumerate();
        let paragraphs = paragraphs.map(|(at, text)| {
            let id = ElementId::from((self.id.clone(), format!("paragraph-{at}")));
            // The kit puts what is selected in several of them together, in this
            // order.
            let words = SelectableText::new((id.clone(), "words"), text.clone())
                .document_order(at as u64)
                .selection_color(marked);
            spoken(div().id(id).role(Role::Label).aria_value(text))
                .debug_selector(move || format!("fp-about-paragraph-{at}"))
                .when(at > 0, |this| this.pt(u(BETWEEN)))
                .child(words)
        });
        div()
            .id(self.id.clone())
            .debug_selector(|| "fp-about-text".into())
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px(u(SIDE))
            .pb(u(dimension::SPACE_24))
            .cursor_text()
            .text_style(TextStyle::Callout)
            .line_height(u(LINE))
            .text_color(colors.text_secondary.hsla)
            .children(paragraphs)
    }
}
