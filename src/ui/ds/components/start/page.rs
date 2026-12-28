//! What lies on the sheet: a title, a sentence, the content of the page, and
//! the foot with what can be done.
//!
//! The foot has the same height on every page, whether it holds a quiet verb
//! or not. So the main action never moves while somebody goes on from page to
//! page with the mouse in one place. A page without a foot ends with its
//! content: the welcome, and the one that asks for a password, whose button
//! stands in the field.
//!
//! Where a page has no room, on a small display or with a long name in it, its
//! air gives way, see [`air`](super::air). If that is not enough, what is between
//! the title and the foot scrolls. So nothing ever lies behind the main action
//! or below the window. Tab scrolls to where it leads, and what went wrong
//! scrolls into view.

use std::ops::Range;

use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Div, ElementId, Entity, FontWeight, HighlightStyle,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, RenderOnce, Role,
    ScrollHandle, SharedString, Size, StatefulInteractiveElement as _, Styled as _, StyledText,
    WeakFocusHandle, Window, accesskit::Live, canvas, div, point, prelude::FluentBuilder as _, px,
    size,
};
use gpui_component::{Icon, IconName};

use super::super::main_window::nodes::{announced, spoken};
use super::super::main_window::prose::with_its_place;
use super::super::main_window::{
    Announcement, FOLD, GONE_ROWS, MainAction, QuietVerb, fold, fold_above, gone_above, more_below,
};
use super::BLEED;
use super::air::{air_in, least};
use super::facts::StartFacts;
use super::frame::{VERY_LOW, size_of};
use super::steps::Steps;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// The room around what is on the sheet, in points.
const SIDE: f32 = dimension::SPACE_32;
const ABOVE: f32 = 28.;
/// Under Ferris the title is larger and has more room in its own line.
const ABOVE_LARGE: f32 = 26.;
/// What is left of it over a page that is higher than its room.
const ABOVE_LEAST: f32 = 14.;
const LEAD_ABOVE: f32 = dimension::SPACE_6;
const CONTENT_ABOVE: f32 = 22.;
/// Facts have air of their own, and the first of many steps begins higher.
const FACTS_ABOVE: f32 = 10.;
const STEPS_ABOVE: f32 = 16.;
/// Between the lead and a line that belongs to it.
const LINE_ABOVE: f32 = 14.;

/// The foot: the main action, 8 below it a line of verbs, and 16 to the edge.
const FOOT: f32 = dimension::HEIGHT_CAPSULE + dimension::SPACE_8 + dimension::HEIGHT_CONTROL + 16.;

/// Between the end of what scrolls and the main action.
const CONTENT_BELOW: f32 = dimension::SPACE_8;

/// Under the last line of a page that ends with its words.
const END: f32 = 30. - CONTENT_BELOW;

/// The least a list gets that scrolls on its own, with what stands above and
/// below it: the search, two rows and a half, and a sentence.
const LIST: f32 = 190. + CONTENT_BELOW;

/// A text on a page, which VoiceOver reads as one, without the breaks that
/// only the eye needs.
pub(super) fn text(id: impl Into<ElementId>, words: &SharedString) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .role(Role::Label)
        .aria_value(in_one_line(words))
}

pub(in crate::ui::ds::components) fn in_one_line(words: &SharedString) -> SharedString {
    if words.contains('\n') {
        words.replace('\n', " ").into()
    } else {
        words.clone()
    }
}

/// The sentence `text` with `strong` in the color of text and heavier.
fn with_strong(text: SharedString, strong: Option<Range<usize>>, cx: &App) -> StyledText {
    let (set, strong) = with_its_place(&text, strong);
    StyledText::new(set).with_highlights(strong.map(|range| {
        (
            range,
            HighlightStyle {
                color: Some(cx.ds().colors.text_primary.hsla),
                font_weight: Some(FontWeight::SEMIBOLD),
                ..HighlightStyle::default()
            },
        )
    }))
}

/// What stands on a page below its words.
pub(super) enum Part {
    /// Stays as high as it is.
    Whole(AnyElement),
    /// Gets lower by itself where the page has no room.
    Gives(AnyElement),
    /// Takes the room that is left.
    Fills(AnyElement),
    /// Above the next one.
    Air(f32),
}

