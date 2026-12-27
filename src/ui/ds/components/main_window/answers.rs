//! The question a page puts, its two answers, and what becomes of the side
//! nobody takes.
//!
//! Neither answer is safer than the other, so both look the same: two
//! capsules of one size and color, and none of them is chosen for somebody.
//! Copper is for what the page leads to, never for an answer. A chosen answer
//! has a strong edge and no check mark, which would say that it is saved. The
//! one exception is a question where only one of the two loses something: then
//! that one is a word and no capsule.
//!
//! The labels are short, since the question stands over them. VoiceOver reads
//! the question as the name of the two and a whole sentence for each, with
//! what becomes of the other side after it. The left and the right arrow go
//! from one to the other and answer nothing.

use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, FocusHandle, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, RenderOnce, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, accesskit, div,
    prelude::FluentBuilder as _, px,
};

use super::super::button::PRESSED_OPACITY;
use super::EntryShape;
use super::axis::{Hairline, line};
use super::control::{Press, outside_ring};
use super::name::CutValue;
use super::nodes::spoken;
use super::prose::prose;
use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{MEDIUM, TextStyle, TextStyled as _, u};

/// The height of an answer in the small form of a page, in points.
const SMALL: f32 = 36.;

/// The room at each side of a label, in pixels at every text size: the ends
/// are round, and that is as far as they bend. With less, the two answers
/// stand below each other.
const SIDE: f32 = 13.;

/// Between two answers beside each other and below each other, in points.
const GAP: (f32, f32) = (dimension::SPACE_8, dimension::SPACE_6);

/// How wide the edge of an answer is, in pixels, and of the chosen one.
const EDGE: (f32, f32) = (1., 2.);

/// One of two answers.
pub struct Answer {
    press: Press,
    label: SharedString,
    chosen: bool,
    word: bool,
}

impl Answer {
    /// `label` is what stands on it, such as "From this Mac", and `name` what
    /// VoiceOver reads: "Keep the password from this Mac".
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        name: impl Into<SharedString>,
    ) -> Self {
        Self {
            press: Press::new(id, name),
            label: label.into(),
            chosen: false,
            word: false,
        }
    }

    /// The answer that was given. It can still be changed.
    pub fn chosen(mut self, chosen: bool) -> Self {
        self.chosen = chosen;
        self
    }

    /// Only a word, beside an answer that loses nothing.
    pub fn only_a_word(mut self) -> Self {
        self.word = true;
        self
    }

    pub fn focus_handle(mut self, focus: FocusHandle) -> Self {
        self.press = self.press.focus(Some(focus));
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.press.handler = Some(Rc::new(handler));
        self
    }
}

/// A question with its two answers.
#[derive(IntoElement)]
pub struct Answers {
    id: ElementId,
    shape: EntryShape,
    question: SharedString,
    two: [Answer; 2],
    waits: bool,
    fate: Vec<SharedString>,
    lost: bool,
}

impl Answers {
    pub fn new(
        id: impl Into<ElementId>,
        shape: EntryShape,
        question: impl Into<SharedString>,
        two: [Answer; 2],
    ) -> Self {
        Self {
            id: id.into(),
            shape,
            question: question.into(),
            two,
            waits: false,
            fate: Vec::new(),
            lost: false,
        }
    }

    /// The answers do not count yet: something was not on the screen so far.
    /// The sentence under them has to say so.
    pub fn wait(mut self, waits: bool) -> Self {
        self.waits = waits;
        self
    }

    /// What becomes of the other side, and then when all of it is saved. Each
    /// sentence keeps together where it fits a line.
    pub fn fate(mut self, sentences: impl IntoIterator<Item = SharedString>) -> Self {
        self.fate = sentences.into_iter().collect();
        self
    }

    /// The other side is gone after the answer, which the first sentence
    /// says. It has the sign for attention.
    pub fn loses(mut self, lost: bool) -> Self {
        self.lost = lost;
        self
    }

    /// What VoiceOver reads after each answer, and in the sentence itself.
    fn says(&self) -> Option<SharedString> {
        let says = self.fate.join(" ");
        if says.is_empty() {
            None
        } else if self.lost {
            Some(format!("{}, {says}", tr!("a11y.attention")).into())
        } else {
            Some(says.into())
        }
    }
}

