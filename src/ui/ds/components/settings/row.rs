//! One option: what it is, what operates it, and what follows from it.
//!
//! The control stands level with the first line of the name, whatever its
//! height, and the sentence is a part of the option: VoiceOver reads it as
//! the description of the control. In a row without a control, or with verbs
//! that have names of their own, the words are a text. Where they have words
//! to choose in them, they are the name of the group of these.

use gpui::{
    AnyElement, App, Bounds, ElementId, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, RenderOnce, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, WeakFocusHandle, Window, canvas, div, point,
    prelude::FluentBuilder as _, px,
};

use super::super::main_window::{FOLD, QuietVerb, VaultMark, VerbTone, prose, spoken, wrapped};
use super::PickSentence;
use super::page::FADE;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{MEDIUM, TextStyle, TextStyled as _, u};

/// Between two rows half of it each, and to the hairlines, in points.
const APART: f32 = 9.;

/// Between the words and what operates them, in points.
const GAP: f32 = 20.;

/// Something that operates an option.
pub trait OptionControl: IntoElement {
    /// The height of the line it stands in, in points. The first line of the
    /// words is centered on it. A control that is no higher than that line
    /// may stand higher than this.
    const LINE: f32 = 18.;

    /// The row tells it what the option is and what follows from it, for
    /// VoiceOver.
    fn called(self, name: &SharedString, about: Option<&SharedString>) -> Self;
}

/// What stands before the name of a row that tells a state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RowSign {
    /// All is well.
    Good,
    /// Something waits for an answer.
    Decision,
    /// Something does not work until somebody does something.
    Attention,
    Vault(VaultMark),
}

/// What stands at the end of a row.
enum End {
    Nothing,
    Control(AnyElement),
    Verbs(Vec<QuietVerb>),
    Words(SharedString),
}

/// An option on the axis.
#[derive(IntoElement)]
pub struct OptionRow {
    id: ElementId,
    name: SharedString,
    sign: Option<RowSign>,
    /// Behind the name in mono: the name of a file.
    file: Option<SharedString>,
    sentence: Option<PickSentence>,
    about: Option<SharedString>,
    end: End,
    line: f32,
    /// The sentence has the whole width, and not only that of the name.
    wide: bool,
    close: bool,
    under: Vec<AnyElement>,
    /// The page it is on.
    page: Option<ScrollHandle>,
    grows_in_view: bool,
}

