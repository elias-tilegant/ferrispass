//! What lies on the sheet: a title, a sentence, and the content under it.

use gpui::{
    AnyElement, App, ElementId, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, prelude::FluentBuilder as _, px,
};

use super::super::main_window::control::outside_ring;
use super::super::main_window::nodes::spoken;
use super::super::main_window::prose::in_company;
use super::super::main_window::{fold, more_below};
use super::super::settings::InView;
use super::super::start::in_one_line;
use super::SIDE;
use super::row::hairline;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{REGULAR, TextStyle, TextStyled as _, u};

/// Over the title, which is larger under Ferris.
const ABOVE: f32 = 24.;
const ABOVE_UNDER_FERRIS: f32 = 22.;
/// Between the version and the sentence.
const LEAD_ABOVE: f32 = 10.;

/// One page. What is on it scrolls where a small display has no room.
#[derive(IntoElement)]
pub struct AboutPage {
    id: ElementId,
    title: SharedString,
    focus: Option<FocusHandle>,
    version: Option<AnyElement>,
    lead: Option<SharedString>,
    centered: bool,
    scroll: ScrollHandle,
    /// Each with whether a hairline is over it.
    content: Vec<(bool, AnyElement)>,
    scrolls_itself: Option<AnyElement>,
    foot: Option<SharedString>,
}

impl AboutPage {
    /// Panics on an empty title, in every build.
    pub fn new(
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        scroll: &ScrollHandle,
    ) -> Self {
        let title = title.into();
        assert!(!title.is_empty(), "a page needs a title");
        Self {
            id: id.into(),
            title,
            focus: None,
            version: None,
            lead: None,
            centered: false,
            scroll: scroll.clone(),
            content: Vec::new(),
            scrolls_itself: None,
            foot: None,
        }
    }

    /// The first page: all words stand in the middle, with the version under
    /// the name, and the rows lie at the end of the sheet.
    pub fn under_ferris(mut self, version: impl IntoElement) -> Self {
        self.version = Some(version.into_any_element());
        self.centered = true;
        self
    }

    /// The title has the keyboard when the page opens, so that VoiceOver begins
    /// there. It is no stop for Tab.
    pub fn title_focus(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }

    /// The sentence under the title. A line break in it is where the eye rests;
    /// VoiceOver does not hear it.
    pub fn lead(mut self, lead: impl Into<SharedString>) -> Self {
        self.lead = Some(lead.into());
        self
    }

    /// Something under the words. The page comes along when the keyboard goes
    /// there.
    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.content.push((false, child.into_any_element()));
        self
    }

    /// Rows with a hairline between each two, which the page follows as well.
    pub fn rows<E: IntoElement>(mut self, rows: impl IntoIterator<Item = E>) -> Self {
        for (at, row) in rows.into_iter().enumerate() {
            self.content.push((at > 0, row.into_any_element()));
        }
        self
    }

    /// A long list or a license, which has the rest of the page and scrolls
    /// under the title.
    pub fn scrolls(mut self, content: impl IntoElement) -> Self {
        self.scrolls_itself = Some(content.into_any_element());
        self
    }

    /// The last line of the sheet.
    pub fn foot(mut self, foot: impl Into<SharedString>) -> Self {
        self.foot = Some(foot.into());
        self
    }
}

impl RenderOnce for AboutPage {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let (surface, quiet) = (colors.bg_entry.hsla, colors.text_secondary.hsla);
        let centered = self.centered;
        let ringed = (self.focus.as_ref())
            .is_some_and(|focus| focus.is_focused(window) && window.last_input_was_keyboard());
        let title = spoken(
            div()
                .id((self.id.clone(), "title"))
                .debug_selector(|| "fp-about-title".into())
                .role(Role::Heading)
                .aria_level(1)
                .aria_label(self.title.clone()),
        )
        .when_some(self.focus, |title, focus| {
            title.track_focus(&focus.tab_stop(false))
        })
        .relative()
        .max_w_full()
        .text_style(if centered {
            TextStyle::Display
        } else {
            TextStyle::Title1
        })
        .child(in_company(&self.title))
        .children(ringed.then(|| outside_ring(colors.focus_ring.hsla, Some(dimension::RADIUS_XS))));
        let lead = self.lead.map(|lead| {
            let words = if lead.contains('\n') {
                lead.clone()
            } else {
                in_company(&lead)
            };
            spoken(
                div()
                    .id((self.id.clone(), "lead"))
                    .debug_selector(|| "fp-about-lead".into())
                    .role(Role::Label)
                    .aria_value(in_one_line(&lead)),
            )
            .pt(u(if centered {
                LEAD_ABOVE
            } else {
                dimension::SPACE_6
            }))
            .text_color(quiet)
            .child(words)
        });
        let head = div()
            .debug_selector(|| "fp-about-head".into())
            .flex_none()
            .px(u(SIDE))
            .pt(u(if centered { ABOVE_UNDER_FERRIS } else { ABOVE }))
            .when(centered, |head| head.text_center())
            // The ring goes around the words and not around the line.
            .child(
                div()
                    .flex()
                    .when(centered, |line| line.justify_center())
                    .child(title),
            )
            .children(self.version.map(|version| {
                let version = InView::new((self.id.clone(), "version"), &self.scroll, version);
                div().flex().justify_center().pt(u(3.)).child(version)
            }))
            .children(lead);
        let foot = self.foot.map(|foot| {
            spoken(
                div()
                    .id((self.id.clone(), "foot"))
                    .debug_selector(|| "fp-about-foot".into())
                    .role(Role::Label)
                    .aria_value(foot.clone()),
            )
            .flex_none()
            .px(u(SIDE))
            .pt(u(LEAD_ABOVE))
            .pb(u(14.))
            .text_center()
            .text_style(TextStyle::Caption)
            .font_weight(REGULAR)
            .text_color(quiet)
            .child(foot)
        });
        let page = div()
            .debug_selector(|| "fp-about-page".into())
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .text_style(TextStyle::Body);
        if let Some(content) = self.scrolls_itself {
            let below = self.scroll;
            return page.child(head).child(
                div()
                    .debug_selector(|| "fp-about-rest".into())
                    .relative()
                    .flex_1()
                    .min_h(px(0.))
                    .mt(u(14.))
                    .child(content)
                    .child(over_the_edge(surface, below)),
            );
        }
        let below = self.scroll.clone();
        let line = colors.entry_line.hsla;
        let mut content = Vec::new();
        for (at, (has_a_line, part)) in self.content.into_iter().enumerate() {
            content.extend(has_a_line.then(|| hairline(line).into_any_element()));
            let id = (self.id.clone(), format!("part-{at}"));
            content.push(InView::new(id, &self.scroll, part).into_any_element());
        }
        page.child(
            div()
                .id((self.id, "scroll"))
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .flex()
                .flex_col()
                .child(head)
                .when(centered, |page| {
                    // The rows lie at the end, with some air in any case.
                    page.child(div().flex_1().min_h(u(dimension::SPACE_12)))
                })
                .child(div().flex_none().px(u(SIDE)).children(content))
                .children(foot),
        )
        .child(over_the_edge(surface, below))
    }
}

/// The fade at the end of what scrolls, and not over the round corners of the
/// sheet.
fn over_the_edge(surface: gpui::Hsla, scroll: ScrollHandle) -> impl IntoElement {
    div()
        .absolute()
        .left(px(dimension::RADIUS_LG))
        .right(px(dimension::RADIUS_LG))
        .bottom_0()
        .child(fold(surface, move || more_below(&scroll)))
}
