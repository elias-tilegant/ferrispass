//! Editing an entry in place: every value keeps its place on the axis and gets
//! a field around it.
//!
//! The text in a field starts on the axis, so the field starts 11 before it.
//! Nothing moves when an entry is edited but the lines, which get a little
//! more room. A field is 32 high; the title keeps its size.
//!
//! A field shows its ring whenever it has the focus, also after a click: a
//! text field always says where the letters go. A wrong value has a carmine
//! edge and one sentence under the field that says what is right. The save
//! button is calm then, and pressing it leads to the field. A press beside the
//! text of a field, on its edge or below its last line, is one on the field.
//!
//! Where a line has no room for its fields, the last ones go on below, each
//! with its label. The bar does the same: its question is never cut, and the
//! verbs that answer it stay where the verbs of an entry are.
//!
//! A hidden secret is twelve dots here too, [`HiddenField`]. It takes no
//! input: the caller puts an input in its place when somebody starts to type
//! a new one, [`EditField::framing`].
//!
//! Leaving with changes asks in the bar and not in a dialog, [`EditBar`].

use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, Entity, FocusHandle, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, accesskit::Live, div,
    prelude::FluentBuilder as _, px, transparent_black,
};
use gpui_component::input::{Input, InputState, Textarea, TextareaState};
use gpui_component::{FocusableExt as _, Size};

use super::super::AccessibilityId;
use super::super::button::PRESSED_OPACITY;
use super::super::keycap::{keys_text, parse_keys};
use super::EntryShape;
use super::axis::{SPILL, label};
use super::control::{Press, QuietVerb, Tool, VerbSize, keep_press, outside_ring};
use super::field_line::hidden_dots;
use super::list_head::ZONE;
use super::mark::VaultMark;
use super::name::{CutValue, FadingName, Fitting, wrapped};
use super::nodes::{announced, spoken};
use super::tile::EntryTile;
use crate::tr;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::{ColorSet, dimension};
use crate::ui::ds::typography::{MEDIUM, TextStyle, TextStyled as _, u};
use crate::ui::ds::{ActiveTokens as _, Mode};

/// The text in a field starts this far from its edge, in pixels, and so the
/// field starts this far before the axis.
const INSET: f32 = 11.;

/// The height of a field, of the one for the title, and of a text area, in
/// points.
const FIELD: f32 = 32.;
const TITLE: f32 = 40.;
const TITLE_NARROW: f32 = 36.;
const AREA: f32 = 68.;

/// Between two fields of one line, in points.
const BESIDE: f32 = 10.;

/// The least of a field that shares its line with others, in points, before it
/// goes to a line of its own.
const FIELD_MIN: f32 = 96.;

/// Between a label and the text of its field while the entry is edited, in
/// points, and how far the labels move to the left for it.
fn gap(shape: EntryShape) -> (f32, f32) {
    if shape.narrow() { (20., 6.) } else { (26., 6.) }
}

/// A label and a value on the axis of the editor. `before` is what
/// [`label`] returns, or the tile.
fn edit_line(shape: EntryShape, before: Option<Div>, top: f32, value: Div, cx: &App) -> Div {
    let colors = cx.ds().colors;
    if shape.stacked() {
        return div()
            .flex()
            .flex_col()
            .w_full()
            .text_color(colors.text_secondary.hsla)
            .children(before.map(|before| div().flex().pb(u(3.)).child(before)))
            .child(value.w_full().text_color(colors.text_primary.hsla));
    }
    let (gap, out) = gap(shape);
    div()
        .flex()
        .ml(u(-out - SPILL))
        .gap(u(gap))
        .child(
            div()
                .flex()
                .flex_none()
                .justify_end()
                .w(u(shape.label() + SPILL))
                .pt(u(top))
                .text_color(colors.text_secondary.hsla)
                .children(before),
        )
        .child(value.flex_1().min_w(px(0.)))
}

/// What the frame of a field shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Framed {
    focused: bool,
    wrong: bool,
    title: bool,
    area: bool,
}

/// The frame of a field: an edge inside its bounds, and outside it the ring
/// while it has the focus.
fn frame(look: Framed, shape: EntryShape, cx: &App) -> Div {
    let colors = cx.ds().colors;
    let edge = match (look.focused, look.wrong) {
        // The ring stands for the edge.
        (true, _) => transparent_black(),
        (false, true) => colors.field_border_error.hsla,
        (false, false) => colors.border_control.hsla,
    };
    let ring = if look.wrong {
        colors.status_danger_text.hsla
    } else {
        colors.focus_ring.hsla
    };
    let height = match (look.title, look.area) {
        (true, _) if shape.narrow() => TITLE_NARROW,
        (true, _) => TITLE,
        (_, true) => AREA,
        _ => FIELD,
    };
    div()
        .debug_selector(|| "fp-edit-field".into())
        .relative()
        .flex()
        .min_w(px(0.))
        .min_h(u(height))
        // Both reach to the edge, which is 1 of the padding.
        .pl(px(INSET - 1.))
        .pr(u(dimension::SPACE_6 - 1.))
        .gap(u(dimension::SPACE_2))
        .rounded(px(dimension::RADIUS_MD))
        .border_1()
        .border_color(edge)
        .bg(colors.bg_entry.hsla)
        .text_color(colors.text_primary.hsla)
        .map(|this| {
            if look.area {
                this.items_start().py(u(dimension::SPACE_6))
            } else {
                this.items_center()
            }
        })
        .children(look.focused.then(|| {
            // Outside the edge, not outside the padding box.
            let outset = -(dimension::FOCUS_GAP + dimension::FOCUS_WIDTH + 1.);
            outside_ring(ring, Some(dimension::RADIUS_MD))
                .top(px(outset))
                .left(px(outset))
                .right(px(outset))
                .bottom(px(outset))
        }))
}

/// What a field holds.
enum Content {
    Text(Entity<InputState>),
    Area(Entity<TextareaState>),
    /// An input of the caller's, such as one for a secret, and whether it has
    /// the focus.
    Framed(AnyElement, bool),
}

/// A field somebody types in.
#[derive(IntoElement)]
pub struct EditField {
    id: ElementId,
    name: SharedString,
    shape: EntryShape,
    content: Content,
    identifier: bool,
    title: bool,
    wrong: bool,
    width: Option<f32>,
    ends: Vec<AnyElement>,
    accessibility_id: Option<AccessibilityId>,
}

impl EditField {
    /// `name` is what VoiceOver reads, the label beside the field. Panics on
    /// an empty name, in every build.
    pub fn new(
        id: impl Into<ElementId>,
        shape: EntryShape,
        name: impl Into<SharedString>,
        state: &Entity<InputState>,
    ) -> Self {
        Self::of(id, shape, name, Content::Text(state.clone()))
    }