/// One page.
#[derive(IntoElement)]
pub struct StartPage {
    title: SharedString,
    lead: Option<SharedString>,
    strong: Option<Range<usize>>,
    second: Option<SharedString>,
    centered: bool,
    first: Option<AnyElement>,
    line: Option<Hint>,
    parts: Vec<Part>,
    above: f32,
    in_the_middle: bool,
    has_a_list: bool,
    ends_with_its_words: bool,
    keeps_its_title: bool,
    /// It is not drawn, and only its height with the least air is of interest.
    is_tight: bool,
    wrong: Option<SharedString>,
    action: Option<MainAction>,
    others: Vec<QuietVerb>,
}

/// What a page keeps as long as it is the same one.
#[derive(Default)]
struct Middle {
    scroll: ScrollHandle,
    /// What had the keyboard when the page was drawn last.
    keyboard: Option<WeakFocusHandle>,
    /// How far below the beginning of the page the last ring was. An arrow
    /// moves it from choice to choice, and the group keeps the keyboard.
    ring: Option<Pixels>,
    /// And what it said went wrong, in a window of what size, in points.
    wrong: Option<(SharedString, Size<f32>)>,
    /// Something else went wrong since then. That comes first, wherever the
    /// keyboard goes at the same moment.
    has_news: bool,
    /// Where the line is that says it, unless the end of the page does.
    line: Option<Bounds<Pixels>>,
    /// The page had something above its words, see [`StartPage::first`].
    had_first: bool,
}

impl Middle {
    /// What comes above the words has to be seen, also by somebody who had
    /// scrolled down to what they pressed for it.
    fn note_first(&mut self, has_first: bool) {
        let had_first = std::mem::replace(&mut self.had_first, has_first);
        if has_first && !had_first {
            self.scroll.set_offset(point(px(0.), px(0.)));
        }
    }

    /// Notes what went wrong. Another one has to come into view, and the same
    /// one again in a window of another size. The end of the page is there at
    /// once, and a line above it once somebody knows where it is.
    fn note(&mut self, wrong: Option<SharedString>, is_in_the_line: bool, window: Size<f32>) {
        let wrong = wrong.map(|says| (says, window));
        self.has_news = wrong.is_some() && wrong != self.wrong;
        if self.has_news && !is_in_the_line {
            self.scroll.scroll_to_bottom();
        }
        self.line = None;
        self.wrong = wrong;
    }

    /// Goes to the `ring` around what has the keyboard, once it is another one
    /// or somewhere else on the page. Whoever scrolls away from the field they
    /// type in is not taken back. Says whether the page scrolls.
    fn follow(
        &mut self,
        keyboard: Option<WeakFocusHandle>,
        ring: Option<Bounds<Pixels>>,
        room: Bounds<Pixels>,
        fades: [Pixels; 2],
    ) -> bool {
        let is_another = self.keyboard != keyboard;
        self.keyboard = keyboard;
        let has_news = std::mem::take(&mut self.has_news);
        let line = self.line.filter(|_| has_news);
        // The ring was measured before anything scrolls here.
        let scrolled = self.scroll.offset().y;
        let is_lifted = line.is_some_and(|line| self.lift(line, room, fades));
        let Some(ring) = ring else {
            return is_lifted;
        };
        let place = ring.top() - room.top() - scrolled;
        let before = self.ring.replace(place);
        let has_moved = before.is_none_or(|before| (place - before).abs() > px(1.));
        match has_news {
            true => is_lifted,
            false => (is_another || has_moved) && self.show(ring, room, fades),
        }
    }

    /// Scrolls a `line` that is not clear of the `fades` to the upper one. So as
    /// much as can be is in view of what comes after it.
    fn lift(&self, line: Bounds<Pixels>, room: Bounds<Pixels>, fades: [Pixels; 2]) -> bool {
        let [above, below] = fades;
        let by = room.top() + above - line.top();
        let is_clear = by <= px(0.) && line.bottom() <= room.bottom() - below;
        !is_clear && self.scroll_by(by)
    }

