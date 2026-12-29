//! The head of an entry: its large tile, its title with two lines under it,
//! one notice at most, and the first step before the main action.
//!
//! The title is the heading of the region. Up to 24 characters it is set in
//! the largest style; a longer one takes a smaller style and at most two
//! lines. Below it stand what the entry is with where it belongs, and who can
//! see it; each is a text of its own for VoiceOver, without the dot between
//! the two and without the mark of the vault. The color of the word for a
//! production system never stands alone: the word says it. A title that takes
//! a third line has a tooltip with all of it, and one without any letters
//! leaves its place to the lines below.
//!
//! A notice is one sentence on the axis with its glyph where labels stand and
//! one verb. What it says is about this entry; what is about the list stands
//! in the head of the list.

use std::rc::Rc;

use gpui::{
    App, ClickEvent, ElementId, FontFeatures, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, RenderOnce, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, accesskit::Live, div, prelude::FluentBuilder as _, px, relative,
};

use super::EntryShape;
use super::asked::WhyAsked;
use super::axis::{Hairline, label, line, thirds};
use super::control::{Press, QuietVerb, Tool, VerbTone, outside_ring};
use super::main_action::MainAction;
use super::mark::VaultMark;
use super::measure::width_in;
use super::name::{CutValue, FadingName, seen, wrapped};
use super::nodes::{announced, spoken};
use super::prose::prose;
use super::tile::EntryTile;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, tabular_figures, u};

/// A space between two words of the line under the title, in points.
const SPACE: f32 = 3.5;

/// A title longer than this many characters is set smaller.
const LONG_TITLE: usize = 24;

/// How many lines a title takes at most.
const TITLE_LINES: usize = 2;

/// The most a narrow first step gives to what is done about it, so that the
/// name of the other entry keeps the rest.
const STEP_SHARE: f32 = 0.6;

/// The same while the button that copies stands behind it.
const STEP_SHARE_BESIDE_A_TOOL: f32 = 0.45;

/// Between what an entry is and where it belongs.
const DOT: &str = "·";

/// The large tile, the title and the two lines under it.
#[derive(IntoElement)]
pub struct EntryTitle {
    id: ElementId,
    shape: EntryShape,
    tile: EntryTile,
    title: SharedString,
    /// What the entry is, and whether that is a production system.
    what: Option<(SharedString, bool)>,
    place: Option<SharedString>,
    who: Option<(VaultMark, SharedString)>,
    small: bool,
}

impl EntryTitle {
    pub fn new(
        id: impl Into<ElementId>,
        shape: EntryShape,
        tile: EntryTile,
        title: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            shape,
            tile,
            title: title.into(),
            what: None,
            place: None,
            who: None,
            small: false,
        }
    }

    /// With the tile of a row, a smaller title and nothing about who can see
    /// the entry, for a page whose answers have to show with what they are
    /// about.
    pub fn small(mut self, small: bool) -> Self {
        self.small = small;
        self
    }

    /// What the entry is: "Login". Without it where the kind is not
    /// certain.
    pub fn what(mut self, words: impl Into<SharedString>) -> Self {
        self.what = some(words).map(|words| (words, false));
        self
    }

    /// The word for a production system, which says what the entry is and
    /// stands in ochre.
    pub fn production(mut self, word: impl Into<SharedString>) -> Self {
        self.what = some(word).map(|word| (word, true));
        self
    }

    /// Where the entry belongs, the name of its folder. It stands behind what
    /// the entry is with a dot between them, and moves to the next line as a
    /// whole when there is no room.
    pub fn place(mut self, name: impl Into<SharedString>) -> Self {
        self.place = some(name);
        self
    }

    /// The vault, with who can see the entry where that is known.
    pub fn who(mut self, mark: VaultMark, words: impl Into<SharedString>) -> Self {
        self.who = some(words).map(|words| (mark, words));
        self
    }
}

/// `words`, if they say anything.
fn some(words: impl Into<SharedString>) -> Option<SharedString> {
    Some(words.into()).filter(|words| !words.trim().is_empty())
}

/// Whether `title` is set smaller and on up to two lines.
fn is_long(title: &str) -> bool {
    seen(title) > LONG_TITLE
}