    /// A field of several lines, for the notes. It grows with what is in it.
    pub fn area(
        id: impl Into<ElementId>,
        shape: EntryShape,
        name: impl Into<SharedString>,
        state: &Entity<TextareaState>,
    ) -> Self {
        Self::of(id, shape, name, Content::Area(state.clone()))
    }

    /// A field around an input the caller brings, without an edge or a ring
    /// of its own: the input for a secret, which clears itself. `focused` says
    /// whether it has the focus.
    pub fn framing(
        id: impl Into<ElementId>,
        shape: EntryShape,
        name: impl Into<SharedString>,
        input: impl IntoElement,
        focused: bool,
    ) -> Self {
        Self::of(
            id,
            shape,
            name,
            Content::Framed(input.into_any_element(), focused),
        )
    }

    fn of(
        id: impl Into<ElementId>,
        shape: EntryShape,
        name: impl Into<SharedString>,
        content: Content,
    ) -> Self {
        let name = name.into();
        assert!(!name.is_empty(), "a field needs a name");
        Self {
            id: id.into(),
            name,
            shape,
            content,
            identifier: false,
            title: false,
            wrong: false,
            width: None,
            ends: Vec::new(),
            accessibility_id: None,
        }
    }

    /// A host or a number, in mono.
    pub fn identifier(mut self) -> Self {
        self.identifier = true;
        self
    }

    /// The title of the entry, in its size.
    pub fn title(mut self) -> Self {
        self.title = true;
        self
    }

    /// The value is wrong. An [`EditNote::wrong`] under the field says what
    /// is right.
    pub fn wrong(mut self, wrong: bool) -> Self {
        self.wrong = wrong;
        self
    }

    /// As wide as what goes in, in points, such as 52 for a system number.
    /// Without it the field takes the room there is.
    pub fn width(mut self, points: f32) -> Self {
        self.width = Some(points);
        self
    }

    /// A tool at the end, such as the one that shows a secret.
    pub fn tool(mut self, tool: Tool) -> Self {
        self.ends.push(tool.in_field().into_any_element());
        self
    }

    /// A verb at the end, such as the one that rolls a new password.
    pub fn verb(mut self, verb: QuietVerb) -> Self {
        self.ends.push(
            verb.size(VerbSize::Field)
                .in_shape(self.shape)
                .into_any_element(),
        );
        self
    }

    /// The id of the input for UI tests. An input the caller brings,
    /// [`Self::framing`], has its own.
    pub fn accessibility_id(mut self, id: AccessibilityId) -> Self {
        self.accessibility_id = Some(id);
        self
    }
}

/// `field` as wide as `width` points, or as wide as there is room.
fn sized(field: Div, width: Option<f32>) -> Div {
    match width {
        Some(width) => field.flex_none().w(u(width)).max_w_full(),
        None => field.flex_1().min_w(u(FIELD_MIN)),
    }
}

/// The tools and verbs at the end of the field `id`. They have ids of their
/// own in every field, so that the tool that shows the secret of one is not
/// that of the next.
fn ends(id: &ElementId, ends: Vec<AnyElement>) -> Option<impl IntoElement + use<>> {
    (!ends.is_empty()).then(|| {
        div()
            .id((id.clone(), "ends"))
            .flex()
            .min_w(px(0.))
            .items_center()
            .gap(u(dimension::SPACE_2))
            .children(ends)
    })
}

impl RenderOnce for EditField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let style = if self.title {
            TextStyle::Title1
        } else if self.identifier {
            TextStyle::Identifier
        } else {
            TextStyle::Body
        };
        let area = matches!(self.content, Content::Area(_));
        let focus = match &self.content {
            Content::Text(state) => Some(state.focus_handle(cx)),
            Content::Area(state) => Some(state.focus_handle(cx)),
            Content::Framed(..) => None,
        };
        let focused = focus.as_ref().is_some_and(|focus| focus.is_focused(window));
        let (input, focused) = match self.content {
            Content::Text(state) => {
                let input = Input::new(&state)
                    .id((self.id.clone(), "input"))
                    .aria_label(self.name)
                    .appearance(false)
                    .focus_ring(false)
                    .when_some(self.accessibility_id.as_ref(), |input, id| {
                        id.apply_to_input(input)
                    });
                let input = input.p_0().text_style(style);
                (input.into_any_element(), focused)
            }
            Content::Area(state) => {
                let input = Textarea::new(&state)
                    .aria_label(self.name)
                    .appearance(false)
                    .when_some(self.accessibility_id.as_ref(), |input, id| {
                        id.apply_to_textarea(input)
                    })
                    .p_0()
                    .text_style(style);
                // The Kit pads several lines by itself, whatever it is told.
                let (x, y) = (Size::default().input_px(), Size::default().input_py());
                let input = div().mx(-x).my(-y).child(input);
                (input.into_any_element(), focused)
            }
            Content::Framed(input, focused) => (input, focused),
        };
        let look = Framed {
            focused,
            wrong: self.wrong,
            title: self.title,
            area,
        };
        sized(frame(look, self.shape, cx), self.width)
            // The input itself is only as high as its lines.
            .when_some(focus, |this, focus| keep_press(this, focus).cursor_text())
            .child(div().flex_1().min_w(px(0.)).child(input))
            .children(ends(&self.id, self.ends))
    }
}

/// A secret of the entry before somebody types a new one: twelve dots,
/// whatever its length. A press starts typing.
#[derive(IntoElement)]
pub struct HiddenField {
    press: Press,
    shape: EntryShape,
    ringed: bool,
    ends: Vec<AnyElement>,
}

impl HiddenField {
    /// `label` is the name of the field: "Password". VoiceOver reads "hidden"
    /// after it.
    pub fn new(
        id: impl Into<ElementId>,
        shape: EntryShape,
        label: impl Into<SharedString>,
    ) -> Self {
        let label = label.into();
        assert!(!label.is_empty(), "a field needs a name");
        Self {
            press: Press::new(id, format!("{label}, {}", tr!("a11y.hidden"))),
            shape,
            ringed: false,
            ends: Vec::new(),
        }
    }

    pub fn tool(mut self, tool: Tool) -> Self {
        self.ends.push(tool.in_field().into_any_element());
        self
    }

    pub fn verb(mut self, verb: QuietVerb) -> Self {
        self.ends.push(
            verb.size(VerbSize::Field)
                .in_shape(self.shape)
                .into_any_element(),
        );
        self
    }

    pub fn focus_handle(mut self, focus: FocusHandle) -> Self {
        self.press = self.press.focus(Some(focus));
        self
    }

    /// Draws the focus ring without the focus, for a picture of it.
    pub fn ringed(mut self, ringed: bool) -> Self {
        self.ringed = ringed;
        self
    }

