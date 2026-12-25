//! One value of an entry on the axis: what it is called, the value, and the
//! tools for it, 48 high with a hairline over it.
//!
//! A click on the value copies it, and so do Space and Return while the line
//! has the focus. What a copy shows is the caller's to say: the flash, then
//! the time the copy has left with a verb that ends it, then that it was
//! cleared. The line never copies and keeps no time. VoiceOver reads out once
//! that something was copied and once that it was cleared; the seconds only
//! show.
//!
//! A user or an address that is too long loses its middle, and then a tooltip
//! has all of it. A secret has none, however long it is.
//!
//! Nothing in a line lies on something else. What a copy says keeps to the
//! room before the tools: a value gives way to it, the ring of a code does
//! where there is no room for both, and where the long words do not fit there
//! are the short ones. Only a shown secret gives way to nothing. Beside it
//! the words and the verb that clears are there where it leaves room for
//! them, so that no line of it moves when it is copied.
//!
//! A hidden secret is twelve dots whatever its length, and the code of a
//! one-time password is three and three. The dots are drawn, not text, and
//! for VoiceOver the line is "Password, hidden": neither says how long the
//! secret is. A shown secret takes as many lines as it needs, its digits and
//! symbols in colors of their own. It reaches the accessibility tree only
//! while it is shown and assistive technology is running, which the caller
//! says through [`FieldLine::assistive`]: as a text of its own after the
//! button that copies it, since VoiceOver reads no value on a button. A one-time code never reaches this
//! part at all: the line shows how long it holds, and the caller copies it.

use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, FocusHandle, FontWeight, HighlightStyle,
    InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledText, UnderlineStyle, Window,
    accesskit::Live, combine_highlights, div, prelude::FluentBuilder as _, px,
};
use zeroize::Zeroizing;

use super::super::AccessibilityId;
use super::super::button::ClickHandler;
use super::super::otp::{announced_seconds, ring_canvas, seconds_text};
use super::EntryShape;
use super::axis::{Hairline, REACH, label, line};
use super::control::{Press, QuietVerb, Tool, inner_ring};
use super::name::{CutValue, Fitting, Yielding, joins, starts, wrapped, yields};
use super::nodes::{announced, spoken};
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::FpIcon;
use crate::ui::ds::tokens::{ColorSet, dimension};
use crate::ui::ds::typography::{TextStyle, TextStyled as _, tabular_figures, u};
use crate::{tp, tr};

/// How many dots a hidden secret is, whatever its length.
pub(super) const DOTS: usize = 12;

/// The height of a line of dots, and how far they stand apart, in points.
const DOTS_LINE: f32 = 18.;
pub(super) const DOT_GAP: f32 = 4.5;

/// How many dots each half of a hidden code is.
const CODE_DOTS: usize = 3;

/// The diameter of the ring of a code, in points.
const RING: f32 = 18.;

/// Between a value and what a copy of it says, in points.
const SAID_GAP: f32 = 14.;

/// What the line is for, which says how high it is and how large its value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Form {
    #[default]
    Field,
    /// One side of a field somebody decides about.
    Side,
    /// The same where several fields differ, or a value that is only looked
    /// at beside them. Without a hairline.
    Close,
}

/// The height of a line in [`Form::Close`], in points.
const CLOSE: f32 = 34.;

impl Form {
    /// The height of a line in an entry of `shape`, in points.
    fn height(self, shape: EntryShape) -> f32 {
        match self {
            Self::Field => shape.field_line(),
            Self::Side => shape.side_line(),
            Self::Close => shape.field_line().min(CLOSE),
        }
    }

    /// The style of a value people read, with its weight.
    fn text(self, shape: EntryShape) -> (TextStyle, FontWeight) {
        let style = if self == Self::Side && !shape.brief() {
            TextStyle::Title3
        } else {
            TextStyle::Body
        };
        (style, TextStyle::Body.weight())
    }

    /// The style of a shown secret.
    fn secret(self, shape: EntryShape) -> TextStyle {
        if self == Self::Side && !shape.brief() {
            TextStyle::SecretLg
        } else {
            TextStyle::Secret
        }
    }
}

/// What the line shows of its value.
enum Shown {
    Text(SharedString),
    /// A host or a number: mono, and cut in the middle.
    Identifier(SharedString),
    Secret(Option<Zeroizing<String>>),
    Code {
        left: Duration,
        period: Duration,
    },
}

/// What a copy of the value shows.
enum Copied {
    No,
    Running {
        /// The time it has left, in full and in the few words a narrow entry
        /// has room for.
        words: SharedString,
        short: SharedString,
        /// What VoiceOver reads out.
        says: SharedString,
    },
    /// That it was cleared, on the screen and for VoiceOver.
    Cleared {
        words: SharedString,
        says: SharedString,
    },
}

/// A value of an entry. It has no `Debug`, so it cannot be printed with its
/// secret.
#[derive(IntoElement)]
pub struct FieldLine {
    id: ElementId,
    shape: EntryShape,
    form: Form,
    label: SharedString,
    shown: Shown,
    /// Where a shown secret begins to differ from the one it is compared
    /// with, in bytes.
    differs_from: Option<usize>,
    description: Option<SharedString>,
    number: bool,
    assistive: bool,
    copied: Copied,
    flash: bool,
    held: bool,
    ringed: bool,
    focus: Option<FocusHandle>,
    copy: Option<(SharedString, ClickHandler)>,
    by_its_button: bool,
    clear: Option<(SharedString, ClickHandler)>,
    reveal: Option<(SharedString, ClickHandler)>,
    accessibility_id: Option<AccessibilityId>,
}

impl FieldLine {
    /// A value people read, such as a user or a website.
    pub fn text(
        id: impl Into<ElementId>,
        shape: EntryShape,
        label: impl Into<SharedString>,
        value: impl Into<SharedString>,
    ) -> Self {
        Self::of(id, shape, label, Shown::Text(value.into()))
    }

    /// A value people compare letter by letter, such as the host of a server.
    /// A long one loses its middle, since both of its ends say something.
    pub fn identifier(
        id: impl Into<ElementId>,
        shape: EntryShape,
        label: impl Into<SharedString>,
        value: impl Into<SharedString>,
    ) -> Self {
        Self::of(id, shape, label, Shown::Identifier(value.into()))
    }

    /// A secret, hidden until [`Self::revealed`] hands it over.
    pub fn secret(
        id: impl Into<ElementId>,
        shape: EntryShape,
        label: impl Into<SharedString>,
    ) -> Self {
        Self::of(id, shape, label, Shown::Secret(None))
    }

    /// A one-time code with `left` of `period` to go. The line does not take
    /// the code.
    pub fn code(
        id: impl Into<ElementId>,
        shape: EntryShape,
        label: impl Into<SharedString>,
        left: Duration,
        period: Duration,
    ) -> Self {
        Self::of(id, shape, label, Shown::Code { left, period })
    }

    /// Panics on an empty label, in every build.
    fn of(
        id: impl Into<ElementId>,
        shape: EntryShape,
        label: impl Into<SharedString>,
        shown: Shown,
    ) -> Self {
        let label = label.into();
        assert!(!label.is_empty(), "a field needs a name");
        Self {
            id: id.into(),
            shape,
            form: Form::Field,
            label,
            shown,
            differs_from: None,
            description: None,
            number: false,
            assistive: false,
            copied: Copied::No,
            flash: false,
            held: false,
            ringed: false,
            focus: None,
            copy: None,
            by_its_button: false,
            clear: None,
            reveal: None,
            accessibility_id: None,
        }
    }

    /// Shows the secret. The caller hands it over only while it shows, and
    /// ends that on a new selection, when the app locks, and in time. Any
    /// other line takes no notice.
    pub fn revealed(mut self, secret: Zeroizing<String>) -> Self {
        if let Shown::Secret(slot) = &mut self.shown {
            *slot = Some(secret);
        }
        self
    }

    /// The secret is the number of a card, its PIN or its security code. The
    /// long one shows in groups of four, and none of them has a color: there is
    /// nothing its digits stand apart from. What is copied is up to the caller.
    pub fn number(mut self) -> Self {
        self.number = true;
        self
    }

    /// One of two sides, larger than any other line: the one thing on the
    /// page somebody decides about. The label is the side.
    pub fn side(mut self) -> Self {
        self.form = Form::Side;
        self
    }