impl RenderOnce for EntryTitle {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let shape = self.shape;
        let small = self.small;
        let long = is_long(&self.title) || small;
        let title = some(self.title).map(|title| {
            let (style, top) = if long {
                // The first line stands level with the top of the tile.
                (TextStyle::Title2, -4.)
            } else {
                (shape.title(), if shape.narrow() { -6. } else { -7. })
            };
            spoken(
                div()
                    .id(self.id.clone())
                    .debug_selector(|| "fp-entry-title".into())
                    .role(Role::Heading)
                    .aria_label(title.clone())
                    .aria_level(1),
            )
            .flex()
            .mt(u(top))
            .text_style(style)
            .child(CutValue::in_lines(
                title,
                TITLE_LINES,
                u(style.line_height()),
            ))
        });
        let says: Vec<SharedString> = self
            .what
            .iter()
            .map(|(what, _)| what.clone())
            .chain(self.place.clone())
            .collect();
        let parts = [
            self.what.map(|(word, production)| {
                wrapped(word).when(production, |this| {
                    this.font_weight(TextStyle::Headline.weight())
                        .text_color(colors.status_attention_text.hsla)
                })
            }),
            self.place
                .map(|place| wrapped(place).debug_selector(|| "fp-entry-place".into())),
        ];
        let style = if small {
            TextStyle::Callout
        } else {
            TextStyle::Body
        };
        let sign = width_in(&DOT.into(), style, FontFeatures::default(), window);
        let gap = 2. * u(SPACE).to_pixels(window.rem_size()) + sign;
        let what = (!says.is_empty()).then(|| {
            spoken(
                div()
                    .id((self.id.clone(), "what"))
                    .debug_selector(|| "fp-entry-what".into())
                    .role(Role::Label)
                    .aria_value(says.join(", ")),
            )
            .when(long && !small, |this| this.pt(u(dimension::SPACE_4)))
            .text_style(style)
            .text_color(colors.text_secondary.hsla)
            // Each part has the room for the dot before it, which is beside the
            // line for the first one of a line. So the dot is only between two.
            .overflow_x_hidden()
            .child(div().flex().flex_wrap().ml(-gap).children(
                parts.into_iter().flatten().enumerate().map(|(n, part)| {
                    div()
                        .relative()
                        .min_w(px(0.))
                        .pl(gap)
                        .when(n > 0, |this| this.child(dot(gap)))
                        .child(part.min_w(px(0.)))
                }),
            ))
        });
        let who = self.who.filter(|_| !small).map(|(mark, words)| {
            spoken(
                div()
                    .id((self.id, "who"))
                    .debug_selector(|| "fp-entry-who".into())
                    .role(Role::Label)
                    .aria_value(words.clone())
                    .flex(),
            )
            .pt(u(5.))
            .gap(u(7.))
            .text_style(TextStyle::Callout)
            .text_color(colors.text_secondary.hsla)
            .child(div().flex_none().pt(u(dimension::SPACE_4)).child(mark))
            .child(wrapped(words).min_w(px(0.)))
        });
        let texts = div()
            .flex_1()
            .min_w(px(0.))
            .children(title)
            .children(what)
            .children(who);
        let tile = if small {
            self.tile
        } else {
            self.tile.large(shape)
        };
        if shape.stacked() {
            return div().flex().w_full().gap(u(14.)).child(tile).child(texts);
        }
        line(
            shape,
            Some(div().child(tile)),
            0.,
            texts,
            Hairline::None,
            cx,
        )
    }
}

/// The dot in the middle of the `gap` before a part of the line.
fn dot(gap: Pixels) -> impl IntoElement {
    div()
        .debug_selector(|| "fp-entry-dot".into())
        .absolute()
        .top_0()
        .left_0()
        .w(gap)
        .flex()
        .justify_center()
        .child(DOT)
}

/// How serious a notice is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NoticeTone {
    /// Something happened: a new password came in.
    #[default]
    News,
    /// Something needs somebody soon: a password expires.
    Attention,
    /// Something failed: the entry is not saved. VoiceOver reads it out at
    /// once.
    Danger,
}

impl NoticeTone {
    pub const ALL: [NoticeTone; 3] = [Self::News, Self::Attention, Self::Danger];
}

/// One sentence about the entry, with one verb.
#[derive(IntoElement)]
pub struct Notice {
    id: ElementId,
    shape: EntryShape,
    tone: NoticeTone,
    icon: FpIcon,
    sentence: SharedString,
    is_an_answer: bool,
    verbs: Vec<QuietVerb>,
}

impl Notice {
    pub fn new(
        id: impl Into<ElementId>,
        shape: EntryShape,
        tone: NoticeTone,
        icon: FpIcon,
        sentence: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            shape,
            tone,
            icon,
            sentence: sentence.into(),
            is_an_answer: false,
            verbs: Vec::new(),
        }
    }

    /// Somebody has pressed something and this is what became of it, so
    /// VoiceOver reads it out.
    pub fn answers(mut self) -> Self {
        self.is_an_answer = true;
        self
    }

    /// What to do about it, at the end of the line. Two of them stand below
    /// the sentence: a password was rolled, and the website has the old one.
    pub fn verb(mut self, verb: QuietVerb) -> Self {
        self.verbs.push(verb.tone(VerbTone::Primary));
        self
    }
}

