//! The words of the editor that are pressed: one that opens a list, and the
//! line of what else an entry can have.
//!
//! A word stands on the axis like any other text. Its surface shows under the
//! pointer and while its list is open, and reaches 6 around it.

use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, Role, SharedString, Stateful, StatefulInteractiveElement as _,
    Styled as _, Window, div, prelude::FluentBuilder as _, px,
};

use super::super::AccessibilityId;
use super::super::button::{ClickHandler, PRESSED_OPACITY};
use super::EntryShape;
use super::axis::label;
use super::control::{Press, Tool, outside_ring};
use super::drop_list::cover;
use super::editor::{Change, edit_line, label_words};
use super::mark::VaultMark;
use super::name::FadingName;
use super::nodes::spoken;
use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{MEDIUM, TextStyle, TextStyled as _, u};

/// How far the surface of a word reaches beyond it, in points.
const AROUND: f32 = dimension::SPACE_6;

/// The height of a word and of one in the line of what can be added, in
/// points.
const WORD: f32 = 22.;
const ADDED: f32 = 24.;

/// The group a word makes for its text, which fades on another color under
/// the pointer.
const GROUP: &str = "fp-word";

/// A word that is pressed.
pub(super) struct Word {
    pub press: Press,
    pub words: SharedString,
    pub mark: Option<VaultMark>,
    pub change: Change,
    /// Whether the list under it is open. Without one the word opens none.
    pub open: Option<bool>,
    pub ringed: bool,
    pub style: TextStyle,
    pub height: f32,
    /// Stands out from the text around it by its weight.
    pub medium: bool,
}

impl Word {
    /// `name` is what VoiceOver reads for it, `words` what it shows.
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        words: impl Into<SharedString>,
    ) -> Self {
        Self {
            press: Press::new(id, name),
            words: words.into(),
            mark: None,
            change: Change::None,
            open: None,
            ringed: false,
            style: TextStyle::Body,
            height: WORD,
            medium: false,
        }
    }

    fn build(mut self, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        let colors = cx.ds().colors;
        let hover = colors.bg_entry_hover.hsla;
        let open = self.open == Some(true);
        let changed = self.change.is_some();
        self.press.description = self.change.description();
        let ink = if open || changed {
            colors.text_primary.hsla
        } else {
            colors.text_secondary.hsla
        };
        let over = colors.text_primary.hsla;
        let surface = if open { hover } else { colors.bg_entry.hsla };
        let body = div()
            .debug_selector(|| "fp-word".into())
            .group(GROUP)
            .relative()
            .flex()
            .min_w(px(0.))
            .items_center()
            .gap(u(5.))
            .h(u(self.height))
            .px(u(AROUND))
            .rounded(px(dimension::RADIUS_SM))
            // At rest it has none, or it would cover the ring of the word over
            // it: the lines of the head are close.
            .when(open, |this| this.bg(hover))
            .text_style(self.style)
            .text_color(ink)
            .when(changed || self.medium, |this| this.font_weight(MEDIUM))
            .hover(move |style| style.bg(hover).text_color(over))
            .children(
                self.mark
                    .map(|mark| div().flex_none().pr(u(dimension::SPACE_2)).child(mark)),
            )
            .child(
                div()
                    .flex()
                    .min_w(px(0.))
                    .child(FadingName::new(self.words, surface).hover(GROUP, hover)),
            )
            .children(self.open.map(|_| {
                glyph(FpIcon::ChevronDown, IconSize::Chip12)
                    .flex_none()
                    .text_color(colors.text_tertiary.hsla)
            }));
        let (word, ringed) = self.press.make(body, window, cx);
        spoken(
            word.active(|style| style.opacity(PRESSED_OPACITY))
                .when_some(self.open, |this, open| this.aria_expanded(open)),
        )
        .children((ringed || self.ringed).then(|| close_ring(colors.focus_ring.hsla)))
        .children(open.then(cover))
    }

    /// The word with its text on the left edge of what it stands in, and the
    /// arrow that takes its change back behind it.
    pub fn with_undo(self, window: &mut Window, cx: &mut App) -> Div {
        let id = self.press.id.clone();
        let undo = self.change.tool(&id, &self.press.name);
        div()
            .flex()
            .min_w(px(0.))
            .max_w_full()
            .items_center()
            .child(
                div()
                    .flex()
                    .min_w(px(0.))
                    .mx(u(-AROUND))
                    .child(self.build(window, cx)),
            )
            .children(undo.map(small_tool))
    }

    /// The word alone, in a line of words.
    pub fn alone(self, window: &mut Window, cx: &mut App) -> Div {
        div()
            .flex()
            .min_w(px(0.))
            .max_w_full()
            .mx(u(-AROUND))
            .child(self.build(window, cx))
    }
}