    /// Scrolls until `what` is in `room`, clear of the `fades` at its edges, and
    /// says whether that is a change.
    fn show(&self, what: Bounds<Pixels>, room: Bounds<Pixels>, fades: [Pixels; 2]) -> bool {
        let [above, below] = fades;
        let up = room.top() + above - what.top();
        let down = room.bottom() - below - what.bottom();
        let by = if up > px(0.) {
            up
        } else if down < px(0.) {
            // The beginning of something that is higher than the room.
            down.max(up)
        } else {
            return false;
        };
        self.scroll_by(by)
    }

    /// As far as there is something. Says whether that is a change.
    fn scroll_by(&self, by: Pixels) -> bool {
        let now = self.scroll.offset();
        let next = (now.y + by).clamp(-self.scroll.max_offset().y, px(0.));
        self.scroll.set_offset(point(now.x, next));
        next != now.y
    }
}

/// Goes where the keyboard goes, see [`Middle::follow`].
fn follows_the_keyboard(middle: Entity<Middle>) -> impl IntoElement {
    canvas(
        move |room, window, cx| {
            let ring = window.take_autoscroll();
            let keyboard = window.focused(cx).map(|focus| focus.downgrade());
            let fades = [GONE_ROWS, FOLD].map(|high| u(high).to_pixels(window.rem_size()));
            let scrolls = middle.update(cx, |middle, _| middle.follow(keyboard, ring, room, fades));
            if scrolls {
                window.request_animation_frame();
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .inset_0()
}

/// Where `name` stands in `text`: in quotation marks if it does anywhere, since
/// a short name can be a part of another word.
pub(super) fn find(text: &str, name: &str) -> Option<Range<usize>> {
    if name.is_empty() {
        return None;
    }
    let quoted = [('“', '”'), ('„', '“')]
        .into_iter()
        .find_map(|(open, close)| {
            let at = text.find(&format!("{open}{name}{close}"))?;
            Some(at + open.len_utf8())
        });
    let at = quoted.or_else(|| text.find(name))?;
    Some(at..at + name.len())
}

impl StartPage {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            lead: None,
            strong: None,
            second: None,
            centered: false,
            first: None,
            line: None,
            parts: Vec::new(),
            above: CONTENT_ABOVE,
            in_the_middle: false,
            has_a_list: false,
            ends_with_its_words: false,
            keeps_its_title: false,
            is_tight: false,
            wrong: None,
            action: None,
            others: Vec::new(),
        }
    }

    /// The sentence under the title. A line break in it is where the eye
    /// rests; VoiceOver does not hear it.
    pub fn lead(mut self, lead: impl Into<SharedString>) -> Self {
        self.lead = Some(lead.into());
        self
    }

    /// The part of the lead that stands out: the name of the vault. A name
    /// that is not in it changes nothing.
    pub fn strong(mut self, name: &str) -> Self {
        self.strong = self.lead.as_ref().and_then(|lead| find(lead, name));
        self
    }

    /// Another sentence with a free line before it.
    pub fn second(mut self, second: Option<impl Into<SharedString>>) -> Self {
        self.second = second.map(Into::into);
        self
    }

    /// The words stand in the middle under Ferris, and the title is larger.
    pub fn under_ferris(mut self) -> Self {
        self.centered = true;
        self
    }

    /// Comes before the lead, so that it is in view however little room the page
    /// has. The page goes to its top when this comes, wherever it was.
    pub fn first(mut self, content: impl IntoElement) -> Self {
        self.first = Some(content.into_any_element());
        self
    }

    /// A line that belongs to the lead, closer to it than the content.
    pub fn line(mut self, line: Hint) -> Self {
        self.line = Some(line);
        self
    }

    /// The content is one line, in the middle between the words and the main
    /// action.
    pub fn in_the_middle(mut self) -> Self {
        self.in_the_middle = true;
        self
    }

    /// The content begins with facts.
    pub fn with_facts(mut self) -> Self {
        self.above = FACTS_ABOVE;
        self
    }

    /// The content is steps, more of them than anything else has lines.
    pub fn with_steps(mut self) -> Self {
        self.above = STEPS_ABOVE;
        self
    }

    /// The page is as high as what is on it, for
    /// [`Stage::Rest`](super::Stage::Rest). It has no foot.
    pub fn ends_with_its_words(mut self) -> Self {
        self.ends_with_its_words = true;
        self
    }

    /// In a very low window the edge of what scrolls would be between two parts
    /// of this page. The title stays where it is there, so that the edge cuts a
    /// line and somebody sees that more follows.
    pub fn keeps_its_title(mut self) -> Self {
        self.keeps_its_title = true;
        self
    }

    /// How high the page has to be so that nothing in it scrolls, on a sheet that
    /// is `width` wide.
    pub(super) fn least_height(
        mut self,
        width: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) -> Pixels {
        self.is_tight = true;
        let room = size(AvailableSpace::Definite(width), AvailableSpace::MaxContent);
        self.into_any_element()
            .layout_as_root(room, window, cx)
            .height
    }

    /// The content has a list that scrolls on its own, and gets the room there
    /// is.
    pub fn with_a_list(mut self) -> Self {
        self.has_a_list = true;
        self
    }

    pub fn child(mut self, content: impl IntoElement) -> Self {
        self.parts.push(Part::Whole(content.into_any_element()));
        self
    }

    /// The same with air above it, in points, which gives way.
    pub fn below(mut self, above: f32, content: impl IntoElement) -> Self {
        self.parts.push(Part::Air(above));
        self.child(content)
    }

    /// The same for something that is not always there.
    pub fn maybe_below(self, above: f32, content: Option<impl IntoElement>) -> Self {
        match content {
            Some(content) => self.below(above, content),
            None => self,
        }
    }

    /// Names and what they stand for, a line each.
    pub fn facts(mut self, facts: StartFacts) -> Self {
        self.parts.extend(facts.parts());
        self
    }

    /// What somebody does, one after the other.
    pub fn steps(mut self, steps: Steps) -> Self {
        self.parts.extend(steps.parts());
        self
    }

    /// Something that takes the room that is left, with what comes after it at
    /// the end of the page.
    pub fn child_that_fills(mut self, content: impl IntoElement) -> Self {
        self.parts.push(Part::Fills(content.into_any_element()));
        self
    }

    /// Something that gets lower by itself where the page has no room, such as
    /// [`WordTiles`](super::WordTiles).
    pub fn child_that_gives(mut self, content: impl IntoElement) -> Self {
        self.parts.push(Part::Gives(content.into_any_element()));
        self
    }

    /// The last thing on the page says what went wrong, if something did.
    /// Whoever pressed the button has to see it, also in a low window.
    pub fn went_wrong(mut self, wrong: Option<SharedString>) -> Self {
        self.wrong = wrong;
        self
    }

    pub fn children(mut self, content: impl IntoIterator<Item = impl IntoElement>) -> Self {
        for content in content {
            self = self.child(content);
        }
        self
    }

    /// What goes on, at the foot of the page.
    pub fn action(mut self, action: MainAction) -> Self {
        self.action = Some(action.alone());
        self
    }

    /// A quiet verb under the main action. Two of them stand side by side.
    pub fn other(mut self, verb: QuietVerb) -> Self {
        self.others.push(verb);
        self
    }

    pub fn others(mut self, verbs: impl IntoIterator<Item = QuietVerb>) -> Self {
        self.others.extend(verbs);
        self
    }
}

/// How the parts of a page fill the room below its words.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fills {
    FromAbove,
    /// One line, in the middle between the words and the main action.
    InTheMiddle,
    /// A list in it scrolls on its own and takes what is left.
    WithAList,
}

