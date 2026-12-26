//! What stands around two sides that differ: what differs and why somebody is
//! asked, the name of a field over its two sides, what helps where somebody
//! is not sure, and the name of what holds either way.

use gpui::{
    App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px, relative,
};

use super::EntryShape;
use super::axis::{Hairline, UNDER_A_HAIRLINE, label, line};
use super::control::{QuietVerb, VerbTone};
use super::name::wrapped;
use super::nodes::spoken;
use super::prose::prose;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// As wide as a space of a sentence, in points.
const SPACE: f32 = 3.5;

/// Sentences that each keep together where they fit a line.
fn sentences(all: Vec<SharedString>) -> gpui::Div {
    div()
        .flex()
        .flex_wrap()
        .min_w(px(0.))
        .gap_x(u(SPACE))
        .children(
            all.into_iter()
                .map(|words| prose(words).min_w(px(0.)).max_w_full()),
        )
}

/// What differs, as a heading, and in one or two sentences why somebody has
/// to say which one stays.
#[derive(IntoElement)]
pub struct WhyAsked {
    id: ElementId,
    shape: EntryShape,
    what: SharedString,
    why: Vec<SharedString>,
    verb: Option<QuietVerb>,
}

impl WhyAsked {
    pub fn new(
        id: impl Into<ElementId>,
        shape: EntryShape,
        what: impl Into<SharedString>,
        why: impl IntoIterator<Item = SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            shape,
            what: what.into(),
            why: why.into_iter().collect(),
            verb: None,
        }
    }

    /// The way to the question, on a page that does not ask it: at the end of
    /// the heading, or below the sentences without room.
    pub fn verb(mut self, verb: QuietVerb) -> Self {
        self.verb = Some(verb.tone(VerbTone::Primary));
        self
    }
}

/// A verb next to words of this height, which it does not make higher. Its
/// word ends where the column does, or stands below and begins there.
fn beside(verb: QuietVerb, shape: EntryShape, line: f32) -> gpui::Div {
    let hangs = u(-(dimension::HEIGHT_CONTROL - line) / 2.);
    let side = u(-QuietVerb::PADDING);
    div()
        .flex()
        .min_w(px(0.))
        .max_w_full()
        .map(|this| {
            if shape.narrow() {
                this.ml(side).mb(hangs)
            } else {
                this.mr(side).my(hangs)
            }
        })
        .child(verb.in_shape(shape))
}

impl RenderOnce for WhyAsked {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let shape = self.shape;
        let stacked = shape.stacked();
        let sign = || {
            div().flex_none().child(
                glyph(FpIcon::StatusDecision, IconSize::Standard16)
                    .debug_selector(|| "fp-asked-sign".into())
                    .text_color(colors.text_secondary.hsla),
            )
        };
        let what = spoken(
            div()
                .id((self.id.clone(), "what"))
                .debug_selector(|| "fp-asked-what".into())
                .role(Role::Heading)
                .aria_level(2)
                .aria_label(self.what.clone()),
        )
        .text_style(TextStyle::Headline)
        .child(prose(self.what));
        let why = (!self.why.is_empty()).then(|| {
            spoken(
                div()
                    .id((self.id, "why"))
                    .debug_selector(|| "fp-asked-why".into())
                    .role(Role::Label)
                    .aria_value(self.why.join(" ")),
            )
            .pt(u(dimension::SPACE_2))
            .text_style(TextStyle::Callout)
            .text_color(colors.text_secondary.hsla)
            .child(sentences(self.why))
        });
        let says = div().flex_1().min_w(px(0.)).child(what).children(why);
        let says = match self.verb {
            None => says,
            Some(verb) => {
                let below = shape.narrow();
                let line_height = if below {
                    dimension::HEIGHT_CONTROL
                } else {
                    TextStyle::Headline.line_height()
                };
                let verb =
                    beside(verb, shape, line_height).debug_selector(|| "fp-asked-verb".into());
                if below {
                    says.child(div().flex().pt(u(dimension::SPACE_4)).child(verb))
                } else {
                    let row = div().flex().flex_1().min_w(px(0.)).items_start();
                    row.gap_x(u(dimension::SPACE_16)).child(says).child(verb)
                }
            }
        };
        // Without a column for labels the sign stands before the words.
        let value = if stacked {
            div()
                .flex()
                .gap(u(dimension::SPACE_12))
                .child(sign())
                .child(says)
        } else {
            says
        };
        line(shape, (!stacked).then(sign), 0., value, Hairline::None, cx)
    }
}

/// The name of a field over its two sides, on the axis, with a hairline
/// below. A page about one field has none: its heading says what it is.
#[derive(IntoElement)]
pub struct FieldName {
    id: ElementId,
    shape: EntryShape,
    words: SharedString,
}

impl FieldName {
    pub fn new(
        id: impl Into<ElementId>,
        shape: EntryShape,
        words: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            shape,
            words: words.into(),
        }
    }
}