impl OptionRow {
    /// Panics without a name, in every build.
    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>) -> Self {
        let name = name.into();
        assert!(!name.is_empty(), "an option needs a name");
        Self {
            id: id.into(),
            name,
            sign: None,
            file: None,
            sentence: None,
            about: None,
            end: End::Nothing,
            line: 18.,
            wide: true,
            close: false,
            under: Vec::new(),
            page: None,
            grows_in_view: false,
        }
    }

    /// A row whose name is a sentence with words to choose in it. `name` is
    /// what VoiceOver calls it.
    pub fn sentence(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        sentence: PickSentence,
    ) -> Self {
        let mut row = Self::new(id, name);
        row.sentence = Some(sentence);
        row.line = dimension::HEIGHT_CONTROL;
        row
    }

    pub fn sign(mut self, sign: RowSign) -> Self {
        self.sign = Some(sign);
        self
    }

    /// The name of a file behind the name of the row.
    pub fn file(mut self, name: impl Into<SharedString>) -> Self {
        self.file = Some(name.into());
        self
    }

    /// What follows from the option, or how things stand. Set it before the
    /// control, which reads it out.
    pub fn about(mut self, words: impl Into<SharedString>) -> Self {
        self.about = Some(words.into()).filter(|words: &SharedString| !words.is_empty());
        self
    }

    /// What operates the option.
    pub fn control<C: OptionControl>(mut self, control: C) -> Self {
        self.line = C::LINE;
        // Beside something small the sentence stays under its name, so that
        // the control has the end of the row to itself.
        self.wide = C::LINE > 18.;
        let control = control.called(&self.name, self.about.as_ref());
        self.end = End::Control(control.into_any_element());
        self
    }

    /// Something to do, in the color of text. The last one ends on the edge
    /// of the column.
    pub fn verb(self, verb: QuietVerb) -> Self {
        self.with(verb.tone(VerbTone::Primary))
    }

    /// Something to do that is second to the rest, such as "Disconnect …".
    pub fn quieter(self, verb: QuietVerb) -> Self {
        self.with(verb.tone(VerbTone::Secondary))
    }

    fn with(mut self, verb: QuietVerb) -> Self {
        match &mut self.end {
            End::Verbs(verbs) => verbs.push(verb),
            _ => self.end = End::Verbs(vec![verb]),
        }
        self
    }

    /// Words at the end in place of a verb: "42 %".
    pub fn doing(mut self, words: impl Into<SharedString>) -> Self {
        self.end = End::Words(words.into());
        self
    }

    /// Closer to the row over it, which it belongs to.
    pub fn close(mut self) -> Self {
        self.close = true;
        self
    }

    /// Something under the words, over the whole width: a note, a question, a
    /// field.
    pub fn under(mut self, part: impl IntoElement) -> Self {
        self.under.push(part.into_any_element());
        self
    }

    /// Whenever the row gets another height, the page scrolls so far that all
    /// of it shows, or its first line and as much as there is room for. For a
    /// row that has something unfolded; after that anybody can scroll away.
    pub fn stays_in_view(mut self, scroll: &ScrollHandle) -> Self {
        self.page = Some(scroll.clone());
        self.grows_in_view = true;
        self
    }

    /// The page scrolls to the row when Tab goes there.
    pub(super) fn on_page(mut self, scroll: &ScrollHandle) -> Self {
        self.page.get_or_insert_with(|| scroll.clone());
        self
    }

    /// The height of its first line, in points. The word of the group stands
    /// level with it.
    pub(super) fn line(&self) -> f32 {
        self.line
    }

    /// The words as a text of their own: "Up to date, 10:42. With iCloud
    /// Drive."
    fn says(&self) -> SharedString {
        let mut says = self.name.to_string();
        if let Some(file) = &self.file {
            says = format!("{says} {file}");
        }
        if let End::Words(words) = &self.end {
            says = format!("{says}, {words}");
        }
        match &self.about {
            Some(about) => format!("{says}. {about}").into(),
            None => says.into(),
        }
    }
}

impl RowSign {
    fn draw(self, cx: &App) -> AnyElement {
        let colors = cx.ds().colors;
        let (icon, ink) = match self {
            Self::Good => (FpIcon::Check, colors.status_ok_text),
            Self::Decision => (FpIcon::StatusDecision, colors.status_attention_text),
            Self::Attention => (FpIcon::StatusAttention, colors.status_attention_text),
            Self::Vault(mark) => return mark.into_any_element(),
        };
        glyph(icon, IconSize::Standard16)
            .flex_none()
            .text_color(ink.hsla)
            .into_any_element()
    }
}

