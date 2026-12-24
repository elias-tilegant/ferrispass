//! The action bar: the foot of the quick panel, one line of 44 points.
//!
//! At the left it says what Return does, one action with its key. While the
//! panel asks before a production system, or a decision is open, or the last
//! action failed, that sentence stands there instead. A question stays whole,
//! and what it is about, the system and the user, gives way next to it. Next
//! to the sentence is room for one short status.
//! When the line gets tight, the action gives what it can do without, such as
//! the end of a long title or of the name before an `@`, but neither the
//! client nor the user ([`Shortcut::gives_way`]). Only then does a status that
//! adds something, such as "2 identical matches", go, and it goes as a whole.
//! One that says what just happened, such as "Password copied · cleared in
//! 10 s" or "Nothing copied", stays, and the action gives way
//! ([`ActionBar::news`]). At the right are at most two buttons: "Clear now",
//! only while a copy of ours is on the clipboard, and "Actions" with the key
//! that opens the action list. While the panel is locked there is one, "Open
//! FerrisPass".
//!
//! Only the sentence at the left is semibold: it is what the eye should land
//! on. The status and the buttons are in the regular weight.
//!
//! Everything stays on one line. What does not fit is cut off with an
//! ellipsis, but the seconds go as a whole: half of them says nothing, and
//! the thread shows the time as well. All of it is in
//! [`ActionBar::description_text`], which the panel puts into the
//! description of the element that has focus, since the texts in the bar are
//! no nodes. What comes up by itself is an exception, since VoiceOver does not
//! read a description again when it changes: a question, what failed and what
//! just happened are live texts ([`Announced`]), which it reads out as they
//! appear, a question and what failed at once. The same words again are read
//! again when they are about something new ([`ActionBar::said`]).
//!
//! The keys of both ends are the caller's to say. The bar binds none.

use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, SharedString, Stateful, Styled as _, Window, accesskit::Live,
    div, prelude::FluentBuilder as _, px,
};
use gpui_component::Icon;

use super::announced::{Announced, announced};
use super::button::ClickHandler;
use super::fitted_text::{FittedText, GivesWay};
use super::{Button, Shortcut};
use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::FpIcon;
use crate::ui::ds::tokens::{ColorSet, dimension};
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// The size of the glyphs before a sentence, in points.
const GLYPH: f32 = 14.0;

/// The height of the status, one line of `Callout`, in points. What wraps
/// under it is not drawn.
const STATUS_LINE: f32 = 16.0;

/// How much sooner than the status the action gives way. So large that the
/// share of the status is lost in the rounding while the action has something
/// to give: a thousandth of a point less, and a note that has to show whole
/// wraps out of the line.
const GIVES_WAY: f32 = 1e12;

/// Between what was copied and when it is cleared. Punctuation, the same in
/// both languages, as on a row's second line.
const DOT: &str = "\u{b7} ";

/// Between the sentences of the description, unless one ends in a stop of
/// its own.
const SENTENCE_SEPARATOR: &str = ". ";

/// What stands at the left in place of the action.
#[derive(Clone, PartialEq, Eq)]
pub enum BarNotice {
    /// The panel asks before it acts on a production system: ochre, and read
    /// out at once.
    Asks {
        /// What to press again, and what that does.
        question: SharedString,
        /// The system and the user, or the entry's title.
        about: SharedString,
        /// What of it gives way where the line gets tight.
        gives: Vec<GivesWay>,
    },
    /// Something to mind before going on: ochre.
    Waits(SharedString),
    /// A decision is open: blue, and ochre once it is a day old. The text
    /// has to say how long it waits, since the glyph is the same.
    Decision { text: SharedString, stale: bool },
    /// The last action failed: carmine, and read out at once.
    Failed(SharedString),
}

/// What a question is about is an entry's, so it is left out.
impl std::fmt::Debug for BarNotice {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Asks { question, .. } => formatter
                .debug_struct("Asks")
                .field("question", question)
                .finish_non_exhaustive(),
            Self::Waits(text) => formatter.debug_tuple("Waits").field(text).finish(),
            Self::Decision { text, stale } => formatter
                .debug_struct("Decision")
                .field("text", text)
                .field("stale", stale)
                .finish(),
            Self::Failed(text) => formatter.debug_tuple("Failed").field(text).finish(),
        }
    }
}

impl BarNotice {
    /// The whole notice in words: a question with what it is about.
    fn text(&self) -> SharedString {
        match self {
            Self::Asks {
                question, about, ..
            } => format!("{question}{SENTENCE_SEPARATOR}{about}").into(),
            Self::Waits(text) | Self::Decision { text, .. } | Self::Failed(text) => text.clone(),
        }
    }

    fn color(&self, colors: &ColorSet) -> Hsla {
        match self {
            Self::Asks { .. } | Self::Waits(_) | Self::Decision { stale: true, .. } => {
                colors.status_attention_text.hsla
            }
            Self::Decision { stale: false, .. } => colors.status_decision_text.hsla,
            Self::Failed(_) => colors.status_danger_text.hsla,
        }
    }

