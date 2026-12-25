//! The rows of the small window: one that leads on, and one that leads to the
//! browser and says before that what becomes of the words there.

use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, FocusHandle, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, RenderOnce, Role, SharedString, Styled as _, Window, div, px,
};

use super::super::button::ClickHandler;
use super::super::main_window::control::{Press, inside_ring};
use super::super::main_window::nodes::spoken;
use super::super::news::in_company;
use super::{BLEED, SIDE};
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// The height of a row with one line, and with a second one under it.
const ONE_LINE: f32 = 38.;
const TWO_LINES: f32 = 50.;

/// `rows` with a hairline between each two.
pub fn between_hairlines<E: IntoElement>(
    rows: impl IntoIterator<Item = E>,
    cx: &App,
) -> Vec<AnyElement> {
    let line = cx.ds().colors.entry_line.hsla;
    let mut all = Vec::new();
    for (at, row) in rows.into_iter().enumerate() {
        if at > 0 {
            all.push(hairline(line).into_any_element());
        }
        all.push(row.into_any_element());
    }
    all
}

pub(super) fn hairline(color: Hsla) -> Div {
    div()
        .debug_selector(|| "fp-about-hairline".into())
        .flex_none()
        .w_full()
        .h(px(1.))
        .bg(color)
}

/// Where a row leads.
#[derive(Clone, Debug, PartialEq, Eq)]
enum End {
    /// To another page.
    On,
    /// To the browser. VoiceOver reads that it opens one.
    Out(SharedString),
}

/// A row that is pressed as a whole.
#[derive(IntoElement)]
pub struct AboutRow {
    id: ElementId,
    title: SharedString,
    beside: Option<SharedString>,
    under: Option<SharedString>,
    end: End,
    focus: Option<FocusHandle>,
    handler: Option<ClickHandler>,
}

impl AboutRow {
    /// A row that leads to another page.
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            beside: None,
            under: None,
            end: End::On,
            focus: None,
            handler: None,
        }
    }

    /// It leads to the browser, to the site that is called `site`. `says` is
    /// what VoiceOver reads about that.
    pub fn leads_out(
        mut self,
        site: impl Into<SharedString>,
        says: impl Into<SharedString>,
    ) -> Self {
        self.beside = Some(site.into());
        self.end = End::Out(says.into());
        self
    }

    /// A second line, such as the license of what the first one names.
    pub fn under(mut self, words: impl Into<SharedString>) -> Self {
        self.under = Some(words.into());
        self
    }

    pub fn focus_handle(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.handler = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for AboutRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let hover = colors.bg_entry_hover.hsla;
        let quiet = colors.text_secondary.hsla;
        let sign = match self.end {
            End::On => FpIcon::ChevronRight,
            End::Out(_) => FpIcon::OpenExternal,
        };
        let name = match (&self.beside, &self.under) {
            (Some(more), _) | (_, Some(more)) => format!("{}, {more}", self.title).into(),
            (None, None) => self.title.clone(),
        };
        let height = if self.under.is_some() {
            TWO_LINES
        } else {
            ONE_LINE
        };
        let row = div()
            .debug_selector(|| "fp-about-row".into())
            .relative()
            .flex_none()
            .mx(u(-BLEED))
            .px(u(BLEED))
            .h(u(height))
            .flex()
            .items_center()
            .gap(u(10.))
            .rounded(px(dimension::RADIUS_MD))
            .hover(move |style| style.bg(hover))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .child(
                        div()
                            .debug_selector(|| "fp-about-row-title".into())
                            .text_style(TextStyle::RowTitle)
                            .truncate()
                            .child(self.title),
                    )
                    .children(self.under.map(|words| {
                        div()
                            .debug_selector(|| "fp-about-row-under".into())
                            .pt(u(1.))
                            .text_style(TextStyle::Callout)
                            .text_color(quiet)
                            .truncate()
                            .child(words)
                    })),
            )
            .children(self.beside.map(|words| {
                div()
                    .flex_none()
                    .text_style(TextStyle::Callout)
                    .text_color(quiet)
                    .child(words)
            }))
            .child(leads(sign, colors.text_tertiary.hsla));
        let mut press = Press::new(self.id, name)
            .focus(self.focus)
            .handler(self.handler);
        if let End::Out(says) = self.end {
            press = press.acts_as(Role::Link);
            press.description = Some(says);
        }
        let (row, ringed) = press.make(row, window, cx);
        let ring = colors.focus_ring.hsla;
        spoken(row).children(ringed.then(|| inside_ring(ring, Some(dimension::RADIUS_MD))))
    }
}

