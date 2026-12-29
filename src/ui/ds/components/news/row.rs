//! The lines of the page: a security hole, what works differently now, and
//! one for each of the smaller things.

use gpui::{
    App, Div, ElementId, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, Role, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div, prelude::FluentBuilder as _, px,
};

use super::super::main_window::axis::{Hairline, label, line};
use super::super::main_window::nodes::spoken;
use super::super::main_window::prose::in_company;
use super::super::main_window::{EntryShape, QuietVerb, VerbTone};
use super::super::security::hang::{Room, hang, sign};
use super::super::settings::{InView, KeyCaps};
use super::head::sentence;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::FpIcon;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{MEDIUM, TextStyle, TextStyled as _, u};

/// The height of one line of the text on this page, in points.
pub(super) const TEXT: f32 = TextStyle::Body.line_height();

/// Over the text of a line and under it, in points, and where its label
/// starts so that both stand level.
const ROOM: f32 = 10.;
const LABEL_TOP: f32 = dimension::SPACE_12;

/// Where the sentences begin beside the keys, in points: after three of them
/// there is still a gap.
const KEYS: f32 = 86.;

/// A label that weighs as much as what it stands before.
fn strong_label(shape: EntryShape, words: SharedString, cx: &App) -> Div {
    label(shape, words)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(cx.ds().colors.text_primary.hsla)
}

/// A security hole: that it is closed, or that the update closes it. The sign
/// before the axis is the only thing that sets the two apart by color, and
/// neither of them is red: nothing has happened yet, and nothing is lost.
#[derive(IntoElement)]
pub struct HoleNotice {
    id: ElementId,
    shape: EntryShape,
    is_open: bool,
    says: SharedString,
    title: SharedString,
    texts: Vec<SharedString>,
    to_do: Option<SharedString>,
}

impl HoleNotice {
    /// `says` is what VoiceOver reads for the sign: "Security hole closed".
    pub fn new(
        id: impl Into<ElementId>,
        shape: EntryShape,
        is_open: bool,
        says: impl Into<SharedString>,
        title: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            shape,
            is_open,
            says: says.into(),
            title: title.into(),
            texts: Vec::new(),
            to_do: None,
        }
    }

    /// What could happen, and who could do it.
    pub fn texts(mut self, texts: impl IntoIterator<Item = SharedString>) -> Self {
        self.texts.extend(texts);
        self
    }

    /// What is left for the person, in stronger text.
    pub fn to_do(mut self, to_do: Option<SharedString>) -> Self {
        self.to_do = to_do;
        self
    }
}

impl RenderOnce for HoleNotice {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let (icon, ink) = if self.is_open {
            (FpIcon::StatusAttention, colors.status_attention_text.hsla)
        } else {
            (FpIcon::Security, colors.status_ok_text.hsla)
        };
        let id = self.id;
        let title = spoken(
            div()
                .id((id.clone(), "title"))
                .debug_selector(|| "fp-hole-title".into())
                .role(Role::Heading)
                .aria_level(2)
                .aria_label(self.title.clone()),
        )
        .text_style(TextStyle::Headline)
        .line_height(u(TEXT))
        .child(in_company(&self.title));
        let texts = (self.texts.into_iter().enumerate()).map(|(at, text)| {
            sentence((id.clone(), format!("text-{at}")), text)
                .pt(u(3.))
                .text_color(colors.text_secondary.hsla)
        });
        let to_do = self.to_do.map(|text| {
            sentence((id.clone(), "to-do"), text)
                .debug_selector(|| "fp-hole-to-do".into())
                .pt(u(7.))
                .font_weight(MEDIUM)
        });
        let words = div().child(title).children(texts).children(to_do);
        let room = Room {
            over: dimension::SPACE_12,
            under: 14.,
            mark: 0.,
        };
        let sign = sign(icon, ink);
        spoken(
            div()
                .id(id)
                .debug_selector(|| "fp-hole".into())
                .role(Role::Group)
                .aria_label(self.says),
        )
        .child(hang(
            self.shape,
            Some(sign),
            room,
            words,
            Hairline::Above,
            cx,
        ))
    }
}

/// What works differently now, such as what a shortcut does. The keys stand
/// before the sentences as keys, so that the eye finds them.
#[derive(IntoElement)]
pub struct KeysChanged {
    id: ElementId,
    shape: EntryShape,
    label: SharedString,
    rows: Vec<(Vec<SharedString>, SharedString, SharedString)>,
}

