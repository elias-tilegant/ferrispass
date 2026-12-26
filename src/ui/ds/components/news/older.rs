//! The updates before this one: a line for each, which unfolds to what it
//! brought.

use std::rc::Rc;

use gpui::{
    App, ClickEvent, Div, ElementId, FocusHandle, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, prelude::FluentBuilder as _, px,
};

use super::super::button::ClickHandler;
use super::super::main_window::axis::{Hairline, label, line};
use super::super::main_window::control::{Press, outside_ring};
use super::super::main_window::nodes::spoken;
use super::super::main_window::prose;
use super::super::main_window::{EntryShape, QuietVerb};
use super::super::settings::{InView, Unfolds};
use super::head::sentence;
use super::row::TEXT;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, tabular_figures, u};

/// The column of the numbers, in points: "0.9.6" fits, and "1.10.12" needs
/// the wider one.
const NUMBER: f32 = 36.;
const LONG_NUMBER: f32 = 50.;
/// The most letters of a number the first one holds.
const SHORT: usize = 5;
const GAP: f32 = dimension::SPACE_12;

/// One of them.
pub struct OlderVersion {
    id: ElementId,
    number: SharedString,
    headline: SharedString,
    date: Option<SharedString>,
    texts: Vec<SharedString>,
    is_open: bool,
    focus: Option<FocusHandle>,
    on_click: Option<ClickHandler>,
}

impl OlderVersion {
    pub fn new(
        id: impl Into<ElementId>,
        number: impl Into<SharedString>,
        headline: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            number: number.into(),
            headline: headline.into(),
            date: None,
            texts: Vec::new(),
            is_open: false,
            focus: None,
            on_click: None,
        }
    }

    pub fn date(mut self, date: Option<SharedString>) -> Self {
        self.date = date;
        self
    }

    /// What it brought, and whether that shows. Without any there is nothing
    /// to unfold, and it is a line to read.
    pub fn texts(mut self, texts: Vec<SharedString>, is_open: bool) -> Self {
        self.texts = texts;
        self.is_open = is_open;
        self
    }

    pub fn focus_handle(mut self, focus: Option<FocusHandle>) -> Self {
        self.focus = focus;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }

    /// Everything the line shows, in the order it shows it.
    fn says(&self) -> String {
        let parts = [Some(&self.number), Some(&self.headline), self.date.as_ref()];
        let parts: Vec<&str> = parts.into_iter().flatten().map(|text| &**text).collect();
        parts.join(", ")
    }

    fn render(self, column: f32, page: &ScrollHandle, window: &mut Window, cx: &mut App) -> Div {
        let colors = cx.ds().colors;
        let hover = colors.bg_entry_hover.hsla;
        let quiet = colors.text_secondary.hsla;
        let says = self.says();
        let unfolds = !self.texts.is_empty() && self.on_click.is_some();
        let is_open = unfolds && self.is_open;
        let id = self.id;
        let chevron = if is_open {
            FpIcon::ChevronDown
        } else {
            FpIcon::ChevronRight
        };
        let row = div()
            .debug_selector(|| "fp-older".into())
            .relative()
            .flex()
            .items_start()
            .gap(u(GAP))
            .p(u(dimension::SPACE_8))
            .rounded(px(dimension::RADIUS_MD))
            .line_height(u(TEXT))
            .child(
                div()
                    .flex_none()
                    .w(u(column))
                    .font_weight(FontWeight::SEMIBOLD)
                    .font_features(tabular_figures())
                    .child(self.number),
            )
            .child(
                prose(self.headline.clone())
                    .debug_selector(|| "fp-older-headline".into())
                    .flex_1()
                    .min_w(px(0.)),
            )
            .children(self.date.map(|date| {
                div()
                    .debug_selector(|| "fp-older-date".into())
                    .flex_none()
                    .text_style(TextStyle::Callout)
                    .line_height(u(TEXT))
                    .font_features(tabular_figures())
                    .text_color(quiet)
                    .ends_at_edge()
                    .child(date)
            }))
            .child(
                // The dates end in one line, whether the line unfolds or not.
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(u(dimension::SPACE_12))
                    .h(u(TEXT))
                    .children(unfolds.then(|| glyph(chevron, IconSize::Chip12).text_color(quiet))),
            );
        let row = if unfolds {
            let press = Press::new(id.clone(), says)
                .focus(self.focus)
                .handler(self.on_click);
            let row = row
                .hover(move |style| style.bg(hover))
                .when(is_open, |row| row.bg(hover));
            let (row, ringed) = press.make(row, window, cx);
            let ring = colors.focus_ring.hsla;
            spoken(row.aria_expanded(is_open))
                .children(ringed.then(|| outside_ring(ring, Some(dimension::RADIUS_MD))))
        } else {
            spoken(row.id(id.clone()).role(Role::Label).aria_value(says))
        };
        let texts = is_open.then(|| {
            let texts = (self.texts.into_iter().enumerate()).map(|(at, text)| {
                sentence((id.clone(), format!("text-{at}")), text)
                    .when(at > 0, |text| text.pt(u(5.)))
            });
            let texts = div()
                .debug_selector(|| "fp-older-texts".into())
                .pt(u(7.))
                .pb(u(dimension::SPACE_12))
                .pl(u(dimension::SPACE_8 + column + GAP))
                .pr(u(dimension::SPACE_8))
                .text_color(quiet)
                .children(texts);
            Unfolds::new((id.clone(), "texts"), texts)
        });
        let whole = div().child(row).children(texts);
        let view = InView::new((id, "view"), page, whole);
        div().child(if is_open { view.grows() } else { view })
    }
}