impl Fills {
    /// The `parts` in the column that scrolls, the first one `above` points
    /// below the words.
    fn with(self, parts: Vec<Part>, above: f32, is_tight: bool) -> Vec<AnyElement> {
        let first = air_in(is_tight, above, least(above)).into_any_element();
        if self == Self::FromAbove {
            let first = (!parts.is_empty()).then_some(first);
            let parts = parts.into_iter().enumerate().map(|(n, part)| match part {
                Part::Whole(part) => div()
                    .debug_selector(move || format!("fp-start-part-{n}"))
                    .flex_none()
                    .w_full()
                    .child(part)
                    .into_any_element(),
                Part::Gives(part) => part,
                Part::Fills(part) => {
                    let rest = div().flex_1().flex().flex_col().child(part);
                    rest.into_any_element()
                }
                Part::Air(above) => air_in(is_tight, above, least(above)).into_any_element(),
            });
            let end = div()
                .debug_selector(|| "fp-start-end".into())
                .flex_none()
                .h(u(CONTENT_BELOW))
                .into_any_element();
            return first.into_iter().chain(parts).chain([end]).collect();
        }
        let parts = parts.into_iter().map(|part| match part {
            Part::Whole(part) | Part::Gives(part) | Part::Fills(part) => part,
            Part::Air(above) => div().flex_none().h(u(above)).into_any_element(),
        });
        let rest = div()
            .debug_selector(|| "fp-start-end".into())
            .flex_1()
            .flex()
            .flex_col();
        if self == Self::InTheMiddle {
            let rest = rest.justify_center().children(parts);
            return vec![rest.into_any_element()];
        }
        // The page counts with the least a list needs and not with all of its
        // rows, or its air would always be gone.
        let rest = rest.relative().min_h(u(LIST)).child(
            div()
                .absolute()
                .inset_0()
                .pb(u(CONTENT_BELOW))
                .flex()
                .flex_col()
                .children(parts),
        );
        vec![first, rest.into_any_element()]
    }
}

