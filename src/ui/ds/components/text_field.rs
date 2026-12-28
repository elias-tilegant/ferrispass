//! The text field: the GPUI Kit's input at the design's size, with its
//! label above it and, when something is wrong, a sentence below it.
//!
//! The Kit input keeps what is hard to get right (editing, selection, input
//! methods, the context menu). This wrapper changes four things about it:
//!
//! - Its height and text size. Kit Medium is 26 high at text size 13 and
//!   writes 11.4 px; the field is 28 high and writes `Body` at 13, and both
//!   grow with the larger text size.
//! - Its name. Without one, the Kit names a field after its placeholder, and
//!   macOS then reads the placeholder as name and value at once. The field's
//!   name is always its label.
//! - Its edge, which turns carmine with an error.
//! - Its focus ring. The Kit tints the edge and lays a 3 px band at half
//!   opacity around it, without a gap; the field turns that off and shows
//!   the ring of every component instead, for focus from the keyboard.
//!
//! The lock screen asks for one secret and nothing else. Its field is a
//! [`CapsuleField`], the frame around an input that holds a secret, with the
//! button inside and its sentences below, each a [`field_note`].

use gpui::{
    AnyElement, App, Div, ElementId, Entity, Focusable as _, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, RenderOnce, Role, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::input::{Input, InputState};
use gpui_component::{FocusableExt as _, Icon, IconName};

use super::focus_ring::{Outline, focus_ring, keyboard_focus_ring};
use super::main_window::{prose, tip};
use super::{AccessibilityId, Button, ButtonSize, InputKeys as _, OneLine};
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::motion::Shake;
use crate::ui::ds::tokens::{ColorSet, dimension};
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// Size of the glyph before an error sentence, in points.
const ERROR_GLYPH: f32 = 12.0;

/// A labelled text field. The text lives in the Kit's `InputState`, which the
/// screen owns.
#[derive(IntoElement)]
pub struct TextField {
    id: ElementId,
    state: Entity<InputState>,
    label: SharedString,
    error: Option<SharedString>,
    disabled: bool,
    always_ringed: bool,
    accessibility_id: Option<AccessibilityId>,
}

impl TextField {
    /// `label` stands above the field and is its name for VoiceOver.
    /// Panics if it is empty.
    pub fn new(
        id: impl Into<ElementId>,
        state: &Entity<InputState>,
        label: impl Into<SharedString>,
    ) -> Self {
        let label = label.into();
        assert!(!label.is_empty(), "a text field needs a name");
        Self {
            id: id.into(),
            state: state.clone(),
            label,
            error: None,
            disabled: false,
            always_ringed: false,
            accessibility_id: None,
        }
    }

    /// A sentence under the field that says what is wrong and what to do.
    ///
    /// It wraps at the field's width. GPUI measures text as one long line, so
    /// a `flex_1` wrapper around the field needs `min_w_0` as well, or the
    /// sentence widens the wrapper.
    pub fn error(mut self, sentence: impl Into<SharedString>) -> Self {
        self.error = Some(sentence.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Shows the focus ring whenever the field has focus, not only after a
    /// key press. For a window that opens to be typed into.
    pub fn ring_while_focused(mut self) -> Self {
        self.always_ringed = true;
        self
    }

    pub fn accessibility_id(mut self, id: AccessibilityId) -> Self {
        self.accessibility_id = Some(id);
        self
    }

    /// The Kit input, sized, named and colored for this field.
    pub(in crate::ui::ds) fn input(&self, cx: &App) -> Input {
        let colors = cx.ds().colors;
        let edge = if self.error.is_some() {
            colors.field_border_error
        } else {
            colors.field_border
        };
        let input = Input::new(&self.state)
            .id((self.id.clone(), "input"))
            .aria_label(self.label.clone())
            .disabled(self.disabled)
            .focus_ring(false)
            .when_some(self.accessibility_id.as_ref(), |input, id| {
                id.apply_to_input(input)
            });
        // `Input::h` sets the height of a multi-line field only; the style
        // sets it for this one.
        Styled::h(input, u(dimension::HEIGHT_CONTROL))
            .rounded(px(dimension::RADIUS_MD))
            .border_color(edge.hsla)
            .bg(colors.field_bg.hsla)
            .text_style(TextStyle::Body)
    }
}

impl RenderOnce for TextField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let input = self.input(cx);
        let focused = !self.disabled && self.state.focus_handle(cx).is_focused(window);
        let ring = if self.always_ringed {
            focused.then(|| focus_ring(Outline::Rounded, cx))
        } else {
            keyboard_focus_ring(focused, Outline::Rounded, window, cx)
        };
        div()
            .flex()
            .flex_col()
            .w_full()
            .min_w_0()
            .gap(u(dimension::SPACE_4))
            .child(
                div()
                    .text_style(TextStyle::Callout)
                    .text_color(colors.text_secondary.hsla)
                    .child(self.label),
            )
            .child(
                div()
                    .debug_selector(|| "fp-text-field-input".into())
                    .keys_of_one_line(&self.state, OneLine::Words)
                    .relative()
                    .child(input)
                    .children(ring),
            )
            .when_some(self.error, |this, sentence| {
                this.child(error_line(self.id, sentence, cx))
            })
    }
}

/// `words` for a field somebody opens to type into. The caret stands where the
/// text begins and is as wide as the room a letter has on its left, so the
/// words begin a thin space later and the caret stands before them.
pub fn after_the_caret(words: impl AsRef<str>) -> SharedString {
    format!("\u{2009}{}", words.as_ref()).into()
}

/// Space around the button inside the capsule field, in points: the button's
/// corners follow the field's.
const CAPSULE_GAP: f32 = (dimension::HEIGHT_CAPSULE - dimension::HEIGHT_CONTROL_LG) / 2.0;

/// A field in the shape of the capsule button, with the button that sends it
/// inside: the master password on the lock screen. It frames an input the
/// caller brings, which has neither an edge nor a ring of its own.
///
/// The input keeps its own name; the frame writes no node.
#[derive(IntoElement)]
pub struct CapsuleField {
    input: AnyElement,
    focused: bool,
    error: bool,
    shake: Option<Shake>,
    action: Option<Button>,
}

impl CapsuleField {
    pub fn new(input: impl IntoElement) -> Self {
        Self {
            input: input.into_any_element(),
            focused: false,
            error: false,
            shake: None,
            action: None,
        }
    }

    /// Whether the input has focus. The ring shows then, however the focus
    /// came: the lock screen opens to be typed into.
    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    /// Turns the edge carmine. The sentence that says why goes below the
    /// field, as a [`field_note`].
    pub fn error(mut self, error: bool) -> Self {
        self.error = error;
        self
    }

    /// The shake the field is in, if any. It moves the field, not what
    /// stands around it.
    pub fn shake(mut self, shake: Option<Shake>) -> Self {
        self.shake = shake;
        self
    }

    /// The button that sends the field, at its right end.
    pub fn action(mut self, button: Button) -> Self {
        self.action = Some(button.size(ButtonSize::Capsule32));
        self
    }
}

impl RenderOnce for CapsuleField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // Nothing moves in a window that is not in front.
        let offset = self
            .shake
            .filter(|_| window.is_window_active())
            .and_then(|shake| shake.offset(cx));
        if offset.is_some() {
            window.request_animation_frame();
        }
        let colors = cx.ds().colors;
        let edge = if self.error {
            colors.field_border_error
        } else if self.focused {
            colors.focus_ring
        } else {
            colors.field_border
        };
        let has_action = self.action.is_some();
        // The edge is inside the height, so what follows is one pixel in.
        let frame = div()
            .flex()
            .items_center()
            .gap(u(dimension::SPACE_8))
            .w_full()
            .h(u(dimension::HEIGHT_CAPSULE))
            .pl(u(dimension::SPACE_16))
            .pr(u(if has_action {
                CAPSULE_GAP - 1.0
            } else {
                dimension::SPACE_12
            }))
            .rounded_full()
            .border_1()
            .border_color(edge.hsla)
            .bg(colors.field_bg.hsla)
            .child(div().flex_1().min_w_0().child(self.input))
            .children(self.action);
        // The edge itself is the ring: twice as thick, inward, and in the
        // color of an error while there is one.
        let ring = self.focused.then(|| {
            div()
                .debug_selector(|| "fp-focus-ring".into())
                .absolute()
                .inset_0()
                .border(px(dimension::FOCUS_WIDTH))
                .border_color(edge.hsla)
                .rounded_full()
        });
        div()
            .debug_selector(|| "fp-capsule-field".into())
            .relative()
            .when_some(offset, |this, offset| this.left(u(offset)))
            .flex_none()
            .w_full()
            .child(frame)
            .children(ring)
    }
}