/// All of them under one hairline, with the way to the list on the web.
#[derive(IntoElement)]
pub struct OlderVersions {
    shape: EntryShape,
    label: SharedString,
    versions: Vec<OlderVersion>,
    all: Option<QuietVerb>,
    page: ScrollHandle,
}

impl OlderVersions {
    /// `page` comes along when Tab goes to one of them.
    pub fn new(shape: EntryShape, label: impl Into<SharedString>, page: &ScrollHandle) -> Self {
        Self {
            shape,
            label: label.into(),
            versions: Vec::new(),
            all: None,
            page: page.clone(),
        }
    }

    pub fn versions(mut self, versions: impl IntoIterator<Item = OlderVersion>) -> Self {
        self.versions.extend(versions);
        self
    }

    /// The way to every version there has been. Its word starts on the axis.
    pub fn all(mut self, verb: QuietVerb) -> Self {
        self.all = Some(verb);
        self
    }
}

impl RenderOnce for OlderVersions {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let is_long = |version: &OlderVersion| version.number.chars().count() > SHORT;
        let column = if self.versions.iter().any(is_long) {
            LONG_NUMBER
        } else {
            NUMBER
        };
        let page = self.page;
        let versions: Vec<_> = (self.versions.into_iter())
            .map(|version| version.render(column, &page, window, cx))
            .collect();
        let all = self.all.map(|verb| {
            let verb = div()
                .debug_selector(|| "fp-older-all".into())
                .flex()
                .child(verb);
            InView::new("news-all-versions-view", &page, verb)
        });
        let value = div().py(u(dimension::SPACE_4)).child(
            // The surface under the pointer reaches beyond the text on both
            // sides. The text stays on the axis.
            div()
                .mx(u(-dimension::SPACE_8))
                .children(versions)
                .children(all.map(|all| div().pt(u(dimension::SPACE_4)).child(all))),
        );
        let before = label(self.shape, self.label);
        div()
            .debug_selector(|| "fp-older-versions".into())
            .pt(u(dimension::SPACE_24))
            .child(line(
                self.shape,
                Some(before),
                14.,
                value,
                Hairline::Above,
                cx,
            ))
    }
}