impl RenderOnce for Notice {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let narrow = self.shape.narrow();
        let several = self.verbs.len() > 1;
        let ink = match self.tone {
            NoticeTone::News => colors.text_secondary.hsla,
            NoticeTone::Attention => colors.status_attention_text.hsla,
            NoticeTone::Danger => colors.status_danger_text.hsla,
        };
        let mark = || {
            let sign = glyph(self.icon, IconSize::Standard16)
                .debug_selector(|| "fp-notice-sign".into())
                .text_color(ink);
            div().flex_none().child(sign)
        };
        let sentence = div()
            .id(self.id)
            .py(u(5.))
            .map(|this| {
                if several {
                    this.pb_0()
                } else if narrow {
                    this.min_w(px(0.)).max_w_full()
                } else {
                    // A long verb gets no more than the other half.
                    this.flex_1().min_w(relative(0.5))
                }
            })
            .child(prose(self.sentence.clone()));
        // What failed cannot wait. The rest is found in its place under the
        // title, or somebody would hear it with every entry they open.
        let live = match self.tone {
            NoticeTone::Danger => Some(Live::Assertive),
            _ => self.is_an_answer.then_some(Live::Polite),
        };
        let sentence = match live {
            Some(live) => announced(sentence, self.sentence, live).into_any_element(),
            None => {
                spoken(sentence.role(Role::Status).aria_label(self.sentence)).into_any_element()
            }
        };
        let shape = self.shape;
        let stacked = shape.stacked();
        let says = div()
            .debug_selector(|| "fp-notice".into())
            .map(|this| {
                if several {
                    return this;
                }
                this.flex()
                    .items_start()
                    .min_h(u(dimension::HEIGHT_CONTROL))
                    .gap_x(u(dimension::SPACE_12))
                    .when(narrow, |this| this.flex_wrap())
            })
            .child(sentence);
        let at_edge = !several && !narrow;
        let verbs = self.verbs.into_iter().map(|verb| {
            let verb = verb.in_shape(shape);
            div().flex().min_w(px(0.)).max_w_full().child(if at_edge {
                verb.ends_at_edge()
            } else {
                verb
            })
        });
        let side = u(-dimension::SPACE_8);
        let says = if several {
            says.child(
                div()
                    .flex()
                    .flex_wrap()
                    .pt(u(dimension::SPACE_4))
                    .ml(side)
                    .gap_x(u(dimension::SPACE_8))
                    .children(verbs),
            )
        } else {
            says.children(verbs.map(|verb| if narrow { verb.ml(side) } else { verb.mr(side) }))
        };
        // Without a column for labels the sign stands before the sentence,
        // also when that takes several lines.
        let value = if stacked {
            div()
                .flex()
                .gap(u(dimension::SPACE_12))
                .child(div().flex_none().pt(u(dimension::SPACE_6)).child(mark()))
                .child(says.flex_1().min_w(px(0.)))
        } else {
            says
        };
        line(
            self.shape,
            (!stacked).then(mark),
            dimension::SPACE_6,
            value,
            Hairline::None,
            cx,
        )
        .text_style(TextStyle::Body)
    }
}

/// What has to happen before the main action: "Connect first", with the entry
/// that does it.
#[derive(IntoElement)]
pub struct FirstStep {
    press: Press,
    shape: EntryShape,
    label: SharedString,
    name: SharedString,
    verb: Option<QuietVerb>,
    tool: Option<Tool>,
    said: Option<SharedString>,
}

impl FirstStep {
    /// `label` says what to do, `name` is the entry it is done with, and
    /// `spoken_name` is what VoiceOver reads for the link to it, such as
    /// "Open Nordhafen GP".
    pub fn new(
        id: impl Into<ElementId>,
        shape: EntryShape,
        label: impl Into<SharedString>,
        name: impl Into<SharedString>,
        spoken_name: impl Into<SharedString>,
    ) -> Self {
        Self {
            press: Press::new(id, spoken_name),
            shape,
            label: label.into(),
            name: name.into(),
            verb: None,
            tool: None,
            said: None,
        }
    }

    /// Does the step from here: types into the other app.
    pub fn verb(mut self, verb: QuietVerb) -> Self {
        self.verb = Some(verb);
        self
    }

    /// Copies the password of the other entry. A narrower entry leaves it
    /// out, and so does a long verb; the other entry has it.
    pub fn copy(mut self, tool: Tool) -> Self {
        self.tool = Some(tool);
        self
    }

    /// What became of the step, in place of its verbs: "Typed in, 10:43".
    /// VoiceOver reads it out when it comes up.
    pub fn said(mut self, words: impl Into<SharedString>) -> Self {
        self.said = Some(words.into());
        self
    }