/// What a sentence below a field is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteTone {
    /// What went wrong.
    Error,
    /// Why something went wrong that a title has named already, and what helps.
    /// It has the glyph of an error and is read like any other text.
    Reason,
    /// What to look out for while typing, such as Caps Lock.
    Attention,
    /// What may help. It has no glyph, so it stays behind the other two.
    Hint,
}

impl NoteTone {
    fn glyph(self) -> Option<Icon> {
        match self {
            Self::Error | Self::Reason => Some(Icon::new(IconName::CircleX)),
            Self::Attention => Some(Icon::new(FpIcon::StatusAttention)),
            Self::Hint => None,
        }
    }

    fn color(self, colors: &ColorSet) -> Hsla {
        match self {
            Self::Reason => colors.text_primary.hsla,
            Self::Error => colors.status_danger_text.hsla,
            Self::Attention => colors.status_attention_text.hsla,
            Self::Hint => colors.text_secondary.hsla,
        }
    }
}

/// A sentence below a field that is drawn without a [`TextField`], as the
/// text field draws its own error.
pub fn field_note(
    id: impl Into<ElementId>,
    tone: NoteTone,
    sentence: impl Into<SharedString>,
    cx: &App,
) -> impl IntoElement {
    note_line(id.into(), tone, sentence.into(), cx)
}