impl RenderOnce for StartPage {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        // Another page begins at its top. One that is measured only has nothing
        // to do with where the one on the screen is.
        let of_what = match self.is_tight {
            true => "start-measured",
            false => "start-middle",
        };
        let middle = window.use_keyed_state(
            (ElementId::from(of_what), self.title.clone()),
            cx,
            |_, _| Middle::default(),
        );
        let size = size_of(window);
        let in_the_line = self.line.as_ref().and_then(Hint::wrong);
        let in_the_line = in_the_line.filter(|_| self.wrong.is_none());
        let is_in_the_line = in_the_line.is_some();
        let wrong = self.wrong.or(in_the_line);
        let has_first = self.first.is_some();
        let scroll = middle.update(cx, |middle, _| {
            middle.note_first(has_first);
            middle.note(wrong, is_in_the_line, size);
            middle.scroll.clone()
        });
        let line = self.line.map(|line| {
            let middle = middle.clone();
            let line = div().pt(u(LINE_ABOVE)).child(line);
            line.on_children_prepainted(move |at, _, cx| {
                middle.update(cx, |middle, _| {
                    middle.line = at.first().copied().filter(|_| is_in_the_line);
                });
            })
        });
        let above = scroll.clone();
        let centered = self.centered;
        let secondary = colors.text_secondary.hsla;
        // The window stays the same one, so VoiceOver would not notice that
        // another page has come.
        let has_come = Announcement::new("start-page", self.title.clone());
        let title = spoken(
            div()
                .id("start-title")
                .debug_selector(|| "fp-start-title".into())
                .role(Role::Heading)
                .aria_level(1)
                .aria_label(self.title.clone())
                .w_full()
                .truncate()
                .text_style(if centered {
                    TextStyle::Display
                } else {
                    TextStyle::Title1
                })
                .child(self.title),
        );
        let strong = self.strong;
        let lead = self.lead.map(|lead| {
            spoken(
                text("start-lead", &lead)
                    .debug_selector(|| "fp-start-lead".into())
                    .text_style(TextStyle::Body)
                    .text_color(secondary),
            )
            .child(with_strong(lead, strong, cx))
        });
        let second = self.second.map(|second| {
            spoken(
                text("start-second", &second)
                    .mt(u(TextStyle::Body.line_height()))
                    .text_style(TextStyle::Body)
                    .text_color(secondary),
            )
            .child(second)
        });
        let has_foot = self.action.is_some() || !self.others.is_empty();
        let foot = has_foot.then(|| {
            let foot = div().flex_none().h(u(FOOT));
            if self.is_tight {
                return foot;
            }
            foot.debug_selector(|| "fp-start-foot".into())
                .px(u(SIDE))
                .flex()
                .flex_col()
                .items_center()
                .children(self.action)
                .child(
                    div()
                        .mt(u(dimension::SPACE_8))
                        .h(u(dimension::HEIGHT_CONTROL))
                        .flex()
                        .items_center()
                        .gap(u(dimension::SPACE_12))
                        .children(self.others),
                )
        });
        let fills = match (self.in_the_middle, self.has_a_list) {
            (true, _) => Fills::InTheMiddle,
            (_, true) => Fills::WithAList,
            _ => Fills::FromAbove,
        };
        let parts = fills.with(self.parts, self.above, self.is_tight);
        let above_title = if centered { ABOVE_LARGE } else { ABOVE };
        let stays = self.keeps_its_title && size.height < VERY_LOW;
        let least_above = if stays { above_title } else { ABOVE_LEAST };
        let above_title = air_in(self.is_tight, above_title, least_above);
        div()
            .debug_selector(|| "fp-start-page".into())
            .w_full()
            .map(|page| match self.ends_with_its_words {
                true => page.min_h(px(0.)).pb(u(END)),
                false => page.h_full(),
            })
            .flex()
            .flex_col()
            .children((!self.is_tight).then_some(has_come))
            .child(above_title)
            .child(
                div()
                    .flex_none()
                    .px(u(SIDE))
                    .when(centered, |head| head.text_center())
                    // Nothing that scrolls comes closer to the title.
                    .when(lead.is_some(), |head| head.pb(u(LEAD_ABOVE)))
                    .child(title),
            )
            .child(
                div()
                    .debug_selector(|| "fp-start-middle".into())
                    .relative()
                    .min_h(px(0.))
                    .flex()
                    .flex_col()
                    .when(!self.ends_with_its_words, |middle| middle.flex_auto())
                    .child(
                        // As wide as the sheet: a part that scrolls cuts off
                        // what is beside it, such as the ring of a field.
                        div()
                            .id("start-scroll")
                            .w_full()
                            .min_h(px(0.))
                            .when(!self.ends_with_its_words, |all| all.flex_auto())
                            .overflow_y_scroll()
                            .track_scroll(&scroll)
                            .px(u(SIDE))
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .flex_none()
                                    .when(centered, |head| head.text_center())
                                    .children(self.first)
                                    .children(lead)
                                    .children(second)
                                    .children(line),
                            )
                            .children(parts),
                    )
                    .child(follows_the_keyboard(middle))
                    .child(fold_above(colors.bg_entry.hsla, GONE_ROWS, move || {
                        gone_above(&above)
                    }))
                    .child(
                        // Not over the round corners of the sheet.
                        div()
                            .absolute()
                            .left(u(SIDE - BLEED))
                            .right(u(SIDE - BLEED))
                            .bottom_0()
                            .h(u(FOLD))
                            .child(fold(colors.bg_entry.hsla, move || more_below(&scroll))),
                    ),
            )
            .children(foot)
    }
}