    /// Runs when somebody wants to type a new secret: with a click, or with
    /// Return or Space.
    pub fn on_start(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.press.handler = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for HiddenField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let dots = div()
            .flex()
            .flex_1()
            .min_w(px(0.))
            .h(u(FIELD - 2.))
            .items_center()
            // Fewer dots rather than some under a verb. They say no length.
            .overflow_hidden()
            .child(hidden_dots(colors));
        let mut press = self.press;
        // A field shows where the letters go, however the focus got there.
        let focused = press.focus_or_own(window, cx).is_focused(window);
        let id = press.id.clone();
        let (dots, _) = press.make(dots, window, cx);
        let look = Framed {
            focused: focused || self.ringed,
            ..Framed::default()
        };
        sized(frame(look, self.shape, cx), None)
            .child(spoken(dots))
            .children(ends(&id, self.ends))
    }
}

/// A field that opens a pick: the folder, the role, the system line.
#[derive(IntoElement)]
pub struct SelectField {
    press: Press,
    shape: EntryShape,
    value: SharedString,
    production: bool,
    unset: bool,
    open: bool,
    width: Option<f32>,
}

impl SelectField {
    /// `name` is the label beside the field, `value` what is picked.
    pub fn new(
        id: impl Into<ElementId>,
        shape: EntryShape,
        name: impl Into<SharedString>,
        value: impl Into<SharedString>,
    ) -> Self {
        Self {
            press: Press::new(id, name).acts_as(Role::ComboBox),
            shape,
            value: value.into(),
            production: false,
            unset: false,
            open: false,
            width: None,
        }
    }

    /// Nothing is picked yet. The value says what to do then, and is quieter
    /// than one that was.
    pub fn unset(mut self, unset: bool) -> Self {
        self.unset = unset;
        self
    }

    /// The value is the word for a production system.
    pub fn production(mut self, production: bool) -> Self {
        self.production = production;
        self
    }

    /// Whether the pick is open.
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    /// See [`EditField::width`].
    pub fn width(mut self, points: f32) -> Self {
        self.width = Some(points);
        self
    }

    /// The focus handle of the caller, so that it can bring the focus back
    /// once the pick closes, or to a field that needs another value.
    pub fn focus_handle(mut self, focus: FocusHandle) -> Self {
        self.press = self.press.focus(Some(focus));
        self
    }

    pub fn accessibility_id(mut self, id: AccessibilityId) -> Self {
        self.press = self.press.identified(id);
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

impl RenderOnce for SelectField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let hover = colors.bg_entry_hover.hsla;
        let value = self.value.clone();
        let field = sized(frame(Framed::default(), self.shape, cx), self.width)
            .text_style(TextStyle::Body)
            .hover(move |style| style.bg(hover))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w(px(0.))
                    .when(self.unset, |this| {
                        this.text_color(colors.text_secondary.hsla)
                    })
                    .when(self.production, |this| {
                        this.font_weight(TextStyle::Headline.weight())
                            .text_color(colors.status_attention_text.hsla)
                    })
                    .child(FadingName::new(self.value, colors.bg_entry.hsla).fill()),
            )
            .child(
                glyph(FpIcon::ChevronDown, IconSize::Chip12)
                    .mr(u(dimension::SPACE_4))
                    .text_color(colors.text_secondary.hsla),
            );
        let (field, ringed) = self.press.make(field, window, cx);
        let outset = -(dimension::FOCUS_GAP + dimension::FOCUS_WIDTH + 1.);
        spoken(field.aria_value(value).aria_expanded(self.open)).children(ringed.then(|| {
            outside_ring(colors.focus_ring.hsla, Some(dimension::RADIUS_MD))
                .top(px(outset))
                .left(px(outset))
                .right(px(outset))
                .bottom(px(outset))
        }))
    }
}

/// A line of the editor: a label and one field, or several beside each other
/// as long as there is room.
#[derive(IntoElement)]
pub struct EditLine {
    shape: EntryShape,
    label: Option<SharedString>,
    changed: bool,
    part: bool,
    fields: Vec<(Option<InlineLabel>, AnyElement)>,
    /// A label that waits for its field.
    next: Option<InlineLabel>,
}

impl EditLine {
    pub fn new(shape: EntryShape, label: impl Into<SharedString>) -> Self {
        Self {
            shape,
            label: Some(label.into()),
            changed: false,
            part: false,
            fields: Vec::new(),
            next: None,
        }
    }

    /// The value is not what is saved. The label says so by its weight.
    pub fn changed(mut self, changed: bool) -> Self {
        self.changed = changed;
        self
    }

    /// The line opens a new part of the editor, with more room over it.
    pub fn opens_part(mut self) -> Self {
        self.part = true;
        self
    }

    pub fn field(mut self, field: impl IntoElement) -> Self {
        let label = self.next.take();
        self.fields.push((label, field.into_any_element()));
        self
    }

    /// What the field after it is, between two fields of one line, and
    /// whether the value of that field is not what is saved. The two stay
    /// together, so that field has a [`width`](EditField::width).
    pub fn label(mut self, words: impl Into<SharedString>, changed: bool) -> Self {
        self.next = Some(InlineLabel {
            words: words.into(),
            changed,
        });
        self
    }
}

/// The look of a label. A value that is not what is saved shows here, in the
/// weight and the color of the label.
fn label_words(label: Div, changed: bool, colors: &ColorSet) -> Div {
    label
        .text_style(TextStyle::Callout)
        .text_color(colors.text_secondary.hsla)
        .when(changed, |this| {
            this.font_weight(MEDIUM)
                .text_color(colors.text_primary.hsla)
        })
}

/// A label between two fields.
#[derive(IntoElement)]
struct InlineLabel {
    words: SharedString,
    changed: bool,
}

impl RenderOnce for InlineLabel {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        label_words(wrapped(self.words), self.changed, cx.ds().colors)
            .debug_selector(|| "fp-inline-label".into())
            .min_w(px(0.))
            .pl(u(dimension::SPACE_6))
    }
}

impl RenderOnce for EditLine {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let changed = self.changed;
        let shape = self.shape;
        let value = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(u(BESIDE))
            .gap_y(u(dimension::SPACE_8))
            .pb(u(10.))
            .when(!shape.stacked(), |this| this.ml(px(-INSET)))
            .children(self.fields.into_iter().map(|(label, field)| {
                match label {
                    None => field,
                    Some(label) => div()
                        .flex()
                        .flex_none()
                        .max_w_full()
                        .items_center()
                        .gap(u(BESIDE))
                        .child(label)
                        .child(field)
                        .into_any_element(),
                }
            }));
        let label = self
            .label
            .map(|words| label_words(label(shape, words), changed, colors));
        edit_line(self.shape, label, dimension::SPACE_8, value, cx)
            .when(self.part, |this| this.mt(u(14.)))
    }
}

/// The head of the editor: the tile, the field for the title, and up to two
/// picks under it, for the role and the folder.
#[derive(IntoElement)]
pub struct EditTitle {
    shape: EntryShape,
    tile: EntryTile,
    title: EditField,
    picks: Vec<SelectField>,
}