impl RenderOnce for FieldName {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let (above, below) = if self.shape.stacked() {
            (dimension::SPACE_12, dimension::SPACE_4)
        } else {
            (dimension::SPACE_16, dimension::SPACE_8)
        };
        let name = spoken(
            div()
                .id(self.id)
                .debug_selector(|| "fp-field-name".into())
                .role(Role::Heading)
                .aria_level(3)
                .aria_label(self.words.clone()),
        )
        .pt(u(above))
        .pb(u(below))
        .border_b_1()
        .border_color(colors.entry_line.hsla)
        .text_style(TextStyle::Headline)
        .child(wrapped(self.words));
        // The label of the first side stands as far below the hairline as any
        // other label.
        let name = div()
            .child(name)
            .when(self.shape.stacked(), |this| this.pb(u(UNDER_A_HAIRLINE)));
        line(self.shape, None, 0., name, Hairline::None, cx)
    }
}

/// What helps somebody who is not sure: a word where labels stand, what to
/// do in one or two sentences, and the verb that begins it.
#[derive(IntoElement)]
pub struct Doubt {
    id: ElementId,
    shape: EntryShape,
    word: SharedString,
    helps: Vec<SharedString>,
    verb: Option<QuietVerb>,
}

impl Doubt {
    pub fn new(
        id: impl Into<ElementId>,
        shape: EntryShape,
        word: impl Into<SharedString>,
        helps: impl IntoIterator<Item = SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            shape,
            word: word.into(),
            helps: helps.into_iter().collect(),
            verb: None,
        }
    }

    /// At the end of the line, or below the sentences without room.
    pub fn verb(mut self, verb: QuietVerb) -> Self {
        self.verb = Some(verb.tone(VerbTone::Primary));
        self
    }
}

impl RenderOnce for Doubt {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let shape = self.shape;
        let narrow = shape.narrow();
        let says = format!("{} {}", self.word, self.helps.join(" "));
        let text = spoken(
            div()
                .id(self.id)
                .debug_selector(|| "fp-doubt".into())
                .role(Role::Label)
                .aria_value(says),
        )
        .map(|this| {
            if narrow {
                this.min_w(px(0.)).max_w_full()
            } else {
                // A long verb gets no more than the other half.
                this.flex_1().min_w(relative(0.5))
            }
        })
        .text_color(colors.text_secondary.hsla)
        .child(sentences(self.helps));
        let line_height = TextStyle::Callout.line_height();
        let verb = self.verb.map(|verb| beside(verb, shape, line_height));
        let room = if narrow {
            dimension::SPACE_12
        } else {
            dimension::SPACE_16
        };
        let value = div()
            .flex()
            .items_start()
            .justify_between()
            .gap_x(u(dimension::SPACE_16))
            .when(narrow, |this| this.flex_wrap())
            .when(!shape.stacked(), |this| this.pt(u(room)))
            .pb(u(room))
            .text_style(TextStyle::Callout)
            .child(text)
            .children(verb);
        // The hairline takes one of the height over the value.
        let label = label(shape, self.word);
        line(shape, Some(label), room + 1., value, Hairline::Above, cx)
    }
}

/// The name over what holds whichever side is taken, with a hairline over it.
#[derive(IntoElement)]
pub struct EitherWay {
    id: ElementId,
    shape: EntryShape,
    words: SharedString,
}

impl EitherWay {
    pub fn new(
        id: impl Into<ElementId>,
        shape: EntryShape,
        words: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            shape,
            words: words.into(),
        }
    }
}

impl RenderOnce for EitherWay {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let name = spoken(
            div()
                .id(self.id)
                .debug_selector(|| "fp-either-way".into())
                .role(Role::Heading)
                .aria_level(2)
                .aria_label(self.words.clone()),
        )
        .pt(u(dimension::SPACE_12))
        .pb(u(dimension::SPACE_4))
        .text_style(TextStyle::Caption)
        .text_color(colors.text_secondary.hsla)
        .child(wrapped(self.words));
        line(self.shape, None, 0., div().child(name), Hairline::Above, cx)
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::super::super::probe;
    use super::super::measure::lines_in;
    use super::super::nodes::heard;
    use super::super::{EntryStep, FieldLine, NoteText};
    use super::*;

    const WHY: [&str; 2] = [
        "Changed on this Mac today at 10:42, in iCloud Drive today at 9:15.",
        "The later one need not be the right one.",
    ];

    fn parts(shape: EntryShape) -> gpui::Div {
        div()
            .debug_selector(|| "column".into())
            .child(WhyAsked::new(
                "why",
                shape,
                "Two different passwords",
                WHY.map(SharedString::from),
            ))
            .child(FieldName::new("name", shape, "Password"))
            .child(
                Doubt::new(
                    "doubt",
                    shape,
                    "Not sure?",
                    ["Copy one and sign in with it.".into()],
                )
                .verb(QuietVerb::new("open", "Open website").leads_out()),
            )
            .child(EitherWay::new("either", shape, "The same either way"))
    }