impl RenderOnce for OptionRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let row = self.id.clone();
        let says = self.says();
        let controlled = matches!(self.end, End::Control(_));
        let has_words_to_choose = self.sentence.is_some();
        let line = self.line;
        let name = div()
            .debug_selector(|| "fp-option-name".into())
            .flex()
            .min_w(px(0.))
            .min_h(u(line))
            .items_center()
            .gap(u(dimension::SPACE_8))
            .text_style(TextStyle::Body)
            .font_weight(MEDIUM)
            .children(self.sign.map(|sign| sign.draw(cx)))
            .map(|this| match self.sentence {
                Some(sentence) => this.child(sentence),
                None => this.child(wrapped(self.name).min_w(px(0.))),
            })
            .children(self.file.map(|file| {
                div()
                    .min_w(px(0.))
                    .text_style(TextStyle::Identifier)
                    .child(wrapped(file))
            }));
        let about = self.about.map(|words| {
            div()
                .debug_selector(|| "fp-option-about".into())
                .pt(u(3.))
                .text_style(TextStyle::Callout)
                .text_color(colors.text_secondary.hsla)
                .child(prose(words))
        });
        let (beside, below) = if self.wide {
            (None, about)
        } else {
            (about, None)
        };
        let words = div().flex_1().min_w(px(0.)).child(name).children(beside);
        // The text says the sentence as well, wherever that stands. The verbs
        // are beside it: VoiceOver finds no button inside of a text, and
        // finds the picks of a sentence in its group.
        let words = if has_words_to_choose {
            let group = words.id(self.id).role(Role::Group).aria_label(says);
            spoken(group).into_any_element()
        } else if controlled {
            // A control reads them out.
            words.into_any_element()
        } else {
            let text = words.id(self.id).role(Role::Label).aria_value(says);
            spoken(text).into_any_element()
        };
        let end = div()
            .debug_selector(|| "fp-option-end".into())
            .flex()
            .flex_none()
            .h(u(line))
            .items_center()
            .gap(u(dimension::SPACE_4));
        let end = match self.end {
            End::Nothing => None,
            End::Control(control) => Some(end.child(control)),
            // A verb has a surface under the pointer, and its word ends on
            // the edge. That of the next one covers a little of it, and the
            // words stay together.
            End::Verbs(verbs) => {
                let last = verbs.len().saturating_sub(1);
                let verbs = verbs.into_iter().enumerate().map(|(at, verb)| {
                    let over = (last - at) as f32 * dimension::SPACE_8;
                    div().relative().left(u(over)).child(verb)
                });
                Some(end.mr(u(-dimension::SPACE_8)).children(verbs))
            }
            End::Words(words) => Some(
                end.text_style(TextStyle::Body)
                    .text_color(colors.text_secondary.hsla)
                    .child(words),
            ),
        };
        let also = if self.grows_in_view {
            Also::Height
        } else {
            Also::Nothing
        };
        let follows = self.page.map(|page| follow(row, page, also, window, cx));
        div()
            .debug_selector(|| "fp-option".into())
            .relative()
            .flex()
            .flex_col()
            .w_full()
            .pt(u(if self.close { 1. } else { APART }))
            .pb(u(APART))
            .text_color(colors.text_primary.hsla)
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(u(GAP))
                    .child(words)
                    .children(end),
            )
            .children(below)
            .children(self.under)
            .when_some(follows, |this, (inside, follows)| {
                this.track_focus(&inside).child(follows)
            })
    }
}

/// What a page knows about one of its parts from the frame before.
struct Seen {
    /// Around everything in it, and no stop for Tab.
    inside: FocusHandle,
    focused: Option<WeakFocusHandle>,
    height: Pixels,
    error: Option<usize>,
}

/// What else than Tab brings a part of a page into view.
enum Also {
    Nothing,
    /// Another height: a row in which something unfolds.
    Height,
    /// An error, by its number.
    Error(Option<usize>),
}

/// A part of a page that Tab goes to, in a row that can be higher than there is
/// room for: a field of a form, the buttons under it. The page comes along.
#[derive(IntoElement)]
pub struct InView {
    id: ElementId,
    page: ScrollHandle,
    part: AnyElement,
    also: Also,
}

impl InView {
    pub fn new(id: impl Into<ElementId>, page: &ScrollHandle, part: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            page: page.clone(),
            part: part.into_any_element(),
            also: Also::Error(None),
        }
    }

    /// Something has unfolded in the part. The page comes along for its new
    /// height as well, as it does for a row. Not to be said of a part that is
    /// folded: the page would go to it when it opens.
    pub fn grows(mut self) -> Self {
        self.also = Also::Height;
        self
    }

    /// The number of the error it shows, if it shows one. The page comes along
    /// for another number as well, wherever the focus is. The same words the
    /// next time are another error: somebody has tried again.
    pub fn error(mut self, number: Option<usize>) -> Self {
        self.also = Also::Error(number);
        self
    }
}