    /// Closer to the lines around it and without a hairline: one of two sides
    /// under the name of their field, or a value that is only looked at.
    pub fn close(mut self) -> Self {
        self.form = Form::Close;
        self
    }

    /// Draws a line under a shown secret from the byte `at` to its end, where
    /// it differs from the other side. It has to be the start of a character.
    pub fn differs_from(mut self, at: Option<usize>) -> Self {
        self.differs_from = at;
        self
    }

    /// What VoiceOver reads after the name, such as where the two sides
    /// begin to differ. Never a secret.
    pub fn description(mut self, description: Option<impl Into<SharedString>>) -> Self {
        self.description = description.map(Into::into);
        self
    }

    /// Whether assistive technology such as VoiceOver is running. Only then,
    /// and only while it shows, does a secret go into the tree.
    pub fn assistive(mut self, assistive: bool) -> Self {
        self.assistive = assistive;
        self
    }

    /// The copy counts down: "Copied, 7 s left", and in a narrow entry
    /// `short`. VoiceOver reads `says` out when it comes up, "Password copied,
    /// cleared in 10 seconds". It is read again when it changes, so it stays
    /// the same for as long as the copy runs.
    pub fn copied(
        mut self,
        words: impl Into<SharedString>,
        short: impl Into<SharedString>,
        says: impl Into<SharedString>,
    ) -> Self {
        self.copied = Copied::Running {
            words: words.into(),
            short: short.into(),
            says: says.into(),
        };
        self
    }

    /// The copy was just cleared. VoiceOver reads `says` out, which names
    /// what was cleared: the clipboard, not the password.
    pub fn cleared(
        mut self,
        words: impl Into<SharedString>,
        says: impl Into<SharedString>,
    ) -> Self {
        self.copied = Copied::Cleared {
            words: words.into(),
            says: says.into(),
        };
        self
    }

    /// The moment right after a copy, for `motion::HOLD_COPY_FLASH`.
    pub fn flash(mut self, flash: bool) -> Self {
        self.flash = flash;
        self
    }

    /// Keeps the look the value has under the pointer.
    pub fn held(mut self, held: bool) -> Self {
        self.held = held;
        self
    }

    /// Draws the focus ring without the focus, for a picture of it.
    pub fn ringed(mut self, ringed: bool) -> Self {
        self.ringed = ringed;
        self
    }

    /// The focus handle of the caller, so that it can bring the focus back to
    /// the line, such as after the copy was cleared.
    pub fn focus_handle(mut self, focus: FocusHandle) -> Self {
        self.focus = Some(focus);
        self
    }

    /// `name` is the name of the copy button, with the field in it: "Copy
    /// password". The handler copies; the line does not.
    pub fn on_copy(
        mut self,
        name: impl Into<SharedString>,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.copy = Some((name.into(), Rc::new(handler)));
        self
    }

    /// Only the button copies. A press on the value does nothing, and the
    /// button is the stop for Tab: a value of long ago is not taken by
    /// accident for the one of today.
    pub fn by_its_button(mut self) -> Self {
        self.by_its_button = true;
        self
    }

    /// The verb that ends a running copy: "Clear now". It shows while one
    /// runs.
    pub fn on_clear(
        mut self,
        words: impl Into<SharedString>,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.clear = Some((words.into(), Rc::new(handler)));
        self
    }

    /// `name` is the name of the button that shows the secret: "Show
    /// password". It stays the same while the secret shows. VoiceOver reads a
    /// switch and whether it is on, and "Hide password, on" would say the
    /// opposite.
    pub fn on_reveal(
        mut self,
        name: impl Into<SharedString>,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.reveal = Some((name.into(), Rc::new(handler)));
        self
    }

    pub fn accessibility_id(mut self, id: AccessibilityId) -> Self {
        self.accessibility_id = Some(id);
        self
    }

    /// What VoiceOver reads for the value. A secret is never in it.
    fn spoken_name(&self) -> SharedString {
        let label = &self.label;
        match &self.shown {
            Shown::Text(value) | Shown::Identifier(value) => format!("{label}, {value}").into(),
            Shown::Secret(Some(_)) => label.clone(),
            Shown::Secret(None) => format!("{label}, {}", tr!("a11y.hidden")).into(),
            Shown::Code { left, .. } => {
                let seconds = usize::try_from(announced_seconds(*left)).unwrap_or(usize::MAX);
                format!(
                    "{label}, {}, {}",
                    tr!("a11y.hidden"),
                    tp!("a11y.seconds_left", seconds)
                )
                .into()
            }
        }
    }

    /// The secret for the tree: only while it shows, and only for somebody
    /// who cannot see it.
    fn spoken_value(&self) -> Option<SharedString> {
        match &self.shown {
            Shown::Secret(Some(secret)) if self.assistive => {
                Some(secret.as_str().to_string().into())
            }
            _ => None,
        }
    }
}

/// A value everybody may see, which loses its middle where there is no room
/// for all of it, and gives way to what a copy says.
fn cut(value: SharedString, (style, weight): (TextStyle, FontWeight)) -> Div {
    yields(div())
        .debug_selector(|| "fp-field-value".into())
        .flex()
        .min_w(px(0.))
        .text_style(style)
        .font_weight(weight)
        .child(CutValue::new(value))
}

/// `groups` of round dots, a little apart. They are shapes, so nothing can
/// read or count them as text.
fn dots(groups: &[usize], colors: &ColorSet) -> Div {
    div()
        .debug_selector(|| "fp-field-dots".into())
        .flex()
        .flex_none()
        .items_center()
        .h(u(DOTS_LINE))
        .gap(u(DOT_GAP))
        .children(groups.iter().enumerate().flat_map(move |(at, count)| {
            let gap = (at > 0).then(|| div().flex_none().w(u(5.)));
            gap.into_iter().chain((0..*count).map(move |_| dot(colors)))
        }))
}

/// One dot.
fn dot(colors: &ColorSet) -> Div {
    div()
        .flex_none()
        .size(u(dimension::SPACE_6))
        .rounded_full()
        .bg(colors.text_secondary.hsla)
}

/// Up to `most` dots `gap` points apart, as many as have room: none of them is
/// cut, and none goes on below.
pub(super) fn dots_with_room(most: usize, gap: f32, colors: &ColorSet) -> Div {
    let line = u(DOTS_LINE);
    // The ones without room go to a second line, which does not show.
    div()
        .debug_selector(|| "fp-field-dots".into())
        .flex()
        .flex_wrap()
        .min_w(px(0.))
        .h(line)
        .overflow_hidden()
        .gap_x(u(gap))
        .children((0..most).map(|_| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .h(line)
                .child(dot(colors))
        }))
}

/// The dots of a hidden secret, as many for each.
fn hidden_dots(colors: &ColorSet) -> Div {
    dots(&[DOTS], colors)
}

/// The digits of the number of a card, 13 to 19 of them. `None` for any other
/// number.
fn card_digits(typed: &str) -> Option<Zeroizing<String>> {
    let mut digits = Zeroizing::new(String::with_capacity(typed.len()));
    digits.extend(typed.chars().filter(|c| !matches!(c, ' ' | '-')));
    let is_card = (13..=19).contains(&digits.len()) && digits.bytes().all(|c| c.is_ascii_digit());
    is_card.then_some(digits)
}

/// The number of a card as people read it out: 13 to 19 digits in groups of
/// four, whatever stood between them. Any other is shown as it was typed, such
/// as the one of a library card.
pub(super) fn card_number(typed: &str) -> Zeroizing<String> {
    let Some(digits) = card_digits(typed) else {
        return Zeroizing::new(typed.to_string());
    };
    // As long as it gets, so that no copy is left where it grew.
    let mut groups = Zeroizing::new(String::with_capacity(digits.len() + 4));
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && at % 4 == 0 {
            groups.push(' ');
        }
        groups.push(digit);
    }
    groups
}

/// Where the byte `at` of the number of a card stands in [`card_number`].
fn in_card_number(typed: &str, at: usize) -> usize {
    if card_digits(typed).is_none() {
        return at;
    }
    let before = typed.get(..at).unwrap_or(typed);
    let digits = before.chars().filter(|c| !matches!(c, ' ' | '-')).count();
    digits + digits / 4
}