impl EditTitle {
    pub fn new(shape: EntryShape, tile: EntryTile, title: EditField) -> Self {
        Self {
            shape,
            tile,
            title: title.title(),
            picks: Vec::new(),
        }
    }

    pub fn pick(mut self, field: SelectField) -> Self {
        self.picks.push(field);
        self
    }
}

impl RenderOnce for EditTitle {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let shape = self.shape;
        let picks = (!self.picks.is_empty()).then(|| {
            div()
                .flex()
                .when(shape.narrow(), |this| this.flex_col())
                .gap(u(BESIDE))
                .mt(u(10.))
                .children(self.picks)
        });
        let value = div()
            .pb(u(10.))
            .when(!shape.stacked(), |this| this.ml(px(-INSET)))
            .child(div().flex().child(self.title))
            .children(picks);
        let tile = self.tile.large(shape);
        edit_line(shape, Some(div().child(tile)), 0., value, cx)
    }
}

/// What a line under a field says.
enum NoteKind {
    Wrong,
    Scope(VaultMark),
    Ready,
    Missing,
}

/// A sentence in the editor, on the axis.
#[derive(IntoElement)]
pub struct EditNote {
    id: ElementId,
    shape: EntryShape,
    kind: NoteKind,
    words: SharedString,
}

impl EditNote {
    /// What is right instead of what was typed, under the field. VoiceOver
    /// reads it out at once, so it comes up when somebody leaves the field and
    /// not while they type.
    pub fn wrong(
        id: impl Into<ElementId>,
        shape: EntryShape,
        words: impl Into<SharedString>,
    ) -> Self {
        Self::of(id, shape, NoteKind::Wrong, words)
    }

    /// Whom the change reaches, with the mark of the vault.
    pub fn scope(
        id: impl Into<ElementId>,
        shape: EntryShape,
        mark: VaultMark,
        words: impl Into<SharedString>,
    ) -> Self {
        Self::of(id, shape, NoteKind::Scope(mark), words)
    }

    /// Everything is there to use the entry.
    pub fn ready(
        id: impl Into<ElementId>,
        shape: EntryShape,
        words: impl Into<SharedString>,
    ) -> Self {
        Self::of(id, shape, NoteKind::Ready, words)
    }

    /// What is still missing to use the entry. It can be saved all the same.
    pub fn missing(
        id: impl Into<ElementId>,
        shape: EntryShape,
        words: impl Into<SharedString>,
    ) -> Self {
        Self::of(id, shape, NoteKind::Missing, words)
    }

    fn of(
        id: impl Into<ElementId>,
        shape: EntryShape,
        kind: NoteKind,
        words: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            shape,
            kind,
            words: words.into(),
        }
    }
}

impl RenderOnce for EditNote {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let wrong = matches!(self.kind, NoteKind::Wrong);
        let icon = |icon, color| glyph(icon, IconSize::Standard16).text_color(color);
        let note = div()
            .id(self.id)
            .debug_selector(|| "fp-edit-note".into())
            .flex();
        let says = self.words.clone();
        let words = wrapped(self.words).flex_1().min_w(px(0.));
        let note = match self.kind {
            NoteKind::Wrong => note
                .gap(u(dimension::SPACE_6))
                .mt(u(-dimension::SPACE_4))
                .pb(u(10.))
                .text_style(TextStyle::Callout)
                .text_color(colors.status_danger_text.hsla)
                .child(icon(FpIcon::StatusDanger, colors.status_danger_text.hsla)),
            NoteKind::Scope(mark) => note
                .gap(u(7.))
                .pb(u(14.))
                .text_style(TextStyle::Callout)
                .text_color(colors.text_secondary.hsla)
                .child(div().flex_none().pt(u(dimension::SPACE_4)).child(mark)),
            NoteKind::Ready | NoteKind::Missing => {
                let (sign, color) = if matches!(self.kind, NoteKind::Ready) {
                    (FpIcon::Check, colors.status_ok_text.hsla)
                } else {
                    (FpIcon::StatusAttention, colors.status_attention_text.hsla)
                };
                note.gap(u(dimension::SPACE_8))
                    .pt(u(14.))
                    .items_center()
                    .text_style(TextStyle::Body)
                    .text_color(colors.text_secondary.hsla)
                    .child(icon(sign, color))
            }
        };
        let note = note.child(words);
        // What is right comes up when somebody leaves the field, and cannot
        // wait. The other notes stand there from the start.
        let note = if wrong {
            announced(note, says, Live::Assertive).into_any_element()
        } else {
            spoken(note.role(Role::Status).aria_label(says)).into_any_element()
        };
        edit_line(self.shape, None, 0., div().child(note), cx)
    }
}

/// The verb that shows the fields an entry seldom has, with their names.
#[derive(IntoElement)]
pub struct MoreFields {
    shape: EntryShape,
    verb: QuietVerb,
    names: SharedString,
}

impl MoreFields {
    /// `names` says what is behind the verb: "Valid until, tags".
    pub fn new(shape: EntryShape, verb: QuietVerb, names: impl Into<SharedString>) -> Self {
        Self {
            shape,
            verb: verb.leads_on(),
            names: names.into(),
        }
    }
}

impl RenderOnce for MoreFields {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let value = div()
            .flex()
            .items_center()
            .gap(u(dimension::SPACE_4))
            .when(!self.shape.stacked(), |this| {
                this.ml(u(-dimension::SPACE_8))
            })
            .child(self.verb.in_shape(self.shape))
            .when(!self.shape.narrow(), |this| {
                this.child(
                    div()
                        .flex()
                        .flex_1()
                        .min_w(px(0.))
                        .text_style(TextStyle::Callout)
                        .text_color(colors.text_secondary.hsla)
                        .child(CutValue::at_end(self.names)),
                )
            });
        edit_line(self.shape, None, 0., value, cx)
    }
}

/// The save button in the bar of the editor. While it can save, it is the one
/// copper surface of the window: an entry that is edited has no main action.
#[derive(IntoElement)]
pub struct SaveButton {
    press: Press,
    keys: &'static str,
    keys_shown: bool,
    calm: bool,
}