/// The sign at the end of a row. Its box ends where the hairline does.
fn leads(sign: FpIcon, ink: Hsla) -> Div {
    div()
        .debug_selector(|| "fp-about-leads".into())
        .flex()
        .flex_none()
        .child(glyph(sign, IconSize::Chip12).text_color(ink))
}

/// A way to report something, which leads to the browser.
#[derive(IntoElement)]
pub struct ReportWay {
    id: ElementId,
    title: SharedString,
    site: SharedString,
    says: Vec<SharedString>,
    leaves: SharedString,
    focus: Option<FocusHandle>,
    handler: Option<ClickHandler>,
}

impl ReportWay {
    /// `site` is where it leads, and `leaves` what VoiceOver reads about that.
    pub fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        site: impl Into<SharedString>,
        leaves: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            site: site.into(),
            says: Vec::new(),
            leaves: leaves.into(),
            focus: None,
            handler: None,
        }
    }

    /// What somebody has to know before they go there, a line for each.
    pub fn says(mut self, says: impl IntoIterator<Item = SharedString>) -> Self {
        self.says.extend(says);
        self
    }

    pub fn focus_handle(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.handler = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for ReportWay {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let hover = colors.bg_entry_hover.hsla;
        let quiet = colors.text_secondary.hsla;
        let line = TextStyle::Body.line_height();
        let name = format!("{}, {}", self.title, self.site);
        let description = [self.says.join(" "), self.leaves.to_string()].join(" ");
        let row = div()
            .debug_selector(|| "fp-about-way".into())
            .relative()
            .flex_none()
            .mx(u(-BLEED))
            .px(u(BLEED))
            .pt(u(11.))
            .pb(u(dimension::SPACE_12))
            .rounded(px(dimension::RADIUS_MD))
            .hover(move |style| style.bg(hover))
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(u(line))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .text_style(TextStyle::Headline)
                            .truncate()
                            .child(self.title),
                    )
                    .child(
                        div()
                            .flex_none()
                            .pr(u(dimension::SPACE_6))
                            .text_style(TextStyle::Callout)
                            .text_color(quiet)
                            .child(self.site),
                    )
                    .child(leads(FpIcon::OpenExternal, colors.text_tertiary.hsla)),
            )
            .child(
                div()
                    .pt(u(dimension::SPACE_2))
                    .text_style(TextStyle::Body)
                    .text_color(quiet)
                    .children(self.says.iter().map(|line| {
                        div()
                            .debug_selector(|| "fp-about-way-says".into())
                            .child(in_company(line))
                    })),
            );
        let mut press = Press::new(self.id, name)
            .acts_as(Role::Link)
            .focus(self.focus)
            .handler(self.handler);
        press.description = Some(description.into());
        let (row, ringed) = press.make(row, window, cx);
        let ring = colors.focus_ring.hsla;
        spoken(row).children(ringed.then(|| inside_ring(ring, Some(dimension::RADIUS_MD))))
    }
}

/// A row of the long list, with the line over it. All of them are equally high,
/// as a list needs it that draws only what shows.
#[derive(IntoElement)]
pub struct LibraryRow {
    row: AboutRow,
    line: bool,
}

impl LibraryRow {
    /// `line` is false for the first one.
    pub fn new(row: AboutRow, line: bool) -> Self {
        Self { row, line }
    }
}

impl RenderOnce for LibraryRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let line = cx.ds().colors.entry_line.hsla;
        div()
            .relative()
            .w_full()
            .px(u(SIDE))
            .child(self.row)
            .children(self.line.then(|| {
                div()
                    .absolute()
                    .top_0()
                    .left(u(SIDE))
                    .right(u(SIDE))
                    .child(hairline(line))
            }))
    }
}