/// Where two shown secrets begin to differ: the byte, for the line under each
/// of them, and which character that is, counted from one as somebody sees
/// them. `None` for two that are the same.
pub fn differ_at(here: &str, there: &str) -> Option<(usize, usize)> {
    if here == there {
        return None;
    }
    let same = here.chars().zip(there.chars());
    let same = same.take_while(|(here, there)| here == there);
    let same: usize = same.map(|(c, _)| c.len_utf8()).sum();
    let with_end = |text: &str| starts(text).chain([text.len()]).collect::<Vec<_>>();
    let both = with_end(here).into_iter().zip(with_end(there)).enumerate();
    // An accent of its own belongs to the letter before it.
    let begins = both.take_while(|(_, (here, there))| here == there && *here <= same);
    begins.last().map(|(count, (at, _))| (at, count + 1))
}

/// The line under what differs, from the byte `at` to the end of `secret`.
fn differs(secret: &str, at: usize, colors: &ColorSet) -> Option<(Range<usize>, HighlightStyle)> {
    let differs = at < secret.len() && secret.is_char_boundary(at);
    let line = UnderlineStyle {
        thickness: px(1.),
        color: Some(colors.text_primary.hsla),
        wavy: false,
    };
    differs.then(|| {
        let style = HighlightStyle {
            underline: Some(line),
            ..HighlightStyle::default()
        };
        (at..secret.len(), style)
    })
}

/// The colors of a shown secret by the place in its text: digits and symbols
/// stand apart from letters. An accent of its own belongs to its letter, and
/// what makes up one emoji stays together. In a `number` there are no letters,
/// so it has the color of the text.
pub(super) fn secret_colors(
    secret: &str,
    number: bool,
    colors: &ColorSet,
) -> Vec<(Range<usize>, HighlightStyle)> {
    if number {
        return Vec::new();
    }
    let mut marks: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    // Whether the character before has a color, and whether it joins the next.
    let (mut apart, mut joined) = (false, false);
    for (at, c) in secret.char_indices() {
        let end = at + c.len_utf8();
        if joined || joins(c) {
            if let Some((range, _)) = marks.last_mut().filter(|_| apart) {
                range.end = end;
            }
        } else {
            apart = !c.is_alphabetic();
            if apart {
                let color = if c.is_numeric() {
                    colors.secret_digit.hsla
                } else {
                    colors.secret_symbol.hsla
                };
                let style = HighlightStyle {
                    color: Some(color),
                    ..HighlightStyle::default()
                };
                marks.push((at..end, style));
            }
        }
        joined = c == '\u{200D}';
    }
    marks
}

impl RenderOnce for FieldLine {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let shape = self.shape;
        let form = self.form;
        if let Shown::Secret(Some(secret)) = &mut self.shown
            && self.number
        {
            self.differs_from = self.differs_from.map(|at| in_card_number(secret, at));
            *secret = card_number(secret);
        }
        let name = self.spoken_name();
        let in_tree = self.spoken_value();
        let revealed = matches!(self.shown, Shown::Secret(Some(_)));
        let running = matches!(self.copied, Copied::Running { .. });
        // Two long names can differ in their middle, so a side keeps it.
        let whole = form != Form::Field && matches!(self.shown, Shown::Text(_));

        let dots_fit = match self.copied {
            Copied::No => true,
            Copied::Running { .. } => shape.copied_dots(),
            Copied::Cleared { .. } => !shape.narrow(),
        };
        // Fewer dots rather than a cut word or verb. They say no length.
        let dotted = |dots: Div| {
            yields(dots)
                .min_w(px(0.))
                .overflow_hidden()
                .into_any_element()
        };
        let mut ring: Option<Div> = None;
        let identifier = (TextStyle::Identifier, TextStyle::Identifier.weight());
        let shown: Option<AnyElement> = match self.shown {
            Shown::Text(value) if whole => {
                let (style, weight) = form.text(shape);
                let text = wrapped(value).text_style(style).font_weight(weight);
                let text = text.debug_selector(|| "fp-field-whole".into());
                Some(text.min_w(px(0.)).into_any_element())
            }
            Shown::Text(value) => Some(cut(value, form.text(shape)).into_any_element()),
            Shown::Identifier(value) => Some(cut(value, identifier).into_any_element()),
            Shown::Secret(Some(secret)) => {
                let marks = secret_colors(&secret, self.number, colors);
                let line = self.differs_from;
                let line = line.and_then(|at| differs(&secret, at, colors));
                let marks = combine_highlights(marks, line);
                Some(
                    div()
                        .debug_selector(|| "fp-field-secret".into())
                        .min_w(px(0.))
                        .whitespace_normal()
                        .text_style(form.secret(shape))
                        .child(StyledText::new(secret.as_str().to_string()).with_highlights(marks))
                        .into_any_element(),
                )
            }
            Shown::Secret(None) => dots_fit.then(|| dotted(hidden_dots(colors))),
            Shown::Code { left, period } => {
                ring = Some(
                    div()
                        .debug_selector(|| "fp-field-ring".into())
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(u(dimension::SPACE_8))
                        .pl(u(dimension::SPACE_2))
                        .pr(u(dimension::SPACE_6))
                        .text_style(TextStyle::Callout)
                        .font_features(tabular_figures())
                        .text_color(colors.text_secondary.hsla)
                        .child(ring_canvas(left, period, RING, colors))
                        .child(seconds_text(left)),
                );
                dots_fit.then(|| dotted(dots(&[CODE_DOTS, CODE_DOTS], colors)))
            }
        };

        // One node for both, so that clearing is a change of what it says.
        let say = |words: Vec<SharedString>, says, color| {
            let words = Fitting::new(words, u(TextStyle::Callout.line_height()));
            let line = div()
                .id("copied")
                .debug_selector(|| "fp-field-copied".into())
                .flex()
                .min_w(px(0.))
                .text_style(TextStyle::Callout)
                .font_features(tabular_figures())
                .text_color(color)
                .map(|this| {
                    if revealed {
                        this.flex_1().child(words.or_nothing(u(SAID_GAP)))
                    } else {
                        this.flex_auto().child(words.asking())
                    }
                });
            announced(line, says, Live::Polite)
        };
        let said = match self.copied {
            Copied::No => None,
            Copied::Running { words, short, says } => {
                let long = (!shape.narrow()).then_some(words);
                let words = long.into_iter().chain([short]).collect();
                Some(say(words, says, colors.text_secondary.hsla))
            }
            Copied::Cleared { words, says } => {
                Some(say(vec![words], says, colors.status_ok_text.hsla))
            }
        };