impl SaveButton {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            press: Press::new(id, label),
            keys: "cmd-s",
            keys_shown: true,
            calm: false,
        }
    }

    /// Something is wrong, and a press leads there instead of saving.
    /// `reason` is what VoiceOver reads after the label.
    pub fn calm(mut self, reason: impl Into<SharedString>) -> Self {
        self.calm = true;
        self.press.description = Some(reason.into());
        self
    }

    pub fn accessibility_id(mut self, id: AccessibilityId) -> Self {
        self.press = self.press.identified(id);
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

impl RenderOnce for SaveButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // The count is there in debug builds only.
        #[cfg(debug_assertions)]
        if !self.calm {
            super::super::copper::note(window, cx);
        }
        let ds = cx.ds();
        let colors = ds.colors;
        let (surface, hover, ink) = if self.calm {
            (
                colors.bg_entry_hover.hsla,
                colors.bg_entry_hover.hsla,
                colors.text_secondary.hsla,
            )
        } else {
            (
                colors.button_primary_bg.hsla,
                colors.button_primary_hover.hsla,
                colors.button_primary_text.hsla,
            )
        };
        let edged = self.calm && matches!(ds.mode, Mode::Dark | Mode::DarkHc);
        let keys = keys_text(&parse_keys(self.keys));
        let body = div()
            .debug_selector(|| "fp-save-button".into())
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .h(u(dimension::HEIGHT_CONTROL))
            .px(u(14.))
            .gap(u(dimension::SPACE_8))
            .rounded_full()
            .bg(surface)
            .whitespace_nowrap()
            .text_style(TextStyle::Headline)
            .text_color(ink)
            .hover(move |style| style.bg(hover))
            .child(self.press.name.clone())
            .when(self.keys_shown, |this| {
                this.child(div().text_style(TextStyle::Caption).child(keys.clone()))
            })
            .when(edged, |this| {
                this.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .rounded_full()
                        .border_1()
                        .border_color(colors.border_separator.hsla),
                )
            });
        let (button, ringed) = self.press.make(body, window, cx);
        spoken(
            button
                .active(|style| style.opacity(PRESSED_OPACITY))
                .aria_keyshortcuts(keys),
        )
        .children(ringed.then(|| outside_ring(colors.focus_ring.hsla, None)))
    }
}

/// What the start of the bar says.
enum Says {
    Count(SharedString, SharedString),
    Asks(SharedString),
}

/// The bar of the editor in the title zone of the entry: how much is not
/// saved, or the question on leaving, and the ways on.
#[derive(IntoElement)]
pub struct EditBar {
    id: ElementId,
    shape: EntryShape,
    says: Says,
    verbs: Vec<QuietVerb>,
    save: SaveButton,
}

impl EditBar {
    /// `count` says how many changes there are and that they are not saved,
    /// `short` the same for a narrow entry and wherever `count` has no room.
    /// `cancel` leaves the editor.
    pub fn new(
        id: impl Into<ElementId>,
        shape: EntryShape,
        count: impl Into<SharedString>,
        short: impl Into<SharedString>,
        cancel: QuietVerb,
        save: SaveButton,
    ) -> Self {
        Self {
            id: id.into(),
            shape,
            says: Says::Count(count.into(), short.into()),
            verbs: vec![cancel],
            save,
        }
    }

    /// Somebody leaves with changes: `question` asks whether to save first.
    /// VoiceOver reads it out at once. The place they were going to opens
    /// after the answer.
    pub fn asks(
        id: impl Into<ElementId>,
        shape: EntryShape,
        question: impl Into<SharedString>,
        discard: QuietVerb,
        keep: QuietVerb,
        save: SaveButton,
    ) -> Self {
        Self {
            id: id.into(),
            shape,
            says: Says::Asks(question.into()),
            verbs: vec![discard, keep],
            save,
        }
    }
}