    /// Each has a shape of its own, so the color never carries it alone.
    fn glyph(&self) -> FpIcon {
        match self {
            Self::Asks { .. } | Self::Waits(_) => FpIcon::StatusAttention,
            Self::Decision { .. } => FpIcon::StatusDecision,
            Self::Failed(_) => FpIcon::StatusDanger,
        }
    }
}

/// The short text next to the action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BarStatus {
    /// Something worked, with a tick.
    Done(SharedString),
    /// A copy that will be cleared, with a tick: what was copied, and when
    /// it is cleared. [`BarStatus::copied`] makes it.
    Copied {
        copied: SharedString,
        clears: SharedString,
    },
    /// Something to know, such as "2 identical matches".
    Note(SharedString),
    /// Something to mind, such as how old the data is while offline: ochre.
    Mind(SharedString),
}

impl BarStatus {
    /// A copy that is on the clipboard: `copied`, such as "Password copied",
    /// and the seconds until it is cleared, if it will be.
    pub fn copied(copied: SharedString, seconds: Option<u64>) -> Self {
        match seconds {
            Some(seconds) => Self::Copied {
                copied,
                clears: tr!("quick.footer.clears_in", seconds = seconds),
            },
            None => Self::Done(copied),
        }
    }

    /// The copy was just cleared.
    pub fn cleared() -> Self {
        Self::Done(tr!("quick.footer.cleared"))
    }

    /// The status with the part that goes when there is no room for it.
    fn texts(&self) -> (&SharedString, Option<SharedString>) {
        match self {
            Self::Done(text) | Self::Note(text) | Self::Mind(text) => (text, None),
            Self::Copied { copied, clears } => (copied, Some(format!("{DOT}{clears}").into())),
        }
    }

    fn color(&self, colors: &ColorSet) -> Hsla {
        match self {
            Self::Done(_) | Self::Copied { .. } => colors.status_ok_text.hsla,
            Self::Note(_) => colors.text_secondary.hsla,
            Self::Mind(_) => colors.status_attention_text.hsla,
        }
    }

    fn glyph(&self) -> Option<FpIcon> {
        match self {
            Self::Done(_) | Self::Copied { .. } => Some(FpIcon::Check),
            Self::Note(_) => None,
            Self::Mind(_) => Some(FpIcon::StatusAttention),
        }
    }
}

/// The foot of the quick panel.
#[derive(IntoElement)]
pub struct ActionBar {
    id: ElementId,
    primary: Option<Shortcut>,
    notice: Option<BarNotice>,
    status: Option<BarStatus>,
    news: bool,
    said: usize,
    on_clear: Option<ClickHandler>,
    actions: Option<(SharedString, ClickHandler)>,
    open_app: Option<(SharedString, ClickHandler)>,
    open: bool,
}

impl ActionBar {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            primary: None,
            notice: None,
            status: None,
            news: false,
            said: 0,
            on_clear: None,
            actions: None,
            open_app: None,
            open: false,
        }
    }

    /// What Return does: its key and the whole sentence, with the target and
    /// the user, such as "Sign in to NHP, client 100 as N.WEISS".
    pub fn primary(mut self, action: Shortcut) -> Self {
        self.primary = Some(action);
        self
    }

    /// A sentence in place of the action.
    pub fn notice(mut self, notice: BarNotice) -> Self {
        self.notice = Some(notice);
        self
    }

    pub fn status(mut self, status: BarStatus) -> Self {
        self.status = Some(status);
        self
    }

    /// Whether the status says what just happened. Then it is the action
    /// that gives way where the line gets tight.
    pub fn news(mut self, news: bool) -> Self {
        self.news = news;
        self
    }

    /// Another number for each thing the bar has to say. VoiceOver reads the
    /// same words again when the number is another one: the second of two
    /// copies is news too.
    pub fn said(mut self, said: usize) -> Self {
        self.said = said;
        self
    }

    /// The button "Clear now". Set it only while a copy of ours is on the
    /// clipboard.
    pub fn on_clear(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_clear = Some(Rc::new(handler));
        self
    }

    /// The button "Actions" with `keys`, a GPUI key string, and what a click
    /// does, which is what the keys do.
    pub fn actions(
        mut self,
        keys: impl Into<SharedString>,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.actions = Some((keys.into(), Rc::new(handler)));
        self
    }

    /// The button "Open FerrisPass" with `keys`, for a panel that has no
    /// actions to list, since it is locked.
    pub fn open_app(
        mut self,
        keys: impl Into<SharedString>,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.open_app = Some((keys.into(), Rc::new(handler)));
        self
    }

    /// Whether the action list is open.
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    /// What the bar says, for the description of the element with focus: the
    /// notice, or else the action with its key, and the status.
    pub fn description_text(&self) -> SharedString {
        let lead = match (&self.notice, &self.primary) {
            (Some(notice), _) => notice.text().to_string(),
            (None, Some(action)) if action.keys_text().is_empty() => action.label().to_string(),
            (None, Some(action)) => format!("{} {}", action.keys_text(), action.label()),
            (None, None) => String::new(),
        };
        let mut text = lead;
        if let Some(status) = &self.status {
            if !text.is_empty() {
                let stopped = text.ends_with(['.', '!', '?']);
                text.push_str(if stopped { " " } else { SENTENCE_SEPARATOR });
            }
            let (first, rest) = status.texts();
            text.push_str(first);
            if let Some(rest) = rest {
                text.push(' ');
                text.push_str(&rest);
            }
        }
        text.into()
    }

    /// Whether the button "Actions" says that its list is open.
    #[cfg(test)]
    pub(crate) fn is_open(&self) -> bool {
        self.open
    }

    /// The buttons at the right, "Clear now" first.
    fn buttons(&self) -> Vec<Button> {
        let clear = self.on_clear.clone().map(|handler| {
            Button::quiet((self.id.clone(), "clear"), tr!("quick.footer.clear_now"))
                .regular()
                .on_click(move |event, window, cx| handler(event, window, cx))
        });
        let actions = self.actions.clone().map(|(keys, handler)| {
            Button::quiet((self.id.clone(), "actions"), tr!("quick.footer.actions"))
                .regular()
                .shortcut(&keys)
                .expanded(self.open)
                .on_click(move |event, window, cx| handler(event, window, cx))
        });
        let open_app = self.open_app.clone().map(|(keys, handler)| {
            Button::quiet((self.id.clone(), "open-app"), tr!("quick.locked.open_app"))
                .regular()
                .shortcut(&keys)
                .on_click(move |event, window, cx| handler(event, window, cx))
        });
        clear.into_iter().chain(actions).chain(open_app).collect()
    }
}