impl KeysChanged {
    pub fn new(
        id: impl Into<ElementId>,
        shape: EntryShape,
        label: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            shape,
            label: label.into(),
            rows: Vec::new(),
        }
    }

    /// One sign for each key, or none, and what they do. `says` is the whole
    /// of it for VoiceOver, with the names of the keys.
    pub fn row(
        mut self,
        keys: Vec<SharedString>,
        text: impl Into<SharedString>,
        says: impl Into<SharedString>,
    ) -> Self {
        self.rows.push((keys, text.into(), says.into()));
        self
    }
}

impl RenderOnce for KeysChanged {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.id;
        let count = self.rows.len();
        let rows = (self.rows.into_iter().enumerate()).map(|(at, (keys, text, says))| {
            let bare = keys.is_empty();
            let words = div()
                .debug_selector(move || format!("fp-changed-words-{at}"))
                .flex_1()
                .min_w(px(0.))
                .pt(u(dimension::SPACE_2))
                .child(in_company(&text));
            spoken(
                div()
                    .id((id.clone(), format!("row-{at}")))
                    .role(Role::ListItem)
                    .aria_label(says)
                    .aria_position_in_set(at + 1)
                    .aria_size_of_set(count),
            )
            .flex()
            .items_start()
            .py(u(3.))
            .when(!bare, |row| {
                row.child(div().flex_none().w(u(KEYS)).child(KeyCaps::new(keys)))
            })
            .child(words)
        });
        let value = spoken(
            div()
                .id((id.clone(), "rows"))
                .role(Role::List)
                .aria_label(self.label.clone()),
        )
        .children(rows);
        let label = strong_label(self.shape, self.label, cx);
        let value = div().py(u(11.)).child(value);
        div().debug_selector(|| "fp-changed".into()).child(line(
            self.shape,
            Some(label),
            LABEL_TOP + dimension::SPACE_6,
            value,
            Hairline::Above,
            cx,
        ))
    }
}

/// One of the smaller things: a word before the axis, a sentence or two on it,
/// and at the end the way there.
#[derive(IntoElement)]
pub struct NewsRow {
    id: ElementId,
    shape: EntryShape,
    label: SharedString,
    text: SharedString,
    strong: bool,
    verb: Option<(QuietVerb, ScrollHandle)>,
}

impl NewsRow {
    pub fn new(
        id: impl Into<ElementId>,
        shape: EntryShape,
        label: impl Into<SharedString>,
        text: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            shape,
            label: label.into(),
            text: text.into(),
            strong: false,
            verb: None,
        }
    }

    /// Something is left to do.
    pub fn strong(mut self) -> Self {
        self.strong = true;
        self
    }

    /// The way there. `page` comes along when Tab goes to it.
    pub fn verb(mut self, verb: QuietVerb, page: &ScrollHandle) -> Self {
        self.verb = Some((verb.tone(VerbTone::Primary), page.clone()));
        self
    }
}

/// `words` with `verb` at their end, level with the first line of `height`.
/// The last letter of the verb stands where the column ends. There is no room
/// beside them in a stacked entry, so it goes under them there.
pub(super) fn with_verb(
    shape: EntryShape,
    words: Div,
    height: f32,
    verb: Option<QuietVerb>,
) -> Div {
    let Some(verb) = verb else { return words };
    let over = (dimension::HEIGHT_CONTROL - height) / 2.;
    if shape.stacked() {
        let verb = div()
            .flex()
            .pt(u(dimension::SPACE_4))
            .ml(u(-QuietVerb::PADDING))
            .child(verb);
        return div().child(words).child(verb);
    }
    div()
        .flex()
        .items_start()
        .gap(u(dimension::SPACE_20 - QuietVerb::PADDING))
        .child(words.flex_1().min_w(px(0.)))
        .child(
            div()
                .flex_none()
                .my(u(-over))
                .mr(u(-QuietVerb::PADDING))
                .child(verb.ends_at_edge()),
        )
}

impl RenderOnce for NewsRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let (id, shape) = (self.id, self.shape);
        let words = sentence((id.clone(), "text"), self.text)
            .debug_selector(|| "fp-news-row-text".into())
            .when(self.strong, |words| words.font_weight(MEDIUM));
        let before = if self.strong {
            strong_label(shape, self.label.clone(), cx)
        } else {
            label(shape, self.label.clone())
        };
        let (verb, page) = self.verb.unzip();
        let value = div().py(u(ROOM)).child(with_verb(shape, words, TEXT, verb));
        let row = spoken(
            div()
                .id(id.clone())
                .debug_selector(|| "fp-news-row".into())
                .role(Role::Group)
                .aria_label(self.label),
        )
        .child(line(
            shape,
            Some(before),
            LABEL_TOP,
            value,
            Hairline::Above,
            cx,
        ));
        match page {
            Some(page) => InView::new((id, "view"), &page, row).into_any_element(),
            None => row.into_any_element(),
        }
    }
}