    pub fn on_open(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.press.handler = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for FirstStep {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let shape = self.shape;
        let surface = colors.bg_entry.hsla;
        let way = div()
            .debug_selector(|| "fp-first-step".into())
            .relative()
            .flex()
            .min_w(px(0.))
            .items_center()
            .h(u(dimension::HEIGHT_CONTROL))
            .gap(u(dimension::SPACE_4))
            .rounded(px(dimension::RADIUS_SM))
            .text_style(TextStyle::RowTitle)
            .child(FadingName::new(self.name, surface))
            .child(
                glyph(FpIcon::ChevronRight, IconSize::Chip12)
                    .flex_none()
                    .text_color(colors.text_tertiary.hsla),
            );
        let said_id = (self.press.id.clone(), "said");
        // The button that copies is always there, under those of the fields. A
        // verb without room for its words gets smaller.
        let tool = self
            .tool
            .filter(|_| self.said.is_none())
            .map(|tool| div().flex_none().mr(u(-dimension::SPACE_6)).child(tool));
        let (way, ringed) = self.press.make(way, window, cx);
        let way = spoken(way).children(
            ringed.then(|| outside_ring(colors.focus_ring.hsla, Some(dimension::RADIUS_SM))),
        );
        let then = match self.said {
            None => self
                .verb
                .map(|verb| verb.in_shape(shape).into_any_element()),
            Some(words) => {
                let line = div()
                    .id(said_id)
                    .debug_selector(|| "fp-first-said".into())
                    .min_w(px(0.))
                    // Where the word of a verb would start or end.
                    .map(|this| {
                        if shape.narrow() {
                            this.pr(u(dimension::SPACE_8))
                        } else {
                            this.pl(u(dimension::SPACE_8))
                        }
                    })
                    .text_style(TextStyle::Callout)
                    .font_features(tabular_figures())
                    .text_color(colors.text_secondary.hsla)
                    .child(words.clone());
                Some(announced(line, words, Live::Polite).into_any_element())
            }
        };
        let value = if shape.narrow() {
            // Without a button the words of the verb end at the edge, and not
            // its box.
            let (share, over) = match tool {
                Some(_) => (STEP_SHARE_BESIDE_A_TOOL, 0.),
                None => (STEP_SHARE, -dimension::SPACE_8),
            };
            div()
                .flex()
                .items_center()
                .gap(u(dimension::SPACE_4))
                // What is left over belongs to the name. As a margin before
                // the verb it was counted twice and pushed it past the edge.
                .child(div().flex().flex_1().min_w(px(0.)).child(way))
                .children(then.map(|then| {
                    div()
                        .flex()
                        .flex_none()
                        .max_w(relative(share))
                        .items_center()
                        .mr(u(over))
                        .child(then)
                }))
                .children(tool)
        } else {
            let then = div()
                .flex()
                .flex_1()
                .min_w(px(0.))
                .items_center()
                .child(div().flex().flex_1().min_w(px(0.)).children(then))
                .children(tool);
            thirds(way, Some(then.into_any_element()), None)
        };
        line(
            shape,
            Some(label(shape, self.label)),
            dimension::SPACE_6,
            value,
            Hairline::None,
            cx,
        )
    }
}

/// The head of an entry from the title to the main action, with the room
/// between its parts, which depends on what is there.
#[derive(IntoElement)]
pub struct EntryTop {
    shape: EntryShape,
    title: EntryTitle,
    asked: Option<WhyAsked>,
    notices: Vec<Notice>,
    first: Option<FirstStep>,
    action: Option<MainAction>,
}

impl EntryTop {
    pub fn new(title: EntryTitle) -> Self {
        Self {
            shape: title.shape,
            title,
            asked: None,
            notices: Vec::new(),
            first: None,
            action: None,
        }
    }

    /// Somebody is asked about this entry, on another page. It stands above
    /// the notices.
    pub fn asked(mut self, asked: WhyAsked) -> Self {
        self.asked = Some(asked);
        self
    }

    /// A second one stands below the first.
    pub fn notice(mut self, notice: Notice) -> Self {
        self.notices.push(notice);
        self
    }

    pub fn first(mut self, step: FirstStep) -> Self {
        self.first = Some(step);
        self
    }

    pub fn action(mut self, action: MainAction) -> Self {
        self.action = Some(action);
        self
    }

    /// The room over the notice, the first step and the main action, in
    /// points.
    fn rooms(&self) -> (f32, f32, f32) {
        let narrow = self.shape.narrow();
        let by = |wide: f32, tight: f32| if narrow { tight } else { wide };
        let says = !self.notices.is_empty() || self.asked.is_some();
        let first = if says {
            dimension::SPACE_8
        } else {
            by(dimension::SPACE_20, 14.)
        };
        let action = if self.first.is_some() {
            by(dimension::SPACE_6, dimension::SPACE_4)
        } else if says {
            14.
        } else {
            by(26., 18.)
        };
        (by(18., 14.), first, action)
    }
}

impl RenderOnce for EntryTop {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (notice, first, action) = self.rooms();
        let asked = self.asked.map(IntoElement::into_any_element);
        let notices = self.notices.into_iter().map(IntoElement::into_any_element);
        let notices = asked.into_iter().chain(notices);
        div()
            .flex()
            .flex_col()
            .w_full()
            .child(self.title)
            .children(notices.enumerate().map(|(at, part)| {
                let room = if at == 0 { notice } else { dimension::SPACE_8 };
                div().pt(u(room)).child(part)
            }))
            .children(self.first.map(|part| div().pt(u(first)).child(part)))
            .children(self.action.map(|part| div().pt(u(action)).child(part)))
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Modifiers, TestAppContext};

    use super::super::super::probe;
    use super::super::nodes::heard;
    use super::super::{EntryStep, FieldLine};
    use super::*;