impl RenderOnce for Answers {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let shape = self.shape;
        let small = shape.brief();
        let says = self.says();
        let question = prose(self.question.clone())
            .debug_selector(|| "fp-question".into())
            .w_full()
            .pb(u(if small { dimension::SPACE_8 } else { 10. }))
            .text_style(TextStyle::Headline);
        let pair = Pair {
            id: self.id.clone(),
            question: self.question,
            shape,
            height: if small {
                SMALL
            } else {
                dimension::HEIGHT_CAPSULE
            },
            two: self.two,
            waits: self.waits,
            says: says.clone(),
        };
        let sign = self.lost.then(|| {
            div().flex_none().child(
                glyph(FpIcon::StatusAttention, IconSize::Standard16)
                    .debug_selector(|| "fp-fate-sign".into())
                    .text_color(colors.status_attention_text.hsla),
            )
        });
        let lost = self.lost;
        let sentences = says.map(|says| {
            let sentences = self.fate.into_iter().enumerate().map(|(at, sentence)| {
                prose(sentence)
                    .min_w(px(0.))
                    .max_w_full()
                    .when(lost && at == 0, |this| {
                        this.text_color(colors.text_primary.hsla)
                    })
            });
            spoken(
                div()
                    .id((self.id, "fate"))
                    .debug_selector(|| "fp-fate".into())
                    .role(Role::Label)
                    .aria_value(says),
            )
            .flex()
            .flex_1()
            .min_w(px(0.))
            .flex_wrap()
            // As wide as a space, between two sentences in one line.
            .gap_x(u(3.5))
            .children(sentences)
        });
        // Without a column for labels the sign stands before the sentence.
        let (before, beside) = if shape.narrow() {
            (None, sign)
        } else {
            (sign, None)
        };
        let under = sentences.map(|sentences| {
            let value = div()
                .flex()
                .w_full()
                .gap(u(dimension::SPACE_8))
                .children(beside)
                .child(sentences);
            let above = if small { dimension::SPACE_8 } else { 10. };
            let line = if shape.narrow() {
                value.into_any_element()
            } else {
                line(shape, before, 0., value, Hairline::None, cx).into_any_element()
            };
            div()
                .pt(u(above))
                .text_style(TextStyle::Callout)
                .text_color(colors.text_secondary.hsla)
                .child(line)
        });
        let hangs = |value: Div| {
            if shape.narrow() {
                value.w_full()
            } else {
                line(shape, None, 0., value, Hairline::None, cx)
            }
        };
        div()
            .debug_selector(|| "fp-answers".into())
            .w_full()
            .child(hangs(
                div()
                    .child(question)
                    // The labels are measured in the style they are set in.
                    .child(div().text_style(TextStyle::Headline).child(pair)),
            ))
            .children(under)
    }
}

/// The two answers, beside each other or, without room for a label, below
/// each other.
#[derive(IntoElement)]
struct Pair {
    id: ElementId,
    question: SharedString,
    shape: EntryShape,
    height: f32,
    two: [Answer; 2],
    waits: bool,
    says: Option<SharedString>,
}

impl RenderOnce for Pair {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let style = window.text_style();
        let size = style.font_size.to_pixels(window.rem_size());
        let widest = self
            .two
            .iter()
            .map(|answer| {
                let run = style.to_run(answer.label.len());
                let text = window.text_system();
                text.shape_line(answer.label.clone(), size, &[run], None)
                    .width()
                    .ceil()
            })
            .fold(px(0.), |one, other| one.max(other));
        let half = self.shape.half(GAP.0, window.rem_size());
        let below = half.is_some_and(|half| widest + px(2. * SIDE) > half);

        let focus = self
            .two
            .each_mut()
            .map(|answer| answer.press.focus_or_own(window, cx));
        let mut at = 0;
        let two = self.two.map(|mut answer| {
            answer.press.description = self.says.clone();
            let place = at;
            at += 1;
            capsule(answer, place, self.height, self.waits, window, cx)
        });
        spoken(
            div()
                .id(self.id)
                .role(Role::Group)
                .aria_label(self.question),
        )
        .flex()
        .w_full()
        .map(|this| {
            if below {
                this.flex_col().gap(u(GAP.1))
            } else if half.is_some() {
                // The second ends where the column does.
                this.justify_between()
            } else {
                this.gap(u(GAP.0))
            }
        })
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            let to = match event.keystroke.key.as_str() {
                "left" => &focus[0],
                "right" => &focus[1],
                _ => return,
            };
            if !event.keystroke.modifiers.modified() {
                window.focus(to, cx);
                cx.stop_propagation();
            }
        })
        .children(two.map(|answer| {
            div()
                .flex()
                .min_w(px(0.))
                .map(|this| match half {
                    _ if below => this.w_full(),
                    Some(half) => this.flex_none().w(half),
                    None => this.flex_1(),
                })
                .child(answer)
        }))
    }
}