impl RenderOnce for EditBar {
    fn render(mut self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let shape = self.shape;
        let stacked = shape.stacked();
        let left = if shape.narrow() {
            dimension::SPACE_6
        } else {
            shape.label() + shape.gap()
        };
        self.save.keys_shown = !shape.narrow();
        let verbs: Vec<_> = self
            .verbs
            .into_iter()
            .map(|verb| verb.in_shape(shape))
            .collect();
        let says = div()
            .id(self.id)
            .debug_selector(|| "fp-edit-count".into())
            .flex()
            .min_w(px(0.));
        let save = div().flex_none().ml(u(dimension::SPACE_4)).child(self.save);
        // The verbs keep their place in the title zone. What has no room
        // beside them goes on below, the first in the bar last.
        let bar = div()
            .debug_selector(|| "fp-edit-bar".into())
            .flex()
            .w_full()
            .items_center()
            .justify_end()
            .gap_x(u(dimension::SPACE_4));
        let verbs = verbs.into_iter().map(IntoElement::into_any_element);
        let verbs = verbs.chain([save.into_any_element()]);
        match self.says {
            Says::Count(words, short) => {
                let says = spoken(says.role(Role::Status).aria_label(words.clone()))
                    .flex_1()
                    .text_style(TextStyle::Callout)
                    .text_color(colors.text_secondary.hsla)
                    // A stacked entry has no room for the words beside the
                    // verbs, and the labels of the fields say what changed.
                    .when(!stacked, |this| {
                        let long = (!shape.narrow()).then_some(words);
                        let height = u(TextStyle::Callout.line_height());
                        this.child(div().flex_none().w(u(left)))
                            .child(Fitting::new(long.into_iter().chain([short]), height))
                    });
                bar.child(says).children(verbs)
            }
            Says::Asks(question) => {
                let words = wrapped(question.clone())
                    .debug_selector(|| "fp-edit-question".into())
                    .min_w(px(0.));
                // The question is what the verbs answer, so it is never left
                // out and never cut. It comes first for VoiceOver, wherever
                // it stands.
                let says = says
                    .text_style(TextStyle::Headline)
                    .text_color(colors.text_primary.hsla)
                    .max_w_full()
                    .map(|this| {
                        if stacked {
                            this.w_full().pb(u(dimension::SPACE_8))
                        } else {
                            // What is before the words gives way first.
                            this.flex_auto()
                                .child(div().flex_1().min_w(px(0.)).max_w(u(left)))
                        }
                    })
                    .child(words);
                let verbs = div()
                    .debug_selector(|| "fp-edit-verbs".into())
                    .flex()
                    .flex_wrap()
                    .max_w_full()
                    .min_h(u(ZONE))
                    .items_center()
                    .content_center()
                    .justify_end()
                    .gap(u(dimension::SPACE_4))
                    .children(verbs);
                bar.flex_wrap_reverse()
                    .child(announced(says, question, Live::Assertive))
                    .child(verbs)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use gpui::{AppContext as _, Modifiers, TestAppContext, VisualTestContext};

    use super::super::super::probe;
    use super::super::EntryStep;
    use super::super::nodes::heard;
    use super::*;

    fn draw(cx: &mut VisualTestContext) {
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }

    fn save(calm: bool) -> SaveButton {
        let save = SaveButton::new("save", "Save");
        if calm {
            save.calm("The system number has two digits.")
        } else {
            save
        }
    }

    /// The count is a status, and the question on leaving is read out at once,
    /// each in full also where a narrow entry shows less. The question comes
    /// before its answers. The buttons keep their whole names.
    #[gpui::test]
    fn the_bar_counts_and_asks(cx: &mut TestAppContext) {
        for step in [EntryStep::Full, EntryStep::Narrow, EntryStep::Stacked] {
            let shape = EntryShape::of(step);
            let said = heard::of(cx, move |_, _| {
                let verb = |id: &'static str, words: &'static str| QuietVerb::new(id, words);
                div()
                    .child(EditBar::new(
                        "count",
                        shape,
                        "3 changes, not saved",
                        "3 changes",
                        verb("cancel", "Cancel"),
                        save(false),
                    ))
                    .child(EditBar::asks(
                        "ask",
                        shape,
                        "Save first?",
                        verb("discard", "Discard").short("No"),
                        verb("keep", "Keep editing").short("Back"),
                        save(true),
                    ))
                    .into_any_element()
            });
            assert_eq!(
                heard::read_out(&said),
                [("Save first?", Live::Assertive)],
                "{step:?}"
            );
            // The question is a text with a value, everything else is named.
            let seen: Vec<_> = said
                .iter()
                .map(|node| match node.role {
                    Role::Label => (node.role, node.value.as_str()),
                    role => (role, node.name.as_str()),
                })
                .collect();
            let button = Role::Button;
            assert_eq!(
                seen,
                [
                    (Role::Status, "3 changes, not saved"),
                    (button, "Cancel"),
                    (button, "Save"),
                    (Role::Label, "Save first?"),
                    (button, "Discard"),
                    (button, "Keep editing"),
                    (button, "Save"),
                ],
                "{step:?}"
            );
            assert_eq!(said[2].description, "");
            assert_eq!(said[6].description, "The system number has two digits.");
        }
    }

    /// The count for a bar without room for the whole sentence.
    const SHORT_COUNT: &str = "Zwei Änderungen";

    /// The bar in an entry `width` pixels wide while text is set at `points`,
    /// with the count or the question.
    fn bar(cx: &mut TestAppContext, width: f32, points: f32, asks: bool) -> &mut VisualTestContext {
        let cx = probe::window(cx, move |_, _| {
            let shape = EntryShape::for_width(px(width), px(points));
            let bar = if asks {
                EditBar::asks(
                    "bar",
                    shape,
                    "Erst sichern?",
                    QuietVerb::new("discard", "Verwerfen"),
                    QuietVerb::new("keep", "Weiter bearbeiten").short("Zurück"),
                    SaveButton::new("save", "Sichern"),
                )
            } else {
                EditBar::new(
                    "bar",
                    shape,
                    "Zwei Änderungen, nicht gesichert",
                    SHORT_COUNT,
                    QuietVerb::new("cancel", "Abbrechen"),
                    SaveButton::new("save", "Sichern"),
                )
            };
            let column = super::super::EntryColumn::new("entry", "Entry", shape).bar(bar);
            div()
                .w(px(width))
                .h(px(300.))
                .child(column)
                .into_any_element()
        });
        cx.update(|window, cx| {
            gpui_component::Theme::global_mut(cx).font_size = px(points);
            window.refresh();
            window.draw(cx).clear(cx);
        });
        draw(cx);
        cx
    }

    /// The count is never cut: where the long words have no room beside the
    /// verbs, the short ones take their place, in every entry that is not
    /// stacked and at both text sizes. 628 is the entry of a window of 1180.
    #[gpui::test]
    fn the_count_is_never_cut(cx: &mut TestAppContext) {
        let mut seen = std::collections::BTreeSet::new();
        // How wide the short words are, whole, at each size.
        let whole = [13., 15.].map(|points| {
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(points));
                div()
                    .flex()
                    .child(
                        div()
                            .debug_selector(|| "whole".into())
                            .text_style(TextStyle::Callout)
                            .child(SHORT_COUNT),
                    )
                    .into_any_element()
            });
            (
                points,
                cx.debug_bounds("whole").expect("the words").size.width,
            )
        });
        for (width, points) in [
            (628., 13.),
            (628., 15.),
            (601., 13.),
            (560., 13.),
            (530., 13.),
            (521., 13.),
            (400., 13.),
            (341., 13.),
        ] {
            let cx = bar(cx, width, points, false);
            let long = cx.debug_bounds("fp-wording-0");
            let short = cx.debug_bounds("fp-wording-last");
            let shown = long.or(short).expect("the count");
            assert!(long.is_none() || short.is_none(), "one of the two");
            let verb = cx.debug_bounds("fp-quiet-verb").expect("the verb");
            assert!(
                shown.right() <= verb.left(),
                "{width} at {points}: {shown:?} {verb:?}"
            );
            let (_, whole) = whole.into_iter().find(|(at, _)| *at == points).unwrap();
            assert!(
                shown.size.width >= whole,
                "{width} at {points}: {shown:?} of {whole:?}"
            );
            seen.insert(long.is_some());
        }
        assert_eq!(seen.len(), 2, "both wordings are used");
    }

    /// The question on leaving shows at every width, inside the entry and
    /// beside or under its answers, never over them.
    #[gpui::test]
    fn the_question_shows_at_every_width(cx: &mut TestAppContext) {
        for (width, points, under) in [
            (628., 13., false),
            (628., 15., false),
            (400., 13., false),
            (360., 13., true),
            (360., 15., true),
            (320., 13., true),
        ] {
            let cx = bar(cx, width, points, true);
            let question = cx.debug_bounds("fp-edit-question").expect("the question");
            let zone = cx.debug_bounds("fp-entry-zone").expect("the zone");
            let save = cx.debug_bounds("fp-save-button").expect("the button");
            let verbs = cx.debug_bounds("fp-edit-verbs").expect("the answers");
            let step = format!("{width} at {points}: {question:?} {verbs:?}");
            assert!(question.bottom() <= zone.bottom(), "{step}: {question:?}");
            assert!(save.right() <= px(width), "{step}: {save:?}");
            assert_eq!(question.top() >= save.bottom(), under, "{step}");
            if !under {
                assert!(question.right() <= verbs.left(), "{step}");
            }
        }
    }

    /// A long question and long German verbs, at every width: the question
    /// takes as many lines as it needs and the verbs go on below each other
    /// before one lies on another.
    #[gpui::test]
    fn the_bar_has_room_for_long_words(cx: &mut TestAppContext) {
        for width in [250., 320., 350., 400., 521., 551., 601., 628.] {
            let cx = probe::window(cx, move |_, _| {
                let shape = EntryShape::for_width(px(width), px(13.));
                let bar = EditBar::asks(
                    "bar",
                    shape,
                    "Sollen die Änderungen an diesem Eintrag gesichert werden?",
                    QuietVerb::new("discard", "Verwerfen"),
                    QuietVerb::new("keep", "Weiterbearbeiten"),
                    SaveButton::new("save", "Speichern"),
                );
                div()
                    .debug_selector(|| "whole".into())
                    .ml(px(100.))
                    .w(u(width - 2. * shape.margin()))
                    .child(bar)
                    .into_any_element()
            });
            let whole = cx.debug_bounds("whole").expect("the bar");
            let question = cx.debug_bounds("fp-edit-question").expect("the question");
            let save = cx.debug_bounds("fp-save-button").expect("the button");
            let verb = cx.debug_bounds("fp-quiet-verb").expect("the last verb");
            let verbs = cx.debug_bounds("fp-edit-verbs").expect("the answers");
            for part in [question, verbs, save, verb] {
                assert!(part.left() >= whole.left(), "{width}: {part:?}");
                assert!(part.right() <= whole.right() + px(0.5), "{width}: {part:?}");
                assert!(part.bottom() <= whole.bottom() + px(0.5), "{width}");
            }
            assert!(!question.intersects(&verbs), "{width}: {question:?}");
            assert!(!verb.intersects(&save), "{width}: {verb:?} {save:?}");
        }
    }