        // What the pointer and the flash light up: the value, 8 further out
        // on the left, up to the tools.
        let hover = colors.bg_entry_hover.hsla;
        let light = div()
            .debug_selector(|| "fp-field-light".into())
            .absolute()
            .top(px(1.))
            .bottom(px(1.))
            .left(px(-REACH))
            .right_0()
            .rounded(px(dimension::RADIUS_MD))
            .when(self.held, |this| this.bg(hover))
            .when(self.flash, |this| this.bg(colors.flash_copy_bg.hsla));
        let copies = self.copy.is_some() && !self.by_its_button;
        let of_the_button = self.focus.clone().filter(|_| self.by_its_button);
        let light = if copies && !self.flash {
            light.group_hover("fp-field-value-area", move |style| style.bg(hover))
        } else {
            light
        };
        // The hairline takes one of the height; stacked, it lies over the
        // label.
        let lined = form != Form::Close;
        let height = if shape.stacked() {
            form.height(shape) - dimension::SPACE_6
        } else if lined {
            form.height(shape) - 1.
        } else {
            form.height(shape)
        };
        let area = div()
            .debug_selector(|| "fp-field-area".into())
            .group("fp-field-value-area")
            .relative()
            .flex()
            .flex_auto()
            .min_w(px(0.))
            .min_h(u(height))
            .items_center()
            .child(light)
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_auto()
                    .min_w(px(0.))
                    .items_center()
                    .when(!revealed, |this| this.gap(u(SAID_GAP)))
                    // The room over and under several lines of a long secret.
                    .when((revealed || whole) && !shape.stacked(), |this| {
                        let style = if whole {
                            form.text(shape).0
                        } else {
                            form.secret(shape)
                        };
                        let line = style.line_height();
                        let room = (height - line) / 2.;
                        // A side has its first line where a short one is, or
                        // the two would not start level with their tools.
                        this.py(u(match form {
                            Form::Side => room,
                            Form::Field | Form::Close => room.min(dimension::SPACE_12),
                        }))
                    })
                    .children(shown)
                    // The room beside a shown secret is there without words
                    // in it too, or its lines would break elsewhere.
                    .when(revealed && said.is_none(), |this| {
                        this.child(div().flex_1().min_w(px(0.)))
                    })
                    .children(said),
            );
        let copy = self.copy.clone().map(|(_, handler)| handler);
        let (area, focused) = if copies {
            // With the id of the line: the control asks for its focus handle
            // before it stands in the line.
            let id = (self.id.clone(), "value");
            let press = Press::new(id, name).handler(copy).focus(self.focus);
            let mut press = press;
            press.description = self.description;
            let press = match self.accessibility_id {
                Some(id) => press.identified(id),
                None => press,
            };
            let (area, focused) = press.make(area, window, cx);
            (spoken(area), focused)
        } else {
            let area = area
                .id("value")
                .role(Role::Group)
                .aria_label(name)
                .when_some(self.description, |this, text| this.aria_description(text))
                .when_some(self.accessibility_id, |this, id| id.apply(this));
            (spoken(area), false)
        };
        // Beside the button and not on it: macOS hands a value of a button
        // on, and VoiceOver does not read it. A text it reads, also letter by
        // letter.
        let area = div()
            .relative()
            .flex()
            .flex_auto()
            .min_w(px(0.))
            .child(area)
            .children(in_tree.map(|secret| {
                spoken(
                    div()
                        .id("shown")
                        .role(Role::Label)
                        .aria_value(secret)
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                )
            }));

        let clear = self.clear.filter(|_| running).map(|(words, handler)| {
            QuietVerb::new("clear", words)
                .on_click(move |event, window, cx| handler(event, window, cx))
        });
        let reveal = self.reveal.map(|(name, handler)| {
            let icon = if revealed {
                FpIcon::EyeOff
            } else {
                FpIcon::Eye
            };
            Tool::new("reveal", icon, name)
                .toggled(revealed)
                .on_click(move |event, window, cx| handler(event, window, cx))
        });
        let copy = self.copy.map(|(name, handler)| {
            let icon = if running { FpIcon::Check } else { FpIcon::Copy };
            let tool = Tool::new("copy", icon, name)
                .done(running)
                .on_click(move |event, window, cx| handler(event, window, cx));
            match of_the_button {
                Some(focus) => tool.focus_handle(focus),
                None => tool,
            }
        });
        let has_tools = reveal.is_some() || copy.is_some();
        // Each of the tools stands 2 after what is before it, and lower than
        // it is, so that a stacked line is not higher for them.
        let compared = form != Form::Field;
        let aside = |tool: AnyElement| {
            div()
                .flex()
                .flex_none()
                .items_center()
                // Beside two sides the tools stand at the first line, where
                // the side does.
                .h(u(if compared {
                    height
                } else {
                    dimension::HEIGHT_CONTROL_SM
                }))
                .pl(u(dimension::SPACE_2))
                .child(tool)
        };
        let ring = ring.map(|ring| {
            // At the first line, as the tools are.
            Yielding::new(ring.when(compared, |this| this.h(u(height))))
        });
        let clear = clear.map(|verb| {
            let verb = aside(verb.into_any_element());
            if revealed {
                Yielding::new(verb).into_any_element()
            } else if dots_fit {
                // The dots give way, and then there is room for both.
                verb.into_any_element()
            } else {
                // The words say what happened, so they stay whole.
                yields(verb).min_w(px(0.)).into_any_element()
            }
        });
        let ring_shows = focused || self.ringed;
        let value = div()
            .id(self.id)
            .debug_selector(|| "fp-field-line".into())
            .relative()
            .flex()
            .map(|this| {
                if compared {
                    this.items_start()
                } else {
                    this.items_center()
                }
            })
            .min_h(u(height))
            .when(shape.stacked(), |this| this.pb(u(dimension::SPACE_6)))
            .child(area)
            .children(ring)
            .children(clear)
            .children(reveal.map(|tool| aside(tool.into_any_element())))
            .children(copy.map(|tool| aside(tool.into_any_element())))
            // The glyph of the last tool ends where the column ends.
            .when(has_tools, |this| this.mr(u(-dimension::SPACE_6)))
            .children(ring_shows.then(|| {
                let end = if has_tools { dimension::SPACE_6 } else { 0. };
                inner_ring(colors.focus_ring.hsla, Some(dimension::RADIUS_MD))
                    .top_0()
                    .left(px(-REACH))
                    .bottom(px(1.))
                    .right(u(end).to_pixels(window.rem_size()) - px(REACH))
            }));
        // One of several lines keeps away from the hairline below.
        let label = label(shape, self.label).when(!shape.stacked() && lined, |this| {
            this.pb(u(dimension::SPACE_12))
        });
        line(
            shape,
            Some(label),
            // The label stands level with the value.
            (form.height(shape) - TextStyle::Callout.line_height()) / 2.
                + if lined { 1. } else { 0. },
            div().child(value),
            if lined {
                Hairline::Above
            } else {
                Hairline::None
            },
            cx,
        )
        .text_style(TextStyle::Body)
    }
}

#[cfg(test)]
mod tests {
    /// Cards have 13 to 19 digits. Whatever else has a number, such as a
    /// library card, shows it the way somebody typed it.
    #[test]
    fn the_number_of_a_card_has_groups_of_four() {
        for (typed, shown) in [
            ("0000111122223333", "0000 1111 2222 3333"),
            ("0000-1111-2222-3333", "0000 1111 2222 3333"),
            ("0000 111122 22333", "0000 1111 2222 333"),
            ("0000111122223", "0000 1111 2222 3"),
            ("0000111122223333444", "0000 1111 2222 3333 444"),
            // One too few and one too many.
            ("000011112222", "000011112222"),
            ("00001111222233334444", "00001111222233334444"),
            ("40 2231 78", "40 2231 78"),
            ("B-4471 7209 0001 2222", "B-4471 7209 0001 2222"),
            // As many bytes as a card has digits.
            (
                "\u{661}\u{662}\u{663}\u{664}\u{665}\u{666}\u{667}",
                "\u{661}\u{662}\u{663}\u{664}\u{665}\u{666}\u{667}",
            ),
            ("", ""),
        ] {
            assert_eq!(card_number(typed).as_str(), shown, "{typed}");
        }
    }

    use std::cell::{Cell, RefCell};

    use gpui::{Modifiers, TestAppContext};

    use super::super::super::probe;
    use super::super::EntryStep;
    use super::super::nodes::heard::{self, Heard};
    use super::*;

    const SECRET: &str = "Hunter2-hunter2!";

    fn password(shown: bool, assistive: bool) -> FieldLine {
        let line = FieldLine::secret("password", EntryShape::default(), "Password")
            .assistive(assistive)
            .on_copy("Copy password", |_, _, _| {})
            .on_reveal("Show password", |_, _, _| {});
        if shown {
            line.revealed(Zeroizing::new(SECRET.to_string()))
        } else {
            line
        }
    }

    fn says(cx: &mut TestAppContext, build: impl Fn() -> FieldLine + 'static) -> Vec<Heard> {
        heard::of(cx, move |_, _| build().into_any_element())
    }

    /// A line is one element with label and value, and its buttons carry the
    /// field in their name.
    #[gpui::test]
    fn a_line_says_label_and_value(cx: &mut TestAppContext) {
        let said = says(cx, || {
            FieldLine::text("user", EntryShape::default(), "User", "N.WEISS")
                .on_copy("Copy user", |_, _, _| {})
        });
        assert_eq!(heard::names(&said), ["User, N.WEISS", "Copy user"]);
        assert!(
            said.iter()
                .all(|node| node.role == Role::Button && node.pressable)
        );

        let said = says(cx, || {
            FieldLine::identifier("host", EntryShape::default(), "Host", "nhp.example")
        });
        assert_eq!(
            (said.len(), said[0].role),
            (1, Role::Group),
            "nothing to press"
        );
    }

    /// A hidden secret is hidden and nothing else: the line is not even given
    /// it. The dots are twelve shapes and no text.
    #[gpui::test]
    fn a_hidden_secret_says_no_length(cx: &mut TestAppContext) {
        let said = says(cx, || password(false, true));
        assert_eq!(
            heard::names(&said),
            ["Password, hidden", "Show password", "Copy password"]
        );
        assert!(said.iter().all(|node| node.value.is_empty()));
        let cx = probe::window(cx, |_, _| password(false, true).into_any_element());
        let dots = cx.debug_bounds("fp-field-dots").expect("the dots");
        let unit = cx.update(|window, _| u(1.).to_pixels(window.rem_size()));
        let twelve = unit * (12. * 6. + 11. * 4.5);
        assert!((dots.size.width - twelve).abs() < px(2.), "{dots:?}");
    }