/// How a line under a field or a list is meant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tone {
    Good,
    Attention,
    Danger,
    /// Something to know, with a glyph that says what about.
    Known(FpIcon),
    /// A sentence without a glyph.
    Plain,
}

/// A line under what somebody did: a tick, a sign to look twice, or what was
/// wrong. It never stands in the way, and nothing moves beside it.
///
/// VoiceOver reads it out by itself once it comes up, except for a line that
/// is there from the start.
#[derive(IntoElement)]
pub struct Hint {
    id: ElementId,
    tone: Tone,
    strong: Option<SharedString>,
    text: Option<SharedString>,
    then: Option<SharedString>,
}

impl Hint {
    fn new(id: impl Into<ElementId>, tone: Tone) -> Self {
        Self {
            id: id.into(),
            tone,
            strong: None,
            text: None,
            then: None,
        }
    }

    fn text(mut self, text: impl Into<SharedString>) -> Self {
        self.text = Some(text.into());
        self
    }

    /// What somebody typed is good, or was understood.
    pub fn good(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Self {
        Self::new(id, Tone::Good).text(text)
    }

    /// Something to look at twice, which is nobody's fault.
    pub fn attention(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Self {
        Self::new(id, Tone::Attention).text(text)
    }

    /// The same with a first sentence that says what it is.
    pub fn attention_to(
        id: impl Into<ElementId>,
        said: impl Into<SharedString>,
        why: Option<SharedString>,
    ) -> Self {
        Self {
            strong: Some(said.into()),
            text: why,
            ..Self::new(id, Tone::Attention)
        }
    }

    /// What did not work.
    pub fn danger(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Self {
        Self::new(id, Tone::Danger).text(text)
    }

    /// Something to know, there from the start.
    pub fn known(id: impl Into<ElementId>, icon: FpIcon, text: impl Into<SharedString>) -> Self {
        Self::new(id, Tone::Known(icon)).text(text)
    }

    /// A sentence without a glyph, there from the start.
    pub fn plain(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Self {
        Self::new(id, Tone::Plain).text(text)
    }

    /// The same with a first sentence that nobody may overlook.
    pub fn plain_to(
        id: impl Into<ElementId>,
        said: impl Into<SharedString>,
        text: impl Into<SharedString>,
    ) -> Self {
        Self {
            strong: Some(said.into()),
            ..Self::plain(id, text)
        }
    }

    /// What helps, on a line of its own.
    pub fn then(mut self, then: impl Into<SharedString>) -> Self {
        self.then = Some(then.into());
        self
    }

    /// What it says, if that is what went wrong.
    fn wrong(&self) -> Option<SharedString> {
        (self.tone == Tone::Danger).then(|| self.says())
    }

    fn says(&self) -> SharedString {
        let all: Vec<SharedString> = [&self.strong, &self.text, &self.then]
            .into_iter()
            .flatten()
            .map(in_one_line)
            .collect();
        all.join(" ").into()
    }
}

impl RenderOnce for Hint {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let says = self.says();
        let quiet = colors.text_secondary.hsla;
        let (sign, ink) = match self.tone {
            Tone::Good => (
                Some((Icon::new(FpIcon::Check), colors.status_ok_text.hsla)),
                quiet,
            ),
            Tone::Attention => (
                Some((
                    Icon::new(FpIcon::StatusDecision),
                    colors.status_attention_text.hsla,
                )),
                quiet,
            ),
            Tone::Danger => {
                let danger = colors.status_danger_text.hsla;
                // The sign of a field that says what is wrong with it.
                (Some((Icon::new(IconName::CircleX), danger)), danger)
            }
            Tone::Known(icon) => (Some((Icon::new(icon), quiet)), quiet),
            Tone::Plain => (None, quiet),
        };
        // What went wrong stands out from the calm sentence after it.
        let stands_out = self.tone == Tone::Danger && self.then.is_some();
        let line = div()
            .id(self.id)
            .debug_selector(|| "fp-start-hint".into())
            .flex()
            .flex_none()
            .w_full()
            .gap(u(dimension::SPACE_8))
            .text_style(TextStyle::Callout)
            .text_color(ink)
            .children(sign.map(|(icon, color)| {
                icon.size(u(IconSize::Standard16.points()))
                    .flex_none()
                    .text_color(color)
            }))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .gap(u(dimension::SPACE_4))
                    .child({
                        // One text, so that the second sentence follows the
                        // first in the same line.
                        let strong = self.strong.unwrap_or_default();
                        let all = match (&*strong, self.text) {
                            (_, None) => strong.clone(),
                            ("", Some(text)) => text,
                            (strong, Some(text)) => format!("{strong} {text}").into(),
                        };
                        let range = (!strong.is_empty()).then(|| 0..strong.len());
                        div()
                            .when(stands_out, |line| line.font_weight(FontWeight::SEMIBOLD))
                            .child(with_strong(all, range, cx))
                    })
                    .children(self.then.map(|then| div().text_color(quiet).child(then))),
            );
        match self.tone {
            Tone::Known(_) | Tone::Plain => {
                spoken(line.role(Role::Label).aria_value(says)).into_any_element()
            }
            _ => announced(line, says, Live::Polite).into_any_element(),
        }
    }
}
