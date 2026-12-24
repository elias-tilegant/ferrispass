//! One sentence at the foot of the list, about all that stands in it: what
//! waits until somebody has decided. It does not scroll.

use gpui::{
    App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::list_head::TEXT_EDGE;
use super::name::wrapped;
use super::nodes::spoken;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// The sentence with a hairline over it, as wide as the text of the rows.
#[derive(IntoElement)]
pub struct ListFoot {
    id: ElementId,
    words: SharedString,
}

impl ListFoot {
    pub fn new(id: impl Into<ElementId>, words: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            words: words.into(),
        }
    }
}

impl RenderOnce for ListFoot {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        spoken(
            div()
                .id(self.id)
                .debug_selector(|| "fp-list-foot".into())
                .role(Role::Label)
                .aria_value(self.words.clone()),
        )
        .flex_none()
        .mx(px(TEXT_EDGE))
        .pt(u(dimension::SPACE_12))
        .pb(u(dimension::SPACE_16))
        .border_t_1()
        .border_color(colors.border_separator.hsla)
        .text_style(TextStyle::Callout)
        .text_color(colors.text_secondary.hsla)
        .child(wrapped(self.words))
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::super::super::probe;
    use super::super::nodes::heard;
    use super::*;

    /// The sentence stands under the text of the rows and takes the lines it
    /// needs.
    #[gpui::test]
    fn the_sentence_stands_under_the_text_of_the_rows(cx: &mut TestAppContext) {
        const WORDS: &str = "Until you decide, your changes are not in the file, \
                             and nothing that was changed somewhere else arrives here.";
        let build = |_: &mut Window, _: &mut App| {
            div()
                .debug_selector(|| "list".into())
                .flex()
                .flex_col()
                .w(px(300.))
                .child(ListFoot::new("foot", WORDS))
                .into_any_element()
        };
        let said = heard::of(cx, build);
        assert_eq!((said.len(), said[0].value.as_str()), (1, WORDS));
        let cx = probe::window(cx, build);
        let list = cx.debug_bounds("list").expect("the list");
        let foot = cx.debug_bounds("fp-list-foot").expect("the sentence");
        assert_eq!(foot.left() - list.left(), px(TEXT_EDGE));
        assert_eq!(list.right() - foot.right(), px(TEXT_EDGE));
        assert!(foot.size.height > px(3. * 16. + 28.), "more than two lines");
    }
}