/// Something that goes with what is typed into the field, such as a file, in
/// line with the sentences there. It takes one line, however long its name is,
/// and its tooltip says where it lies.
pub fn field_extra(
    id: impl Into<ElementId>,
    icon: FpIcon,
    words: impl Into<SharedString>,
    place: impl Into<SharedString>,
    cx: &App,
) -> Stateful<Div> {
    let words = words.into();
    let icon = glyph(icon, IconSize::Chip12).text_color(NoteTone::Hint.color(cx.ds().colors));
    note_row(id.into(), NoteTone::Hint, words.clone(), cx)
        .child(sign_box().child(icon))
        .child(div().flex_1().min_w_0().truncate().child(words))
        .tooltip(tip(place.into()))
}

/// A field with buttons inside, and its sentences below. VoiceOver reads the
/// sentences before the field: after it they would come behind the buttons,
/// where nobody who has just heard the field looks for them.
pub fn field_with_notes(field: impl IntoElement, notes: Option<impl IntoElement>) -> Div {
    div()
        .flex()
        .flex_col_reverse()
        .flex_none()
        .children(notes)
        .child(field)
}

/// The sentence under a field with an error. The Kit input takes no
/// description, so the sentence is a node of its own, which VoiceOver
/// reaches right after the field.
fn error_line(field: ElementId, sentence: SharedString, cx: &App) -> Stateful<Div> {
    note_line((field, "error").into(), NoteTone::Error, sentence, cx)
}

/// What stands before the first line, for those that have a sign.
fn sign(tone: NoteTone, colors: &ColorSet) -> Option<Div> {
    let color = match tone {
        // Under a title that has the news, only the sign is red.
        NoteTone::Reason => NoteTone::Error.color(colors),
        _ => tone.color(colors),
    };
    let glyph = tone.glyph()?;
    let sign = div().debug_selector(|| "fp-text-field-error-glyph".into());
    // The glyph has the color of the text around it.
    Some(sign.text_color(color).child(glyph.size(u(ERROR_GLYPH))))
}

fn note_line(id: ElementId, tone: NoteTone, sentence: SharedString, cx: &App) -> Stateful<Div> {
    let sign = sign(tone, cx.ds().colors);
    note_row(id, tone, sentence.clone(), cx)
        .child(sign_box().children(sign))
        // Without a minimum of zero, a flex item is as wide as its longest
        // line and a long sentence runs out of the field.
        .child(prose(sentence).flex_1().min_w_0())
}

/// The row of a sentence, before what is in it.
fn note_row(id: ElementId, tone: NoteTone, says: SharedString, cx: &App) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(|| "fp-text-field-error".into())
        .role(Role::Label)
        .aria_value(says)
        .flex()
        .items_start()
        .gap(u(dimension::SPACE_4))
        .text_style(TextStyle::Callout)
        .text_color(tone.color(cx.ds().colors))
}

