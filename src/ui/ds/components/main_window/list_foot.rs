//! One sentence at the foot of the list, about all that stands in it: what
//! waits until somebody has decided. It does not scroll.

use gpui::{
    App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, RenderOnce,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::list_head::{ListHead, TEXT_EDGE};
use super::nodes::spoken;
use super::prose::prose;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// The hairline over it, which is as thin in large text.
const LINE: f32 = 1.;

/// The sentence with a hairline over it, as wide as the text of the rows.
#[derive(IntoElement)]
pub struct ListFoot {
    id: ElementId,
    words: SharedString,
}

impl ListFoot {
    /// How high it is with `words` in a list `wide` pixels wide. The rows have
    /// that much less room.
    pub fn height(words: &SharedString, wide: Pixels, window: &Window) -> Pixels {
        let lines = ListHead::lines_of(words, wide, window) as f32;
        let edges = dimension::SPACE_12 + dimension::SPACE_16;
        let points = edges + lines * TextStyle::Callout.line_height();
        u(points).to_pixels(window.rem_size()) + px(LINE)
    }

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
        .border_t(px(LINE))
        .border_color(colors.border_separator.hsla)
        .text_style(TextStyle::Callout)
        .text_color(colors.text_secondary.hsla)
        .child(prose(self.words))
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::super::super::probe;
    use super::super::nodes::heard;
    use super::*;
    use crate::app::settings::TextSize;
    use crate::ui::ds::text_size_points;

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

    /// The rows make room for it before it is drawn, so its height is known
    /// to the pixel.
    #[gpui::test]
    fn its_height_is_known_before(cx: &mut TestAppContext) {
        let long = "Until you decide, your changes are not in the file, and nothing that was \
                    changed somewhere else arrives here.";
        let number = "Move 3 plants into their place";
        for size in [TextSize::Standard, TextSize::Large].map(text_size_points) {
            for (words, wide) in [
                ("Short", 300.),
                (long, 300.),
                (number, 120.),
                (number, 130.),
            ] {
                let cx = probe::window(cx, move |window, _| {
                    window.set_rem_size(px(size));
                    let list = div().w(px(wide)).child(ListFoot::new("foot", words));
                    list.into_any_element()
                });
                let known =
                    cx.update(|window, _| ListFoot::height(&words.into(), px(wide), window));
                let foot = cx.debug_bounds("fp-list-foot").expect("the sentence");
                assert!((foot.size.height - known).abs() < px(0.5), "{words} {wide}");
            }
        }
    }
}