/// The focus ring of a word, without the usual gap: with it, the ring would
/// touch the letters of the line above.
fn close_ring(color: Hsla) -> Div {
    let gap = px(dimension::FOCUS_GAP);
    let radius = dimension::RADIUS_SM - dimension::FOCUS_GAP;
    div()
        .absolute()
        .top(gap)
        .left(gap)
        .right(gap)
        .bottom(gap)
        .child(outside_ring(color, Some(radius)))
}

/// The arrow behind a word, which is lower than a tool in a field.
fn small_tool(tool: Tool) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(u(WORD))
        .ml(u(9.))
        .child(tool.in_field())
}

/// The line of what else the entry can have. A press puts the field in its
/// place, and the word leaves the line.
#[derive(IntoElement)]
pub struct AddLine {
    id: ElementId,
    shape: EntryShape,
    words: Vec<(SharedString, ClickHandler, Option<AccessibilityId>)>,
}

impl AddLine {
    pub fn new(id: impl Into<ElementId>, shape: EntryShape) -> Self {
        Self {
            id: id.into(),
            shape,
            words: Vec::new(),
        }
    }

    /// One thing to add: "One-time code".
    pub fn word(
        mut self,
        words: impl Into<SharedString>,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.words.push((words.into(), Rc::new(handler), None));
        self
    }

    /// The id of the last word for UI tests.
    pub fn accessibility_id(mut self, id: AccessibilityId) -> Self {
        if let Some((_, _, slot)) = self.words.last_mut() {
            *slot = Some(id);
        }
        self
    }
}

impl RenderOnce for AddLine {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let shape = self.shape;
        let title = tr!("main.edit.add");
        let words: Vec<AnyElement> = self
            .words
            .into_iter()
            .map(|(words, handler, id)| {
                // "Add" stands before all of them, and somebody who hears one
                // word hears it, too.
                let name = tr!("main.edit.add_one", field = words);
                // Not its place: the next word would have the focus of one
                // that left the line.
                let mut word = Word::new((self.id.clone(), words.clone()), name, words);
                word.press = word.press.handler(Some(handler));
                word.press.accessibility_id = id;
                word.height = ADDED;
                word.medium = true;
                word.alone(window, cx).into_any_element()
            })
            .collect();
        let value = spoken(
            div()
                .id(self.id)
                .role(Role::Group)
                .aria_label(title.clone()),
        )
        .debug_selector(|| "fp-edit-adds".into())
        .flex()
        .flex_wrap()
        .pt(u(dimension::SPACE_6 + 1.))
        .gap_y(u(dimension::SPACE_4))
        .gap_x(u(18.))
        .children(words);
        let label = label_words(label(shape, title), false, cx.ds().colors);
        edit_line(shape, Some(label), 11., div().child(value), cx)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use gpui::{Modifiers, TestAppContext};

    use super::super::super::probe;
    use super::super::nodes::heard;
    use super::*;

    fn nothing(_: &ClickEvent, _: &mut Window, _: &mut App) {}

    /// The lines of the head are closer than a ring is wide, so a word covers
    /// nothing around it until its list is open.
    #[gpui::test]
    fn a_word_at_rest_has_no_surface(cx: &mut TestAppContext) {
        let surfaces = [None, Some(false), Some(true)].map(|open| {
            let cx = probe::window(cx, move |window, cx| {
                let mut word = Word::new("word", "Kind", "Web login");
                word.open = open;
                div()
                    .p(px(20.))
                    .child(word.alone(window, cx))
                    .into_any_element()
            });
            let word = cx.debug_bounds("fp-word").expect("the word");
            let mut quads = cx.update(|window, _| window.painted_quads());
            // GPUI paints the middle and the edges of one surface apart.
            quads.dedup_by_key(|quad| quad.bounds);
            let scale = cx.update(|window, _| window.scale_factor());
            quads
                .iter()
                .filter(|quad| quad.bounds == word.scale(scale))
                .count()
        });
        assert_eq!(surfaces, [0, 0, 1]);
    }

    /// Its ring keeps clear of the letters in the line over it.
    #[gpui::test]
    fn the_ring_of_a_word_lies_close(cx: &mut TestAppContext) {
        let cx = probe::window(cx, |window, cx| {
            let mut word = Word::new("word", "Kind", "Web login");
            word.ringed = true;
            div()
                .p(px(20.))
                .child(word.alone(window, cx))
                .into_any_element()
        });
        let word = cx.debug_bounds("fp-word").expect("the word");
        let ring = cx.debug_bounds("fp-focus-ring").expect("the ring");
        assert_eq!(ring, word.dilate(px(dimension::FOCUS_WIDTH)));
    }