    /// The tree gets a secret while it shows and assistive technology runs,
    /// and in no other case. It is a value then, never part of a name.
    #[gpui::test]
    fn the_tree_gets_a_secret_only_while_it_shows_to_assistive_technology(cx: &mut TestAppContext) {
        for (shown, assistive) in [(false, false), (false, true), (true, false), (true, true)] {
            let said = says(cx, move || password(shown, assistive));
            let told: Vec<_> = said.iter().filter(|node| node.value == SECRET).collect();
            // On a text, the one role whose value VoiceOver reads.
            assert!(told.iter().all(|node| node.role == Role::Label));
            assert_eq!(
                told.len(),
                usize::from(shown && assistive),
                "shown {shown}, assistive {assistive}"
            );
            for node in &said {
                for text in [&node.name, &node.description, &node.keys] {
                    assert!(!text.contains("unter"), "a secret in {node:?}");
                }
            }
        }
    }

    /// Only a secret line keeps a secret it is handed.
    #[gpui::test]
    fn another_line_keeps_no_secret(cx: &mut TestAppContext) {
        let said = says(cx, || {
            FieldLine::text("user", EntryShape::default(), "User", "N.WEISS")
                .assistive(true)
                .revealed(Zeroizing::new(SECRET.to_string()))
        });
        assert!(
            said.iter()
                .all(|node| node.texts().iter().all(|text| !text.contains("unter")))
        );
    }

    /// The line of a code says how long it holds, in steps of five seconds.
    /// It has no way to take the code.
    #[gpui::test]
    fn a_code_says_how_long_it_holds(cx: &mut TestAppContext) {
        let said = says(cx, || {
            let of = Duration::from_secs;
            FieldLine::code("code", EntryShape::default(), "Code", of(18), of(30))
                .on_copy("Copy code", |_, _, _| {})
        });
        assert_eq!(
            heard::names(&said),
            ["Code, hidden, 20 seconds left", "Copy code"]
        );
    }

    /// VoiceOver reads the number of a card in the groups that show.
    #[gpui::test]
    fn the_number_of_a_card_is_read_in_groups(cx: &mut TestAppContext) {
        let said = heard::of(cx, |_, _| {
            FieldLine::secret("number", EntryShape::default(), "Card number")
                .number()
                .revealed(Zeroizing::new("0000111122223333".into()))
                .assistive(true)
                .into_any_element()
        });
        let values = said.iter().map(|node| node.value.as_str());
        let values: Vec<_> = values.filter(|value| !value.is_empty()).collect();
        assert_eq!(values, ["0000 1111 2222 3333"]);
    }

    /// Letters keep the color of the text, digits and symbols have their own. A
    /// number has none.
    #[test]
    fn digits_and_symbols_stand_apart() {
        let colors = &crate::ui::ds::tokens::LIGHT;
        let marks = secret_colors("aB1-ü", false, colors);
        let places: Vec<_> = marks
            .iter()
            .map(|(place, style)| (place.clone(), style.color))
            .collect();
        assert_eq!(
            places,
            [
                (2..3, Some(colors.secret_digit.hsla)),
                (3..4, Some(colors.secret_symbol.hsla)),
            ]
        );
        assert_eq!(secret_colors("0000 1111", true, colors), []);
    }

    /// An accent that macOS writes as a character of its own has the color of
    /// its letter, and the parts of one emoji stay one part of the text.
    #[test]
    fn an_accent_has_the_color_of_its_letter() {
        let colors = &crate::ui::ds::tokens::LIGHT;
        let places = |secret: &str| -> Vec<_> {
            let marks = secret_colors(secret, false, colors);
            let ends = |(place, _): (Range<usize>, _)| (place.start, place.end);
            marks.into_iter().map(ends).collect()
        };
        assert_eq!(places("u\u{308}ber"), []);
        assert_eq!(places("\u{308}a"), []);
        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
        assert_eq!(places(&format!("a{family}b")), [(1, 1 + family.len())]);
        assert_eq!(places("1\u{20E3}2"), [(0, 4), (4, 5)]);
    }

    /// That a copy was made and that it was cleared are read out once each,
    /// after what VoiceOver is saying. The seconds go on beside it and are
    /// not read, and a line without a copy has nothing to read out.
    #[gpui::test]
    fn a_copy_is_read_out_once_and_politely(cx: &mut TestAppContext) {
        let line = |seconds: Option<u64>| {
            let line = password(false, true);
            match seconds {
                None => line,
                Some(0) => line.cleared("Cleared", "Clipboard cleared"),
                Some(left) => line.copied(
                    format!("Copied, {left} s left"),
                    format!("{left} s"),
                    "Password copied, cleared in 10 seconds",
                ),
            }
        };
        let copied = ("Password copied, cleared in 10 seconds", Live::Polite);
        let cleared = ("Clipboard cleared", Live::Polite);
        for (left, read) in [
            (None, None),
            (Some(10), Some(copied)),
            (Some(9), Some(copied)),
            (Some(0), Some(cleared)),
        ] {
            let said = says(cx, move || line(left));
            assert_eq!(heard::read_out(&said), Vec::from_iter(read), "{left:?}");
            for node in &said {
                let texts = node.texts();
                assert!(
                    !texts.iter().any(|text| text.contains("s left")),
                    "the seconds in {node:?}"
                );
            }
        }
    }