    /// Several short fields go on in the next line where the entry has no
    /// room for them, each beside its label and all of it inside.
    #[gpui::test]
    fn fields_go_on_below_with_their_labels(cx: &mut TestAppContext) {
        let mut lines = std::collections::BTreeSet::new();
        for width in [250., 320., 350., 521., 601.] {
            let shape = EntryShape::for_width(px(width), px(13.));
            let cx = probe::window(cx, move |_, _| {
                let field = |id: &'static str, name: &'static str, width| {
                    SelectField::new(id, shape, name, "100").width(width)
                };
                let line = EditLine::new(shape, "Systemkennung und Mandant")
                    .field(field("sid", "SID", 64.))
                    .label("Mandant", false)
                    .field(field("client", "Mandant", 52.))
                    .label("Instanznummer", true)
                    .field(field("number", "Instanznummer", 52.));
                div()
                    .debug_selector(|| "whole".into())
                    .ml(px(100.))
                    .w(u(width - 2. * shape.margin()))
                    .child(line)
                    .into_any_element()
            });
            let whole = cx.debug_bounds("whole").expect("the line");
            let label = cx.debug_bounds("fp-label").expect("the first label");
            let inline = cx.debug_bounds("fp-inline-label").expect("the last label");
            let field = cx.debug_bounds("fp-edit-field").expect("the last field");
            let out = cx.update(|window, _| u(gap(shape).1 + SPILL).to_pixels(window.rem_size()));
            assert!(
                label.left() >= whole.left() - out - px(0.5),
                "{width}: {label:?}"
            );
            assert!(
                field.right() <= whole.right() + px(0.5),
                "{width}: {field:?}"
            );
            assert!(inline.right() <= field.left(), "{width}: {inline:?}");
            let level = (inline.center().y - field.center().y).abs();
            assert!(level < px(2.), "{width}: {inline:?} beside {field:?}");
            lines.insert(field.top() > whole.top() + px(20.));
        }
        assert_eq!(lines.len(), 2, "in one line and in several");
    }

    /// The dots of a hidden secret end before a long verb, which stays whole.
    /// The ring shows with the focus however it got there.
    #[gpui::test]
    fn a_hidden_field_shows_its_focus_and_covers_no_verb(cx: &mut TestAppContext) {
        let focus = cx.update(|cx| cx.focus_handle());
        let handle = focus.clone();
        let cx = probe::window(cx, move |_, _| {
            let shape = EntryShape::of(EntryStep::Narrow);
            let field = HiddenField::new("password", shape, "Passwort")
                .focus_handle(handle.clone())
                .verb(QuietVerb::new("roll", "Neu erzeugen").on_click(|_, _, _| {}))
                .on_start(|_, _, _| {});
            div()
                .p(px(20.))
                .w(u(226.))
                .flex()
                .child(field)
                .into_any_element()
        });
        let verb = cx.debug_bounds("fp-quiet-verb").expect("the verb");
        let dots = cx.debug_bounds("fp-field-dots").expect("the dots");
        assert!(dots.right() > verb.left(), "there is not enough room");
        let color = crate::ui::ds::tokens::LIGHT.text_secondary.hsla;
        let ends = cx.update(|window, _| {
            let scale = window.scale_factor();
            let quads = window.painted_quads().into_iter();
            let dots = quads.filter(|quad| quad.background == color.into());
            dots.map(|dot| dot.bounds.intersect(&dot.content_mask.bounds).right().0 / scale)
                .collect::<Vec<_>>()
        });
        assert!(ends.len() > 4, "{ends:?}");
        let left = f32::from(verb.left());
        assert!(ends.iter().all(|end| *end <= left), "{ends:?}, {left}");

        assert_eq!(cx.debug_bounds("fp-focus-ring"), None);
        cx.simulate_mouse_move(verb.center(), None, Modifiers::default());
        cx.update(|window, cx| window.focus(&focus, cx));
        draw(cx);
        assert!(!cx.update(|window, _| window.last_input_was_keyboard()));
        assert!(cx.debug_bounds("fp-focus-ring").is_some());
    }