/// The room of the glyph: as high as a line, so it stays with the first one,
/// and as wide as a glyph without one, so sentences line up.
fn sign_box() -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .w(u(ERROR_GLYPH))
        .h(u(TextStyle::Callout.line_height()))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui::{
        AppContext as _, Bounds, EntityInputHandler as _, Font, Hsla, Pixels, TestAppContext,
        TextRun, VisualTestContext, font,
    };

    use super::super::{Button, probe};
    use super::*;
    use crate::app::settings::ThemeChoice;
    use crate::ui::ds::tokens::{LIGHT, TEXT_SIZE_LARGE, TEXT_SIZE_STANDARD};
    use crate::ui::ds::{self, A11yPrefs, Appearance};

    fn text(value: &'static str) -> SharedString {
        SharedString::new_static(value)
    }

    fn apply_text_size(cx: &mut TestAppContext, text_size: f32) {
        cx.update(|cx| {
            gpui_component::init(cx);
            ds::apply(
                cx,
                Appearance {
                    choice: ThemeChoice::Light,
                    prefs: A11yPrefs::default(),
                    text_size,
                },
            );
        });
    }

    /// The height of the field's input in a window at `text_size`.
    fn input_height(cx: &mut TestAppContext, text_size: f32) -> f32 {
        apply_text_size(cx, text_size);
        let cx = probe::window(cx, |window, cx| {
            let state = cx.new(|cx| InputState::new(window, cx));
            TextField::new("server", &state, text("Server")).into_any_element()
        });
        let bounds = cx.debug_bounds("fp-text-field-input").expect("the input");
        f32::from(bounds.size.height)
    }

    #[gpui::test]
    #[should_panic(expected = "a text field needs a name")]
    fn a_text_field_needs_a_name_in_every_build(cx: &mut TestAppContext) {
        probe::in_frame(cx, |window, cx| {
            let state = cx.new(|cx| InputState::new(window, cx));
            let _ = TextField::new("unnamed", &state, SharedString::default());
        });
    }

    #[gpui::test]
    fn text_field_is_28_high_at_13_and_32_at_15(cx: &mut TestAppContext) {
        assert_eq!(input_height(cx, TEXT_SIZE_STANDARD), 28.0);
        // 28 points at 13 are 32.3 at 15: the field grows with the text.
        // Layout snaps to device pixels, half a point at the test's scale.
        let large = input_height(cx, TEXT_SIZE_LARGE);
        let expected = 28.0 * TEXT_SIZE_LARGE / TEXT_SIZE_STANDARD;
        assert!((large - expected).abs() <= 0.5, "{large}, not {expected}");
    }

    /// How wide the field's input sets `value` in a window at `text_size`,
    /// and how wide `value` is in `Body` there. The test platform paints no
    /// glyphs, but the input lays its text out with the size it was given,
    /// and the bounds it reports for a range of it come from that layout.
    fn input_text_widths(
        cx: &mut TestAppContext,
        text_size: f32,
        value: &'static str,
    ) -> (Pixels, Pixels) {
        apply_text_size(cx, text_size);
        let state: Rc<RefCell<Option<Entity<InputState>>>> = Rc::default();
        let kept = state.clone();
        let cx = probe::window(cx, move |window, cx| {
            let state = kept
                .borrow_mut()
                .get_or_insert_with(|| {
                    cx.new(|cx| InputState::new(window, cx).default_value(value))
                })
                .clone();
            TextField::new("server", &state, text("Server")).into_any_element()
        });
        let state = state.borrow().clone().expect("the input state");
        let laid_out = cx.update(|window, cx| {
            state.update(cx, |state, cx| {
                state.bounds_for_range(0..value.len(), Bounds::default(), window, cx)
            })
        });
        let laid_out = laid_out.expect("the input laid out its text").size.width;
        (laid_out, text_width(cx, value, TextStyle::Body))
    }

    /// The Kit input writes 11.4 px at text size 13; the field writes
    /// `Body`, 13 points, and grows with the larger text size.
    #[gpui::test]
    fn text_field_writes_body_at_13_and_15(cx: &mut TestAppContext) {
        const VALUE: &str = "nhp.example.com:3200";
        for text_size in [TEXT_SIZE_STANDARD, TEXT_SIZE_LARGE] {
            let (laid_out, body) = input_text_widths(cx, text_size, VALUE);
            assert!(
                (laid_out - body).abs() <= px(0.5),
                "at {text_size}: the input sets its text {laid_out:?} wide, in Body it is {body:?}"
            );
        }
    }

    #[gpui::test]
    fn text_field_has_its_own_name_not_the_placeholder(cx: &mut TestAppContext) {
        // The Kit wraps its input, so its node is read from the drawn tree.
        let states: Rc<RefCell<Option<[Entity<InputState>; 2]>>> = Rc::default();
        let cx = probe::window(cx, move |window, cx| {
            let mut states = states.borrow_mut();
            let [ours, kit] = states
                .get_or_insert_with(|| {
                    [(); 2].map(|()| {
                        cx.new(|cx| {
                            InputState::new(window, cx).placeholder(text("name@example.com"))
                        })
                    })
                })
                .clone();
            div()
                .child(TextField::new("user", &ours, text("User name")))
                // What the Kit does without a name of its own.
                .child(Input::new(&kit))
                .into_any_element()
        });
        let fields: Vec<_> = cx
            .update(|window, _| gpui_base::test_support::snapshots(window))
            .into_iter()
            .filter(|node| node.role() == Some(Role::TextInput))
            .collect();
        assert_eq!(fields.len(), 2);
        let named = |ours: bool| {
            let mut found = fields.iter();
            found.find(|field| (field.label() == Some("User name")) == ours)
        };
        let ours = named(true).expect("a field with a name of its own");
        let kit = named(false).expect("a field with the Kit's name");
        let names = (
            ours.role(),
            ours.label().map(str::to_string),
            ours.placeholder().map(str::to_string),
            kit.label().map(str::to_string),
        );
        let (role, name, placeholder, kit_name) = names;
        assert_eq!(role, Some(Role::TextInput));
        assert_eq!(name.as_deref(), Some("User name"));
        assert_eq!(placeholder.as_deref(), Some("name@example.com"));
        assert_eq!(
            kit_name.as_deref(),
            Some("name@example.com"),
            "the Kit names a field after its placeholder"
        );
    }

    /// Tab shows the ring around the input and takes it to the button after
    /// the field, and a click does not show it. The Kit's own ring, which
    /// tints the edge and lays a band at half opacity around it, is off, so
    /// the ring is the only edge focus adds.
    #[gpui::test]
    fn the_text_field_shows_the_focus_ring_for_the_keyboard_only(cx: &mut TestAppContext) {
        let state: Rc<RefCell<Option<Entity<InputState>>>> = Rc::default();
        let cx = probe::window(cx, move |window, cx| {
            let state = state
                .borrow_mut()
                .get_or_insert_with(|| cx.new(|cx| InputState::new(window, cx)))
                .clone();
            div()
                .p(px(8.))
                .child(TextField::new("server", &state, text("Server")))
                .child(Button::secondary("connect", text("Connect")))
                .into_any_element()
        });
        probe::assert_keyboard_focus_ring(cx, "fp-text-field-input");
    }

    #[gpui::test]
    fn an_error_turns_the_edge_carmine_and_is_read_after_the_field(cx: &mut TestAppContext) {
        let edges = |cx: &mut TestAppContext, error: Option<&'static str>| -> Vec<Hsla> {
            let cx = probe::window(cx, move |window, cx| {
                let state = cx.new(|cx| InputState::new(window, cx));
                let field = TextField::new("server", &state, text("Server"));
                match error {
                    Some(sentence) => field.error(text(sentence)),
                    None => field,
                }
                .into_any_element()
            });
            cx.update(|window, _| {
                window
                    .painted_quads()
                    .into_iter()
                    .map(|quad| quad.border_color)
                    .collect()
            })
        };
        let plain = edges(cx, None);
        assert!(plain.contains(&LIGHT.field_border.hsla));
        assert!(!plain.contains(&LIGHT.field_border_error.hsla));
        let wrong = edges(cx, Some("The address needs a port."));
        assert!(wrong.contains(&LIGHT.field_border_error.hsla));

        let (role, node) = probe::in_frame(cx, |_, cx| {
            probe::node(error_line(
                "server".into(),
                text("The address needs a port."),
                cx,
            ))
        });
        assert_eq!(role, Some(Role::Label));
        assert_eq!(node.value(), Some("The address needs a port."));
    }

    /// A field drawn in a window under an underline, which its texts
    /// inherit. The test platform paints no glyphs, but it does paint the
    /// underline of each line of text, as wide as the line.
    fn underlined_field<'a>(
        cx: &'a mut TestAppContext,
        error: Option<&'static str>,
    ) -> &'a mut VisualTestContext {
        probe::window(cx, move |window, cx| {
            let state = cx.new(|cx| InputState::new(window, cx));
            let field = TextField::new("server", &state, text("Server"));
            let field = match error {
                Some(sentence) => field.error(text(sentence)),
                None => field,
            };
            div().underline().child(field).into_any_element()
        })
    }

    /// How wide `text` is when set in `style` in this window.
    fn text_width(cx: &mut VisualTestContext, text: &'static str, style: TextStyle) -> Pixels {
        cx.update(|window, _| {
            let run = TextRun {
                len: text.len(),
                font: Font {
                    weight: style.weight(),
                    ..font(style.family().name())
                },
                color: Hsla::default(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let size = u(style.size()).to_pixels(window.rem_size());
            window
                .text_system()
                .shape_line(text.into(), size, &[run], None)
                .width
        })
    }

    /// The order in which the parts are drawn is the order VoiceOver reads
    /// them in.
    #[gpui::test]
    fn a_note_below_a_field_is_read_before_it(cx: &mut TestAppContext) {
        type Read = Vec<(&'static str, Bounds<Pixels>)>;
        let read: Rc<RefCell<Read>> = Rc::default();
        let noted = read.clone();
        probe::window(cx, move |_, _| {
            let part = |name: &'static str| {
                let noted = noted.clone();
                gpui::canvas(
                    move |bounds, _, _| noted.borrow_mut().push((name, bounds)),
                    |_, _, _, _| {},
                )
                .w(px(200.))
                .h(px(20.))
            };
            noted.borrow_mut().clear();
            field_with_notes(part("the field"), Some(part("the note"))).into_any_element()
        });
        let read = read.borrow();
        let [(first, note), (second, field)] = read[..] else {
            panic!("two parts: {read:?}");
        };
        assert_eq!((first, second), ("the note", "the field"));
        assert!(note.top() >= field.bottom(), "{note:?} below {field:?}");
        assert_eq!(note.left(), field.left());
    }

    /// The error sentence is part of the field: the field draws it below
    /// the input, as text people see and not only as the value VoiceOver
    /// reads.
    #[gpui::test]
    fn an_error_shows_its_sentence_below_the_input(cx: &mut TestAppContext) {
        const SENTENCE: &str = "The address needs a port.";

        let plain = underlined_field(cx, None);
        let input = plain
            .debug_bounds("fp-text-field-input")
            .expect("the input");
        let lines = probe::painted_lines(plain);
        assert!(
            lines.iter().any(|(line, _)| line.bottom() <= input.top()),
            "the label is painted above the input: {lines:?}"
        );
        assert!(
            lines.iter().all(|(line, _)| line.top() < input.bottom()),
            "without an error nothing is painted below the input: {lines:?}"
        );

        let wrong = underlined_field(cx, Some(SENTENCE));
        let input = wrong
            .debug_bounds("fp-text-field-input")
            .expect("the input");
        let lines = probe::painted_lines(wrong);
        let below: Vec<_> = lines
            .iter()
            .filter(|(line, _)| line.top() >= input.bottom())
            .collect();
        assert_eq!(
            below.len(),
            1,
            "one line of text below the input, the sentence: {lines:?}"
        );
        let (line, color) = *below[0];
        let danger = wrong.update(|_, cx| cx.ds().colors.status_danger_text.hsla);
        assert_eq!(color, danger, "the sentence is in the danger color");
        let width = text_width(wrong, SENTENCE, TextStyle::Callout);
        assert!(
            (line.size.width - width).abs() <= px(0.5),
            "the line is the sentence in Callout: {:?} wide, not {width:?}",
            line.size.width
        );
        assert!(
            line.left() > input.left(),
            "the sentence follows its glyph: {line:?}, input {input:?}"
        );
    }

    /// A long sentence wraps beside its glyph instead of running out of the
    /// field, wherever a screen puts the field, and what follows the field
    /// moves down by the lines it takes.
    #[gpui::test]
    fn a_long_error_wraps_within_the_field(cx: &mut TestAppContext) {
        const SENTENCE: &str = "That was not the right master password. Check Caps Lock and \
                                the keyboard layout, then try again.";
        const WIDTH: f32 = 240.0;
        type Place = fn(gpui::AnyElement) -> Div;
        let places: [(&str, Place); 4] = [
            ("block", |field| div().w(px(WIDTH)).child(field)),
            ("row", |field| {
                div()
                    .flex()
                    .w(px(WIDTH + 100.))
                    .child(field)
                    .child(div().flex_none().w(px(100.)))
            }),
            ("column at the start", |field| {
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .w(px(WIDTH))
                    .child(field)
            }),
            ("beside another item", |field| {
                div()
                    .flex()
                    .w(px(WIDTH + 100.))
                    .child(div().flex_1().min_w_0().child(field))
                    .child(div().flex_none().w(px(100.)))
            }),
        ];
        let mut wrong = Vec::new();
        for text_size in [TEXT_SIZE_STANDARD, TEXT_SIZE_LARGE] {
            for (name, place) in places {
                apply_text_size(cx, text_size);
                let cx = probe::window(cx, move |window, cx| {
                    let state = cx.new(|cx| InputState::new(window, cx));
                    let field = TextField::new("server", &state, text("Server"))
                        .error(text(SENTENCE))
                        .into_any_element();
                    div()
                        .underline()
                        .child(place(field))
                        .child(div().debug_selector(|| "after".into()).h(px(1.)))
                        .into_any_element()
                });
                let input = cx.debug_bounds("fp-text-field-input").expect("the input");
                let error = cx.debug_bounds("fp-text-field-error").expect("the error");
                let glyph = cx
                    .debug_bounds("fp-text-field-error-glyph")
                    .expect("the glyph");
                let after = cx.debug_bounds("after").expect("what follows");
                let below: Vec<_> = probe::painted_lines(cx)
                    .into_iter()
                    .map(|(line, _)| line)
                    .filter(|line| line.top() >= input.bottom())
                    .collect();
                let scale = text_size / TEXT_SIZE_STANDARD;
                let line_height = px(TextStyle::Callout.line_height() * scale);
                let near = px(0.5);
                let right = input.left() + px(WIDTH) + near;
                let checks = [
                    ("the sentence wraps", below.len() > 1),
                    ("the input keeps to its place", input.right() <= right),
                    (
                        "every line ends inside",
                        below.iter().all(|line| line.right() <= right),
                    ),
                    (
                        "every line starts after the glyph",
                        below.iter().all(|line| line.left() >= glyph.right()),
                    ),
                    (
                        "the glyph is on the first line",
                        (glyph.center().y - error.top() - line_height / 2.).abs() <= px(1.),
                    ),
                    (
                        "the glyph keeps its size",
                        [glyph.size.width, glyph.size.height]
                            .iter()
                            .all(|side| (*side - px(ERROR_GLYPH * scale)).abs() <= near),
                    ),
                    (
                        "the error is as high as its lines",
                        error.size.height >= line_height * below.len() as f32 - px(1.),
                    ),
                    (
                        "what follows moves down",
                        after.top() >= error.bottom() - near,
                    ),
                ];
                for (what, holds) in checks {
                    if !holds {
                        wrong.push(format!(
                            "{name} at {text_size}: not so: {what}; input {input:?}, \
                             error {error:?}, glyph {glyph:?}, lines {below:?}"
                        ));
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    fn capsule(
        cx: &mut TestAppContext,
        build: impl Fn(CapsuleField) -> CapsuleField + 'static,
    ) -> &mut VisualTestContext {
        apply_text_size(cx, TEXT_SIZE_STANDARD);
        probe::window(cx, move |_, _| {
            div()
                .p_4()
                .child(build(CapsuleField::new(div().child(text("input")))))
                .into_any_element()
        })
    }

    #[gpui::test]
    fn the_capsule_field_is_as_high_as_the_large_button(cx: &mut TestAppContext) {
        for with_button in [false, true] {
            let cx = capsule(cx, move |field| {
                if with_button {
                    field.action(Button::large("send", text("Unlock")))
                } else {
                    field
                }
            });
            let field = cx.debug_bounds("fp-capsule-field").expect("the field");
            assert_eq!(f32::from(field.size.height), dimension::HEIGHT_CAPSULE);
            // The button is the only thing filled in copper. Its corners
            // follow the field's: the same gap above, below and beside it.
            let filled: Vec<Bounds<Pixels>> = cx.update(|window, _| {
                let scale = window.scale_factor();
                window
                    .painted_quads()
                    .into_iter()
                    .filter(|quad| quad.background == LIGHT.button_primary_bg.hsla.into())
                    .map(|quad| quad.bounds.map(|value| px(value.0 / scale)))
                    .collect()
            });
            assert_eq!(!filled.is_empty(), with_button);
            for button in filled {
                assert_eq!(f32::from(button.size.height), dimension::HEIGHT_CONTROL_LG);
                assert_eq!(f32::from(button.top() - field.top()), CAPSULE_GAP);
                assert_eq!(f32::from(field.bottom() - button.bottom()), CAPSULE_GAP);
                assert_eq!(f32::from(field.right() - button.right()), CAPSULE_GAP);
            }
        }
    }

    #[gpui::test]
    fn the_capsule_field_shows_focus_and_error_on_its_edge(cx: &mut TestAppContext) {
        for (focused, error) in [(false, false), (true, false), (false, true), (true, true)] {
            let cx = capsule(cx, move |field| field.focused(focused).error(error));
            let edges: Vec<Hsla> = cx.update(|window, _| {
                window
                    .painted_quads()
                    .into_iter()
                    .map(|quad| quad.border_color)
                    .collect()
            });
            let case = format!("focused {focused}, error {error}");
            let ring = focused && !error;
            assert_eq!(edges.contains(&LIGHT.focus_ring.hsla), ring, "{case}");
            assert_eq!(
                edges.contains(&LIGHT.field_border_error.hsla),
                error,
                "{case}"
            );
            let rests = !focused && !error;
            assert_eq!(edges.contains(&LIGHT.field_border.hsla), rests, "{case}");
            // One outline, and it is on the field and not around it. It is
            // thicker with the focus, also in the color of an error.
            let field = cx.debug_bounds("fp-capsule-field").expect("the field");
            let ring = cx.debug_bounds("fp-focus-ring");
            assert_eq!(ring, focused.then_some(field), "{case}");
        }
    }

    #[gpui::test]
    fn a_note_below_a_field_is_read_as_text(cx: &mut TestAppContext) {
        // The words, and the sign before them. Under a title that has the news,
        // only the sign is red.
        let red = LIGHT.status_danger_text.hsla;
        let amber = LIGHT.status_attention_text.hsla;
        for (tone, words, glyph) in [
            (NoteTone::Error, red, Some(red)),
            (NoteTone::Reason, LIGHT.text_primary.hsla, Some(red)),
            (NoteTone::Attention, amber, Some(amber)),
            (NoteTone::Hint, LIGHT.text_secondary.hsla, None),
        ] {
            let (role, node) = probe::in_frame(cx, move |_, cx| {
                probe::node(note_line("note".into(), tone, text("Caps Lock is on."), cx))
            });
            assert_eq!(role, Some(Role::Label));
            assert_eq!(node.value(), Some("Caps Lock is on."));
            // Color alone tells nothing: what went wrong and what to look
            // out for have a shape as well.
            let mut colors = |shows: fn(NoteTone, &App) -> Option<AnyElement>| {
                let cx = probe::window(cx, move |_, cx| {
                    div()
                        .underline()
                        .children(shows(tone, cx))
                        .into_any_element()
                });
                let lines = probe::painted_lines(cx).into_iter();
                let mut colors: Vec<Hsla> = lines.map(|(_, color)| color).collect();
                colors.dedup();
                let has_sign = cx.debug_bounds("fp-text-field-error-glyph").is_some();
                assert_eq!(has_sign, glyph.is_some(), "{tone:?}");
                colors
            };
            let note = |tone: NoteTone, cx: &App| {
                let note = note_line("note".into(), tone, text("Caps Lock is on."), cx);
                Some(note.into_any_element())
            };
            assert_eq!(colors(note), [words], "{tone:?}");
            // Only text tells its color, so a letter stands beside the glyph.
            let sign = |tone: NoteTone, cx: &App| {
                sign(tone, cx.ds().colors).map(|sign| sign.child(text("letter")).into_any_element())
            };
            assert_eq!(colors(sign), Vec::from_iter(glyph), "{tone:?}");
        }
    }

    /// A file that goes with the field is one line of text like the sentences
    /// there, and its words begin where theirs do.
    #[gpui::test]
    fn a_file_below_a_field_is_in_line_with_the_sentences(cx: &mut TestAppContext) {
        let extra = |name: String, cx: &App| {
            field_extra("file", FpIcon::Key, name, text("/keys/home.keyx"), cx)
        };
        let (role, node) = probe::in_frame(cx, move |_, cx| {
            probe::node(extra("Key file: home.keyx".into(), cx))
        });
        assert_eq!(role, Some(Role::Label));
        assert_eq!(node.value(), Some("Key file: home.keyx"));

        for long in [false, true] {
            let cx = probe::window(cx, move |_, cx| {
                let name = if long {
                    "home ".repeat(80)
                } else {
                    "home".into()
                };
                div()
                    .w(px(300.))
                    .underline()
                    .child(extra(name, cx))
                    .child(field_note("note", NoteTone::Error, text("It is gone."), cx))
                    .into_any_element()
            });
            let lines = probe::painted_lines(cx);
            let [(file, _), (sentence, _)] = lines[..] else {
                panic!("a line each: {lines:?}");
            };
            assert_eq!(file.left(), sentence.left());
            assert!(file.right() <= px(300.) && file.bottom() <= sentence.top());
        }
    }
}
