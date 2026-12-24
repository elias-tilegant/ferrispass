//! The title of the page and the sentence under it.

use gpui::{
    App, Div, ElementId, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px,
};
use gpui_base::SelectableText;

use super::super::main_window::EntryShape;
use super::super::main_window::axis::{Hairline, line};
use super::super::main_window::control::outside_ring;
use super::super::main_window::name::wrapped;
use super::super::main_window::nodes::spoken;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// Two words that are this long together may stand on two lines after all, in
/// letters: in a narrow column with large text they need one each.
const LONGEST_PAIR: usize = 24;

/// `text` with its last two words kept together, so that none of them stands
/// alone on the last line.
pub(super) fn in_company(text: &SharedString) -> SharedString {
    let Some((before, last)) = text.rsplit_once(' ') else {
        return text.clone();
    };
    let next = before.rsplit(' ').next().unwrap_or_default();
    if next.chars().count() + last.chars().count() > LONGEST_PAIR {
        return text.clone();
    }
    format!("{before}\u{a0}{last}").into()
}

/// A sentence VoiceOver reads as it is.
pub(super) fn sentence(id: impl Into<ElementId>, text: SharedString) -> Div {
    let words = wrapped(in_company(&text));
    div().child(spoken(div().id(id).role(Role::Label).aria_value(text)).child(words))
}

/// The head of the page. It has the focus when the page opens, so that
/// VoiceOver begins there, but it is no stop for Tab.
#[derive(IntoElement)]
pub struct NewsHead {
    id: ElementId,
    shape: EntryShape,
    title: SharedString,
    sentence: Option<SharedString>,
    selectable: bool,
    focus: Option<FocusHandle>,
}

impl NewsHead {
    /// Panics on an empty title, in every build.
    pub fn new(
        id: impl Into<ElementId>,
        shape: EntryShape,
        title: impl Into<SharedString>,
    ) -> Self {
        let title = title.into();
        assert!(!title.is_empty(), "a heading needs words");
        Self {
            id: id.into(),
            shape,
            title,
            sentence: None,
            selectable: false,
            focus: None,
        }
    }

    pub fn sentence(mut self, sentence: Option<SharedString>) -> Self {
        self.sentence = sentence;
        self
    }

    /// Whether the sentence can be selected and copied. It is for one that
    /// names a file: somebody has to find that file.
    pub fn selectable(mut self, selectable: bool) -> Self {
        self.selectable = selectable;
        self
    }

    pub fn focus_handle(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }
}

impl RenderOnce for NewsHead {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let ringed = self
            .focus
            .as_ref()
            .is_some_and(|focus| focus.is_focused(window) && window.last_input_was_keyboard());
        let title = spoken(
            div()
                .id((self.id.clone(), "title"))
                .debug_selector(|| "fp-news-title".into())
                .role(Role::Heading)
                .aria_level(1)
                .aria_label(self.title.clone()),
        )
        .when_some(self.focus, |title, focus| {
            title.track_focus(&focus.tab_stop(false))
        })
        .relative()
        .max_w_full()
        .text_style(TextStyle::Display)
        .child(wrapped(in_company(&self.title)))
        .children(ringed.then(|| outside_ring(colors.focus_ring.hsla, Some(dimension::RADIUS_XS))));
        let under = self.sentence.map(|text| {
            let words = if self.selectable {
                let marked = colors.bg_selected.hsla;
                let id = (self.id.clone(), "path");
                let words = SelectableText::new(id, text.clone()).selection_color(marked);
                let node = div().id((self.id.clone(), "sentence"));
                div()
                    .cursor_text()
                    .child(spoken(node.role(Role::Label).aria_value(text)).child(words))
            } else {
                sentence((self.id.clone(), "sentence"), text)
            };
            words
                .debug_selector(|| "fp-news-sentence".into())
                .pt(u(dimension::SPACE_4))
                .text_color(colors.text_secondary.hsla)
        });
        let value = div()
            .debug_selector(|| "fp-news-head".into())
            .min_w(px(0.))
            .pb(u(dimension::SPACE_16))
            // The ring goes around the words and not around the line.
            .child(div().flex().child(title))
            .children(under);
        line(self.shape, None, 0., value, Hairline::None, cx)
    }
}
