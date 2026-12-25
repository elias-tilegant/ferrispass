//! Things to press or to type, large on the ground: the keys that bring the
//! panel up, the chest of the menu bar where there are none, and the code for
//! the browser.
//!
//! Once the keys were pressed they go down and turn patina: that is the whole
//! answer, and it needs no figure.

use gpui::{
    App, BoxShadow, Div, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, point,
    prelude::FluentBuilder as _, px,
};

use super::super::main_window::nodes::spoken;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

const KEY: (f32, f32) = (76., 72.);
/// As narrow as "Command" allows.
const NARROW_KEY: f32 = 62.;
const KEYS_BELOW: f32 = 44.;
const CODE_KEY: (f32, f32) = (40., 56.);
const CODE_GAP: f32 = 5.;
/// The gap in the middle of a code, for the eye.
const CODE_MIDDLE: f32 = 17.;
const CODE_BELOW: f32 = 52.;
const CODE_RADIUS: f32 = 10.;
/// How far a key goes down, and how high it stands, in points.
const THROW: f32 = 3.;

/// The edge a key stands on.
fn stands() -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: gpui::black().opacity(0.25),
        offset: point(px(0.), px(THROW)),
        blur_radius: px(0.),
        spread_radius: px(0.),
        inset: false,
    }]
}

/// What the keys say about the shortcut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Waits,
    Worked,
}

/// The keys of a shortcut, one beside the other.
#[derive(IntoElement)]
pub struct BigKeys {
    says: SharedString,
    keys: Vec<(Option<SharedString>, SharedString)>,
    state: State,
}

impl BigKeys {
    /// `says` is what VoiceOver reads for all of them: "Control, Option,
    /// Command, P". Each key has its sign and its name, or a letter alone.
    pub fn new(
        says: impl Into<SharedString>,
        keys: impl IntoIterator<Item = (Option<SharedString>, SharedString)>,
    ) -> Self {
        Self {
            says: says.into(),
            keys: keys.into_iter().collect(),
            state: State::Waits,
        }
    }

    pub fn worked(mut self, worked: bool) -> Self {
        if worked {
            self.state = State::Worked;
        }
        self
    }
}

impl RenderOnce for BigKeys {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = self.state;
        let keys = (self.keys.into_iter().enumerate())
            .map(|(n, (sign, name))| key(n, sign, name, state, cx).flex_none());
        picture("start-keys", self.says)
            .debug_selector(|| "fp-big-keys".into())
            .mb(u(KEYS_BELOW))
            .gap(u(dimension::SPACE_8))
            .children(keys)
    }
}

/// The same keys in a picture on another page. They say nothing, and where
/// there is no room for five of them they get narrower.
pub(in crate::ui::ds::components) fn keys_in_a_picture(
    keys: Vec<(Option<SharedString>, SharedString)>,
    cx: &App,
) -> Div {
    let keys = (keys.into_iter().enumerate()).map(|(n, (sign, name))| {
        let key = key(n, sign, name, State::Waits, cx);
        key.flex_shrink(1.).min_w(u(NARROW_KEY))
    });
    div()
        .debug_selector(|| "fp-big-keys".into())
        .flex()
        .justify_center()
        .w_full()
        .gap(u(dimension::SPACE_8))
        .children(keys)
}