impl RenderOnce for InView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (inside, follows) = follow(self.id, self.page, self.also, window, cx);
        div()
            .relative()
            .track_focus(&inside)
            .child(self.part)
            .child(follows)
    }
}

/// Makes `page` scroll to a part of it when the keyboard takes the focus into
/// it or on in it, and for what `also` says. The part tracks the focus handle
/// and holds the element. It does both in one place, since the two may happen
/// in one frame.
///
/// The parts of a row come before the row. A row there is room for shows whole,
/// and its parts with it. A higher one leaves it to them: it does nothing in a
/// frame in which one of them has made the page scroll. What has just unfolded
/// is no way to the focus yet, so a row that unfolds shows from its top.
fn follow(
    id: ElementId,
    page: ScrollHandle,
    also: Also,
    window: &mut Window,
    cx: &mut App,
) -> (FocusHandle, AnyElement) {
    let seen = window.use_keyed_state((id, "seen"), cx, |_, cx| Seen {
        inside: cx.focus_handle(),
        focused: None,
        height: px(0.),
        error: None,
    });
    let inside = seen.read(cx).inside.clone();
    let part = inside.clone();
    let follows = canvas(
        move |bounds, window, cx| {
            let has_focus = part.contains_focused(window, cx);
            let focused = window.focused(cx).filter(|_| has_focus);
            let before = seen.read(cx);
            let comes = window.last_input_was_keyboard()
                && focused.as_ref().is_some_and(|focused| {
                    let before = &before.focused;
                    before.as_ref().is_none_or(|before| before != focused)
                });
            let is_row = !matches!(also, Also::Error(_));
            let calls = match &also {
                Also::Nothing => comes,
                Also::Height => comes || before.height != bounds.size.height,
                Also::Error(error) => comes || (error.is_some() && *error != before.error),
            };
            seen.update(cx, |seen, _| {
                seen.focused = focused.map(|focused| focused.downgrade());
                seen.height = bounds.size.height;
                if let Also::Error(error) = also {
                    seen.error = error;
                }
            });
            if !calls {
                return;
            }
            let points = |points| u(points).to_pixels(window.rem_size());
            let (view, top, bottom) = (page.bounds(), points(FADE), points(FOLD));
            // Where this frame has it. A part of this one may have scrolled
            // already.
            let at = window.element_offset();
            if is_row && is_higher(bounds, view, bottom) && page.offset() != at {
                return;
            }
            let by = to_show(bounds, view, top, bottom);
            if by != px(0.) {
                page.set_offset(point(at.x, (at.y - by).min(px(0.))));
                window.request_animation_frame();
            }
        },
        |_, _, _, _| {},
    );
    (inside, follows.absolute().inset_0().into_any_element())
}

/// Whether there is no room for all of `row`.
fn is_higher(row: Bounds<Pixels>, view: Bounds<Pixels>, bottom: Pixels) -> bool {
    row.size.height > view.size.height - bottom
}

/// How far the page has to go down for `row` to show in `view`, where what is
/// scrolled fades out at the top and at the bottom. A row that is higher than
/// the view shows from its top, and once somebody has scrolled on in it, it
/// stays where it is for as long as they have something of it before them.
fn to_show(row: Bounds<Pixels>, view: Bounds<Pixels>, top: Pixels, bottom: Pixels) -> Pixels {
    let above = row.top() - view.top();
    let below = row.bottom() - (view.bottom() - bottom);
    if above >= px(0.) {
        below.min(above).max(px(0.))
    } else if is_higher(row, view, bottom) && row.bottom() > view.center().y {
        px(0.)
    } else {
        above.max(below) - top
    }
}
