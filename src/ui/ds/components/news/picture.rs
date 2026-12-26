//! The pictures of the page. They are drawn from the parts of the app, so
//! that they follow the look, the text size and the shortcut that is set. The
//! words beside them say it all, so VoiceOver hears nothing of them.

use gpui::{
    App, Div, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce,
    SharedString, Styled as _, Window, div, prelude::FluentBuilder as _, px, rgb, svg,
};

use super::super::start::keys::keys_in_a_picture;
use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{MEDIUM, TextStyle, TextStyled as _, u};

/// The height of the picture with the keys, in points.
const KEYS: f32 = 136.;

/// A row of the picture with the entries, in points.
const ROW: f32 = 36.;

/// The large thing somebody sees under a sentence.
#[derive(IntoElement)]
pub enum Picture {
    /// The keys of a shortcut, the same as in the first start: the sign of
    /// each and its name, or a letter alone.
    Keys(Vec<(Option<SharedString>, SharedString)>),
    /// Three rows of the page "Security". They are always the same three, and
    /// never entries of the person who looks at it.
    Entries,
}

/// An entry that stands for one of a kind.
struct Example {
    drawing: &'static str,
    /// The ground of its picture. A website brings its own colors, which are
    /// the same by day and by night, so they are no tokens.
    ground: u32,
    name: SharedString,
    state: SharedString,
    is_expired: bool,
}

fn examples() -> [Example; 3] {
    [
        Example {
            drawing: "icons/example/library.svg",
            ground: 0x22446e,
            name: tr!("news.example.library"),
            state: tr!("news.example.expired"),
            is_expired: true,
        },
        Example {
            drawing: "icons/example/bookshop.svg",
            ground: 0x8e4a2c,
            name: tr!("news.example.bookshop"),
            state: tr!("news.example.reused"),
            is_expired: false,
        },
        Example {
            drawing: "icons/example/photos.svg",
            ground: 0x2c6e7c,
            name: tr!("news.example.photos"),
            state: tr!("news.example.easy_to_guess"),
            is_expired: false,
        },
    ]
}

impl Example {
    fn row(self, first: bool, cx: &App) -> Div {
        let colors = cx.ds().colors;
        let side = u(dimension::HEIGHT_CONTROL_SM);
        let tile = div()
            .flex_none()
            .size(side)
            .rounded(px(dimension::RADIUS_SM))
            .overflow_hidden()
            .bg(rgb(self.ground))
            .child(
                svg()
                    .path(self.drawing)
                    .size(side)
                    .text_color(gpui::white()),
            );
        let ink = if self.is_expired {
            colors.status_attention_text.hsla
        } else {
            colors.text_secondary.hsla
        };
        let state = div()
            .debug_selector(|| "fp-example-state".into())
            .flex()
            .flex_none()
            .items_center()
            .gap(u(5.))
            .text_style(TextStyle::Callout)
            .text_color(ink)
            .ends_at_edge()
            .when(self.is_expired, |state| {
                state.child(glyph(FpIcon::Clock, IconSize::Standard16).text_color(ink))
            })
            .child(self.state);
        div()
            .debug_selector(|| "fp-example".into())
            .flex()
            .items_center()
            .gap(u(10.))
            .h(u(ROW))
            .when(!first, |row| {
                row.border_t_1().border_color(colors.border_separator.hsla)
            })
            .child(tile)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .font_weight(MEDIUM)
                    .child(self.name),
            )
            .child(state)
    }
}

impl RenderOnce for Picture {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let edge: Option<Hsla> = (cx.ds().mode)
            .increased_contrast()
            .then_some(colors.border_separator.hsla);
        let ground = div()
            .debug_selector(|| "fp-picture".into())
            .w_full()
            .rounded(px(dimension::RADIUS_LG))
            .bg(colors.ground_bg.hsla)
            .when_some(edge, |ground, edge| ground.border_1().border_color(edge));
        match self {
            Self::Keys(keys) => ground
                .flex()
                .items_center()
                .h(u(KEYS))
                .px(u(dimension::SPACE_16))
                // The edge a key stands on is a part of it.
                .pb(px(3.))
                .child(keys_in_a_picture(keys, cx)),
            Self::Entries => ground.p(u(dimension::SPACE_16)).child(
                div()
                    .debug_selector(|| "fp-picture-sheet".into())
                    .rounded(px(dimension::RADIUS_MD))
                    .bg(colors.bg_entry.hsla)
                    .py(u(dimension::SPACE_4))
                    .px(u(14.))
                    .children(
                        (examples().into_iter().enumerate())
                            .map(|(at, example)| example.row(at == 0, cx)),
                    ),
            ),
        }
    }
}