/// `text` on one line after its glyph, cut off where the room ends.
fn sentence(glyph: Option<FpIcon>, text: SharedString, color: Hsla) -> Div {
    div()
        .flex()
        .items_center()
        .gap(u(dimension::SPACE_6))
        .min_w(px(0.))
        .text_color(color)
        .children(glyph.map(|glyph| {
            Icon::new(glyph)
                .flex_none()
                .size(u(GLYPH))
                .text_color(color)
        }))
        .child(
            div()
                .debug_selector(|| "fp-action-bar-sentence".into())
                .min_w(px(0.))
                .truncate()
                .child(text),
        )
}

/// What a question is about, quieter than the question. It gets shorter
/// before the question loses a letter.
fn about(text: SharedString, gives: Vec<GivesWay>, colors: &ColorSet) -> Div {
    let mut about = div()
        .debug_selector(|| "fp-action-bar-about".into())
        .min_w(px(0.))
        .pl(u(dimension::SPACE_4))
        .text_style(TextStyle::Callout)
        .text_color(colors.text_primary.hsla)
        .child(FittedText::new(text, gives));
    about.style().flex_shrink = Some(GIVES_WAY);
    about
}

/// The notice at the left. A question and what failed are nodes, which
/// VoiceOver reads out at once. `said` counts them ([`ActionBar::said`]).
fn notice_line(id: &ElementId, said: usize, notice: &BarNotice, colors: &ColorSet) -> AnyElement {
    let color = notice.color(colors);
    let line = match notice {
        BarNotice::Asks {
            question,
            about: of,
            gives,
        } => sentence(Some(notice.glyph()), question.clone(), color).child(about(
            of.clone(),
            gives.clone(),
            colors,
        )),
        _ => sentence(Some(notice.glyph()), notice.text(), color),
    }
    .text_style(TextStyle::Headline)
    .id((id.clone(), SharedString::from(format!("notice-{said}"))));
    match notice {
        BarNotice::Asks { .. } | BarNotice::Failed(_) => {
            at_once(line, notice.text()).into_any_element()
        }
        BarNotice::Waits(_) | BarNotice::Decision { .. } => line.into_any_element(),
    }
}

/// `line` with a question or with what failed: VoiceOver reads `text` out at
/// once.
fn at_once(line: Stateful<Div>, text: SharedString) -> Announced {
    announced(line, text, Live::Assertive)
}

/// `line` with what just happened: VoiceOver reads `text` out when it is done
/// with what it says. The seconds until a copy is cleared count down and are
/// not in it.
fn happened(line: Stateful<Div>, text: SharedString) -> Announced {
    announced(line, text, Live::Polite)
}