    /// Two fields may each have a tool with the same id: they are two stops.
    #[gpui::test]
    fn the_tools_of_two_fields_are_apart(cx: &mut TestAppContext) {
        let cx = probe::window(cx, |_, _| {
            let shape = EntryShape::default();
            let field = |id: &'static str| {
                let eye = Tool::new("reveal", FpIcon::Eye, "Show").on_click(|_, _, _| {});
                HiddenField::new(id, shape, "Password").tool(eye)
            };
            div()
                .w(px(400.))
                .child(field("one"))
                .child(field("two"))
                .into_any_element()
        });
        let mut stops = Vec::new();
        for _ in 0..4 {
            cx.update(|window, cx| window.focus_next(cx));
            let stop = cx.update(|window, cx| window.focused(cx)).expect("a stop");
            if !stops.contains(&stop) {
                stops.push(stop);
            }
        }
        assert_eq!(stops.len(), 2);
    }

    /// The caller can bring the focus back to a pick that closed.
    #[gpui::test]
    fn a_pick_takes_the_focus_back(cx: &mut TestAppContext) {
        let focus = cx.update(|cx| cx.focus_handle());
        let handle = focus.clone();
        let cx = probe::window(cx, move |_, _| {
            let shape = EntryShape::default();
            let field = SelectField::new("folder", shape, "Folder", "Nordhafen AG")
                .focus_handle(handle.clone())
                .on_open(|_, _, _| {});
            div().p(px(20.)).w(px(300.)).child(field).into_any_element()
        });
        cx.simulate_keystrokes("a");
        cx.update(|window, cx| window.focus(&focus, cx));
        draw(cx);
        assert!(cx.debug_bounds("fp-focus-ring").is_some());
    }

    /// A press below the last line of the notes, or on the edge of any field,
    /// is one on the field.
    #[gpui::test]
    fn all_of_a_field_takes_a_press(cx: &mut TestAppContext) {
        type States = (Entity<InputState>, Entity<TextareaState>);
        let kept: Rc<RefCell<Option<States>>> = Rc::default();
        let slot = kept.clone();
        let cx = probe::window(cx, move |window, cx| {
            let mut slot = slot.borrow_mut();
            let (line, notes) = slot.get_or_insert_with(|| {
                let line = cx.new(|cx| InputState::new(window, cx));
                (line, cx.new(|cx| TextareaState::new(window, cx)))
            });
            let shape = EntryShape::default();
            div()
                .p(px(20.))
                .w(px(400.))
                .child(EditField::new("user", shape, "User", line))
                .child(EditField::area("notes", shape, "Notes", notes))
                .into_any_element()
        });
        let area = cx.debug_bounds("fp-edit-field").expect("the notes");
        let (line, notes) = kept.borrow().clone().expect("the states");
        let low = gpui::point(area.center().x, area.bottom() - px(6.));
        cx.simulate_click(low, Modifiers::default());
        assert!(cx.update(|window, cx| notes.focus_handle(cx).is_focused(window)));
        // The field before it, on its edge at the left.
        let edge = gpui::point(area.left() + px(3.), area.top() - px(8.));
        cx.simulate_click(edge, Modifiers::default());
        assert!(cx.update(|window, cx| line.focus_handle(cx).is_focused(window)));
    }

    /// The id for tests reaches the input of the notes. The Kit makes an input
    /// of its text area only while it draws, so no test can read the node.
    #[test]
    fn the_notes_have_their_id() {
        let ids = probe::calls_in("main_window/editor.rs", "id.apply_to_textarea(input)");
        assert_eq!(ids.len(), 1, "{ids:?}");
    }

    /// A label shows by its weight and its color that the value is not what
    /// is saved, before the first field of a line and between two.
    #[test]
    fn a_changed_value_shows_in_its_label() {
        let colors = &crate::ui::ds::tokens::LIGHT;
        for (changed, weight, color) in [
            (
                false,
                TextStyle::Callout.weight(),
                colors.text_secondary.hsla,
            ),
            (true, MEDIUM, colors.text_primary.hsla),
        ] {
            let mut label = label_words(div(), changed, colors);
            let look = &label.style().text;
            assert_eq!(look.font_weight, Some(weight), "changed: {changed}");
            assert_eq!(look.color, Some(color), "changed: {changed}");
        }
        // Both places take their words from there.
        let uses = probe::calls_in("main_window/editor.rs", "label_words(");
        assert_eq!(uses.len(), 3, "the two and the function: {uses:#?}");
    }

    /// The save button takes the copper from the main action, which an
    /// edited entry has not, and none while something is wrong.
    #[cfg(debug_assertions)]
    #[gpui::test]
    fn only_a_button_that_saves_is_copper(cx: &mut TestAppContext) {
        for (calm, surfaces) in [(false, 1), (true, 0)] {
            let cx = probe::window(cx, move |_, _| save(calm).into_any_element());
            assert_eq!(
                cx.update(|window, cx| super::super::super::copper::surfaces(window, cx)),
                surfaces
            );
        }
    }

    /// A wrong value is read out at once, everything else under a field is a
    /// status. A secret says only that it is hidden, and a pick says what is
    /// picked.
    #[gpui::test]
    fn the_fields_say_what_they_are(cx: &mut TestAppContext) {
        let said = heard::of(cx, |_, _| {
            let shape = EntryShape::default();
            div()
                .child(HiddenField::new("password", shape, "Password").on_start(|_, _, _| {}))
                .child(SelectField::new("role", shape, "Role", "Production").open(true))
                .child(EditNote::wrong("wrong", shape, "Two digits."))
                .child(EditNote::scope(
                    "scope",
                    shape,
                    VaultMark::own(),
                    "Only you.",
                ))
                .child(EditNote::ready("ready", shape, "Ready."))
                .child(EditNote::missing("missing", shape, "No client yet."))
                .into_any_element()
        });
        let seen: Vec<_> = said
            .iter()
            .map(|node| (node.role, node.name.as_str(), node.value.as_str()))
            .collect();
        assert_eq!(
            seen,
            [
                (Role::Button, "Password, hidden", ""),
                (Role::ComboBox, "Role", "Production"),
                (Role::Label, "", "Two digits."),
                (Role::Status, "Only you.", ""),
                (Role::Status, "Ready.", ""),
                (Role::Status, "No client yet.", ""),
            ]
        );
        assert_eq!(said[1].expanded, Some(true));
        assert_eq!(heard::read_out(&said), [("Two digits.", Live::Assertive)]);
    }

    /// The fields of the editor stand on the axis with their text: the edge
    /// is 10 further out, and a field is 32 high with or without the focus.
    #[gpui::test]
    fn a_field_keeps_its_place_with_the_focus(cx: &mut TestAppContext) {
        let states = Rc::new(RefCell::new(None));
        let kept = states.clone();
        let cx = probe::window(cx, move |window, cx| {
            let mut kept = kept.borrow_mut();
            let state = kept
                .get_or_insert_with(|| cx.new(|cx| InputState::new(window, cx)))
                .clone();
            let shape = EntryShape::default();
            div()
                .p(px(20.))
                .w(px(620.))
                .child(
                    EditLine::new(shape, "Number")
                        .field(EditField::new("number", shape, "Number", &state).width(52.)),
                )
                .into_any_element()
        });
        let rest = cx.debug_bounds("fp-edit-field").expect("the field");
        let unit = cx.update(|window, _| u(1.).to_pixels(window.rem_size()));
        assert!((rest.size.height - unit * 32.).abs() < px(1.), "{rest:?}");
        assert!((rest.size.width - unit * 52.).abs() < px(1.), "{rest:?}");
        assert_eq!(cx.debug_bounds("fp-focus-ring"), None);

        cx.simulate_click(rest.center(), Modifiers::default());
        draw(cx);
        let focused = cx.debug_bounds("fp-edit-field").expect("the field");
        let ring = cx
            .debug_bounds("fp-focus-ring")
            .expect("a field has its ring at once");
        assert_eq!(rest, focused, "nothing moves");
        assert_eq!(ring, rest.dilate(px(3.)));
        cx.simulate_input("00");
        let state = states.borrow().clone().expect("the state");
        assert_eq!(cx.update(|_, cx| state.read(cx).value()), "00");
    }

    /// A click on the dots starts a new secret, and so does Return. The field
    /// is never given the old one.
    #[gpui::test]
    fn a_press_starts_a_new_secret(cx: &mut TestAppContext) {
        let started = Rc::new(RefCell::new(0));
        let count = started.clone();
        let cx = probe::window(cx, move |_, _| {
            let count = count.clone();
            div()
                .p(px(20.))
                .w(px(400.))
                .flex()
                .child(
                    HiddenField::new("password", EntryShape::default(), "Password")
                        .on_start(move |_, _, _| *count.borrow_mut() += 1),
                )
                .into_any_element()
        });
        let dots = cx.debug_bounds("fp-field-dots").expect("the dots");
        cx.simulate_click(dots.center(), Modifiers::default());
        heard::press(cx, "enter");
        assert_eq!(*started.borrow(), 2);
    }
}