/// One key, the `n`th: its sign over its name, or a letter alone.
fn key(n: usize, sign: Option<SharedString>, name: SharedString, state: State, cx: &App) -> Div {
    let colors = cx.ds().colors;
    let (surface, ink) = match state {
        State::Waits => (
            colors.ground_selected.hsla,
            colors.ground_selected_text.hsla,
        ),
        State::Worked => (colors.ground_ok.hsla, colors.ground_lit_text.hsla),
    };
    div()
        .debug_selector(move || format!("fp-big-key-{n}"))
        .relative()
        .w(u(KEY.0))
        .h(u(KEY.1))
        .rounded(px(dimension::RADIUS_LG))
        .bg(surface)
        .text_color(ink)
        .map(|key| match state {
            State::Waits => key.shadow(stands()),
            State::Worked => key.top(px(THROW)),
        })
        .map(|key| match sign {
            Some(sign) => key
                .child(
                    div()
                        .absolute()
                        .top(u(dimension::SPACE_8))
                        .right(u(10.))
                        .text_style(TextStyle::Title2)
                        .font_weight(gpui::FontWeight::NORMAL)
                        .child(sign),
                )
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom(u(9.))
                        .text_center()
                        .text_style(TextStyle::Caption)
                        .child(name),
                ),
            // "P" is as large as on a keyboard. "Space" would not fit.
            None => key
                .flex()
                .items_center()
                .justify_center()
                .text_style(if name.chars().count() > 3 {
                    TextStyle::Callout
                } else {
                    TextStyle::Title1
                })
                .font_weight(crate::ui::ds::typography::MEDIUM)
                .child(name),
        })
}

/// The chest of the menu bar, as large as a key and flat, since it is not here
/// that somebody clicks it. The page names it in words, so VoiceOver does not
/// hear of it twice.
#[derive(IntoElement)]
pub struct BigChest;

impl RenderOnce for BigChest {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        div()
            .debug_selector(|| "fp-big-chest".into())
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .mb(u(KEYS_BELOW))
            .w(u(KEY.0))
            .h(u(KEY.1))
            .rounded(px(dimension::RADIUS_LG))
            .bg(colors.ground_selected.hsla)
            .child(
                glyph(FpIcon::Shell, IconSize::Drop32).text_color(colors.ground_selected_text.hsla),
            )
    }
}

/// One picture for VoiceOver, with `says` for its name.
fn picture(id: &'static str, says: SharedString) -> gpui::Stateful<Div> {
    spoken(div().id(id).role(Role::Image).aria_label(says))
        .flex()
        .flex_none()
}

/// The letters somebody types in the browser.
#[derive(IntoElement)]
pub struct CodeKeys {
    name: SharedString,
    code: SharedString,
}

impl CodeKeys {
    /// How many empty keys stand there while no code is good for anything.
    const EXPECTED: usize = 8;

    /// `name` is what VoiceOver says before the letters. They are read one by
    /// one: as a word nobody could type them.
    pub fn new(name: impl Into<SharedString>, code: impl Into<SharedString>) -> Self {
        Self {
            name: name.into(),
            code: code.into(),
        }
    }
}

impl RenderOnce for CodeKeys {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let letters: Vec<Option<char>> = if self.code.is_empty() {
            vec![None; Self::EXPECTED]
        } else {
            self.code
                .chars()
                .filter(|c| c.is_alphanumeric())
                .map(Some)
                .collect()
        };
        let spelled: Vec<String> = letters.iter().flatten().map(char::to_string).collect();
        let says = if spelled.is_empty() {
            self.name
        } else {
            format!("{}: {}", self.name, spelled.join(", ")).into()
        };
        let flat = spelled.is_empty();
        let (surface, ink) = if flat {
            (colors.ground_hover.hsla, colors.ground_text_secondary.hsla)
        } else {
            (
                colors.ground_selected.hsla,
                colors.ground_selected_text.hsla,
            )
        };
        let middle = letters.len() / 2;
        let halves = letters.len().is_multiple_of(2);
        let keys = (letters.into_iter().enumerate()).map(|(n, letter)| {
            div()
                .flex_none()
                .w(u(CODE_KEY.0))
                .h(u(CODE_KEY.1))
                .when(halves && n == middle, |key| key.ml(u(CODE_MIDDLE)))
                .rounded(px(CODE_RADIUS))
                .bg(surface)
                .when(!flat, |key| key.shadow(stands()))
                .flex()
                .items_center()
                .justify_center()
                .text_style(TextStyle::Code)
                .children(letter.map(|letter| letter.to_string()))
        });
        picture("start-code", says)
            .debug_selector(|| "fp-code-keys".into())
            .mb(u(CODE_BELOW))
            .gap(u(CODE_GAP))
            .text_color(ink)
            .children(keys)
    }
}