/// A notice on a page of the panel, with the glyph and the color it has in
/// the bar. It comes up by itself, so VoiceOver reads it out, what failed at
/// once. It wraps, and it is no bolder than the sentence whose place it takes.
pub fn page_notice(id: impl Into<ElementId>, notice: &BarNotice, colors: &ColorSet) -> Announced {
    let color = notice.color(colors);
    let line = div()
        .id(id)
        .flex()
        .justify_center()
        .gap(u(dimension::SPACE_6))
        .text_color(color)
        .child(
            // In the middle of the first line.
            div()
                .flex()
                .flex_none()
                .items_center()
                .h(u(TextStyle::Body.line_height()))
                .child(Icon::new(notice.glyph()).size(u(GLYPH)).text_color(color)),
        )
        // Lines of a page are centered. Two of a notice begin next to the
        // glyph.
        .child(div().min_w(px(0.)).text_left().child(notice.text()));
    match notice {
        BarNotice::Asks { .. } | BarNotice::Failed(_) => at_once(line, notice.text()),
        BarNotice::Waits(_) | BarNotice::Decision { .. } => happened(line, notice.text()),
    }
}

impl RenderOnce for ActionBar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let buttons = self.buttons();
        let news = self.news && self.status.is_some();
        let lead: Option<AnyElement> = match (self.notice, self.primary) {
            (Some(notice), _) => Some(notice_line(&self.id, self.said, &notice, colors)),
            (None, Some(action)) => Some(
                if news {
                    action.cut_off()
                } else {
                    action.fitted()
                }
                .gap(u(dimension::SPACE_8))
                .text_style(TextStyle::Headline)
                .text_color(colors.text_primary.hsla)
                .into_any_element(),
            ),
            (None, None) => None,
        };
        // A note shows whole or not at all: next to an item that is as high
        // as the line and takes no width, it wraps out of the line when it
        // does not fit. One that is news has to show, and is cut off.
        let whole = matches!(self.status, Some(BarStatus::Note(_))) && !news;
        let status = self.status.map(|status| {
            let color = status.color(colors);
            let (first, rest) = status.texts();
            let said = sentence(status.glyph(), first.clone(), color)
                .debug_selector(|| "fp-action-bar-said".into())
                .when(whole, |said| said.flex_none().whitespace_nowrap());
            [
                Some(if news {
                    let id = SharedString::from(format!("said-{}", self.said));
                    happened(said.id((self.id.clone(), id)), first.clone()).into_any_element()
                } else {
                    said.into_any_element()
                }),
                rest.map(|rest| {
                    div()
                        .debug_selector(|| "fp-action-bar-clears".into())
                        .flex_none()
                        .whitespace_nowrap()
                        .pl(u(dimension::SPACE_4))
                        .text_color(color)
                        .child(rest)
                        .into_any_element()
                }),
            ]
        });
        div()
            .debug_selector(|| "fp-action-bar".into())
            .flex()
            .flex_none()
            .items_center()
            .gap(u(dimension::SPACE_12))
            .w_full()
            .h(u(dimension::HEIGHT_PANEL_FOOTER))
            // The text starts where the magnifier and the tiles do, and the
            // last key ends where the field cards do: a quiet button has 12
            // points of its own around what it shows.
            .pl(u(dimension::SPACE_16))
            .pr(u(dimension::SPACE_4))
            .bg(colors.panel_footer_bg.hsla)
            .border_t_1()
            .border_color(colors.border_separator.hsla)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(dimension::SPACE_12))
                    .flex_1()
                    .min_w(px(0.))
                    // The action gives way first: down to what it cannot do
                    // without, the least its content takes, and never more
                    // than there is. Next to news it goes altogether.
                    .child(
                        div()
                            .debug_selector(|| "fp-action-bar-lead".into())
                            .flex()
                            .max_w_full()
                            .when(news, |this| this.min_w(px(0.)).overflow_hidden())
                            .map(|mut this| {
                                this.style().flex_shrink = Some(GIVES_WAY);
                                this
                            })
                            .children(lead),
                    )
                    // The second part of the status wraps when it has no
                    // room, out of the one line that shows.
                    .child(
                        div()
                            .debug_selector(|| "fp-action-bar-status".into())
                            .flex()
                            .flex_wrap()
                            .content_start()
                            .justify_end()
                            .flex_1()
                            .min_w(px(0.))
                            .map(|mut this| {
                                this.style().flex_basis = Some(gpui::Length::Auto);
                                this
                            })
                            .h(u(STATUS_LINE))
                            .overflow_hidden()
                            .text_style(TextStyle::Callout)
                            .when(whole, |this| {
                                this.child(div().flex_none().h(u(STATUS_LINE)))
                            })
                            .children(status.into_iter().flatten().flatten()),
                    ),
            )
            .child(
                div()
                    .debug_selector(|| "fp-action-bar-buttons".into())
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(u(dimension::SPACE_4))
                    .children(buttons),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use gpui::{Modifiers, Role, TestAppContext};

    use super::super::{GivesWay, announced, probe};
    use super::*;
    use crate::i18n::{Language, shown_in};

    fn text(value: &'static str) -> SharedString {
        SharedString::new_static(value)
    }

    fn sign_in() -> Shortcut {
        Shortcut::from_keystroke("enter", text("Sign in to NHP, client 100 as N.WEISS"))
    }

    fn question() -> BarNotice {
        BarNotice::Asks {
            question: text("Production: press \u{23ce} again to sign in"),
            about: text("NHP 100 as N.WEISS"),
            gives: Vec::new(),
        }
    }

    fn full() -> ActionBar {
        ActionBar::new("bar")
            .primary(sign_in())
            .status(BarStatus::copied(text("Password copied"), Some(10)))
            .on_clear(|_, _, _| {})
            .actions("cmd-k", |_, _, _| {})
    }

    /// The bar has the button "Actions" with the keys it was given, which
    /// says whether the list is open, and "Clear now" before it only while
    /// there is something to clear.
    #[gpui::test]
    fn the_buttons_are_clear_now_and_actions(cx: &mut TestAppContext) {
        let read = |cx: &mut TestAppContext, build: fn() -> ActionBar| {
            probe::in_frame(cx, move |window, cx| {
                build()
                    .buttons()
                    .into_iter()
                    .map(|button| {
                        let base = button.into_base(window, cx);
                        probe::node(RenderOnce::render(base, window, cx))
                    })
                    .collect::<Vec<_>>()
            })
        };
        let both = read(cx, full);
        let names: Vec<_> = both.iter().map(|(_, node)| node.label()).collect();
        assert_eq!(names, [Some("Clear now"), Some("Actions")]);
        assert!(both.iter().all(|(role, _)| *role == Some(Role::Button)));
        assert_eq!(both[1].1.keyboard_shortcut(), Some("\u{2318}K"));
        assert_eq!(both[1].1.is_expanded(), Some(false));

        let open = read(cx, || {
            ActionBar::new("bar")
                .actions("cmd-j", |_, _, _| {})
                .open(true)
        });
        assert_eq!(open.len(), 1, "nothing to clear");
        assert_eq!(open[0].1.keyboard_shortcut(), Some("\u{2318}J"));
        assert_eq!(open[0].1.is_expanded(), Some(true));
        assert!(read(cx, || ActionBar::new("bar")).is_empty());
    }

    /// The description has the notice, or else the action with its key, then
    /// the status, all of it whole.
    #[test]
    fn the_description_says_what_the_bar_shows() {
        assert_eq!(
            full().description_text(),
            "\u{23ce} Sign in to NHP, client 100 as N.WEISS. \
             Password copied · cleared in 10 s"
        );
        assert_eq!(
            full()
                .notice(question())
                .status(BarStatus::Note(text("2 identical matches")))
                .description_text(),
            "Production: press \u{23ce} again to sign in. NHP 100 as N.WEISS. \
             2 identical matches"
        );
        assert_eq!(ActionBar::new("bar").description_text(), "");
        assert_eq!(
            BarStatus::copied(text("Password copied"), None),
            BarStatus::Done(text("Password copied"))
        );
    }

    /// Next to the sentence for Return, which is semibold, the buttons are
    /// in the regular weight.
    #[gpui::test]
    fn the_buttons_do_not_compete_with_the_main_action(cx: &mut TestAppContext) {
        let weights = probe::in_frame(cx, |window, cx| {
            full()
                .buttons()
                .into_iter()
                .map(|button| button.into_base(window, cx).style().text.font_weight)
                .collect::<Vec<_>>()
        });
        assert_eq!(weights, [Some(TextStyle::Body.weight()); 2]);
        assert!(TextStyle::Body.weight() < TextStyle::Headline.weight());
    }

    /// What VoiceOver gets of a line it reads out by itself: a text whose
    /// words are the value of a live node. AccessKit's Mac side reads out
    /// nothing else, neither a name nor a role such as alert.
    fn read_out(line: Announced) -> (String, Live) {
        let (role, node) = probe::node(line);
        assert_eq!(role, Some(Role::Label));
        assert_eq!(node.label(), None, "the words are the value");
        let words = node.value().expect("words");
        (words.to_string(), node.live().expect("a live node"))
    }

    /// What a question is about is an entry's, and the log gets none of it.
    #[test]
    fn the_log_does_not_say_what_a_question_is_about() {
        let shown = format!("{:?}", question());
        assert!(shown.contains("Production"), "{shown}");
        for secret in ["NHP", "100", "N.WEISS"] {
            assert!(!shown.contains(secret), "{shown}");
        }
    }

    /// A question and what failed are read out at once, and what just happened
    /// when VoiceOver is done with what it says. Nothing else in the bar is a
    /// node, so of the seconds, which count down, it hears nothing.
    #[gpui::test]
    fn what_failed_and_what_just_happened_are_read_out(cx: &mut TestAppContext) {
        let line = || div().id("line");
        let failed = read_out(at_once(line(), text("SAP GUI didn't start.")));
        assert_eq!(failed, ("SAP GUI didn't start.".into(), Live::Assertive));
        let copied = read_out(happened(line(), text("Password copied")));
        assert_eq!(copied, ("Password copied".into(), Live::Polite));

        let nodes = |cx: &mut TestAppContext, bar: fn() -> ActionBar| {
            announced::heard_in_a_frame(cx, move |_, _| bar().into_any_element())
        };
        let news = nodes(cx, || full().news(true));
        assert_eq!(news, [("Password copied".into(), Live::Polite)]);
        assert_eq!(nodes(cx, full), [], "it is not news");
        let failed = nodes(cx, || {
            full().notice(BarNotice::Failed(text("SAP GUI didn't start.")))
        });
        assert_eq!(failed, [("SAP GUI didn't start.".into(), Live::Assertive)]);
        let asked = nodes(cx, || full().notice(question()));
        let words = "Production: press \u{23ce} again to sign in. NHP 100 as N.WEISS";
        assert_eq!(asked, [(words.into(), Live::Assertive)]);
    }

    /// VoiceOver reads a live text when it comes up and when its words change.
    /// So the same words about something new come up as another node, and stay
    /// one node for as long as it is the same thing.
    #[gpui::test]
    fn the_same_words_are_read_out_again(cx: &mut TestAppContext) {
        let ids = |cx: &mut TestAppContext, said: usize, notice: Option<BarNotice>| {
            probe::in_frame(cx, move |_, cx| {
                let colors = cx.ds().colors;
                let id = ElementId::from("bar");
                let notice = notice.clone().unwrap_or_else(question);
                let mut line = notice_line(&id, said, &notice, colors);
                line.downcast_mut::<Announced>()
                    .and_then(|line| gpui::Element::id(line))
                    .expect("an id")
            })
        };
        let failed = || Some(BarNotice::Failed(text("SAP GUI didn't start.")));
        assert_eq!(ids(cx, 1, failed()), ids(cx, 1, failed()));
        assert_ne!(ids(cx, 1, failed()), ids(cx, 2, failed()));
        assert_ne!(ids(cx, 1, None), ids(cx, 2, None));
    }

    /// The question stays whole for as long as there is room for it, and what
    /// it is about gives way next to it, before the buttons lose anything.
    #[gpui::test]
    fn a_question_stays_whole_and_what_it_is_about_gives_way(cx: &mut TestAppContext) {
        let mut questions = Vec::new();
        let mut abouts = Vec::new();
        for width in [900., 640., 560., 300.] {
            let cx = probe::window(cx, move |_, _| {
                let bar = ActionBar::new("bar")
                    .notice(question())
                    .on_clear(|_, _, _| {})
                    .actions("cmd-k", |_, _, _| {});
                div().w(u(width)).child(bar).into_any_element()
            });
            let mut part = |name| cx.debug_bounds(name).expect(name);
            let (asked, of) = (part("fp-action-bar-sentence"), part("fp-action-bar-about"));
            let end = part("fp-action-bar-buttons");
            assert!(asked.right() <= of.left(), "{width}");
            assert!(of.right() <= end.left(), "{width}: over the buttons");
            questions.push(asked.size.width);
            abouts.push(of.size.width);
        }
        assert_eq!(questions[..3], [questions[0]; 3], "{abouts:?}");
        assert!(
            abouts[1] <= abouts[0] && abouts[2] < abouts[1],
            "{abouts:?}"
        );
        assert!(questions[3] < questions[0], "then the question");
    }

    /// Every question the panel asks is there as a whole beside both buttons,
    /// with some of what it is about. The panel grows with its text, so this
    /// holds for large text as well.
    #[gpui::test]
    fn the_questions_of_the_panel_have_their_room(cx: &mut TestAppContext) {
        for language in [Language::German, Language::English] {
            for ask in [
                || tr!("quick.question.sign_in", keys = "\u{23ce}"),
                || tr!("quick.question.copy", keys = "\u{21e7}\u{2318}C"),
                || tr!("quick.question.open", keys = "\u{23ce}"),
                || tr!("quick.question.click"),
            ] {
                let mut width_in = |width: f32| {
                    let cx = probe::window(cx, move |_, _| {
                        shown_in::with(language, || {
                            let bar = ActionBar::new("bar")
                                .notice(BarNotice::Asks {
                                    question: ask(),
                                    about: text("NHP 100 as N.WEISS"),
                                    gives: Vec::new(),
                                })
                                .on_clear(|_, _, _| {})
                                .actions("cmd-k", |_, _, _| {});
                            div().w(u(width)).child(bar).into_any_element()
                        })
                    });
                    let mut part = |name| cx.debug_bounds(name).expect(name).size.width;
                    (part("fp-action-bar-sentence"), part("fp-action-bar-about"))
                };
                let (whole, _) = width_in(2000.);
                let (asked, about) = width_in(dimension::WIDTH_PANEL);
                assert_eq!(asked, whole, "{language:?}, {}", ask());
                assert!(about > px(20.), "{language:?}, {}: {about:?}", ask());
            }
        }
    }

    /// On a page a notice has the glyph and the color it has in the bar, and
    /// is read out, what failed at once.
    #[gpui::test]
    fn a_notice_on_a_page_is_the_one_of_the_bar(cx: &mut TestAppContext) {
        let failed = || BarNotice::Failed(text("The vault wasn't unlocked."));
        let waits = || BarNotice::Waits(text("The typed text is gone."));
        let nodes = probe::in_frame(cx, move |_, cx| {
            let colors = cx.ds().colors;
            [failed(), waits()].map(|notice| {
                let mut line = page_notice("notice", &notice, colors);
                let color = line.line().style().text.color;
                assert_eq!(color, Some(notice.color(colors)));
                assert_ne!(color, Some(colors.text_secondary.hsla));
                read_out(line)
            })
        });
        let expected = [
            ("The vault wasn't unlocked.".to_string(), Live::Assertive),
            ("The typed text is gone.".to_string(), Live::Polite),
        ];
        assert_eq!(nodes, expected);
    }

    /// What just happened stays whole and it is the action that gives way,
    /// down to a bar that has room for the status alone.
    #[gpui::test]
    fn news_stays_whole_and_the_action_gives_way(cx: &mut TestAppContext) {
        let mut widths = Vec::new();
        let mut leads = Vec::new();
        for width in [1200., 720., 640., 520.] {
            let cx = probe::window(cx, move |_, _| {
                div()
                    .w(u(width))
                    .child(full().news(true))
                    .into_any_element()
            });
            let mut part = |name| cx.debug_bounds(name).expect(name);
            let (lead, status, clears, end) = (
                part("fp-action-bar-lead"),
                part("fp-action-bar-status"),
                part("fp-action-bar-clears"),
                part("fp-action-bar-buttons"),
            );
            assert!(lead.right() <= status.left(), "{width}");
            assert!(status.right() <= end.left(), "{width}");
            assert_eq!(clears.top(), status.top(), "{width}: on the one line");
            assert!(clears.right() <= status.right(), "{width}: cut");
            widths.push(clears.right() - status.left());
            leads.push(lead.size.width);
        }
        assert!(widths.iter().all(|w| *w > px(100.)), "{widths:?}");
        assert!(leads[3] < leads[0], "{leads:?}");
    }

    /// Where there is no room for the news either, the seconds go, then the
    /// end of the sentence. It never lies over the buttons.
    #[gpui::test]
    fn news_never_lies_over_the_buttons(cx: &mut TestAppContext) {
        let statuses: [fn() -> BarStatus; 3] = [
            || BarStatus::copied(text("Selected text copied"), Some(10)),
            || BarStatus::Mind(text("Nothing copied. Press again.")),
            || BarStatus::Note(text("The new code will be copied. Esc cancels.")),
        ];
        for status in statuses {
            for width in [400., 340., 280.] {
                let cx = probe::window(cx, move |_, _| {
                    let bar = full().status(status()).news(true);
                    div().w(u(width)).child(bar).into_any_element()
                });
                let mut part = |name| cx.debug_bounds(name).expect(name);
                let (said, line) = (part("fp-action-bar-said"), part("fp-action-bar-status"));
                let end = part("fp-action-bar-buttons");
                assert!(line.right() <= end.left(), "{width}");
                assert!(said.right() <= end.left(), "{width}: over the buttons");
                assert_eq!(said.top(), line.top(), "{width}: gone");
                assert!(said.size.width > px(0.), "{width}: nothing left of it");
            }
        }
    }

    /// An action with nothing that gives way, such as a long user name that is
    /// no address, is cut where the buttons begin.
    #[gpui::test]
    fn an_action_never_lies_over_the_buttons(cx: &mut TestAppContext) {
        const USER: &str = "NORA_WEISS_ADMINISTRATION_NORDHAFEN_LOGISTIK_EUROPA";
        for width in [900., 480., 320.] {
            let cx = probe::window(cx, move |_, _| {
                let words = format!("Sign in to NHP, client 100 as {USER}");
                let bar = ActionBar::new("bar")
                    .primary(Shortcut::from_keystroke("enter", words))
                    .on_clear(|_, _, _| {})
                    .actions("cmd-k", |_, _, _| {});
                div().w(u(width)).child(bar).into_any_element()
            });
            let word = cx.debug_bounds("fp-shortcut-label").expect("the words");
            let end = cx
                .debug_bounds("fp-action-bar-buttons")
                .expect("the buttons");
            assert!(word.right() <= end.left(), "{width}: over the buttons");
            assert!(word.size.width > px(0.), "{width}");
        }
    }

    /// The bar is 44 points high in every state and stays on one line in a
    /// narrow box: the status gives way first, then the sentence at the
    /// left, and the buttons keep their size.
    #[gpui::test]
    fn the_bar_stays_one_line_and_the_status_gives_way_first(cx: &mut TestAppContext) {
        let mut buttons = Vec::new();
        let mut leads = Vec::new();
        for width in [720., 640., 320.] {
            let cx = probe::window(cx, move |_, _| {
                div().w(u(width)).child(full()).into_any_element()
            });
            let bar = cx.debug_bounds("fp-action-bar").expect("the bar");
            let height = cx.update(|window, _| u(44.).to_pixels(window.rem_size()));
            assert!((bar.size.height - height).abs() <= px(1.), "{width}");
            let mut part = |name| cx.debug_bounds(name).expect(name);
            let (lead, status, end) = (
                part("fp-action-bar-lead"),
                part("fp-action-bar-status"),
                part("fp-action-bar-buttons"),
            );
            assert!(lead.right() <= status.left(), "{width}");
            assert!(status.right() <= end.left(), "{width}");
            assert!(end.right() <= bar.right(), "{width}");
            buttons.push(end.size.width);
            leads.push(lead.size.width);
        }
        assert_eq!(buttons, [buttons[0]; 3], "the buttons keep their size");
        assert_eq!(leads[0], leads[1], "the status gives way first");
        assert!(leads[2] < leads[0], "then the sentence");
    }

    /// A long title in the action gives way before what can be read later,
    /// which stays whole for as long as the title has something to give, and
    /// then goes as a whole. The buttons are never pushed out.
    #[gpui::test]
    fn a_long_title_gives_way_before_a_note(cx: &mut TestAppContext) {
        const TITLE: &str = "Nordhafen Logistik Gruppe Europa Lagerverwaltung";
        let bar = || {
            let words = format!("Sign in to NHP 100 {TITLE} as N.WEISS");
            let start = words.find(TITLE).expect("the title");
            let gives = GivesWay::name(start..start + TITLE.len());
            ActionBar::new("bar")
                .primary(Shortcut::from_keystroke("enter", words).gives_way(vec![gives]))
                .status(BarStatus::Note(text("2 identical matches")))
                .actions("cmd-k", |_, _, _| {})
        };
        let mut seen = Vec::new();
        for width in (400..=1400).step_by(40) {
            let cx = probe::window(cx, move |_, _| {
                div().w(u(width as f32)).child(bar()).into_any_element()
            });
            let mut part = |name| cx.debug_bounds(name).expect(name);
            let (lead, status) = (part("fp-action-bar-lead"), part("fp-action-bar-status"));
            let (note, end) = (part("fp-action-bar-said"), part("fp-action-bar-buttons"));
            let whole = note.top() == status.top()
                && note.left() >= status.left()
                && note.right() <= status.right();
            let gone = note.top() >= status.bottom() || status.size.width == px(0.);
            assert!(whole || gone, "{width}: half a note");
            assert!(lead.right() <= status.left(), "{width}");
            assert!(status.right() <= end.left(), "{width}");
            assert!(end.right() <= part("fp-action-bar").right(), "{width}");
            seen.push((whole, lead.size.width));
        }
        // From the widest bar down: the title gets shorter and shorter next
        // to a whole note, and only then the note goes.
        seen.reverse();
        let whole = seen.iter().take_while(|(whole, _)| *whole).count();
        assert!(seen[whole..].iter().all(|(whole, _)| !whole), "{seen:?}");
        let title = seen[0].1 - seen[whole - 1].1;
        assert!(title > px(200.), "the title gave only {title:?}: {seen:?}");
        assert!(whole < seen.len(), "the note stays in any bar: {seen:?}");
    }

    /// When the bar gets tight the seconds go as a whole, before a letter of
    /// what was copied does.
    #[gpui::test]
    fn the_seconds_go_as_a_whole(cx: &mut TestAppContext) {
        for (width, shown) in [(900., true), (640., false)] {
            let cx = probe::window(cx, move |_, _| {
                div().w(u(width)).child(full()).into_any_element()
            });
            let status = cx.debug_bounds("fp-action-bar-status").expect("a status");
            let clears = cx.debug_bounds("fp-action-bar-clears").expect("the time");
            if shown {
                assert_eq!(clears.top(), status.top(), "{width}");
                assert!(clears.right() <= status.right(), "{width}");
            } else {
                assert!(clears.top() >= status.bottom(), "{width}: half a time");
            }
        }
    }

    /// Each button runs its own handler.
    #[gpui::test]
    fn the_buttons_run_their_handlers(cx: &mut TestAppContext) {
        let runs = Rc::new(RefCell::new(Vec::new()));
        let seen = runs.clone();
        let cx = probe::window(cx, move |_, _| {
            let (clear, actions) = (seen.clone(), seen.clone());
            div()
                .w(px(720.))
                .child(
                    ActionBar::new("bar")
                        .on_clear(move |_, _, _| clear.borrow_mut().push("clear"))
                        .actions("cmd-k", move |_, _, _| actions.borrow_mut().push("actions")),
                )
                .into_any_element()
        });
        let buttons = cx
            .debug_bounds("fp-action-bar-buttons")
            .expect("the buttons");
        let middle = buttons.center().y;
        cx.simulate_click(
            gpui::point(buttons.left() + px(8.), middle),
            Modifiers::none(),
        );
        cx.simulate_click(
            gpui::point(buttons.right() - px(8.), middle),
            Modifiers::none(),
        );
        assert_eq!(*runs.borrow(), ["clear", "actions"]);
    }
}