    #[test]
    fn a_title_is_long_from_25_characters_on() {
        assert!(!is_long("NHP 100"));
        assert!(!is_long(&"x".repeat(24)));
        assert!(is_long(&"x".repeat(25)));
        assert!(!is_long(&"ü".repeat(24)), "characters, not bytes");
        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466}";
        assert!(!is_long(&family.repeat(4)), "as somebody counts them");
    }

    /// What became of a press comes above what the entry had to say before.
    #[gpui::test]
    fn two_notices_stand_one_below_the_other(cx: &mut TestAppContext) {
        for step in [EntryStep::Full, EntryStep::Narrow] {
            let shape = EntryShape::of(step);
            let drawn = move |count: usize| {
                let words = ["The entry has just changed.", "Not saved: disk full"];
                let title = EntryTitle::new("title", shape, EntryTile::new(FpIcon::TypeSap), "NAS");
                let notice = move |(at, words): (usize, &'static str)| {
                    Notice::new(at, shape, NoticeTone::News, FpIcon::Clock, words).answers()
                };
                let notices = words.into_iter().enumerate().take(count).map(notice);
                notices.fold(EntryTop::new(title), EntryTop::notice)
            };
            let said = heard::of(cx, move |_, _| drawn(2).into_any_element());
            let words: Vec<_> = heard::read_out(&said).into_iter().map(|it| it.0).collect();
            assert_eq!(
                words,
                ["The entry has just changed.", "Not saved: disk full"]
            );
            let [one, two] = [1, 2].map(|count| {
                let cx = probe::window(cx, move |window, _| {
                    window.set_rem_size(px(13.));
                    let top = div().debug_selector(|| "top".into()).child(drawn(count));
                    div().w(px(500.)).child(top).into_any_element()
                });
                let top = cx.debug_bounds("top").expect("the top").size.height;
                let notice = cx.debug_bounds("fp-notice").expect("a notice");
                (top, notice.size.height)
            });
            assert_eq!(two.0 - one.0, two.1 + px(dimension::SPACE_8));
        }
    }

    /// The title is the heading, in full, and what the entry is and who can
    /// see it are a text each. Tile, vault mark and dot say nothing. A notice
    /// is a status with its verb after it; one about a failure is read out at
    /// once.
    #[gpui::test]
    fn the_head_says_title_notice_and_step(cx: &mut TestAppContext) {
        let shape = EntryShape::default();
        let long = "Musterhandel Verwaltungsgesellschaft Fernzugriff";
        let said = heard::of(cx, move |_, _| {
            EntryTop::new(
                EntryTitle::new("title", shape, EntryTile::new(FpIcon::TypeSap), long)
                    .production("Production system")
                    .place("Nordhafen AG")
                    .who(VaultMark::own(), "Personal"),
            )
            .notice(
                Notice::new(
                    "notice",
                    shape,
                    NoticeTone::Attention,
                    FpIcon::StatusAttention,
                    "The password expires in 5 days.",
                )
                .verb(QuietVerb::new("renew", "Renew")),
            )
            .first(
                FirstStep::new("first", shape, "First", "Nordhafen GP", "Open Nordhafen GP")
                    .verb(QuietVerb::new("type", "Type in"))
                    .copy(Tool::new(
                        "copy",
                        FpIcon::Copy,
                        "Copy password of Nordhafen GP",
                    ))
                    .on_open(|_, _, _| {}),
            )
            .into_any_element()
        });
        assert_eq!(heard::read_out(&said), [], "nothing just happened");
        let said: Vec<_> = said
            .iter()
            .map(|node| match node.role {
                Role::Label => (node.role, node.value.as_str()),
                role => (role, node.name.as_str()),
            })
            .collect();
        assert_eq!(
            said,
            [
                (Role::Heading, long),
                (Role::Label, "Production system, Nordhafen AG"),
                (Role::Label, "Personal"),
                (Role::Status, "The password expires in 5 days."),
                (Role::Button, "Renew"),
                (Role::Button, "Open Nordhafen GP"),
                (Role::Button, "Type in"),
                (Role::Button, "Copy password of Nordhafen GP"),
            ]
        );
        let said = heard::of(cx, move |_, _| {
            let icon = FpIcon::StatusDanger;
            Notice::new("notice", shape, NoticeTone::Danger, icon, "Not saved.").into_any_element()
        });
        assert_eq!(heard::read_out(&said), [("Not saved.", Live::Assertive)]);
        assert_eq!(said.len(), 1);
    }

    /// One verb stands at the end of the sentence, two below it, with the
    /// first on the axis like the sentence. All of them can be pressed.
    #[gpui::test]
    fn two_verbs_of_a_notice_stand_below(cx: &mut TestAppContext) {
        for step in [EntryStep::Full, EntryStep::Narrow, EntryStep::Stacked] {
            for (count, below) in [(1, false), (2, true)] {
                let cx = probe::window(cx, move |window, _| {
                    window.set_rem_size(px(13.));
                    let words = "The new password is saved.";
                    let shape = EntryShape::of(step);
                    let notice = Notice::new("n", shape, NoticeTone::News, FpIcon::Dice, words);
                    let verbs = ["Copy the previous one", "Done"].into_iter().take(count);
                    let notice = verbs.enumerate().fold(notice, |notice, (at, verb)| {
                        notice.verb(QuietVerb::new(("verb", at), verb))
                    });
                    div().w(px(700.)).child(notice).into_any_element()
                });
                let words = cx.debug_bounds("fp-notice").expect("the sentence");
                let verb = cx.debug_bounds("fp-quiet-verb").expect("the last verb");
                let under = verb.top() >= words.top() + px(20.);
                assert_eq!(under, below, "{step:?} with {count}: {verb:?} {words:?}");
                // The ground of a verb reaches a little past the edge, its
                // word does not.
                let edge = px(700. + dimension::SPACE_8);
                assert!(verb.right() <= edge, "{step:?} with {count}");
            }
        }
    }

    /// Either half of the line under the title may be missing, and the other
    /// then stands without a dot.
    #[gpui::test]
    fn the_line_under_the_title_says_what_there_is(cx: &mut TestAppContext) {
        type Look = fn(EntryTitle) -> EntryTitle;
        let looks: [(Look, Option<&str>, bool); 4] = [
            (|title| title, None, false),
            (|title| title.what("Login"), Some("Login"), false),
            (|title| title.place("Family"), Some("Family"), false),
            (
                |title| title.what("Login").place("Family"),
                Some("Login, Family"),
                true,
            ),
        ];
        for (look, says, dot) in looks {
            let title = move || {
                let tile = EntryTile::new(FpIcon::TypeWeb);
                let title = EntryTitle::new("title", EntryShape::default(), tile, "Shop");
                div().w(px(600.)).child(look(title)).into_any_element()
            };
            let said = heard::of(cx, move |_, _| title());
            let texts = said.iter().filter(|node| node.role == Role::Label);
            let texts: Vec<_> = texts.map(|node| node.value.as_str()).collect();
            assert_eq!(texts, Vec::from_iter(says));
            let cx = probe::window(cx, move |_, _| title());
            assert_eq!(cx.debug_bounds("fp-entry-dot").is_some(), dot, "{says:?}");
        }
    }

    /// The small head has the tile of a row and half the height, and says
    /// nothing about who can see the entry. Its title stands level with the
    /// top of the tile and on the axis like the large one.
    #[gpui::test]
    fn the_small_head_takes_half_the_room(cx: &mut TestAppContext) {
        for (width, text) in [(628., 13.), (360., 13.), (628., 15.)] {
            let mut heads = Vec::new();
            for small in [false, true] {
                let cx = probe::window(cx, move |window, _| {
                    window.set_rem_size(px(text));
                    let shape = EntryShape::for_width(px(width), px(text));
                    let tile = EntryTile::new(FpIcon::TypeWeb);
                    let title = EntryTitle::new("title", shape, tile, "Bookshop")
                        .what("Web login")
                        .place("Household")
                        .who(VaultMark::own(), "Personal, only for you")
                        .small(small);
                    div()
                        .debug_selector(|| "head".into())
                        .w(px(width - 2. * shape.margin()))
                        .child(title)
                        .into_any_element()
                });
                assert_eq!(cx.debug_bounds("fp-entry-who").is_some(), !small);
                let mut at = |name| cx.debug_bounds(name).expect("it is drawn");
                let head = at("head");
                heads.push((head, at("fp-entry-title"), at("fp-entry-tile")));
            }
            let [(large, title, tile), (small, small_title, small_tile)] = heads[..] else {
                panic!("two heads");
            };
            let points = |points: f32| px(points * text / 13.);
            assert!((small_tile.size.height - points(32.)).abs() < px(0.6));
            assert!(small.size.height * 1.5 < large.size.height, "{width}");
            assert_eq!(small_title.left(), title.left(), "{width} at {text}");
            assert_eq!(small_tile.right(), tile.right(), "{width} at {text}");
        }
    }

    /// What is missing leaves no trace: no heading without letters, no dot
    /// after a place without a name, and nothing pulled over the top edge.
    #[gpui::test]
    fn a_missing_title_leaves_no_trace(cx: &mut TestAppContext) {
        for title in ["", "  "] {
            let build = move || {
                let tile = EntryTile::new(FpIcon::TypeWeb);
                EntryTitle::new("title", EntryShape::default(), tile, title)
                    .what("Login")
                    .place("")
                    .who(VaultMark::own(), "Personal")
            };
            let said = heard::of(cx, move |_, _| build().into_any_element());
            let texts: Vec<_> = said.iter().map(|node| node.value.as_str()).collect();
            assert_eq!(texts, ["Login", "Personal"]);
            let cx = probe::window(cx, move |_, _| {
                div()
                    .debug_selector(|| "whole".into())
                    .w(px(600.))
                    .child(build())
                    .into_any_element()
            });
            let whole = cx.debug_bounds("whole").expect("the head");
            let what = cx.debug_bounds("fp-entry-what").expect("what it is");
            assert!(what.top() >= whole.top(), "{what:?} in {whole:?}");
            assert_eq!(cx.debug_bounds("fp-entry-dot"), None);
        }
    }

    /// A title that does not fit into its two lines has a tooltip.
    #[gpui::test]
    fn a_title_can_be_read_whole(cx: &mut TestAppContext) {
        let long = "Musterhandel Verwaltungsgesellschaft mbH und Co. KG Nordwest";
        for (title, tips) in [("NHP 100", false), (long, true)] {
            let cx = probe::window(cx, move |_, _| {
                let shape = EntryShape::of(EntryStep::Stacked);
                let tile = EntryTile::new(FpIcon::TypeWeb);
                let title = EntryTitle::new("title", shape, tile, title);
                div().w(u(240.)).child(title).into_any_element()
            });
            let title = cx.debug_bounds("fp-entry-title").expect("the title");
            let at = title.origin + gpui::point(px(10.), px(10.));
            assert_eq!(heard::tooltip_at(cx, at).is_some(), tips);
        }
    }

    /// The sign of a notice stands beside its sentence, and the verb beside
    /// or under it, at every width: nothing lies on anything else.
    #[gpui::test]
    fn a_notice_keeps_its_sign_beside_the_sentence(cx: &mut TestAppContext) {
        let sentence = "Das Passwort läuft in fünf Tagen ab, am 28. Dezember 2026.";
        for width in [320., 350., 521., 601.] {
            let shape = EntryShape::for_width(px(width), px(13.));
            let cx = probe::window(cx, move |_, _| {
                let icon = FpIcon::StatusAttention;
                let notice =
                    Notice::new("notice", shape, NoticeTone::Attention, icon, sentence).verb(
                        QuietVerb::new("renew", "Neues Passwort eintragen und sichern"),
                    );
                div()
                    .w(u(width - 2. * shape.margin()))
                    .child(notice)
                    .into_any_element()
            });
            let sign = cx.debug_bounds("fp-notice-sign").expect("the sign");
            let notice = cx.debug_bounds("fp-notice").expect("the notice");
            let verb = cx.debug_bounds("fp-quiet-verb").expect("the verb");
            assert!(sign.right() < notice.left(), "{width}: {sign:?} {notice:?}");
            let line = u(TextStyle::Body.line_height() + 8.);
            let line = cx.update(|window, _| line.to_pixels(window.rem_size()));
            assert!(sign.bottom() <= notice.top() + line, "{width}: {sign:?}");
            let side = cx.update(|window, _| u(8.).to_pixels(window.rem_size()));
            assert!(verb.right() <= notice.right() + side + px(0.5), "{width}");
        }
    }

    /// The name of the other entry keeps its room beside whatever is done
    /// about it, and nothing leaves the line. A verb without room for its
    /// words gets smaller, and the button that copies is always there.
    #[gpui::test]
    fn the_first_step_keeps_its_name(cx: &mut TestAppContext) {
        for width in [320., 350., 521., 601., 644.] {
            for verb in ["Eintippen", "In GlobalProtect eintippen und verbinden"] {
                for said in [None, Some("An GlobalProtect übergeben, 10:43")] {
                    let shape = EntryShape::for_width(px(width), px(13.));
                    let cx = probe::window(cx, move |_, _| {
                        let name = "Nordhafen GlobalProtect Rechenzentrum Nord";
                        let step = FirstStep::new("first", shape, "Erst verbinden", name, "Open")
                            .verb(QuietVerb::new("type", verb).on_click(|_, _, _| {}))
                            .copy(Tool::new("copy", FpIcon::Copy, "Copy"));
                        let step = match said {
                            Some(words) => step.said(words),
                            None => step,
                        };
                        div()
                            .debug_selector(|| "whole".into())
                            .w(u(width - 2. * shape.margin()))
                            .child(step)
                            .into_any_element()
                    });
                    let at = format!("{width}, {verb}, {said:?}");
                    let whole = cx.debug_bounds("whole").expect("the step");
                    let way = cx.debug_bounds("fp-first-step").expect("the name");
                    let unit = cx.update(|window, _| u(1.).to_pixels(window.rem_size()));
                    assert!(way.size.width >= unit * 60., "{at}: {way:?}");
                    let part = if said.is_some() {
                        "fp-first-said"
                    } else {
                        "fp-quiet-verb"
                    };
                    let then = cx.debug_bounds(part).expect(part);
                    assert!(way.right() <= then.left(), "{at}: {way:?} {then:?}");
                    let edge = whole.right() + unit * 8.5;
                    assert!(then.right() <= edge, "{at}: {then:?}");
                    let tool = cx.debug_bounds("fp-tool");
                    if let Some(tool) = tool {
                        assert!(then.right() <= tool.left() + px(0.5), "{at}: {tool:?}");
                        assert!(tool.right() <= edge, "{at}: {tool:?}");
                    }
                    assert_eq!(tool.is_some(), said.is_none(), "{at}");
                }
            }
        }
    }

    /// Where the place has no room beside what the entry is, it stands on a
    /// line of its own, and no line has the dot at one of its ends.
    #[gpui::test]
    fn the_dot_stands_only_between_two_parts(cx: &mut TestAppContext) {
        for word in ["Production system", "Entwicklungssystem", "Login"] {
            let mut wrapped = 0;
            for width in (90..420).step_by(15) {
                let shape = EntryShape::of(EntryStep::Stacked);
                let cx = probe::window(cx, move |_, _| {
                    let tile = EntryTile::new(FpIcon::TypeSap);
                    let title = EntryTitle::new("title", shape, tile, "NHP 100")
                        .production(word)
                        .place("Nordhafen AG");
                    // The tile and the gap stand before the texts.
                    div()
                        .w(px(width as f32 + 70.))
                        .child(title)
                        .into_any_element()
                });
                let line = cx.debug_bounds("fp-entry-what").expect("the line");
                let dot = cx.debug_bounds("fp-entry-dot").expect("the dot");
                let place = cx.debug_bounds("fp-entry-place").expect("the place");
                assert_eq!(dot.top(), place.top(), "{word}, {width}");
                if place.top() > line.top() + px(4.) {
                    wrapped += 1;
                    assert_eq!(place.left(), line.left(), "{word}, {width}");
                    assert!(dot.right() <= line.left(), "{word}, {width}: out of view");
                } else {
                    assert!(dot.left() > line.left() + px(20.), "{word}, {width}");
                    assert!(place.left() >= dot.right(), "{word}, {width}");
                }
            }
            assert!(wrapped > 2, "{word} wrapped at {wrapped} widths");
        }
    }

    /// What became of the first step is read out once it is there.
    #[gpui::test]
    fn a_step_that_was_done_is_read_out(cx: &mut TestAppContext) {
        let shape = EntryShape::default();
        for (words, read) in [
            (None, None),
            (
                Some("Typed in, 10:43"),
                Some(("Typed in, 10:43", Live::Polite)),
            ),
        ] {
            let said = heard::of(cx, move |_, _| {
                let step = FirstStep::new("first", shape, "First", "Nordhafen GP", "Open")
                    .verb(QuietVerb::new("type", "Type in"));
                match words {
                    Some(words) => step.said(words),
                    None => step,
                }
                .into_any_element()
            });
            assert_eq!(heard::read_out(&said), Vec::from_iter(read));
        }
    }

    /// The button that copies stands under those of the fields at every
    /// width, whether or not a verb stands before it.
    #[gpui::test]
    fn the_copy_of_the_first_step_keeps_to_the_edge(cx: &mut TestAppContext) {
        for width in [300., 360., 521., 601., 644.] {
            let shape = EntryShape::for_width(px(width), px(13.));
            let edges = ["a verb", "no verb", "a field"].map(|line| {
                let cx = probe::window(cx, move |_, _| {
                    let step = FirstStep::new("first", shape, "First", "Nordhafen GP", "Open")
                        .copy(Tool::new("copy", FpIcon::Copy, "Copy"));
                    let verb = QuietVerb::new("type", "Type in").on_click(|_, _, _| {});
                    let field = FieldLine::text("field", shape, "User", "nora");
                    let line = match line {
                        "a verb" => step.verb(verb).into_any_element(),
                        "no verb" => step.into_any_element(),
                        _ => field.on_copy("Copy user", |_, _, _| {}).into_any_element(),
                    };
                    div()
                        .w(px(width - 2. * shape.margin()))
                        .child(line)
                        .into_any_element()
                });
                cx.debug_bounds("fp-tool").expect("a button").right()
            });
            assert_eq!(edges, [edges[0]; 3], "at {width}");
        }
    }

    /// The word of the verb ends where the column does at every narrow width,
    /// or before the button that copies.
    #[gpui::test]
    fn the_verb_of_a_narrow_first_step_keeps_to_the_edge(cx: &mut TestAppContext) {
        for width in [361., 401., 441., 481., 519.] {
            for copies in [false, true] {
                let shape = EntryShape::for_width(px(width), px(13.));
                assert!(shape.narrow() && !shape.stacked(), "{width}");
                let cx = probe::window(cx, move |_, _| {
                    let verb = QuietVerb::new("type", "Type in").on_click(|_, _, _| {});
                    let mut step =
                        FirstStep::new("first", shape, "First", "Nordhafen GP", "Open").verb(verb);
                    if copies {
                        step = step.copy(Tool::new("copy", FpIcon::Copy, "Copy"));
                    }
                    div()
                        .debug_selector(|| "whole".into())
                        .w(px(width - 2. * shape.margin()))
                        .child(step)
                        .into_any_element()
                });
                let at = format!("{width}, copies: {copies}");
                let unit = cx.update(|window, _| u(1.).to_pixels(window.rem_size()));
                let whole = cx.debug_bounds("whole").expect("the step");
                let way = cx.debug_bounds("fp-first-step").expect("the name");
                let verb = cx.debug_bounds("fp-quiet-verb").expect("the verb");
                assert!(way.right() <= verb.left(), "{at}: {way:?} {verb:?}");
                let ends = match cx.debug_bounds("fp-tool").filter(|_| copies) {
                    Some(tool) => verb.right() + unit * dimension::SPACE_4 - tool.left(),
                    None => verb.right() - unit * dimension::SPACE_8 - whole.right(),
                };
                assert!(ends.abs() < px(1.), "{at}: {ends:?} {whole:?} {verb:?}");
            }
        }
    }

    /// The name of the other entry opens it, with a ring for the keyboard.
    #[gpui::test]
    fn the_first_step_leads_to_its_entry(cx: &mut TestAppContext) {
        let opened = Rc::new(std::cell::Cell::new(0));
        let count = opened.clone();
        let cx = probe::window(cx, move |_, _| {
            let count = count.clone();
            let shape = EntryShape::default();
            div()
                .p(px(20.))
                .w(px(620.))
                .child(
                    FirstStep::new("first", shape, "First", "Nordhafen GP", "Open")
                        .verb(QuietVerb::new("type", "Type in").on_click(|_, _, _| {}))
                        .on_open(move |_, _, _| count.set(count.get() + 1)),
                )
                .into_any_element()
        });
        let way = probe::assert_keyboard_focus_ring(cx, "fp-first-step");
        let before = opened.get();
        cx.simulate_click(way.center(), Modifiers::default());
        assert_eq!(opened.get(), before + 1);
    }
}