    /// Every word starts on the axis, and what stands before it ends at the
    /// labels, in every shape and at both text sizes.
    #[gpui::test]
    fn everything_hangs_on_the_axis(cx: &mut TestAppContext) {
        for (width, text) in [(628., 13.), (628., 15.), (360., 13.), (360., 15.)] {
            let shape = EntryShape::for_width(px(width), px(text));
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(text));
                let column = parts(shape).w(px(width - 2. * shape.margin()));
                column.into_any_element()
            });
            let mut bounds = |name| cx.debug_bounds(name).expect("it is drawn");
            let column = bounds("column");
            let axis = bounds("fp-field-name").left();
            assert_eq!(bounds("fp-either-way").left(), axis, "{width} at {text}");
            assert_eq!(bounds("fp-doubt").left(), axis, "{width} at {text}");
            let what = bounds("fp-asked-what");
            assert_eq!(bounds("fp-asked-why").left(), what.left());
            let sign = bounds("fp-asked-sign");
            assert!(sign.right() < what.left());
            assert!((sign.center().y - what.center().y).abs() < px(1.));
            if shape.stacked() {
                assert_eq!(axis, column.left());
                assert_eq!(sign.left(), column.left());
            } else {
                assert_eq!(what.left(), axis, "{width} at {text}");
                let label = bounds("fp-label Not sure?");
                assert_eq!(label.right(), sign.right(), "{width} at {text}");
            }
            // The word of the verb ends or begins at the edge, not its box.
            let verb = bounds("fp-quiet-verb");
            let over = u(QuietVerb::PADDING).to_pixels(px(text));
            if shape.narrow() {
                assert!((verb.left() + over - axis).abs() < px(0.6));
                assert!(verb.top() >= bounds("fp-doubt").bottom() - px(8.));
            } else {
                assert!((verb.right() - over - column.right()).abs() < px(0.6));
            }
        }
    }

    /// The last word of a sentence is not alone on its line, and a number
    /// stands with what it counts.
    #[gpui::test]
    fn the_sentences_are_set_as_prose(cx: &mut TestAppContext) {
        const SAYS: &str = "Move 3 plants into their place";
        for room in (90..230).step_by(10) {
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(13.));
                let shape = EntryShape::of(EntryStep::Stacked);
                div()
                    .w(px(room as f32))
                    .child(WhyAsked::new("why", shape, SAYS, [SAYS.into()]))
                    .child(Doubt::new("doubt", shape, "Not sure?", [SAYS.into()]))
                    .into_any_element()
            });
            for (part, style, above) in [
                ("fp-asked-what", TextStyle::Headline, 0.),
                ("fp-asked-why", TextStyle::Callout, dimension::SPACE_2),
                ("fp-doubt", TextStyle::Callout, 0.),
            ] {
                let size = cx.debug_bounds(part).expect("it is drawn").size;
                let lines = (size.height - px(above)) / px(style.line_height());
                let expected =
                    cx.update(|window, _| lines_in(&SAYS.into(), style, size.width, window));
                assert_eq!(lines.round() as usize, expected, "{part} in {room}");
            }
        }
    }

    /// Where labels stand over their values, that of the first side is as far
    /// below the hairline as any other label, for notes too.
    #[gpui::test]
    fn the_first_side_keeps_its_distance(cx: &mut TestAppContext) {
        for (text, is_notes) in [(13., false), (13., true), (15., false), (15., true)] {
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(text));
                let shape = EntryShape::of(EntryStep::Stacked);
                let side = |name: &'static str| FieldLine::text(name, shape, name, "nora");
                let first = if is_notes {
                    let notes = NoteText::notes("Mac", shape, "Mac", "nora").close();
                    notes.into_any_element()
                } else {
                    side("Mac").close().into_any_element()
                };
                let alone = div().debug_selector(|| "alone".into());
                div()
                    .child(FieldName::new("name", shape, "User"))
                    .child(first)
                    .child(alone.child(side("Website")))
                    .into_any_element()
            });
            let mut bounds = |name| cx.debug_bounds(name).expect("it is drawn");
            let below = bounds("fp-label Mac").top() - bounds("fp-field-name").bottom();
            let hairline = px(1.);
            let usual = bounds("fp-label Website").top() - bounds("alone").top() - hairline;
            assert!((below - usual).abs() < px(0.1), "{below} and {usual}");
        }
    }

    /// The headings are found one below the other, and each sentence is read
    /// whole.
    #[gpui::test]
    fn the_parts_say_all_of_it(cx: &mut TestAppContext) {
        let said = heard::of(cx, |_, _| {
            parts(EntryShape::of(EntryStep::Full)).into_any_element()
        });
        let headings: Vec<_> = said
            .iter()
            .filter(|node| node.role == Role::Heading)
            .map(|node| (node.name.as_str(), node.level))
            .collect();
        assert_eq!(
            headings,
            [
                ("Two different passwords", Some(2)),
                ("Password", Some(3)),
                ("The same either way", Some(2)),
            ]
        );
        let texts: Vec<_> = said
            .iter()
            .filter(|node| node.role == Role::Label)
            .map(|node| node.value.as_str())
            .collect();
        assert_eq!(
            texts,
            [&*WHY.join(" "), "Not sure? Copy one and sign in with it."]
        );
    }
}
