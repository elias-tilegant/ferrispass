//! The ways into FerrisPass, on the welcome: two doors for what nearly
//! everybody does, and rows for the others.
//!
//! None of them is the copper one. Nothing is chosen yet, so Return does
//! nothing here, and nobody makes a vault by pressing it once too often. The
//! digit at the right is a key for those who look for one.

use std::rc::Rc;

use gpui::{
    App, ClickEvent, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px,
};

use super::super::button::{ClickHandler, PRESSED_OPACITY};
use super::super::chest::open_chest;
use super::super::main_window::control::{Press, outside_ring};
use super::super::main_window::nodes::spoken;
use super::BLEED;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{MEDIUM, TextStyle, TextStyled as _, u};

const DOOR_HEIGHT: f32 = 126.;
const DOOR_PADDING: f32 = 14.;
const PICTURE: f32 = 40.;
const PICTURE_RADIUS: f32 = 10.;
/// What the line under the title has room for, whether it needs it or not: so
/// the titles of two doors begin at the same height.
const TEXT: f32 = 2. * TextStyle::Callout.line_height();

/// What VoiceOver calls a way: its title, and the line under it.
fn name(title: &SharedString, text: Option<&SharedString>) -> SharedString {
    match text {
        Some(text) => format!("{title}. {text}").into(),
        None => title.clone(),
    }
}

/// The picture on a door.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoorSign {
    /// Open and empty: a vault that is still to be made.
    Chest,
    File,
}

/// One of the two large ways. Two of them stand side by side and share the
/// width.
#[derive(IntoElement)]
pub struct Door {
    key: u8,
    sign: DoorSign,
    title: SharedString,
    text: SharedString,
    handler: ClickHandler,
}

impl Door {
    /// `key` is the digit that does the same.
    pub fn new(
        key: u8,
        sign: DoorSign,
        title: impl Into<SharedString>,
        text: impl Into<SharedString>,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            key,
            sign,
            title: title.into(),
            text: text.into(),
            handler: Rc::new(handler),
        }
    }
}

impl RenderOnce for Door {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let key = self.key;
        let ink = colors.text_primary.hsla;
        let sign = match self.sign {
            DoorSign::Chest => open_chest(IconSize::Door22, ink, window).into_any_element(),
            DoorSign::File => glyph(FpIcon::File, IconSize::Door22)
                .text_color(ink)
                .into_any_element(),
        };
        let picture = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(u(PICTURE))
            .rounded(px(PICTURE_RADIUS))
            .border_1()
            .border_color(colors.tile_border.hsla)
            .bg(colors.tile_sid_bg.hsla)
            .child(sign);
        let door = div()
            .debug_selector(move || format!("fp-door-{key}"))
            .relative()
            .flex_1()
            .min_w(px(0.))
            .min_h(u(DOOR_HEIGHT))
            .p(u(DOOR_PADDING))
            .rounded(px(dimension::RADIUS_LG))
            .bg(colors.bg_entry_hover.hsla)
            .hover(|style| style.bg(colors.bg_selected.hsla))
            .flex()
            .flex_col()
            .justify_between()
            .child(picture)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(u(dimension::SPACE_2))
                    .child(
                        div()
                            .text_style(TextStyle::Headline)
                            .debug_selector(move || format!("fp-door-title-{key}"))
                            .child(self.title.clone()),
                    )
                    .child(
                        div()
                            .min_h(u(TEXT))
                            .text_style(TextStyle::Callout)
                            .text_color(colors.text_secondary.hsla)
                            .child(self.text.clone()),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .top(u(DOOR_PADDING))
                    .right(u(DOOR_PADDING))
                    .text_style(TextStyle::Caption)
                    .text_color(colors.text_tertiary.hsla)
                    .child(key.to_string()),
            );
        let (door, ringed) = Press::new(
            ("start-door", key as usize),
            name(&self.title, Some(&self.text)),
        )
        .handler(Some(self.handler))
        .make(door, window, cx);
        spoken(
            door.active(|style| style.opacity(PRESSED_OPACITY))
                .aria_keyshortcuts(key.to_string()),
        )
        .children(ringed.then(|| outside_ring(colors.focus_ring.hsla, Some(dimension::RADIUS_LG))))
    }
}

/// One of the ways that fewer take.
pub struct Way {
    key: u8,
    title: SharedString,
    text: Option<SharedString>,
    handler: ClickHandler,
    focus: Option<FocusHandle>,
    on_hover: Option<HoverHandler>,
}

type HoverHandler = Box<dyn Fn(&bool, &mut Window, &mut App)>;

impl Way {
    pub fn new(
        key: u8,
        title: impl Into<SharedString>,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            key,
            title: title.into(),
            text: None,
            handler: Rc::new(handler),
            focus: None,
            on_hover: None,
        }
    }

    pub fn text(mut self, text: impl Into<SharedString>) -> Self {
        self.text = Some(text.into());
        self
    }

    /// For a window whose arrows go through the ways.
    pub fn focus(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }

    /// Runs when the pointer comes and when it leaves.
    pub fn on_hover(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_hover = Some(Box::new(handler));
        self
    }
}

const WAY: f32 = 36.;
const WAY_OF_TWO_LINES: f32 = 56.;
/// Above the first line and below the last one, if the text takes two.
const AIR: f32 = 8.;

/// The rows with a hairline between them.
#[derive(IntoElement)]
pub struct Ways(Vec<Way>);

impl Ways {
    pub fn new(ways: impl IntoIterator<Item = Way>) -> Self {
        Self(ways.into_iter().collect())
    }
}

impl RenderOnce for Ways {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let rows: Vec<_> = (self.0.into_iter().enumerate())
            .map(|(n, way)| {
                let key = way.key;
                let height = if way.text.is_some() {
                    WAY_OF_TWO_LINES
                } else {
                    WAY
                };
                let named = name(&way.title, way.text.as_ref());
                let row = div()
                    .debug_selector(move || format!("fp-way-{key}"))
                    .relative()
                    .flex()
                    .items_center()
                    .gap(u(dimension::SPACE_12))
                    .mx(u(-BLEED))
                    .px(u(BLEED))
                    .min_h(u(height))
                    .when(way.text.is_some(), |row| row.py(u(AIR)))
                    .rounded(px(dimension::RADIUS_MD))
                    .hover(|style| style.bg(colors.bg_entry_hover.hsla))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_style(TextStyle::Body)
                                    .font_weight(MEDIUM)
                                    .truncate()
                                    .child(way.title),
                            )
                            .children(way.text.map(|text| {
                                div()
                                    .text_style(TextStyle::Callout)
                                    .text_color(colors.text_secondary.hsla)
                                    .line_clamp(2)
                                    .child(text)
                            })),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_style(TextStyle::Caption)
                            .text_color(colors.text_tertiary.hsla)
                            .ends_at_edge()
                            .child(key.to_string()),
                    );
                let (row, ringed) = Press::new(("start-way", key as usize), named)
                    .handler(Some(way.handler))
                    .focus(way.focus)
                    .make(row, window, cx);
                let row = row.when_some(way.on_hover, |row, handler| row.on_hover(handler));
                let row = spoken(
                    row.active(|style| style.opacity(PRESSED_OPACITY))
                        .aria_keyshortcuts(key.to_string()),
                )
                .children(
                    ringed
                        .then(|| outside_ring(colors.focus_ring.hsla, Some(dimension::RADIUS_MD))),
                );
                div()
                    .when(n > 0, |this| {
                        this.border_t_1().border_color(colors.entry_line.hsla)
                    })
                    .child(row)
            })
            .collect();
        div().w_full().flex().flex_col().children(rows)
    }
}