    /// A click on the value copies, and each tool does what it says.
    #[gpui::test]
    fn the_value_and_the_tools_run_their_handlers(cx: &mut TestAppContext) {
        let log: Rc<RefCell<Vec<&str>>> = Rc::default();
        let noted = log.clone();
        let cx = probe::window(cx, move |_, _| {
            let note = |what: &'static str| {
                let log = noted.clone();
                move |_: &ClickEvent, _: &mut Window, _: &mut App| log.borrow_mut().push(what)
            };
            div()
                .w(px(580.))
                .child(
                    FieldLine::secret("password", EntryShape::default(), "Password")
                        .copied("Copied, 7 s left", "7 s", "Password copied")
                        .on_copy("Copy password", note("copy"))
                        .on_clear("Clear now", note("clear"))
                        .on_reveal("Show password", note("reveal")),
                )
                .into_any_element()
        });
        let click = |cx: &mut gpui::VisualTestContext, at| {
            cx.simulate_click(at, Modifiers::default());
        };
        let value = cx
            .debug_bounds("fp-field-area")
            .expect("the value")
            .center();
        click(cx, value);
        let clear = cx.debug_bounds("fp-quiet-verb").expect("the verb").center();
        click(cx, clear);
        let copy = cx.debug_bounds("fp-tool").expect("the last tool");
        click(cx, copy.center());
        click(cx, copy.center() - gpui::point(copy.size.width, px(0.)));
        assert_eq!(*log.borrow(), ["copy", "clear", "copy", "reveal"]);
    }

    /// A label of one line keeps the height of the line. One of several
    /// makes it higher and stays clear of the hairline below.
    #[gpui::test]
    fn a_long_label_makes_its_line_higher(cx: &mut TestAppContext) {
        for (words, lines) in [
            ("User", 1.),
            ("Number of the insurance", 2.),
            ("Number of the insurance with bicycles and glass", 3.),
        ] {
            for (width, points) in [(601., 13.), (601., 15.), (450., 13.)] {
                let shape = EntryShape::for_width(px(width), px(points));
                let cx = probe::window(cx, move |window, _| {
                    window.set_rem_size(px(points));
                    let line = FieldLine::text("a", shape, words, "nora");
                    let line = div().debug_selector(|| "line".into()).child(line);
                    div().w(px(400.)).child(line).into_any_element()
                });
                let at = format!("{words} at {width}, {points}");
                let line = cx.debug_bounds("line").expect("the line");
                let label = format!("fp-label {words}").leak();
                let label = cx.debug_bounds(label).expect("the label");
                let unit = cx.update(|window, _| u(1.).to_pixels(window.rem_size()));
                if lines == 1. {
                    let height = unit * shape.field_line();
                    assert!((line.size.height - height).abs() < px(1.), "{at}");
                }
                // The box of the label has the room below it.
                let text = unit * (TextStyle::Callout.line_height() * lines);
                let below = line.bottom() - label.top() - text;
                assert!(below >= unit * 11., "{at}: {below:?} below it");
            }
        }
    }

    /// The verb that clears shows only while a copy runs.
    #[gpui::test]
    fn there_is_nothing_to_clear_without_a_copy(cx: &mut TestAppContext) {
        let line = || password(false, false).on_clear("Clear now", |_, _, _| {});
        let clears = |said: &[Heard]| said.iter().any(|node| node.name == "Clear now");
        assert!(!clears(&says(cx, line)));
        assert!(clears(
            &says(cx, move || line().copied("Copied", "7 s", "Copied"))
        ));
        assert!(!clears(
            &says(cx, move || line().cleared("Cleared", "Cleared"))
        ));
    }

    /// Tab goes to the value first and then through the tools. The ring of
    /// the value lies inside the line, around value and tools, and shows for
    /// the keyboard only. Space copies.
    #[gpui::test]
    fn the_line_is_reached_and_ringed_inside(cx: &mut TestAppContext) {
        let copies = Rc::new(RefCell::new(0));
        let count = copies.clone();
        let cx = probe::window(cx, move |_, _| {
            let count = count.clone();
            div()
                .p(px(20.))
                .w(px(620.))
                .child(
                    password(false, false)
                        .on_copy("Copy password", move |_, _, _| *count.borrow_mut() += 1),
                )
                .into_any_element()
        });
        let draw = |cx: &mut gpui::VisualTestContext| {
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
        };
        let value = cx.debug_bounds("fp-field-area").expect("the value");
        cx.simulate_click(value.center(), Modifiers::default());
        draw(cx);
        assert_eq!(
            cx.debug_bounds("fp-focus-ring-inside"),
            None,
            "after a click"
        );
        cx.update(|window, cx| window.blur(cx));

        cx.simulate_keystrokes("tab");
        cx.update(|window, cx| {
            window.blur(cx);
            window.focus_next(cx);
        });
        draw(cx);
        let ring = cx.debug_bounds("fp-focus-ring-inside").expect("a ring");
        let line = cx.debug_bounds("fp-field-line").expect("the line");
        assert!(ring.top() >= line.top() && ring.bottom() <= line.bottom());
        assert!(ring.right() > value.right(), "around the tools too");
        assert_eq!(cx.debug_bounds("fp-focus-ring"), None, "none outside");
        heard::press(cx, "space");
        assert_eq!(*copies.borrow(), 2);

        // The tools have the ring of a button.
        for _ in 0..2 {
            cx.update(|window, cx| window.focus_next(cx));
            draw(cx);
            assert_eq!(cx.debug_bounds("fp-focus-ring-inside"), None);
            assert!(cx.debug_bounds("fp-focus-ring").is_some());
        }
    }

    /// Two lines have a stop of their own each, for value and tool.
    #[gpui::test]
    fn two_lines_do_not_share_a_stop(cx: &mut TestAppContext) {
        let cx = probe::window(cx, |_, _| {
            let line = |id: &'static str| {
                FieldLine::text(id, EntryShape::default(), "Field", "value")
                    .on_copy("Copy", |_, _, _| {})
            };
            div()
                .w(px(620.))
                .child(line("one"))
                .child(line("two"))
                .into_any_element()
        });
        let mut stops = Vec::new();
        for _ in 0..8 {
            cx.update(|window, cx| window.focus_next(cx));
            let stop = cx.update(|window, cx| window.focused(cx)).expect("a stop");
            if !stops.contains(&stop) {
                stops.push(stop);
            }
        }
        assert_eq!(stops.len(), 4);
    }

    /// Every line of an entry has its height whatever it shows, so that
    /// nothing moves when a value is copied.
    #[gpui::test]
    fn a_copy_does_not_move_the_lines(cx: &mut TestAppContext) {
        for step in [EntryStep::Full, EntryStep::Narrow, EntryStep::Stacked] {
            let shape = EntryShape::of(step);
            let looks: [fn(FieldLine) -> FieldLine; 4] = [
                |line| line,
                |line| line.flash(true).copied("Copied, 7 s left", "7 s", "Copied"),
                |line| line.copied("Copied, 7 s left", "7 s", "Copied"),
                |line| line.cleared("Cleared", "Cleared"),
            ];
            let heights = looks.map(|look| {
                let cx = probe::window(cx, move |_, _| {
                    let line = FieldLine::secret("password", shape, "Password")
                        .on_copy("Copy password", |_, _, _| {})
                        .on_clear("Clear now", |_, _, _| {});
                    div()
                        .w(px(300.))
                        .child(div().debug_selector(|| "whole".into()).child(look(line)))
                        .into_any_element()
                });
                cx.debug_bounds("whole").expect("the line").size.height
            });
            assert!(
                heights.iter().all(|height| *height == heights[0]),
                "{step:?}: {heights:?}"
            );
        }
    }

    /// A shown secret keeps its lines as well, however long it is and however
    /// little room there is: the words and the verb that clears are there
    /// only if it leaves room for them.
    #[gpui::test]
    fn a_shown_secret_does_not_move_when_it_is_copied(cx: &mut TestAppContext) {
        let (mut with, mut without) = (0, 0);
        for width in [340., 350., 521., 551., 601., 628.] {
            for letters in (4..64).step_by(3) {
                let looks: [fn(FieldLine) -> FieldLine; 3] = [
                    |line| line,
                    |line| line.copied("Copied, 7 s left", "7 s", "Copied"),
                    |line| line.cleared("Clipboard cleared", "Clipboard cleared"),
                ];
                let mut seen = Vec::new();
                for look in looks {
                    let cx = probe::window(cx, move |_, _| {
                        let shape = EntryShape::for_width(px(width), px(13.));
                        let line = FieldLine::secret("password", shape, "Password")
                            .revealed(Zeroizing::new("m".repeat(letters)))
                            .on_copy("Copy password", |_, _, _| {})
                            .on_clear("Clear now", |_, _, _| {})
                            .on_reveal("Show password", |_, _, _| {});
                        div()
                            .w(u(width - 2. * shape.margin()))
                            .child(look(line))
                            .into_any_element()
                    });
                    seen.push(cx.debug_bounds("fp-field-secret").expect("the secret"));
                    if seen.len() == 2 {
                        match cx.debug_bounds("fp-quiet-verb") {
                            Some(verb) => {
                                with += 1;
                                assert!(seen[1].right() <= verb.left(), "{width}, {letters}");
                            }
                            None => without += 1,
                        }
                    }
                }
                assert_eq!(seen[0], seen[1], "{letters} letters at {width}, copied");
                assert_eq!(seen[0], seen[2], "{letters} letters at {width}, cleared");
            }
        }
        assert!(with > 0 && without > 0, "both happen: {with}, {without}");
    }

    /// What a copy says never lies on a tool, on the ring of a code or on the
    /// verb that clears, in German and at every width an entry changes at.
    #[gpui::test]
    fn the_words_of_a_copy_keep_to_their_room(cx: &mut TestAppContext) {
        const LONG: &str = "nathalie.weissenberger-extern@service.nordhafen.example";
        type Look = fn(EntryShape) -> FieldLine;
        let looks: [Look; 3] = [
            |shape| FieldLine::text("line", shape, "Benutzer", LONG),
            |shape| {
                FieldLine::secret("line", shape, "Passwort")
                    .on_reveal("Passwort anzeigen", |_, _, _| {})
            },
            |shape| {
                let half = Duration::from_secs(15);
                FieldLine::code("line", shape, "Einmalcode", half, half * 2)
            },
        ];
        let [short, cleared] = ["noch 10 s", "Zwischenablage geleert"].map(|words| {
            let cx = probe::window(cx, move |_, _| {
                let words = div()
                    .debug_selector(|| "whole".into())
                    .text_style(TextStyle::Callout)
                    .font_features(tabular_figures())
                    .child(words);
                div().flex().child(words).into_any_element()
            });
            cx.debug_bounds("whole").expect("the words").size.width
        });
        let cx = probe::window(cx, |_, _| {
            let verb = QuietVerb::new("clear", "Jetzt löschen").on_click(|_, _, _| {});
            div().flex().child(verb).into_any_element()
        });
        let clear = cx
            .debug_bounds("fp-quiet-verb")
            .expect("the verb")
            .size
            .width;
        for width in [320., 341., 350., 360., 521., 551., 601., 610., 628.] {
            for look in looks {
                for running in [true, false] {
                    let cx = probe::window(cx, move |_, _| {
                        let shape = EntryShape::for_width(px(width), px(13.));
                        let line = look(shape)
                            .on_copy("Kopieren", |_, _, _| {})
                            .on_clear("Jetzt löschen", |_, _, _| {});
                        let line = if running {
                            line.copied("Kopiert, noch 10 s übrig", "noch 10 s", "Kopiert")
                        } else {
                            line.cleared("Zwischenablage geleert", "Zwischenablage geleert")
                        };
                        div()
                            .w(u(width - 2. * shape.margin()))
                            .child(line)
                            .into_any_element()
                    });
                    let at = format!("{width}, running {running}");
                    let line = cx.debug_bounds("fp-field-line").expect("the line");
                    let words = cx
                        .debug_bounds("fp-wording-0")
                        .or(cx.debug_bounds("fp-wording-last"))
                        .expect("the words");
                    let mut row = vec![("words", words)];
                    for part in ["fp-field-ring", "fp-quiet-verb", "fp-tool"] {
                        row.extend(cx.debug_bounds(part).map(|place| (part, place)));
                    }
                    for pair in row.windows(2) {
                        let [(one, left), (other, right)] = pair else {
                            unreachable!()
                        };
                        assert!(left.right() <= right.left(), "{at}: {one} on {other}");
                    }
                    let (_, last) = row[row.len() - 1];
                    assert!(last.right() <= line.right() + px(0.5), "{at}: {last:?}");
                    // All of the words, and not their beginning. That it was
                    // cleared has no shorter words, so in the narrowest entry
                    // a tooltip may have to say it.
                    let whole = if running { short } else { cleared };
                    if words.size.width < whole - px(0.5) {
                        assert!(!running && width <= 350., "{at}: {words:?}");
                        assert!(heard::tooltip_at(cx, words.center()).is_some());
                    }
                    // The verb is only cut when there is no room left.
                    if let Some(verb) = cx.debug_bounds("fp-quiet-verb")
                        && verb.size.width < clear - px(0.5)
                    {
                        let empty = verb.left() - words.right();
                        assert!(empty < px(16.), "{at}: {empty:?} beside {verb:?}");
                        assert!(width <= 600., "{at}: dots beside a cut verb");
                    }
                    if let Some(dots) = cx.debug_bounds("fp-field-dots") {
                        assert!(dots.right() <= words.left(), "{at}: {dots:?}");
                    }
                }
            }
        }
    }

    /// The id for tests stands on the line also when nothing copies it.
    #[gpui::test]
    fn a_line_without_a_copy_keeps_its_id(cx: &mut TestAppContext) {
        for copies in [true, false] {
            let said = says(cx, move || {
                let line = FieldLine::text("user", EntryShape::default(), "User", "N.WEISS")
                    .accessibility_id(AccessibilityId::new("main", "user", 0));
                if copies {
                    line.on_copy("Copy user", |_, _, _| {})
                } else {
                    line
                }
            });
            assert_eq!(said[0].id, "fp.main.user.0", "copies {copies}");
        }
    }

    /// A user or an address that is cut has a tooltip with all of it. A
    /// secret and a code have none, shown or hidden and however long, and
    /// neither has a value that fits. A click copies in every case.
    #[gpui::test]
    fn only_a_value_everybody_may_see_has_a_tooltip(cx: &mut TestAppContext) {
        const LONG: &str = "nathalie.weissenberger-extern@service.nordhafen.example";
        let shape = EntryShape::default();
        type Look = fn(EntryShape) -> FieldLine;
        let looks: [(&str, bool, Look); 6] = [
            ("a long user", true, |shape| {
                FieldLine::text("line", shape, "User", LONG)
            }),
            ("a long host", true, |shape| {
                FieldLine::identifier("line", shape, "Host", LONG)
            }),
            ("a short user", false, |shape| {
                FieldLine::text("line", shape, "User", "N.WEISS")
            }),
            ("a shown secret", false, |shape| {
                let secret = Zeroizing::new(LONG.to_string());
                FieldLine::secret("line", shape, "Password").revealed(secret)
            }),
            ("a hidden secret", false, |shape| {
                FieldLine::secret("line", shape, "Password")
            }),
            ("a code", false, |shape| {
                let half = Duration::from_secs(15);
                FieldLine::code("line", shape, "Code", half, half * 2)
            }),
        ];
        for (name, tips, look) in looks {
            let copies = Rc::new(Cell::new(0));
            let count = copies.clone();
            let cx = probe::window(cx, move |_, _| {
                let count = count.clone();
                let line = look(shape).on_copy("Copy", move |_, _, _| count.set(count.get() + 1));
                div().w(px(360.)).child(line).into_any_element()
            });
            let area = cx.debug_bounds("fp-field-area").expect("the value");
            // On the value itself, which starts at the left.
            let at = gpui::point(area.left() + px(12.), area.center().y);
            cx.simulate_mouse_move(at, None, Modifiers::default());
            cx.executor().advance_clock(Duration::from_secs(2));
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
            let tip = cx.debug_bounds("fp-whole-text");
            assert_eq!(tip.is_some(), tips, "{name}");
            cx.simulate_click(at, Modifiers::default());
            assert_eq!(copies.get(), 1, "{name}");
        }
    }

    /// The part has no way to print a secret: no `Debug`, and no tooltip of
    /// its own. What a value may have goes through `cut`, once for a text and
    /// once for an identifier.
    #[test]
    fn a_line_cannot_be_printed() {
        let code = probe::code_only(include_str!("field_line.rs"));
        let line = code.split("pub struct FieldLine").next().expect("the part");
        let derived = line.rsplit("#[derive(").next().expect("its derives");
        assert!(derived.starts_with("IntoElement)"), "{derived}");
        assert!(!code.contains("fmt::Debug") && !code.contains(".tooltip("));
        let cuts = probe::calls_in("main_window/field_line.rs", "cut(");
        let of_a_value = |line: &&String| {
            line.contains("Shown::Text(value) =>") || line.contains("Shown::Identifier(value) =>")
        };
        // The third is `fn cut` itself.
        assert_eq!(cuts.len(), 3, "{cuts:#?}");
        assert_eq!(cuts.iter().filter(of_a_value).count(), 2, "{cuts:#?}");
        let values = probe::calls_in("main_window/field_line.rs", "CutValue::new(");
        assert_eq!(values.len(), 1, "{values:#?}");
    }

    /// A line in one of its forms, with a shown or a hidden secret.
    fn formed(form: Form, shape: EntryShape, secret: Option<&'static str>) -> FieldLine {
        let line = FieldLine::secret("side", shape, "This Mac")
            .on_copy("Copy the password from this Mac", |_, _, _| {})
            .on_reveal("Show the password from this Mac", |_, _, _| {});
        let line = match form {
            Form::Field => line,
            Form::Side => line.side(),
            Form::Close => line.close(),
        };
        match secret {
            Some(secret) => line.revealed(Zeroizing::new(secret.to_string())),
            None => line,
        }
    }

    /// A line somebody decides about is higher than a field, one of several
    /// is lower, and showing a short secret moves nothing. The side stands
    /// level with its value and with the tools.
    #[gpui::test]
    fn a_side_has_its_height(cx: &mut TestAppContext) {
        let wide = EntryShape::for_width(px(628.), px(13.));
        let low = wide.in_height(px(600.), px(13.));
        let narrow = EntryShape::for_width(px(360.), px(13.));
        for (form, shape, high) in [
            (Form::Side, wide, 56.),
            (Form::Side, low, 44.),
            (Form::Side, narrow, 44.),
            (Form::Close, wide, 34.),
            (Form::Close, narrow, 34.),
            (Form::Field, wide, 48.),
        ] {
            for secret in [None, Some("Rabe-7!Teich")] {
                let cx = probe::window(cx, move |window, _| {
                    window.set_rem_size(px(13.));
                    div()
                        .debug_selector(|| "around".into())
                        .w(px(560.))
                        .child(formed(form, shape, secret))
                        .into_any_element()
                });
                let mut at = |name| cx.debug_bounds(name).expect("it is drawn");
                let case = format!("{form:?} {}, shown {}", shape.brief(), secret.is_some());
                assert_eq!(at("around").size.height, px(high), "{case}");
                let label = at("fp-label-line-0").center().y;
                let value = if secret.is_some() {
                    "fp-field-secret"
                } else {
                    "fp-field-dots"
                };
                assert!((at(value).center().y - label).abs() <= px(1.), "{case}");
                assert!((at("fp-tool").center().y - label).abs() <= px(1.), "{case}");
            }
        }
    }

    /// The time a code has left stands level with its dots and its button,
    /// also in a line that is compared with another one.
    #[gpui::test]
    fn the_time_of_a_code_stands_at_its_line(cx: &mut TestAppContext) {
        let wide = EntryShape::for_width(px(628.), px(13.));
        let narrow = EntryShape::for_width(px(360.), px(13.));
        for (form, shape) in [
            (Form::Field, wide),
            (Form::Side, wide),
            (Form::Side, narrow),
            (Form::Close, wide),
            (Form::Close, narrow),
        ] {
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(13.));
                let (left, period) = (Duration::from_secs(21), Duration::from_secs(30));
                let line = FieldLine::code("code", shape, "This Mac", left, period)
                    .on_copy("Copy the code from this Mac", |_, _, _| {});
                let line = match form {
                    Form::Field => line,
                    Form::Side => line.side(),
                    Form::Close => line.close(),
                };
                div().w(px(560.)).child(line).into_any_element()
            });
            let mut at = |name| cx.debug_bounds(name).expect("it is drawn").center().y;
            let ring = at("fp-field-ring");
            for beside in ["fp-field-dots", "fp-tool"] {
                let case = format!("{form:?} {}, {beside}", shape.brief());
                assert!((at(beside) - ring).abs() <= px(1.), "{case}");
            }
        }
    }

    /// Two long names can differ in their middle. A side shows all of it, and
    /// its label stays at the first line; the field of an entry cuts it.
    #[gpui::test]
    fn a_side_shows_all_of_its_text(cx: &mut TestAppContext) {
        let shape = EntryShape::for_width(px(628.), px(13.));
        for (form, whole) in [
            (Form::Side, true),
            (Form::Close, true),
            (Form::Field, false),
        ] {
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(13.));
                let name = format!("{} here {}", "Haus ".repeat(20), "Garten ".repeat(20));
                let mut line = FieldLine::text("side", shape, "This Mac", name);
                line.form = form;
                div()
                    .debug_selector(|| "around".into())
                    .w(px(560.))
                    .child(line)
                    .into_any_element()
            });
            let mut at = |name| cx.debug_bounds(name);
            let around = at("around").expect("the line");
            assert_eq!(at("fp-field-value").is_none(), whole, "{form:?}");
            let Some(text) = at("fp-field-whole") else {
                assert!(around.size.height <= px(48.), "{form:?}");
                continue;
            };
            assert!(text.size.height > px(30.), "{form:?}: several lines");
            assert!(around.contains(&text.origin) && text.right() <= around.right());
            assert!(text.bottom() <= around.bottom(), "{form:?}");
            let label = at("fp-label-line-0").expect("the label").center().y;
            let first = text.top() + px(form.text(shape).0.line_height() / 2.);
            assert!((first - label).abs() <= px(2.), "{form:?}");
        }
    }

    /// The place is the start of a character as somebody sees it, in both,
    /// and the number is the one they would count to.
    #[test]
    fn two_secrets_part_at_a_whole_character() {
        for (number, here, there, at) in [
            (1, "Rabe-7", "Rabe-7", None),
            (2, "Rabe-7", "Rabe-8", Some((5, 6))),
            (3, "Rabe", "Rabe-8", Some((4, 5))),
            (4, "", "Rabe", Some((0, 1))),
            (5, "xRabe", "yRabe", Some((0, 1))),
            (6, "Gr\u{fc}n", "Gr\u{fc}ner", Some((5, 5))),
            // An accent of its own, and a tone of skin.
            (7, "Cafe\u{301}", "Cafe\u{300}", Some((3, 4))),
            (8, "Cafe\u{301}", "Cafe", Some((3, 4))),
            (
                9,
                "a\u{1F44D}\u{1F3FB}",
                "a\u{1F44D}\u{1F3FF}",
                Some((1, 2)),
            ),
        ] {
            assert_eq!(differ_at(here, there), at, "case {number}");
            assert_eq!(differ_at(there, here), at, "case {number}, turned");
        }
    }

    /// Two sides are compared one above the other: both start at one place,
    /// and a line runs under each from the first character that differs.
    #[gpui::test]
    fn a_line_runs_under_what_differs(cx: &mut TestAppContext) {
        for (from, lines) in [(None, 0), (Some(5), 2), (Some(0), 2), (Some(99), 0)] {
            let cx = probe::window(cx, move |_, _| {
                let shape = EntryShape::for_width(px(628.), px(13.));
                let side = |id: &'static str, secret| {
                    FieldLine::secret(id, shape, id)
                        .side()
                        .on_copy("Copy", |_, _, _| {})
                        .revealed(Zeroizing::new(String::from(secret)))
                        .differs_from(from)
                };
                div()
                    .w(px(560.))
                    .child(side("one", "Rabe-7!Teich"))
                    .child(side("two", "Rabe-Moor-91"))
                    .into_any_element()
            });
            // Digits, symbols and letters are painted by themselves. Those of
            // one line of text have one height.
            let underlines = cx.update(|window, _| window.painted_underlines());
            let mut tops: Vec<_> = underlines
                .iter()
                .map(|line| line.bounds.origin.y.0.round() as i32)
                .collect();
            tops.dedup();
            assert_eq!(tops.len(), lines, "from {from:?}");
            let start = |top: i32| {
                let here = underlines
                    .iter()
                    .filter(|line| line.bounds.origin.y.0.round() as i32 == top);
                here.map(|line| line.bounds.origin.x.0)
                    .fold(f32::MAX, f32::min)
            };
            if let [one, two] = tops[..] {
                assert_eq!(start(one), start(two), "from {from:?}");
            }
        }
    }

    /// In the number of a card the line starts at the same digit, wherever
    /// that stands once the digits are in groups.
    #[test]
    fn the_line_starts_at_its_digit() {
        for typed in [
            "0000111122223333",
            "0000-1111-2222-3333",
            "0000 111122 22333",
            "4711",
            "B-4471 7209",
        ] {
            let shown = card_number(typed);
            for (at, digit) in typed.char_indices() {
                if card_digits(typed).is_some() && !digit.is_ascii_digit() {
                    continue;
                }
                let to = in_card_number(typed, at);
                assert_eq!(shown[to..].chars().next(), Some(digit), "{typed} at {at}");
            }
        }
    }

    /// A long password takes more lines in every form. The side and the tools
    /// stay at the first one.
    #[gpui::test]
    fn the_tools_of_a_side_stay_at_the_first_line(cx: &mut TestAppContext) {
        const LONG: &str = "Rabe-Moor-91-Teich-Nebel-44-Fuchs-Wolke-17-Rabe-Moor-91-\
                            Teich-Nebel-44-Fuchs-Wolke-17-Rabe-Moor-91-Teich-Nebel";
        for (form, shape) in [
            (Form::Side, EntryShape::for_width(px(628.), px(13.))),
            (Form::Close, EntryShape::for_width(px(628.), px(13.))),
            (Form::Side, EntryShape::for_width(px(360.), px(13.))),
        ] {
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(13.));
                let line = div().w(px(320.)).child(formed(form, shape, Some(LONG)));
                line.into_any_element()
            });
            let mut at = |name| cx.debug_bounds(name).expect("it is drawn");
            let (label, tool) = (at("fp-label-line-0"), at("fp-tool"));
            let secret = at("fp-field-secret");
            assert!(secret.size.height > px(60.), "{form:?}: several lines");
            assert!((tool.center().y - label.center().y).abs() <= px(1.));
            let first = secret.top() + px(form.secret(shape).line_height() / 2.);
            assert!((first - label.center().y).abs() <= px(2.), "{form:?}");
        }
    }

    /// Where the two sides begin to differ is read after the name, also of a
    /// line that nobody can press.
    #[gpui::test]
    fn a_side_says_where_it_differs(cx: &mut TestAppContext) {
        for copies in [true, false] {
            let said = says(cx, move || {
                let line = FieldLine::secret("side", EntryShape::default(), "This Mac")
                    .side()
                    .description(Some("differs from character 8"));
                if copies {
                    line.on_copy("Copy", |_, _, _| {})
                } else {
                    line
                }
            });
            assert_eq!(said[0].name, "This Mac, hidden");
            assert_eq!(said[0].description, "differs from character 8");
        }
    }
}