/// The first or the second answer as it is drawn, with its node.
fn capsule(
    answer: Answer,
    at: usize,
    height: f32,
    waits: bool,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let colors = cx.ds().colors;
    let Answer {
        press,
        label,
        chosen,
        word,
    } = answer;
    // One that waits is flat. The chosen one stays what it is.
    let flat = waits && !chosen;
    let ink = if flat {
        colors.text_secondary.hsla
    } else {
        colors.text_primary.hsla
    };
    let (edge, line) = if chosen {
        (EDGE.1, colors.text_primary.hsla)
    } else if flat {
        (EDGE.0, colors.border_separator.hsla)
    } else {
        (EDGE.0, colors.border_control.hsla)
    };
    let hover = if word {
        colors.bg_entry_hover.hsla
    } else {
        colors.bg_selected_unfocused.hsla
    };
    let body = div()
        .debug_selector(move || format!("fp-answer-{at}"))
        .relative()
        .flex()
        .w_full()
        .items_center()
        .justify_center()
        .h(u(height))
        .px(u(dimension::SPACE_8))
        .rounded_full()
        .text_color(ink)
        .when(word, |this| this.font_weight(MEDIUM))
        .when(!word && !flat, |this| this.bg(colors.bg_entry_hover.hsla))
        .when(!flat, |this| this.hover(move |style| style.bg(hover)))
        .child(CutValue::at_end(label))
        .when(!word || chosen, |this| {
            this.child(
                div()
                    .debug_selector(|| "fp-answer-edge".into())
                    .absolute()
                    .inset_0()
                    .rounded_full()
                    .border(px(edge))
                    .border_color(line),
            )
        });
    let (button, ringed) = press.make(body, window, cx);
    spoken(
        button
            .when(!flat, |this| {
                this.active(|style| style.opacity(PRESSED_OPACITY))
            })
            .aria_toggled(if chosen {
                accesskit::Toggled::True
            } else {
                accesskit::Toggled::False
            }),
    )
    .children(ringed.then(|| outside_ring(colors.focus_ring.hsla, None)))
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use gpui::{Bounds, Modifiers, Pixels, TestAppContext, VisualTestContext};

    use super::super::super::probe;
    use super::super::measure::lines_in;
    use super::super::nodes::heard;
    use super::*;

    const LABELS: [&str; 2] = ["From this Mac", "From iCloud Drive"];
    const FATE: [&str; 2] = [
        "The other one stays under Earlier versions.",
        "Your answer will be saved right away.",
    ];

    type Given = Rc<RefCell<Vec<usize>>>;

    fn answers(shape: EntryShape, labels: [&str; 2], given: &Given) -> Answers {
        let answer = |at: usize| {
            let given = given.clone();
            let name = [
                "Keep the password from this Mac",
                "Keep the one from iCloud",
            ][at];
            Answer::new(("answer", at), labels[at].to_string(), name)
                .on_click(move |_, _, _| given.borrow_mut().push(at))
        };
        Answers::new(
            "answers",
            shape,
            "Which password should stay?",
            [answer(0), answer(1)],
        )
        .fate(FATE.map(SharedString::from))
    }

    fn drawn<'a>(
        cx: &'a mut TestAppContext,
        (width, height, text): (f32, f32, f32),
        labels: [&'static str; 2],
        look: fn(Answers) -> Answers,
    ) -> (&'a mut VisualTestContext, Given) {
        let given = Given::default();
        let to = given.clone();
        let cx = probe::window(cx, move |window, _| {
            window.set_rem_size(px(text));
            let shape = EntryShape::for_width(px(width), px(text)).in_height(px(height), px(text));
            div()
                .debug_selector(|| "column".into())
                .w(px(width - 2. * shape.margin()))
                .child(look(answers(shape, labels, &to)))
                .into_any_element()
        });
        (cx, given)
    }

    /// Both answers, from the left or from the top.
    fn both(cx: &mut VisualTestContext) -> [Bounds<Pixels>; 2] {
        ["fp-answer-0", "fp-answer-1"].map(|at| cx.debug_bounds(at).expect("an answer"))
    }

    /// The two have one size, stand on the axis and end where the column
    /// does, to the pixel. In a narrow entry they take all of its width.
    #[gpui::test]
    fn neither_answer_is_larger(cx: &mut TestAppContext) {
        for (page, high, labels) in [
            ((628., 760., 13.), 44., LABELS),
            ((628., 600., 13.), 36., LABELS),
            ((628., 760., 15.), 44., LABELS),
            ((360., 760., 13.), 36., ["This Mac", "iCloud"]),
            ((411., 760., 15.), 36., ["This Mac", "iCloud"]),
        ] {
            let (cx, _) = drawn(cx, page, labels, |answers| answers);
            let [one, other] = both(cx);
            let column = cx.debug_bounds("column").expect("the column");
            let points = |points: f32| px(points * page.2 / 13.);
            assert_eq!(one.size, other.size, "{page:?}");
            assert!((one.size.height - points(high)).abs() < px(0.6), "{page:?}");
            assert_eq!(one.top(), other.top(), "{page:?}");
            assert!((other.left() - one.right() - points(8.)).abs() < px(0.6));
            assert_eq!(other.right(), column.right(), "{page:?}");
            let axis = if page.0 > 600. { points(120.) } else { px(0.) };
            assert!(
                (one.left() - column.left() - axis).abs() < px(0.6),
                "{page:?}"
            );
        }
    }

    /// The same at any width of the entry, whatever part of a pixel is left.
    #[gpui::test]
    fn no_width_makes_one_answer_larger(cx: &mut TestAppContext) {
        for width in 600..640 {
            for text in [13., 15.] {
                let page = (width as f32, 760., text);
                let (cx, _) = drawn(cx, page, LABELS, |answers| answers);
                let [one, other] = both(cx);
                assert_eq!(one.size, other.size, "{page:?}");
            }
        }
    }

    /// Two labels without room beside each other stand below each other, each
    /// as wide as both were.
    #[gpui::test]
    fn long_labels_stand_below_each_other(cx: &mut TestAppContext) {
        let long = ["Keep the entry", "Move it to the Trash of this vault"];
        let page = (360., 760., 13.);
        let (cx, _) = drawn(cx, page, long, |answers| answers);
        let [one, other] = both(cx);
        let column = cx.debug_bounds("column").expect("the column");
        assert_eq!(one.size, other.size);
        assert_eq!((one.left(), one.right()), (column.left(), column.right()));
        assert_eq!(other.top() - one.bottom(), px(GAP.1));
    }

    /// The last word of the question and of what is under it is not alone on
    /// its line, and a number stands with what it counts.
    #[gpui::test]
    fn the_sentences_are_set_as_prose(cx: &mut TestAppContext) {
        const SAYS: &str = "Move 3 plants into their place";
        for width in (140..280).step_by(10) {
            let page = (width as f32, 760., 13.);
            let (cx, _) = drawn(cx, page, ["Yes", "No"], |mut answers| {
                answers.question = SAYS.into();
                answers.fate([SAYS.into()])
            });
            for (part, style, below) in [
                ("fp-question", TextStyle::Headline, dimension::SPACE_8),
                ("fp-fate", TextStyle::Callout, 0.),
            ] {
                let size = cx.debug_bounds(part).expect("it is drawn").size;
                let lines = (size.height - px(below)) / px(style.line_height());
                let expected =
                    cx.update(|window, _| lines_in(&SAYS.into(), style, size.width, window));
                assert_eq!(lines.round() as usize, expected, "{part} in {width}");
            }
        }
    }

    /// VoiceOver reads the question as the name of the two, a whole sentence
    /// for each, whether it was chosen, and what becomes of the other side.
    #[gpui::test]
    fn the_answers_say_what_they_do(cx: &mut TestAppContext) {
        let (cx, _) = drawn(cx, (628., 760., 13.), LABELS, |mut answers| {
            answers.two[1].chosen = true;
            answers.loses(true)
        });
        let said = heard::again(cx);
        let group = said.iter().find(|node| node.role == Role::Group);
        assert_eq!(group.expect("a group").name, "Which password should stay?");
        let buttons: Vec<_> = said.iter().filter(|node| node.pressable).collect();
        assert_eq!(buttons.len(), 2);
        assert_eq!(buttons[0].name, "Keep the password from this Mac");
        let on = |on| {
            if on {
                accesskit::Toggled::True
            } else {
                accesskit::Toggled::False
            }
        };
        for (button, chosen) in buttons.iter().zip([false, true]) {
            assert_eq!(button.toggled, Some(on(chosen)));
            assert!(button.description.starts_with("Attention, The other one"));
            assert!(button.description.ends_with(FATE[1]));
        }
        let fate = said.iter().find(|node| node.role == Role::Label);
        assert_eq!(fate.expect("the sentence").value, buttons[0].description);
        assert!(cx.debug_bounds("fp-fate-sign").is_some());
    }

    /// Left and right go from one answer to the other and answer nothing;
    /// Space and a click do.
    #[gpui::test]
    fn an_arrow_answers_nothing(cx: &mut TestAppContext) {
        let (cx, given) = drawn(cx, (628., 760., 13.), LABELS, |answers| answers);
        cx.update(|window, cx| window.focus_next(cx));
        cx.simulate_keystrokes("right");
        assert!(given.borrow().is_empty());
        heard::press(cx, "space");
        assert_eq!(*given.borrow(), [1]);
        cx.simulate_keystrokes("right left");
        heard::press(cx, "space");
        assert_eq!(*given.borrow(), [1, 0]);
        let [_, other] = both(cx);
        cx.simulate_click(other.center(), Modifiers::default());
        assert_eq!(*given.borrow(), [1, 0, 1]);
    }

    /// They stand below each other only without that much room at the sides of
    /// a label, and a chosen one needs no more of it than before.
    #[gpui::test]
    fn an_answer_moves_neither_of_them(cx: &mut TestAppContext) {
        let mut beside = Vec::new();
        for (width, text) in (300..=420).step_by(4).flat_map(|at| [(at, 13.), (at, 15.)]) {
            let look = (width as f32, 760., text);
            let answered: [fn(Answers) -> Answers; 2] = [
                |answers| answers,
                |mut answers| {
                    answers.two[1].chosen = true;
                    answers
                },
            ];
            let [open, chosen] = answered.map(|answered| {
                let (cx, _) = drawn(cx, look, LABELS, answered);
                both(cx)
            });
            assert_eq!(open, chosen, "{look:?}");
            let [one, other] = open;
            beside.push((width, one.top() == other.top()));
        }
        // Both ways of standing are among these widths.
        assert!(beside.iter().any(|(_, beside)| *beside));
        assert!(beside.iter().any(|(_, beside)| !beside));
    }

    /// The edges say how an answer stands: one line around each, a strong one
    /// around the chosen one, none around a word. No edge changes a size.
    #[gpui::test]
    fn the_edge_shows_how_an_answer_stands(cx: &mut TestAppContext) {
        type Look = (&'static str, fn(Answers) -> Answers, [f32; 2]);
        let looks: [Look; 4] = [
            ("open", |answers| answers, [1., 1.]),
            (
                "chosen",
                |mut answers| {
                    answers.two[0].chosen = true;
                    answers
                },
                [2., 1.],
            ),
            ("waiting", |answers| answers.wait(true), [1., 1.]),
            (
                "a word",
                |mut answers| {
                    answers.two[1].word = true;
                    answers
                },
                [1., 0.],
            ),
        ];
        let mut sizes = Vec::new();
        for (state, look, expected) in looks {
            let (cx, _) = drawn(cx, (628., 760., 13.), LABELS, look);
            let two = both(cx);
            sizes.push(two.map(|one| one.size));
            let edges = two.map(|one| {
                cx.update(|window, _| {
                    let scale = window.scale_factor();
                    let quads = window.painted_quads();
                    let here = quads.iter().filter(|quad| {
                        px(quad.bounds.origin.x.0 / scale) == one.left()
                            && px(quad.bounds.size.width.0 / scale) == one.size.width
                    });
                    here.map(|quad| quad.border_widths.top.0 / scale)
                        .fold(0., f32::max)
                })
            });
            assert_eq!(edges, expected, "{state}");
        }
        assert!(sizes.iter().all(|size| *size == sizes[0]));
    }
}