    /// A word says what it opens and whether that is open, and that it is not
    /// what is saved; the arrow behind it takes that back.
    #[gpui::test]
    fn a_word_says_its_state(cx: &mut TestAppContext) {
        let said = heard::of(cx, |window, cx| {
            let word = |id: &'static str| {
                let mut word = Word::new(id, "Kind, Web login", "Web login");
                word.press = word.press.handler(Some(Rc::new(nothing)));
                word
            };
            let mut shut = word("shut");
            shut.open = Some(false);
            let mut open = word("open");
            open.open = Some(true);
            open.change = Change::undo(nothing);
            div()
                .child(word("plain").alone(window, cx))
                .child(shut.with_undo(window, cx))
                .child(open.with_undo(window, cx))
                .into_any_element()
        });
        let seen: Vec<_> = said
            .iter()
            .map(|node| (&*node.name, &*node.description, node.expanded))
            .collect();
        assert_eq!(
            seen,
            [
                ("Kind, Web login", "", None),
                ("Kind, Web login", "", Some(false)),
                ("Kind, Web login", "changed", Some(true)),
                ("Take this change back: Kind, Web login", "", None),
            ]
        );
        assert!(said.iter().all(|node| node.role == Role::Button));
    }

    /// Everything that can be added is a button with the whole sentence as its
    /// name, and a press runs its own handler. The words go on in the next line
    /// and stay whole.
    #[gpui::test]
    fn what_can_be_added(cx: &mut TestAppContext) {
        const WORDS: [&str; 5] = [
            "One-time code",
            "Valid until",
            "Tags",
            "Custom field",
            "File",
        ];
        fn line(shape: EntryShape, pressed: &Rc<RefCell<Vec<usize>>>) -> AddLine {
            let line = AddLine::new("add", shape);
            WORDS
                .into_iter()
                .enumerate()
                .fold(line, |line, (at, word)| {
                    let pressed = pressed.clone();
                    line.word(word, move |_, _, _| pressed.borrow_mut().push(at))
                })
        }
        let pressed = Rc::new(RefCell::new(Vec::new()));
        let kept = pressed.clone();
        let said = heard::of(cx, move |_, _| {
            line(EntryShape::default(), &kept).into_any_element()
        });
        assert_eq!(
            heard::names(&said),
            [
                "Add: One-time code",
                "Add: Valid until",
                "Add: Tags",
                "Add: Custom field",
                "Add: File",
                // The group around them is built last.
                "Add",
            ]
        );
        assert_eq!(said[5].role, Role::Group);
        assert!(said[..5].iter().all(|node| node.pressable));

        let mut heights = Vec::new();
        for width in [628., 400.] {
            let kept = pressed.clone();
            let shape = EntryShape::for_width(px(width), px(13.));
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(13.));
                div()
                    .debug_selector(|| "whole".into())
                    .w(px(width - 2. * shape.margin()))
                    .child(line(shape, &kept))
                    .into_any_element()
            });
            let whole = cx.debug_bounds("whole").expect("the line");
            let last = cx.debug_bounds("fp-word").expect("the last word");
            assert!(last.right() <= whole.right() + px(AROUND), "{width}");
            assert_eq!(cx.debug_bounds("fp-name-fade"), None, "nothing is cut");
            heights.push(whole.size.height);
            cx.simulate_click(last.center(), Modifiers::default());
        }
        assert!(heights[1] > heights[0], "{heights:?}");
        assert_eq!(*pressed.borrow(), [4, 4]);
    }

    /// A word that leaves the line takes its focus with it. The one that moves
    /// up has its own.
    #[gpui::test]
    fn the_next_word_does_not_get_the_focus(cx: &mut TestAppContext) {
        let added = Rc::new(RefCell::new(Vec::new()));
        let kept = added.clone();
        let cx = probe::window(cx, move |_, _| {
            let mut line = AddLine::new("add", EntryShape::default());
            for word in ["One-time code", "Web address", "File"] {
                let is_there = kept.borrow().contains(&word);
                if !is_there {
                    let kept = kept.clone();
                    line = line.word(word, move |_, _, _| kept.borrow_mut().push(word));
                }
            }
            line.into_any_element()
        });
        cx.update(|window, cx| window.focus_next(cx));
        for _ in 0..2 {
            heard::press(cx, "enter");
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
        }
        assert_eq!(*added.borrow(), ["One-time code"]);
    }

    /// The surface of a word reaches around it, so its text stands on the axis
    /// and does not move when it is pressed.
    #[gpui::test]
    fn a_word_stands_on_the_axis(cx: &mut TestAppContext) {
        let cx = probe::window(cx, |window, cx| {
            let mut word = Word::new("word", "Kind", "Web login");
            word.open = Some(true);
            div()
                .p(px(40.))
                .child(word.with_undo(window, cx))
                .into_any_element()
        });
        let text = cx.debug_bounds("fp-name-text").expect("the text");
        assert!((text.left() - px(40.)).abs() < px(0.5), "{text:?}");
    }
}
