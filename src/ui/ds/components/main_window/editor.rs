//! Editing an entry in place: every value keeps its place on the axis and gets
//! a field around it.
//!
//! The editor is the reading view with rings around its values. The text in a
//! field starts on the axis, so the field starts 11 before it, and a line is
//! as high as a line of the reading view. Tile, name, user and password stand
//! where they stood before somebody edits.
//!
//! A field shows its ring whenever it has the focus, also after a click: a
//! text field always says where the letters go. A wrong value has a carmine
//! edge and one sentence under the field that says what is right. A press
//! beside the text of a field, on its edge or below its last line, is one on
//! the field.
//!
//! What is not what is saved has a dark label and an arrow inside its field
//! that takes this one change back. The field knows, [`EditPart`], and its
//! line asks it: a label never says something else than the field beside it.
//! VoiceOver hears "changed" with the field.
//!
//! Where a line has no room for its fields, the last ones go on below, each
//! with its label.
//!
//! A hidden secret is twelve dots here too, [`HiddenField`]. Whoever goes into
//! it selects all of it: nobody can change single characters they cannot see.

use std::rc::Rc;

use gpui::{
    Action, Anchor, AnyElement, App, Bounds, ClickEvent, Div, ElementId, Entity, FocusHandle,
    Focusable as _, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    accesskit::Live, canvas, div, fill, prelude::FluentBuilder as _, px, size, transparent_black,
};
use gpui_component::input::{self, Input, InputState, Textarea, TextareaState};
use gpui_component::{FocusableExt as _, Size};

use super::super::button::ClickHandler;
use super::super::{AccessibilityId, InputKeys as _, OneLine};
use super::axis::{SPILL, label};
use super::control::{Press, QuietVerb, Tool, VerbSize, VerbTone, keep_press, outside_ring};
use super::drop_list::cover;
use super::edit_picks::Picks;
use super::field_line::{DOT_GAP, DOTS, dots_with_room};
use super::name::{FADE, FadingName, fade_right, wrapped};
use super::nodes::{announced, spoken};
use super::prose::prose;
use super::{EntryShape, EntryStep};
use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::{ColorSet, dimension};
use crate::ui::ds::typography::{MEDIUM, TextStyle, TextStyled as _, tabular_figures, u};
use crate::ui::secret_input::protected_context_menu;

/// The text in a field starts this far from its edge, in pixels, and so the
/// field starts this far before the axis.
pub(super) const INSET: f32 = 11.;

/// The height of a field, of the one for the name, and of a text area with
/// and without anything else in the entry, in points.
pub(super) const FIELD: f32 = 32.;
const NAME: f32 = 34.;
const AREA: f32 = 52.;
const AREA_ALONE: f32 = 200.;

/// The height of a line in an entry that is nothing but a note, in points.
const PAGE_LINE: f32 = 20.;

/// Between two fields of one line, in points.
const BESIDE: f32 = 10.;
/// The least room between a field and the label of the next one in a narrow
/// entry, in points. It has as much as elsewhere where that fits.
const BESIDE_LEAST: f32 = 6.;

/// From the edge of a text area to the label beside its first line, in points.
const AREA_LABEL: f32 = 9.;

/// Between a field and the sentence under it, in points.
const UNDER: f32 = 6.;

/// Between two dots of a narrow entry, in points, so that twelve of them have
/// room beside the tools.
pub(super) const CLOSE: f32 = 2.4;

/// What the Kit keeps free behind each line of a text area, in pixels. The
/// field has its own room there, which is smaller.
const AFTER_LINES: f32 = 10.;

/// The height of a line of a label, how much of its line is free over one of
/// several lines, and between two of its words, in points.
const LABEL: f32 = 16.;
const LABEL_OVER: f32 = 2.;
const SPACE: f32 = 3.3;

/// The least of a field that shares its line with others, in points, before it
/// goes to a line of its own.
const FIELD_MIN: f32 = 96.;

/// Between a label and the axis while the entry is edited, in points, and how
/// far the labels move to the left for it: a narrow entry has less room there
/// than a field needs.
fn gap(shape: EntryShape) -> (f32, f32) {
    let gap = 20.;
    (gap, gap - shape.gap())
}

/// A label and a value on the axis of the editor. `before` is what
/// [`label`] returns, or the tile.
pub(super) fn edit_line(
    shape: EntryShape,
    before: Option<Div>,
    top: f32,
    value: Div,
    cx: &App,
) -> Div {
    let colors = cx.ds().colors;
    if shape.stacked() {
        return div()
            .flex()
            .flex_col()
            .w_full()
            .text_color(colors.text_secondary.hsla)
            .children(before.map(|before| {
                div()
                    .flex()
                    .pt(u(dimension::SPACE_8))
                    .pb(u(dimension::SPACE_4))
                    .child(before)
            }))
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

/// Over and under a field in its line, in points: the line is as high as one
/// of the reading view, with its hairline.
fn over_field(shape: EntryShape) -> f32 {
    (shape.field_line() - 1. - FIELD) / 2.
}

/// What the frame of a field shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Framed {
    pub focused: bool,
    pub wrong: bool,
    pub look: FieldLook,
}

/// What a field is for, which decides how high it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum FieldLook {
    #[default]
    Line,
    Name,
    Area,
    /// The area of an entry that is nothing but a note.
    Alone,
}

/// The frame of a field: an edge inside its bounds, and outside it the ring
/// while it has the focus.
pub(super) fn frame(framed: Framed, cx: &App) -> Div {
    let colors = cx.ds().colors;
    let edge = match (framed.focused, framed.wrong) {
        // The ring stands for the edge.
        (true, _) => transparent_black(),
        (false, true) => colors.field_border_error.hsla,
        (false, false) => colors.border_control.hsla,
    };
    let ring = if framed.wrong {
        colors.status_danger_text.hsla
    } else {
        colors.focus_ring.hsla
    };
    let height = match framed.look {
        FieldLook::Line => FIELD,
        FieldLook::Name => NAME,
        FieldLook::Area => AREA,
        FieldLook::Alone => AREA_ALONE,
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
        .map(|this| match framed.look {
            FieldLook::Area | FieldLook::Alone => this.items_start().py(u(dimension::SPACE_6)),
            FieldLook::Line | FieldLook::Name => this.items_center(),
        })
        .children(framed.focused.then(|| match framed.look {
            // There is no room for a gap between the name and the bar.
            FieldLook::Name => close_ring(ring, dimension::RADIUS_MD, 1.),
            _ => {
                // Outside the edge, not outside the padding box.
                let outset = -(dimension::FOCUS_GAP + dimension::FOCUS_WIDTH + 1.);
                outside_ring(ring, Some(dimension::RADIUS_MD))
                    .top(px(outset))
                    .left(px(outset))
                    .right(px(outset))
                    .bottom(px(outset))
            }
        }))
}

/// A focus ring directly around a box with corners of `radius`. `edge` is how
/// wide the border of the box is, which its children start inside of.
pub(super) fn close_ring(color: gpui::Hsla, radius: f32, edge: f32) -> Div {
    let outset = -(dimension::FOCUS_WIDTH + edge);
    outside_ring(color, Some(radius - dimension::FOCUS_GAP))
        .top(px(outset))
        .left(px(outset))
        .right(px(outset))
        .bottom(px(outset))
}

/// A field that stands in a line of the editor, [`EditLine::field`].
pub trait EditPart: IntoElement {
    /// Whether its value is not what is saved.
    fn is_changed(&self) -> bool;

    /// Whether it takes the room its line has left, and not a width of its
    /// own.
    fn fills(&self) -> bool {
        true
    }

    /// Whether it holds several lines of text, which begin at its top.
    fn is_area(&self) -> bool {
        false
    }

    /// The field as it stands in an entry of `shape`, `alone` in its line or
    /// beside others: one that is alone takes all the room, whatever its width
    /// is elsewhere. The line sets it.
    fn placed(self, _shape: EntryShape, _alone: bool) -> Self
    where
        Self: Sized,
    {
        self
    }
}

/// How far the value of a field is from what is saved.
#[derive(Clone, Default)]
pub(super) enum Change {
    #[default]
    None,
    /// It is new, and there is nothing to go back to: a field that was added.
    Added,
    /// The arrow takes it back.
    Undo(ClickHandler, Option<FocusHandle>),
}

impl Change {
    pub fn is_some(&self) -> bool {
        !matches!(self, Self::None)
    }

    pub fn added(&mut self, changed: bool) {
        match (changed, &self) {
            (false, _) => *self = Self::None,
            (true, Self::None) => *self = Self::Added,
            (true, _) => {}
        }
    }

    pub fn undo(handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        Self::Undo(Rc::new(handler), None)
    }

    /// The arrow, if there is one, has the caller's `focus`.
    pub fn arrow_has(&mut self, focus: FocusHandle) {
        if let Self::Undo(_, own) = self {
            *own = Some(focus);
        }
    }

    /// The arrow of the control `id`, which is called `name`.
    pub fn tool(&self, id: &ElementId, name: &str) -> Option<Tool> {
        let Self::Undo(handler, focus) = self else {
            return None;
        };
        let handler = handler.clone();
        let says = tr!("main.edit.undo", field = name);
        let tool = Tool::new((id.clone(), "undo"), FpIcon::Undo, says)
            .on_click(move |event, window, cx| handler(event, window, cx));
        Some(match focus {
            Some(focus) => tool.focus_handle(focus.clone()),
            None => tool,
        })
    }

    /// What VoiceOver hears after the name of a control.
    pub fn description(&self) -> Option<SharedString> {
        self.is_some().then(|| tr!("main.edit.changed"))
    }

    /// `name` with the words that it changed and that it is wrong, for an
    /// input: the Kit's has no place for a description.
    pub fn named(&self, name: SharedString, wrong: bool) -> SharedString {
        match self.says(wrong) {
            Some(says) => format!("{name}, {says}").into(),
            None => name,
        }
    }

    /// The same without the name.
    pub fn says(&self, wrong: bool) -> Option<SharedString> {
        let wrong = wrong.then(|| tr!("a11y.wrong"));
        match (self.description(), wrong) {
            (Some(changed), Some(wrong)) => Some(format!("{changed}, {wrong}").into()),
            (changed, wrong) => changed.or(wrong),
        }
    }
}

/// A text that is longer than its field fades at the end instead of being cut
/// in the middle of a letter. Not while somebody is in it, or the cursor would
/// fade as well.
fn runs_out(state: Entity<InputState>, cx: &App) -> impl IntoElement {
    let surface = cx.ds().colors.bg_entry.hsla;
    canvas(
        move |bounds, window, cx| {
            let state = state.read(cx);
            // GPUI keeps a text it measured, and a hidden secret is none it
            // has seen.
            if state.presentation().is_masked() {
                return false;
            }
            let (text, scrolled) = (state.value(), state.scroll_offset().x);
            // GPUI measures one line, whatever somebody pasted.
            let text = if text.contains('\n') {
                SharedString::from(text.replace('\n', " "))
            } else {
                text
            };
            let style = window.text_style();
            let points = style.font_size.to_pixels(window.rem_size());
            let run = style.to_run(text.len());
            let line = window.text_system().shape_line(text, points, &[run], None);
            line.width() + scrolled > bounds.size.width + px(1.)
        },
        move |bounds, long, window, _| {
            if long {
                let width = u(FADE).to_pixels(window.rem_size());
                let end = Bounds::from_anchor_and_size(
                    Anchor::TopRight,
                    bounds.top_right(),
                    size(width, bounds.size.height),
                );
                window.paint_quad(fill(end, fade_right(surface)));
            }
        },
    )
    .absolute()
    .inset_0()
}

/// What a field holds.
enum Content {
    Text(Entity<InputState>),
    Area(Entity<TextareaState>),
    /// An input of the caller's, such as one for a secret, and its state.
    Framed(AnyElement, Option<Entity<InputState>>),
}

/// A field somebody types in.
#[derive(IntoElement)]
pub struct EditField {
    id: ElementId,
    name: SharedString,
    content: Content,
    identifier: bool,
    uncopied: bool,
    holds: OneLine,
    look: FieldLook,
    /// The style of the name of the entry.
    style: Option<TextStyle>,
    wrong: bool,
    ringed: bool,
    width: Option<f32>,
    change: Change,
    ends: Vec<AnyElement>,
    picks: Option<Picks>,
    accessibility_id: Option<AccessibilityId>,
}

impl EditField {
    /// The width of a date with the button that takes it away, in points.
    pub const DATE: f32 = 184.;

    /// `name` is what VoiceOver reads, the label beside the field. Panics on
    /// an empty name, in every build.
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        state: &Entity<InputState>,
    ) -> Self {
        Self::of(id, name, Content::Text(state.clone()))
    }

    /// A field of several lines, for the notes. It grows with what is in it.
    pub fn area(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        state: &Entity<TextareaState>,
    ) -> Self {
        let mut field = Self::of(id, name, Content::Area(state.clone()));
        field.look = FieldLook::Area;
        field
    }

    /// A field around an input the caller brings, without an edge or a ring
    /// of its own: the input for a secret, which clears itself. `state` is the
    /// one of that input. The field asks it for the focus and for the end of a
    /// long text.
    pub fn framing(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        input: impl IntoElement,
        state: Option<&Entity<InputState>>,
    ) -> Self {
        let framed = Content::Framed(input.into_any_element(), state.cloned());
        Self::of(id, name, framed)
    }

    fn of(id: impl Into<ElementId>, name: impl Into<SharedString>, content: Content) -> Self {
        let name = name.into();
        assert!(!name.is_empty(), "a field needs a name");
        Self {
            id: id.into(),
            name,
            content,
            identifier: false,
            uncopied: false,
            holds: OneLine::Words,
            look: FieldLook::default(),
            style: None,
            wrong: false,
            ringed: false,
            width: None,
            change: Change::None,
            ends: Vec::new(),
            picks: None,
            accessibility_id: None,
        }
    }

    /// Offers what somebody may want to type, behind a chevron at the end.
    pub fn picks(mut self, picks: Picks) -> Self {
        self.picks = Some(picks);
        self
    }

    /// A host or a number, in mono.
    pub fn identifier(mut self) -> Self {
        self.identifier = true;
        self
    }

    /// A secret that can be seen while it is typed. Copy and Cut do nothing in
    /// this field, or it would stay on the clipboard.
    pub fn uncopied(mut self) -> Self {
        self.uncopied = true;
        self
    }

    /// What it holds, for a paste of several lines. Without it they are words.
    pub fn holds(mut self, holds: OneLine) -> Self {
        self.holds = holds;
        self
    }

    /// The name of the entry, in the size it has in the reading view.
    pub(super) fn entry_name(mut self, shape: EntryShape) -> Self {
        self.look = FieldLook::Name;
        self.style = Some(shape.title());
        self
    }

    /// The text of an entry that is nothing but a note: it has the room of the
    /// page from the start.
    pub fn alone(mut self) -> Self {
        self.look = FieldLook::Alone;
        self
    }

    /// The value is wrong. An [`EditNote::wrong`] under the field says what
    /// is right.
    pub fn wrong(mut self, wrong: bool) -> Self {
        self.wrong = wrong;
        self
    }

    /// The value is not what is saved, and there is nothing to go back to: the
    /// field was added. Otherwise [`Self::on_undo`] says it.
    pub fn changed(mut self, changed: bool) -> Self {
        self.change.added(changed);
        self
    }

    /// The value is not what is saved. `handler` takes this one change back.
    pub fn on_undo(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.change = Change::undo(handler);
        self
    }

    /// The focus of the arrow, for a field that is drawn in more than one way:
    /// GPUI would give the arrow a new one each time, and whoever is on it
    /// would lose the keyboard.
    pub fn undo_focus(mut self, focus: FocusHandle) -> Self {
        self.change.arrow_has(focus);
        self
    }

    /// As wide as what goes in and its arrow, in points, such as 82 for a
    /// system number. Without it the field takes the room there is.
    pub fn width(mut self, points: f32) -> Self {
        self.width = Some(points);
        self
    }

    /// A tool at the end, such as the one that removes the field.
    pub fn tool(mut self, tool: Tool) -> Self {
        self.ends.push(tool.in_field().into_any_element());
        self
    }

    /// How far the value is from what is saved, for a part made of this one.
    pub(super) fn change(mut self, change: Change) -> Self {
        self.change = change;
        self
    }

    /// Something else at the end, such as the verb that rolls a password.
    pub(super) fn end(mut self, end: impl IntoElement) -> Self {
        self.ends.push(end.into_any_element());
        self
    }

    /// Draws the focus ring without the focus, for a picture of it.
    pub fn ringed(mut self, ringed: bool) -> Self {
        self.ringed = ringed;
        self
    }

    /// The input the caller brings shows a secret, in its type.
    pub(super) fn secret(mut self) -> Self {
        self.style = Some(TextStyle::Secret);
        self
    }

    /// How the text is set. What an empty field says is no identifier.
    fn text_style(&self, empty: bool) -> TextStyle {
        self.style.unwrap_or(if self.identifier && !empty {
            TextStyle::Identifier
        } else {
            TextStyle::Body
        })
    }

    /// The id of the input for UI tests. An input the caller brings,
    /// [`Self::framing`], has its own.
    pub fn accessibility_id(mut self, id: AccessibilityId) -> Self {
        self.accessibility_id = Some(id);
        self
    }
}

impl EditPart for EditField {
    fn is_changed(&self) -> bool {
        self.change.is_some()
    }

    fn fills(&self) -> bool {
        self.width.is_none()
    }

    fn is_area(&self) -> bool {
        matches!(self.look, FieldLook::Area | FieldLook::Alone)
    }

    fn placed(mut self, _: EntryShape, alone: bool) -> Self {
        self.width = self.width.filter(|_| !alone);
        self
    }
}

/// `field` as wide as `width` points, or as wide as there is room.
pub(super) fn sized(field: Div, width: Option<f32>) -> Div {
    match width {
        Some(width) => field.flex_none().w(u(width)).max_w_full(),
        None => field.flex_1().min_w(u(FIELD_MIN)),
    }
}

/// The arrow, tools and verbs at the end of the field `id`. They have ids of
/// their own in every field, so that the tool that shows the secret of one is
/// not that of the next.
pub(super) fn ends(id: &ElementId, undo: Option<Tool>, ends: Vec<AnyElement>) -> Option<Div> {
    let undo = undo.map(|tool| tool.in_field().into_any_element());
    let ends: Vec<_> = undo.into_iter().chain(ends).collect();
    (!ends.is_empty()).then(|| {
        div().flex().flex_none().child(
            div()
                .id((id.clone(), "ends"))
                .flex()
                .min_w(px(0.))
                .items_center()
                .gap(u(dimension::SPACE_2))
                .children(ends),
        )
    })
}

impl RenderOnce for EditField {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let list = self.picks.take().and_then(|picks| {
            let chevron = picks.chevron(&self.id, &self.name).in_field();
            // What takes the field away is the last.
            let at = if picks.is_menu() { 0 } else { self.ends.len() };
            self.ends.insert(at, chevron.into_any_element());
            picks.list(&self.id, self.name.clone(), self.width, None, window, cx)
        });
        let empty = match &self.content {
            Content::Text(state) => state.read(cx).value().is_empty(),
            _ => false,
        };
        let style = self.text_style(empty);
        let focus = match &self.content {
            Content::Text(state) => Some(state.focus_handle(cx)),
            Content::Area(state) => Some(state.focus_handle(cx)),
            Content::Framed(_, state) => state.as_ref().map(|state| state.focus_handle(cx)),
        };
        let focused = focus.as_ref().is_some_and(|focus| focus.is_focused(window));
        let undo = self.change.tool(&self.id, &self.name);
        let name = self.change.named(self.name, self.wrong);
        let uncopied = self.uncopied;
        let input = match self.content {
            Content::Text(state) => {
                // What stands in an empty name is no name yet.
                let ghost = self.look == FieldLook::Name && empty;
                let input = Input::new(&state)
                    .id((self.id.clone(), "input"))
                    .aria_label(name)
                    .appearance(false)
                    .focus_ring(false)
                    .when_some(self.accessibility_id.as_ref(), |input, id| {
                        id.apply_to_input(input)
                    });
                let input = input
                    .p_0()
                    .text_style(style)
                    .when(ghost, |input| input.font_weight(FontWeight::NORMAL))
                    .when(self.uncopied, |input| {
                        input.context_menu(|_, _, _| protected_context_menu().into())
                    });
                let input = div()
                    .keys_of_one_line(&state, self.holds)
                    .relative()
                    .text_style(style)
                    .child(input)
                    .children((!focused).then(|| runs_out(state, cx)));
                input.into_any_element()
            }
            Content::Area(state) => {
                let input = Textarea::new(&state)
                    .aria_label(name)
                    .appearance(false)
                    .when_some(self.accessibility_id.as_ref(), |input, id| {
                        id.apply_to_textarea(input)
                    })
                    .p_0()
                    .text_style(style)
                    .when(uncopied, |input| {
                        input.context_menu(|_, _, _| protected_context_menu().into())
                    })
                    // A page of text needs more air than a remark.
                    .when(self.look == FieldLook::Alone, |input| {
                        input.line_height(u(PAGE_LINE))
                    });
                // The Kit pads several lines by itself, whatever it is told.
                let (x, y) = (Size::default().input_px(), Size::default().input_py());
                let input = div()
                    .keys_of_lines(&state, self.holds)
                    .ml(-x)
                    .mr(-x - px(AFTER_LINES))
                    .my(-y)
                    .child(input);
                input.into_any_element()
            }
            Content::Framed(input, state) => div()
                .relative()
                .when_some(self.style, |this, style| this.text_style(style))
                .child(input)
                .children(state.filter(|_| !focused).map(|state| runs_out(state, cx)))
                .into_any_element(),
        };
        let framed = Framed {
            focused: focused || self.ringed,
            wrong: self.wrong,
            look: self.look,
        };
        let several = matches!(self.look, FieldLook::Area | FieldLook::Alone);
        sized(frame(framed, cx), self.width)
            // The input itself is only as high as its lines.
            .when_some(focus, |this, focus| keep_press(this, focus).cursor_text())
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .when(uncopied, |this| {
                        this.capture_action(|_: &input::Copy, _, cx| cx.stop_propagation())
                            .capture_action(|_: &input::Cut, _, cx| cx.stop_propagation())
                    })
                    .child(input),
            )
            .children(ends(&self.id, undo, self.ends).map(|ends| {
                // The tools are higher than the first line they stand beside.
                let up = if several { -dimension::SPACE_4 } else { 0. };
                ends.relative().top(u(up))
            }))
            .children(list)
    }
}

/// Builds an input with the name VoiceOver reads for it.
pub(super) type MakeInput = Box<dyn FnOnce(SharedString) -> AnyElement>;

type ClearHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// A secret of the entry before somebody types a new one: twelve dots,
/// whatever its length. With the focus all of it is selected, and the next
/// letter takes its place.
///
/// Under the dots waits a real input with nothing in it, which has the focus
/// and cannot be seen. So a letter gets there the way letters do: also one
/// that takes two keys, such as a circumflex and an a, and one from an input
/// method. As soon as something is in it, it stands in the place of the dots.
#[derive(IntoElement)]
pub struct HiddenField {
    id: ElementId,
    label: SharedString,
    dots: usize,
    /// The dots stand closer than elsewhere.
    close: bool,
    wrong: bool,
    ringed: bool,
    width: Option<f32>,
    change: Change,
    ends: Vec<AnyElement>,
    input: Option<(Entity<InputState>, MakeInput)>,
    on_clear: Option<ClearHandler>,
}

impl HiddenField {
    /// `label` is the name of the field: "Password". VoiceOver reads "hidden"
    /// after it.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        let label = label.into();
        assert!(!label.is_empty(), "a field needs a name");
        Self {
            id: id.into(),
            label,
            dots: DOTS,
            close: false,
            wrong: false,
            ringed: false,
            width: None,
            change: Change::None,
            ends: Vec::new(),
            input: None,
            on_clear: None,
        }
    }

    /// Fewer dots, for a secret everybody knows the length of: 3 for the
    /// security code of a card. It is never the length of the value.
    pub fn dots(mut self, count: usize) -> Self {
        self.dots = count;
        self
    }

    /// See [`EditField::width`].
    pub fn width(mut self, points: f32) -> Self {
        self.width = Some(points);
        self
    }

    /// See [`EditField::changed`].
    pub fn changed(mut self, changed: bool) -> Self {
        self.change.added(changed);
        self
    }

    /// See [`EditField::on_undo`].
    pub fn on_undo(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.change = Change::undo(handler);
        self
    }

    pub fn tool(mut self, tool: Tool) -> Self {
        self.ends.push(tool.in_field().into_any_element());
        self
    }

    /// See [`EditField::change`].
    pub(super) fn change(mut self, change: Change) -> Self {
        self.change = change;
        self
    }

    /// See [`EditField::end`].
    pub(super) fn end(mut self, end: impl IntoElement) -> Self {
        self.ends.push(end.into_any_element());
        self
    }

    /// See [`EditField::wrong`].
    pub fn wrong(mut self, wrong: bool) -> Self {
        self.wrong = wrong;
        self
    }

    /// Draws the look with the focus, for a picture of it.
    pub fn ringed(mut self, ringed: bool) -> Self {
        self.ringed = ringed;
        self
    }

    /// The empty input under the dots: its state, and what builds it with the
    /// name it gets.
    pub(super) fn input(mut self, state: Entity<InputState>, make: MakeInput) -> Self {
        self.input = Some((state, make));
        self
    }

    /// Runs when somebody deletes the secret, which leaves nothing. Every key
    /// that deletes something does: all of it is selected.
    pub(super) fn on_clear(mut self, handler: ClearHandler) -> Self {
        self.on_clear = Some(handler);
        self
    }
}

impl EditPart for HiddenField {
    fn is_changed(&self) -> bool {
        self.change.is_some()
    }

    fn fills(&self) -> bool {
        self.width.is_none()
    }

    fn placed(mut self, shape: EntryShape, alone: bool) -> Self {
        self.close = shape.narrow();
        self.width = self.width.filter(|_| !alone);
        self
    }
}

/// Runs `handler` for every key that deletes while nothing is in `state`: the
/// input would have nothing to delete.
fn clears(body: Div, state: &Entity<InputState>, handler: ClearHandler) -> Div {
    fn on<A: Action>(body: Div, state: &Entity<InputState>, handler: &ClearHandler) -> Div {
        let (state, handler) = (state.clone(), handler.clone());
        body.capture_action(move |_: &A, window, cx| {
            if state.read(cx).value().is_empty() {
                cx.stop_propagation();
                handler(window, cx);
            }
        })
    }
    let body = on::<input::Backspace>(body, state, &handler);
    let body = on::<input::Delete>(body, state, &handler);
    let body = on::<input::DeleteToBeginningOfLine>(body, state, &handler);
    let body = on::<input::DeleteToEndOfLine>(body, state, &handler);
    let body = on::<input::DeleteToPreviousWordStart>(body, state, &handler);
    on::<input::DeleteToNextWordEnd>(body, state, &handler)
}

impl RenderOnce for HiddenField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let name = SharedString::from(format!("{}, {}", self.label, tr!("a11y.hidden")));
        let name = self.change.named(name, self.wrong);
        let focus = self.input.as_ref().map(|(state, _)| state.focus_handle(cx));
        // A field shows where the letters go, however the focus got there.
        let focused = focus.as_ref().is_some_and(|focus| focus.is_focused(window)) || self.ringed;
        let undo = self.change.tool(&self.id, &self.label);
        // Fewer dots rather than some under a verb. They say no length.
        let gap = if self.close { CLOSE } else { DOT_GAP };
        let hidden = dots_with_room(self.dots, gap, colors);
        let hidden = if focused {
            // All of it is selected.
            div()
                .debug_selector(|| "fp-edit-picked".into())
                .flex()
                .min_w(px(0.))
                .items_center()
                .h(u(22.))
                .mx(u(-dimension::SPACE_4))
                .px(u(dimension::SPACE_4))
                .rounded(px(dimension::RADIUS_XS))
                .bg(colors.bg_selected.hsla)
                .child(hidden)
        } else {
            hidden
        };
        let body = div()
            .relative()
            .flex()
            .flex_1()
            .min_w(px(0.))
            .h(u(FIELD - 2.))
            .items_center()
            // The selection starts before the first dot.
            .overflow_hidden()
            .ml(u(-dimension::SPACE_4))
            .pl(u(dimension::SPACE_4))
            .child(hidden);
        let body = match self.input {
            Some((state, make)) => {
                let waits = div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .text_style(TextStyle::Secret)
                    .opacity(0.)
                    .child(div().flex_1().min_w(px(0.)).child(make(name)));
                let body = match self.on_clear {
                    Some(handler) => clears(body, &state, handler),
                    None => body,
                };
                body.child(waits).into_any_element()
            }
            // A picture of the field.
            None => {
                let body = body.id(self.id.clone());
                let body = body.role(Role::PasswordInput).aria_label(name);
                spoken(body).into_any_element()
            }
        };
        let framed = Framed {
            focused,
            wrong: self.wrong,
            ..Framed::default()
        };
        sized(frame(framed, cx), self.width)
            .when_some(focus, |this, focus| keep_press(this, focus).cursor_text())
            .child(body)
            .children(ends(&self.id, undo, self.ends))
    }
}

/// A field that opens a pick: the role, the system line, the remote access.
#[derive(IntoElement)]
pub struct SelectField {
    press: Press,
    value: SharedString,
    production: bool,
    unset: bool,
    open: bool,
    ringed: bool,
    width: Option<f32>,
    change: Change,
    picks: Option<Picks>,
}

impl SelectField {
    /// `name` is the label beside the field, `value` what is picked.
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        value: impl Into<SharedString>,
    ) -> Self {
        Self {
            press: Press::new(id, name).acts_as(Role::ComboBox),
            value: value.into(),
            production: false,
            unset: false,
            open: false,
            ringed: false,
            width: None,
            change: Change::None,
            picks: None,
        }
    }

    /// Nothing is picked yet. The value says what to do then, and is quieter
    /// than one that was.
    pub fn unset(mut self, unset: bool) -> Self {
        self.unset = unset;
        self
    }

    /// What there is to pick from. The field opens the list with it.
    pub fn picks(mut self, picks: Picks) -> Self {
        let toggles = picks.toggles();
        self.press.handler = Some(Rc::new(move |_, window, cx| toggles(window, cx)));
        self.press = self.press.focus(picks.opener_focus());
        self.open = picks.is_open();
        self.picks = Some(picks);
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

    /// See [`EditField::changed`].
    pub fn changed(mut self, changed: bool) -> Self {
        self.change.added(changed);
        self
    }

    /// See [`EditField::on_undo`].
    pub fn on_undo(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.change = Change::undo(handler);
        self
    }

    /// The focus handle of the caller, so that it can bring the focus back
    /// once the pick closes, or to a field that needs another value.
    pub fn focus_handle(mut self, focus: FocusHandle) -> Self {
        self.press = self.press.focus(Some(focus));
        self
    }

    /// Draws the focus ring without the focus, for a picture of it.
    pub fn ringed(mut self, ringed: bool) -> Self {
        self.ringed = ringed;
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

impl EditPart for SelectField {
    fn is_changed(&self) -> bool {
        self.change.is_some()
    }

    fn fills(&self) -> bool {
        self.width.is_none()
    }

    fn placed(mut self, _: EntryShape, alone: bool) -> Self {
        self.width = self.width.filter(|_| !alone);
        self
    }
}

/// The group a pick makes for its value, which fades on another color under
/// the pointer.
const PICK: &str = "fp-edit-pick";

impl RenderOnce for SelectField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let hover = colors.bg_entry_hover.hsla;
        let mut press = self.press;
        press.description = self.change.description();
        let id = press.id.clone();
        let list = self
            .picks
            .and_then(|picks| picks.list(&id, press.name.clone(), self.width, None, window, cx));
        let undo = self.change.tool(&id, &press.name);
        // Under everything the field shows and beside its arrow, not around
        // it: VoiceOver does not look for a button inside of a pick.
        let surface = div()
            .absolute()
            .inset_0()
            .rounded(px(dimension::RADIUS_MD - 1.))
            .hover(move |style| style.bg(hover));
        let (surface, ringed) = press.make(surface, window, cx);
        let framed = Framed {
            focused: ringed || self.ringed,
            ..Framed::default()
        };
        sized(frame(framed, cx), self.width)
            .group(PICK)
            .text_style(TextStyle::Body)
            .child(spoken(
                surface
                    .aria_value(self.value.clone())
                    .aria_expanded(self.open),
            ))
            .child(
                div()
                    .relative()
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
                    .child(
                        FadingName::new(self.value, colors.bg_entry.hsla)
                            .hover(PICK, hover)
                            .fill(),
                    ),
            )
            .children(ends(&id, undo, Vec::new()).map(|ends| ends.relative()))
            .child(
                glyph(FpIcon::ChevronDown, IconSize::Chip12)
                    .relative()
                    .flex_none()
                    .mr(u(dimension::SPACE_4))
                    .text_color(colors.text_secondary.hsla),
            )
            .children(list.is_some().then(cover))
            .children(list)
    }
}

/// One field of a line with what stands before and under it.
struct Part {
    /// What the field is called. The first one of a line has its label on the
    /// axis.
    label: Option<SharedString>,
    /// From this step on the field has a line of its own, with its label on
    /// the axis.
    apart: Option<EntryStep>,
    changed: bool,
    fills: bool,
    area: bool,
    /// The field, once it is known whether it stands alone in its line.
    field: Box<dyn FnOnce(bool) -> AnyElement>,
    /// Words behind the field: "in 98 days".
    after: Option<SharedString>,
    under: Vec<AnyElement>,
}

/// A line of the editor: a label and one field, or several beside each other
/// as long as there is room.
#[derive(IntoElement)]
pub struct EditLine {
    shape: EntryShape,
    parts: Vec<Part>,
    /// A label that waits for its field, and from which step on that field has
    /// a line of its own.
    next: (Option<SharedString>, Option<EntryStep>),
    below_when_narrow: bool,
}

impl EditLine {
    pub fn new(shape: EntryShape, label: impl Into<SharedString>) -> Self {
        Self {
            shape,
            parts: Vec::new(),
            next: (Some(label.into()), None),
            below_when_narrow: false,
        }
    }

    pub fn field(mut self, field: impl EditPart + 'static) -> Self {
        let (label, apart) = std::mem::take(&mut self.next);
        let shape = self.shape;
        self.parts.push(Part {
            label,
            apart,
            changed: field.is_changed(),
            fills: field.fills(),
            area: field.is_area(),
            field: Box::new(move |alone| field.placed(shape, alone).into_any_element()),
            after: None,
            under: Vec::new(),
        });
        self
    }

    /// What the field after it is, between two fields of one line. The two
    /// stay together, so that field has a [`width`](EditField::width) unless
    /// it is the last.
    pub fn label(mut self, words: impl Into<SharedString>) -> Self {
        self.next = (Some(words.into()), None);
        self
    }

    /// The same for a field that has a line of its own once the entry is as
    /// narrow as `step`.
    pub fn label_apart_from(mut self, step: EntryStep, words: impl Into<SharedString>) -> Self {
        self.next = (Some(words.into()), Some(step));
        self
    }

    /// Words behind the last field: how long a password is still good for.
    pub fn after(mut self, words: impl Into<SharedString>) -> Self {
        if let Some(part) = self.parts.last_mut() {
            part.after = Some(words.into());
        }
        self
    }

    /// The fields of the line stand below each other in a narrow entry, each
    /// as wide as there is room: the name and the value of a field of
    /// somebody's own.
    pub fn below_when_narrow(mut self) -> Self {
        self.below_when_narrow = true;
        self
    }

    /// What stands under the last field, such as an [`EditNote`]. Nothing
    /// above it moves when it comes up.
    pub fn under(mut self, under: impl IntoElement) -> Self {
        if let Some(part) = self.parts.last_mut() {
            part.under.push(under.into_any_element());
        }
        self
    }
}

/// The look of a label. A value that is not what is saved shows here, in the
/// weight and the color of the label.
pub(super) fn label_words(label: Div, changed: bool, colors: &ColorSet) -> Div {
    label
        .text_style(TextStyle::Callout)
        .text_color(colors.text_secondary.hsla)
        .when(changed, |this| {
            this.font_weight(MEDIUM)
                .text_color(colors.text_primary.hsla)
        })
}

/// How much further than [`BESIDE`] words stand behind a field, in points.
const LABEL_BEHIND: f32 = dimension::SPACE_6;

/// A label between two fields, or words behind one.
fn inline_label(words: SharedString, changed: bool, colors: &ColorSet) -> Div {
    label_words(wrapped(words), changed, colors)
        .debug_selector(|| "fp-inline-label".into())
        .font_features(tabular_figures())
        .min_w(px(0.))
        .pl(u(LABEL_BEHIND))
}

impl EditLine {
    /// The parts of the line as the lines they take in this shape.
    fn lines(&mut self) -> Vec<Vec<Part>> {
        let step = self.shape.step();
        let mut lines: Vec<Vec<Part>> = Vec::new();
        for part in self.parts.drain(..) {
            let opens = part.apart.is_some_and(|from| step >= from);
            match lines.last_mut() {
                Some(line) if !opens => line.push(part),
                _ => lines.push(vec![part]),
            }
        }
        lines
    }
}

/// How far the label of a line stands below its top, in points: level with the
/// value beside it, as in a line of the reading view.
pub(super) fn label_top(shape: EntryShape) -> f32 {
    if shape.narrow() { 15. } else { 17. }
}

impl RenderOnce for EditLine {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let shape = self.shape;
        let below = self.below_when_narrow && shape.narrow();
        let lines = self.lines();
        div()
            .debug_selector(|| "fp-edit-line".into())
            .flex()
            .flex_col()
            .w_full()
            .children(
                lines
                    .into_iter()
                    .map(|line| one_line(shape, line, below, window, cx)),
            )
    }
}

fn one_line(shape: EntryShape, line: Vec<Part>, below: bool, window: &Window, cx: &App) -> Div {
    let colors = cx.ds().colors;
    // The text of an area begins on the line of its label.
    let area = line.first().is_some_and(|part| part.area);
    let over = over_field(shape);
    let top = if area {
        over + AREA_LABEL
    } else {
        label_top(shape)
    };
    let mut under = Vec::new();
    let mut label_of_line = None;
    let between = line.iter().skip(1).any(|part| part.label.is_some());
    let tight = between && shape.narrow() && !shape.stacked();
    let mut fields = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(u(if tight { dimension::SPACE_2 } else { BESIDE }))
        .gap_y(u(if below { BESIDE } else { dimension::SPACE_8 }));
    let changed = line.iter().any(|part| part.changed) && below;
    for (at, part) in line.into_iter().enumerate() {
        under.extend(part.under);
        let field = match part.label {
            Some(words) if at > 0 => div()
                .flex()
                .map(|this| {
                    if part.fills {
                        this.flex_auto()
                    } else {
                        this.flex_none()
                    }
                })
                .max_w_full()
                .min_w(px(0.))
                .items_center()
                .gap(u(BESIDE))
                .child(
                    inline_label(words, part.changed, colors)
                        .when(tight, |this| this.pl(u(dimension::SPACE_2))),
                )
                .child((part.field)(false))
                .into_any_element(),
            words => {
                if at == 0 {
                    label_of_line = words.map(|words| (words, part.changed || changed));
                }
                if below {
                    let field = (part.field)(true);
                    div().flex().w_full().child(field).into_any_element()
                } else {
                    (part.field)(false)
                }
            }
        };
        // Between two fields, not in what holds the label: GPUI measures that
        // without it, and the label would break in the middle of a word.
        let room = (tight && at > 0).then(|| {
            let mut room = div().max_w(u(BESIDE + LABEL_BEHIND - BESIDE_LEAST));
            // Before anything else in the line.
            room.style().flex_grow = Some(1000.);
            room
        });
        fields = fields
            .children(room)
            .child(field)
            .children(part.after.map(|words| {
                inline_label(words, false, colors)
                    .when(tight, |this| this.ml(u(BESIDE - dimension::SPACE_2)))
                    .into_any_element()
            }));
    }
    // The hairline of the reading view is there without a color, so that a
    // value does not move by the width of one.
    let value = div()
        .flex()
        .flex_col()
        .map(|this| {
            if shape.stacked() {
                this.pt(u(dimension::SPACE_2)).pb(u(dimension::SPACE_4))
            } else {
                this.ml(px(-INSET))
                    .border_t_1()
                    .border_color(transparent_black())
                    .pt(u(over))
                    // A sentence under the field brings its own room.
                    .when(under.is_empty(), |this| this.pb(u(over)))
            }
        })
        .child(fields)
        .children(under);
    let label = label_of_line.map(|(words, changed)| {
        let label = label_words(edit_label(shape, words, changed, window), changed, colors);
        if area || shape.stacked() {
            return label;
        }
        // One of two lines stands in the middle of the field, one of more
        // begins at its top.
        div()
            .flex()
            .self_start()
            .min_w(px(0.))
            .items_center()
            .min_h(u(2. * (top - LABEL_OVER) + LABEL))
            .child(label)
    });
    let top = if area || shape.stacked() {
        top
    } else {
        LABEL_OVER
    };
    edit_line(shape, label, top, value, cx)
}

/// [`label`] for the editor. GPUI counts the space before a new line in where
/// it sets a text from the right, so each word is a text of its own here. Words
/// with a no-break space between them stay together.
fn edit_label(shape: EntryShape, words: SharedString, changed: bool, window: &Window) -> Div {
    if shape.stacked() || !words.contains(' ') || in_one_line(shape, &words, changed, window) {
        return label(shape, words);
    }
    // A word that is longer than the column breaks inside.
    let each = words
        .split(' ')
        .map(|word| wrapped(word.to_string()).max_w_full().text_right());
    div()
        .debug_selector({
            let words = words.clone();
            move || format!("fp-label {words}")
        })
        .flex()
        .flex_wrap()
        .justify_end()
        .min_w(px(0.))
        .gap_x(u(SPACE))
        .children(each)
}

/// Whether a label has room beside its field without a break.
fn in_one_line(shape: EntryShape, words: &str, changed: bool, window: &Window) -> bool {
    let weight = if changed { MEDIUM } else { FontWeight::NORMAL };
    width_of(words, TextStyle::Callout, weight, window) <= shape.label() + SPILL
}

/// How wide `words` are in one line, in points. GPUI gives a text whole
/// pixels.
pub(in crate::ui::ds::components) fn width_of(
    words: &str,
    style: TextStyle,
    weight: FontWeight,
    window: &Window,
) -> f32 {
    // GPUI measures one line, whatever a field of somebody's own is called.
    let words = SharedString::from(words.replace('\n', " "));
    let mut run = window.text_style().to_run(words.len());
    run.font.weight = weight;
    let point = u(1.).to_pixels(window.rem_size());
    let size = point * style.size();
    let line = window.text_system().shape_line(words, size, &[run], None);
    line.width().ceil() / point
}

/// How a sentence under a field is meant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NoteKind {
    Plain,
    Hint,
    Wrong,
}

/// A sentence under a field, in line with its text.
#[derive(IntoElement)]
pub struct EditNote {
    id: ElementId,
    kind: NoteKind,
    words: SharedString,
    then: Option<SharedString>,
    away: bool,
    offers: Vec<QuietVerb>,
}

impl EditNote {
    /// What there is to know about the value: "Hard to guess, 20 characters."
    /// VoiceOver reads it out when it comes up and when it changes.
    pub fn new(id: impl Into<ElementId>, words: impl Into<SharedString>) -> Self {
        Self::of(id, NoteKind::Plain, words)
    }

    /// What the value has as a consequence, with a glyph in ochre: the vault
    /// keeps no earlier versions. The entry can be saved all the same.
    pub fn hint(id: impl Into<ElementId>, words: impl Into<SharedString>) -> Self {
        Self::of(id, NoteKind::Hint, words)
    }

    /// What is right instead of what was typed. It comes up when somebody
    /// leaves the field and not while they type.
    pub fn wrong(id: impl Into<ElementId>, words: impl Into<SharedString>) -> Self {
        Self::of(id, NoteKind::Wrong, words)
    }

    fn of(id: impl Into<ElementId>, kind: NoteKind, words: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            kind,
            words: words.into(),
            then: None,
            away: false,
            offers: Vec::new(),
        }
    }

    /// What can be done about it, as words behind the sentence. They go below
    /// it where the field is too narrow for all of it.
    pub fn offers(mut self, verbs: impl IntoIterator<Item = QuietVerb>) -> Self {
        let verbs = verbs.into_iter();
        self.offers = verbs
            .map(|verb| verb.size(VerbSize::Field).tone(VerbTone::Primary))
            .collect();
        self
    }

    /// What is still to do once the entry is saved, in the color of the text,
    /// on a line of its own: "Copy the new one and change it on the website."
    pub fn then(mut self, words: impl Into<SharedString>) -> Self {
        self.then = Some(words.into());
        self
    }

    /// Something else says it for now, such as the list of the rules. The
    /// room stays, so that nothing moves when that closes.
    pub fn away(mut self, away: bool) -> Self {
        self.away = away;
        self
    }
}

impl RenderOnce for EditNote {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let (ink, sign) = match self.kind {
            NoteKind::Plain => (colors.text_secondary.hsla, None),
            NoteKind::Hint => (
                colors.text_secondary.hsla,
                Some((FpIcon::StatusAttention, colors.status_attention_text.hsla)),
            ),
            NoteKind::Wrong => (
                colors.status_danger_text.hsla,
                Some((FpIcon::StatusDanger, colors.status_danger_text.hsla)),
            ),
        };
        let says: SharedString = match &self.then {
            Some(then) => format!("{} {then}", self.words).into(),
            None => self.words.clone(),
        };
        let says = SharedString::from(says.replace('\n', " "));
        let words = div()
            .flex_1()
            .min_w(px(0.))
            .child(prose(self.words))
            .children(self.then.map(|then| {
                prose(then)
                    .pt(u(dimension::SPACE_2))
                    .font_weight(MEDIUM)
                    .text_color(colors.text_primary.hsla)
            }));
        let note = div()
            .id(self.id)
            .debug_selector(|| "fp-edit-note".into())
            .flex()
            // A long one goes on in its next line, also with a verb behind it.
            .max_w_full()
            .gap(u(7.))
            .pt(u(UNDER))
            .pb(u(5.))
            .pl(px(INSET))
            // GPUI counts the space behind a word in, so a word that ends at
            // the edge of the field would begin a new line.
            .mr(u(-dimension::SPACE_6))
            .text_style(TextStyle::Callout)
            .font_features(tabular_figures())
            .text_color(ink)
            .children(sign.map(|(icon, color)| {
                let sign = glyph(icon, IconSize::Standard16).text_color(color);
                div()
                    .debug_selector(|| "fp-edit-sign".into())
                    .flex_none()
                    .child(sign)
            }))
            .child(words);
        let note = match self.away {
            true => note.invisible().into_any_element(),
            false => announced(note, says, Live::Polite).into_any_element(),
        };
        let away = self.away;
        let offers = self.offers.into_iter().map(|verb| verb.away(away));
        if offers.len() == 0 {
            return note;
        }
        div()
            .debug_selector(|| "fp-edit-offers".into())
            .flex()
            .flex_wrap()
            .items_center()
            // As far as the verbs are from one another. The words reach
            // beyond their own end, see above.
            .gap_x(u(dimension::SPACE_12))
            .child(note)
            .child(
                // Below the words they begin where those do.
                div()
                    .max_w_full()
                    .pt(u(dimension::SPACE_2))
                    .pl(px(INSET))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .ml(u(-QuietVerb::PADDING))
                            .children(offers),
                    ),
            )
            .into_any_element()
    }
}

/// What stands where a field was that somebody removed: what becomes of its
/// value, "The removed file stays under “Earlier versions”." It is quiet, has no
/// edge, and its arrow brings the value back.
///
/// Where another field with the same label is left, an [`EditNote`] under that
/// one says it.
#[derive(IntoElement)]
pub struct RemovedField {
    id: ElementId,
    label: SharedString,
    words: SharedString,
    change: Change,
}

impl RemovedField {
    /// `label` is what the field was called: "File".
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        words: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            words: words.into(),
            change: Change::Added,
        }
    }

    /// See [`EditField::on_undo`].
    pub fn on_undo(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.change = Change::undo(handler);
        self
    }
}

impl EditPart for RemovedField {
    fn is_changed(&self) -> bool {
        true
    }
}

impl RenderOnce for RemovedField {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let undo = self.change.tool(&self.id, &self.label);
        let says = SharedString::from(self.words.replace('\n', " "));
        let words = div()
            .id((self.id.clone(), "says"))
            .flex_1()
            .min_w(px(0.))
            .text_style(TextStyle::Callout)
            .text_color(colors.text_secondary.hsla)
            .child(prose(self.words));
        // As high as a field, and the arrow where that of a field is.
        sized(div(), None)
            .debug_selector(|| "fp-edit-removed".into())
            .flex()
            .items_center()
            .min_h(u(FIELD))
            .pl(px(INSET))
            .pr(u(dimension::SPACE_6))
            .gap(u(dimension::SPACE_2))
            .child(announced(words, says, Live::Polite))
            .children(ends(&self.id, undo, Vec::new()))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use gpui::{AppContext as _, Background, Hsla, Modifiers, TestAppContext, VisualTestContext};

    use super::super::super::probe;
    use super::super::field_line::FieldLine;
    use super::super::nodes::heard;
    use super::*;
    use crate::i18n::Language;
    use crate::i18n::fmt::written_date;

    fn draw(cx: &mut VisualTestContext) {
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }

    /// `points` as pixels in the window of a test.
    fn points(cx: &mut VisualTestContext, points: f32) -> gpui::Pixels {
        cx.update(|window, _| u(points).to_pixels(window.rem_size()))
    }

    fn shape(width: f32) -> EntryShape {
        EntryShape::for_width(px(width), px(13.))
    }

    /// The state of an input that a test builds in its window and reads later.
    type Kept<T> = Rc<RefCell<Option<Entity<T>>>>;

    fn text(
        kept: &Kept<InputState>,
        value: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<InputState> {
        let mut kept = kept.borrow_mut();
        kept.get_or_insert_with(|| {
            cx.new(|cx| InputState::new(window, cx).default_value(value.to_string()))
        })
        .clone()
    }

    /// The year of a date is what somebody has to see. The longest one shows
    /// whole in its field, beside the button that takes the field away.
    #[gpui::test]
    fn a_date_shows_with_its_year(cx: &mut TestAppContext) {
        let day = chrono::NaiveDate::from_ymd_opt(2028, 9, 28).expect("a day");
        for language in [Language::German, Language::English] {
            let kept: Kept<InputState> = Rc::default();
            let cx = probe::window(cx, move |window, cx| {
                let state = text(&kept, &written_date(day, language), window, cx);
                let away = Tool::new("away", FpIcon::Close, "Remove");
                let field = EditField::new("until", "Valid until", &state).tool(away);
                let field = field.width(EditField::DATE);
                div().p(px(20.)).w(px(400.)).child(field).into_any_element()
            });
            draw(cx);
            assert_eq!(fades(cx), 0, "{language:?}");
        }
    }

    /// Several short fields go on in the next line where the entry has no room
    /// for them, each beside its label and all of it inside.
    #[gpui::test]
    fn fields_go_on_below_with_their_labels(cx: &mut TestAppContext) {
        let mut lines = std::collections::BTreeSet::new();
        for width in [250., 320., 350., 521., 601., 800.] {
            let shape = shape(width);
            let cx = probe::window(cx, move |_, _| {
                let field = |id: &'static str, name: &'static str, width| {
                    SelectField::new(id, name, "100").width(width)
                };
                let line = EditLine::new(shape, "Systemkennung und Mandant")
                    .field(field("sid", "SID", 76.))
                    .label("Mandant")
                    .field(field("client", "Mandant", 76.))
                    .label("Instanznummer")
                    .field(field("number", "Instanznummer", 82.));
                div()
                    .debug_selector(|| "whole".into())
                    .ml(px(100.))
                    .w(u(width - 2. * shape.margin()))
                    .child(line)
                    .into_any_element()
            });
            let whole = cx.debug_bounds("whole").expect("the line");
            let label = cx.debug_bounds("fp-label Systemkennung und Mandant");
            let label = label.expect("the first label");
            let inline = cx.debug_bounds("fp-inline-label").expect("the last label");
            let field = cx.debug_bounds("fp-edit-field").expect("the last field");
            let out = points(cx, gap(shape).1 + SPILL);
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

    /// In a narrow entry the room before a label gets smaller before its field
    /// goes on below, where it would stand under nothing.
    #[gpui::test]
    fn a_narrow_line_closes_up_first(cx: &mut TestAppContext) {
        let mut line = |width: f32| {
            let shape = EntryShape::of(EntryStep::Narrow);
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(13.));
                let field = |id: &'static str| SelectField::new(id, "Client", "100").width(76.);
                let line = EditLine::new(shape, "SID")
                    .field(field("sid"))
                    .label("SAP client")
                    .field(field("client"));
                div().w(px(width)).child(line).into_any_element()
            });
            let words = cx.debug_bounds("fp-inline-label").expect("the label");
            let field = cx.debug_bounds("fp-edit-field").expect("the last field");
            let line = cx.debug_bounds("fp-edit-line").expect("the line");
            // The label has a little room of its own before its first letter.
            let begins = words.left() + px(dimension::SPACE_2);
            let below = field.top() > line.top() + px(20.);
            (begins, words.size, field.right(), below)
        };
        let (roomy, words, ends, below) = line(900.);
        assert!(!below);
        assert_eq!(roomy, px(shape_start() + 76. + BESIDE + LABEL_BEHIND));
        assert_eq!(words.height, px(TextStyle::Callout.line_height()));
        let (tight, same, _, below) = line(f32::from(ends) - 9.);
        assert!(!below, "it closes up");
        assert_eq!(tight, roomy - px(9.));
        assert_eq!(same, words, "the label stays in one line");
        assert!(line(f32::from(ends) - 11.).3, "no closer than that");
    }

    /// Where the fields of a narrow entry begin, in points.
    fn shape_start() -> f32 {
        let shape = EntryShape::of(EntryStep::Narrow);
        shape.label() + shape.gap() - INSET
    }

    /// A field with a label that leaves the line at a step has a line of its
    /// own from there on, with its label on the axis.
    #[gpui::test]
    fn a_field_leaves_its_line_at_the_step_it_is_told(cx: &mut TestAppContext) {
        for (step, apart) in [
            (EntryStep::Full, false),
            (EntryStep::NoCopiedDots, true),
            (EntryStep::Narrow, true),
        ] {
            let cx = probe::window(cx, move |_, _| {
                let field = |id: &'static str| SelectField::new(id, id, "100").width(76.);
                let line = EditLine::new(EntryShape::of(step), "SID")
                    .field(field("sid"))
                    .label_apart_from(EntryStep::NoCopiedDots, "Number")
                    .field(field("number"));
                div().w(px(700.)).child(line).into_any_element()
            });
            let line = cx.debug_bounds("fp-edit-line").expect("the line");
            let row = points(cx, EntryShape::of(step).field_line());
            let rows = if apart { row * 2. } else { row };
            assert!(
                (line.size.height - rows).abs() < px(1.),
                "{step:?}: {line:?}"
            );
            assert_eq!(cx.debug_bounds("fp-inline-label").is_none(), apart);
        }
    }

    /// The name and the value of a field of somebody's own stand below each
    /// other in a narrow entry, both as wide as there is room.
    #[gpui::test]
    fn two_fields_below_each_other_are_equally_wide(cx: &mut TestAppContext) {
        for (step, below) in [(EntryStep::Full, false), (EntryStep::Narrow, true)] {
            let shape = EntryShape::of(step);
            let cx = probe::window(cx, move |_, _| {
                let name = SelectField::new("name", "Name", "Customer").width(144.);
                let line = EditLine::new(shape, "Own field")
                    .field(name)
                    .field(HiddenField::new("value", "Value"))
                    .below_when_narrow();
                div().w(px(500.)).child(line).into_any_element()
            });
            let edges = cx.update(|window, _| {
                let scale = window.scale_factor();
                let color = crate::ui::ds::tokens::LIGHT.border_control.hsla;
                let quads = window.painted_quads().into_iter();
                quads
                    .filter(|quad| quad.border_color == color)
                    .map(|quad| quad.bounds.map(|value| px(value.0 / scale)))
                    .collect::<Vec<_>>()
            });
            let (first, last) = (edges[0], edges[edges.len() - 1]);
            assert_eq!(first.left() == last.left(), below, "{first:?} {last:?}");
            assert_eq!(first.right() == last.right(), below, "{first:?} {last:?}");
            let apart = last.top() - first.bottom();
            if below {
                let gap = points(cx, BESIDE);
                assert!((apart - gap).abs() < px(1.), "{apart:?}");
            }
        }
    }

    /// The line of a field is as high as one of the reading view, so the values
    /// stay as far apart as they were before somebody edits.
    #[gpui::test]
    fn a_line_is_as_high_as_one_that_is_read(cx: &mut TestAppContext) {
        for (step, height) in [(EntryStep::Full, 48.), (EntryStep::Narrow, 44.)] {
            let cx = probe::window(cx, move |_, _| {
                let field = SelectField::new("role", "Role", "Production");
                let line = EditLine::new(EntryShape::of(step), "Role").field(field);
                div().w(px(500.)).child(line).into_any_element()
            });
            let line = cx.debug_bounds("fp-edit-line").expect("the line");
            let height = points(cx, height);
            assert!((line.size.height - height).abs() < px(0.5), "{line:?}");
        }
    }

    /// A value and its label have the same place in the line of a field as in
    /// one that is read.
    #[gpui::test]
    fn a_value_stays_where_it_was(cx: &mut TestAppContext) {
        const VALUE: &str = "nele.weiss@post.example";
        for step in [EntryStep::Full, EntryStep::NoCopiedDots, EntryStep::Narrow] {
            let shape = EntryShape::of(step);
            let label = "fp-label User";
            let cx = probe::window(cx, move |_, _| {
                let line = FieldLine::text("user", shape, "User", VALUE);
                div().w(px(500.)).child(line).into_any_element()
            });
            let read = [label, "fp-field-value"].map(|part| cx.debug_bounds(part).expect(part));
            let kept: Kept<InputState> = Rc::default();
            let states = kept.clone();
            let cx = probe::window(cx, move |window, cx| {
                let state = text(&states, VALUE, window, cx);
                let field = EditField::new("user", "User", &state);
                let line = EditLine::new(shape, "User").field(field);
                div().w(px(500.)).child(line).into_any_element()
            });
            draw(cx);
            let state = kept.borrow().clone().expect("the state");
            let value = cx.update(|_, cx| state.read(cx).range_to_bounds(&(0..4)));
            let edited = [cx.debug_bounds(label), value].map(|part| part.expect("both"));
            // The first line of the label: what is read may have a taller box.
            let off = (read[0].top() - edited[0].top()).abs();
            assert!(off <= px(0.5), "{step:?}: {read:?} {edited:?}");
            let off = (read[1].center().y - edited[1].center().y).abs();
            assert!(off <= px(0.5), "{step:?}: {read:?} {edited:?}");
            // The field takes some of the narrow gap, so its label steps back.
            let back = if shape.narrow() {
                dimension::SPACE_8
            } else {
                0.
            };
            let off = read[0].right() - edited[0].right() - points(cx, back);
            assert!(off.abs() <= px(0.5), "{step:?}: {read:?} {edited:?}");
            let off = (read[1].left() - edited[1].left()).abs();
            assert!(off <= px(0.5), "{step:?}: {read:?} {edited:?}");
        }
    }

    /// The dots of a hidden secret end before the tools, which stay whole, and
    /// stand closer in a narrow entry. With the focus, however it got there,
    /// the field has its ring and all of the secret is selected.
    #[gpui::test]
    fn a_hidden_field_shows_its_focus_and_covers_no_tool(cx: &mut TestAppContext) {
        let mut wide = Vec::new();
        for (step, width) in [
            (EntryStep::Full, 400.),
            (EntryStep::Narrow, 400.),
            (EntryStep::Narrow, 160.),
        ] {
            let kept = Kept::default();
            let state = kept.clone();
            let cx = probe::window(cx, move |window, cx| {
                let state = text(&kept, "", window, cx);
                let input = Input::new(&state).into_any_element();
                let field = HiddenField::new("password", "Passwort")
                    .input(state, Box::new(|_| input))
                    .tool(Tool::new("eye", FpIcon::Eye, "Show").on_click(|_, _, _| {}))
                    .on_undo(|_, _, _| {});
                div()
                    .p(px(20.))
                    .w(u(width))
                    .child(EditLine::new(EntryShape::of(step), "Passwort").field(field))
                    .into_any_element()
            });
            let tool = cx.debug_bounds("fp-tool").expect("the last tool");
            let color = crate::ui::ds::tokens::LIGHT.text_secondary.hsla;
            let ends = cx.update(|window, _| {
                let scale = window.scale_factor();
                let quads = window.painted_quads().into_iter();
                let pieces = quads.filter(|quad| quad.background == color.into());
                // GPUI paints the middle and the edges of a dot apart.
                let mut dots: Vec<(_, Bounds<gpui::ScaledPixels>)> = Vec::new();
                for piece in pieces {
                    let seen = piece.bounds.intersect(&piece.content_mask.bounds);
                    if seen.is_empty() {
                        continue;
                    }
                    match dots.last_mut() {
                        Some((dot, all)) if *dot == piece.bounds => *all = all.union(&seen),
                        _ => dots.push((piece.bounds, seen)),
                    }
                }
                let ends = dots.iter().map(|(dot, seen)| {
                    assert!(seen == dot, "no dot is cut: {dot:?} {seen:?}");
                    seen.right().0 / scale
                });
                ends.collect::<Vec<_>>()
            });
            assert_eq!(ends.len() == DOTS, width > 200., "{width}: {ends:?}");
            assert!(ends.len() > 2, "{ends:?}");
            let left = f32::from(tool.left());
            assert!(ends.iter().all(|end| *end <= left), "{ends:?}, {left}");
            let dots = cx.debug_bounds("fp-field-dots").expect("the dots");
            wide.push(dots.size.width);

            for part in ["fp-focus-ring", "fp-edit-picked"] {
                assert_eq!(cx.debug_bounds(part), None);
            }
            cx.simulate_mouse_move(tool.center(), None, Modifiers::default());
            cx.update(|window, cx| {
                let state = state.borrow().clone().expect("the input");
                window.focus(&state.focus_handle(cx), cx);
            });
            draw(cx);
            assert!(!cx.update(|window, _| window.last_input_was_keyboard()));
            for part in ["fp-focus-ring", "fp-edit-picked"] {
                assert!(cx.debug_bounds(part).is_some(), "{part}");
            }
        }
        assert!(wide[1] < wide[0], "closer in a narrow entry: {wide:?}");
    }

    /// Two fields may each have a tool with the same id: they are two stops.
    /// The dots alone are none, only the input under them.
    #[gpui::test]
    fn the_tools_of_two_fields_are_apart(cx: &mut TestAppContext) {
        let cx = probe::window(cx, |_, _| {
            let field = |id: &'static str| {
                let eye = Tool::new("reveal", FpIcon::Eye, "Show").on_click(|_, _, _| {});
                HiddenField::new(id, "Password").tool(eye)
            };
            div()
                .w(px(400.))
                .child(field("one"))
                .child(field("two"))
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
        assert_eq!(stops.len(), 2, "the tools of two fields");
    }

    /// The caller can bring the focus back to a pick that closed.
    #[gpui::test]
    fn a_pick_takes_the_focus_back(cx: &mut TestAppContext) {
        let focus = cx.update(|cx| cx.focus_handle());
        let handle = focus.clone();
        let cx = probe::window(cx, move |_, _| {
            let field = SelectField::new("role", "Role", "Production")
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
        let (line, notes): (Kept<InputState>, Kept<TextareaState>) = Default::default();
        let kept = (line.clone(), notes.clone());
        let cx = probe::window(cx, move |window, cx| {
            let line = text(&kept.0, "", window, cx);
            let mut notes = kept.1.borrow_mut();
            let notes = notes.get_or_insert_with(|| cx.new(|cx| TextareaState::new(window, cx)));
            div()
                .p(px(20.))
                .w(px(400.))
                .child(EditField::new("user", "User", &line))
                .child(EditField::area("notes", "Notes", notes))
                .into_any_element()
        });
        let area = cx.debug_bounds("fp-edit-field").expect("the notes");
        let (line, notes) = (line.borrow().clone(), notes.borrow().clone());
        let (line, notes) = (line.expect("a state"), notes.expect("a state"));
        let low = gpui::point(area.center().x, area.bottom() - px(6.));
        cx.simulate_click(low, Modifiers::default());
        assert!(cx.update(|window, cx| notes.focus_handle(cx).is_focused(window)));
        // The field before it, on its edge at the left.
        let edge = gpui::point(area.left() + px(3.), area.top() - px(8.));
        cx.simulate_click(edge, Modifiers::default());
        assert!(cx.update(|window, cx| line.focus_handle(cx).is_focused(window)));
    }

    /// Every field has the same room over it and under it, notes as well, so the
    /// fields stand evenly.
    #[gpui::test]
    fn the_notes_stand_as_far_from_the_others_as_these_do(cx: &mut TestAppContext) {
        for step in [EntryStep::Full, EntryStep::Narrow] {
            let shape = EntryShape::of(step);
            let rooms = [false, true].map(|notes| {
                let (line, area): (Kept<InputState>, Kept<TextareaState>) = Default::default();
                let cx = probe::window(cx, move |window, cx| {
                    let (mut line, mut area) = (line.borrow_mut(), area.borrow_mut());
                    let field = if notes {
                        let state =
                            area.get_or_insert_with(|| cx.new(|cx| TextareaState::new(window, cx)));
                        EditField::area("field", "Notes", state)
                    } else {
                        let state =
                            line.get_or_insert_with(|| cx.new(|cx| InputState::new(window, cx)));
                        EditField::new("field", "User", state)
                    };
                    let line = EditLine::new(shape, "Label").field(field);
                    div().w(px(600.)).child(line).into_any_element()
                });
                let [line, field] = ["fp-edit-line", "fp-edit-field"]
                    .map(|name| cx.debug_bounds(name).expect(name));
                (field.top() - line.top(), line.bottom() - field.bottom())
            });
            let [(over, under), notes] = rooms;
            assert_eq!(over, notes.0, "{step:?}");
            // Only the line of one field has a height of its own, in whole pixels.
            assert!(
                (under - notes.1).abs() < px(1.),
                "{step:?}: {under:?}, {notes:?}"
            );
            assert!(
                (over - under).abs() <= px(1.),
                "{step:?}: {over:?}, {under:?}"
            );
        }
    }

    /// Notes have room for two lines before anybody writes, and the text of an
    /// entry that is nothing else has that of a page.
    #[gpui::test]
    fn an_area_has_its_room_from_the_start(cx: &mut TestAppContext) {
        for (alone, least) in [(false, AREA), (true, AREA_ALONE)] {
            let kept: Kept<TextareaState> = Rc::default();
            let cx = probe::window(cx, move |window, cx| {
                let mut kept = kept.borrow_mut();
                let state = kept.get_or_insert_with(|| cx.new(|cx| TextareaState::new(window, cx)));
                let field = EditField::area("notes", "Notes", state);
                let field = if alone { field.alone() } else { field };
                div().w(px(400.)).child(field).into_any_element()
            });
            let area = cx.debug_bounds("fp-edit-field").expect("the notes");
            let least = points(cx, least);
            assert!((area.size.height - least).abs() < px(1.), "{area:?}");
        }
    }

    /// The id for tests reaches the input of the notes. The Kit makes an input
    /// of its text area only while it draws, so no test can read the node.
    #[test]
    fn the_notes_have_their_id() {
        let ids = probe::calls_in("main_window/editor.rs", "id.apply_to_textarea(input)");
        assert_eq!(ids.len(), 1, "{ids:?}");
    }

    /// A label shows by its weight and its color that the value is not what is
    /// saved, before the first field of a line and between two.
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

    /// The label takes from its field whether that changed: nobody says it a
    /// second time.
    #[gpui::test]
    fn a_line_knows_that_its_field_changed(cx: &mut TestAppContext) {
        let kept: Kept<InputState> = Rc::default();
        let changed = probe::in_frame(cx, move |window, cx| {
            let state = text(&kept, "", window, cx);
            let field = || EditField::new("user", "User", &state);
            let pick = || SelectField::new("role", "Role", "Test");
            let hidden = || HiddenField::new("password", "Password");
            [
                field().is_changed(),
                pick().is_changed(),
                hidden().is_changed(),
                field().changed(true).is_changed(),
                pick().changed(true).is_changed(),
                hidden().changed(true).is_changed(),
                field().on_undo(|_, _, _| {}).is_changed(),
                pick().on_undo(|_, _, _| {}).is_changed(),
                hidden().on_undo(|_, _, _| {}).is_changed(),
            ]
        });
        assert_eq!(changed[..3], [false; 3]);
        assert_eq!(changed[3..], [true; 6]);
    }

    /// The arrow in a field takes its change back and says of which field. A
    /// field that was added has none: there is nothing to go back to. Either
    /// is changed for VoiceOver, in the name of an input, which has no place
    /// for a description.
    #[gpui::test]
    fn the_arrow_takes_one_change_back(cx: &mut TestAppContext) {
        let undone: Rc<Cell<u8>> = Rc::default();
        let count = undone.clone();
        let fields = move |_: &mut Window, _: &mut App| {
            let undo = |by: u8| {
                let count = count.clone();
                move |_: &ClickEvent, _: &mut Window, _: &mut App| count.set(count.get() + by)
            };
            div()
                .w(px(400.))
                .child(HiddenField::new("password", "Password").on_undo(undo(1)))
                .child(SelectField::new("role", "Role", "Test").on_undo(undo(10)))
                .child(SelectField::new("new", "Line", "EWM").changed(true))
                .child(SelectField::new("old", "Access", "None").changed(false))
                .into_any_element()
        };
        let said = heard::of(cx, fields.clone());
        let seen: Vec<_> = said
            .iter()
            .map(|node| (node.name.as_str(), node.description.as_str()))
            .collect();
        assert_eq!(
            seen,
            [
                ("Password, hidden, changed", ""),
                ("Undo this change: Password", ""),
                ("Role", "changed"),
                ("Undo this change: Role", ""),
                ("Line", "changed"),
                ("Access", ""),
            ]
        );
        assert_eq!(Change::Added.named("User".into(), false), "User, changed");
        let both = Change::Added.named("User".into(), true);
        assert_eq!(both, "User, changed, not right yet");
        assert_eq!(Change::None.named("User".into(), false), "User");

        let cx = probe::window(cx, fields);
        let arrow = cx.debug_bounds("fp-tool").expect("the arrow of the role");
        cx.simulate_click(arrow.center(), Modifiers::default());
        assert_eq!(undone.get(), 10);
    }

    /// What becomes of a removed value stands where the field was: the line
    /// keeps its height, the label is that of a change, and the arrow that
    /// brings it back is where the one of any field is. VoiceOver hears the
    /// sentence when it comes up.
    #[gpui::test]
    fn a_removed_field_leaves_its_line(cx: &mut TestAppContext) {
        const STAYS: &str = "The removed file stays under “Earlier versions”.";
        let undone = Rc::new(Cell::new(0));
        let mut line = |removed: bool, width: f32| {
            let count = undone.clone();
            let cx = probe::window(cx, move |_, _| {
                let count = count.clone();
                let undo = move |_: &ClickEvent, _: &mut Window, _: &mut App| {
                    count.set(count.get() + 1);
                };
                let line = EditLine::new(shape(width), "File");
                let line = if removed {
                    line.field(RemovedField::new("file", "File", STAYS).on_undo(undo))
                } else {
                    line.field(SelectField::new("file", "File", "A.pdf").on_undo(undo))
                };
                div().w(px(width)).child(line).into_any_element()
            });
            let arrow = cx.debug_bounds("fp-tool").expect("the arrow");
            cx.simulate_click(arrow.center(), Modifiers::default());
            let line = cx.debug_bounds("fp-edit-line").expect("the line");
            (line.size.height, arrow.center().y, arrow.right())
        };
        let (field, removed) = (line(false, 700.), line(true, 700.));
        assert_eq!(field.0, removed.0);
        assert_eq!(field.1, removed.1);
        assert!(line(true, 360.).2 < px(360.), "the arrow stays inside");
        assert_eq!(undone.get(), 3);
        assert!(RemovedField::new("file", "File", STAYS).is_changed());

        let said = heard::of(cx, |_, _| {
            RemovedField::new("file", "File", STAYS)
                .on_undo(|_, _, _| {})
                .into_any_element()
        });
        assert_eq!(heard::read_out(&said), [(STAYS, Live::Polite)]);
        assert_eq!(heard::names(&said), ["", "Undo this change: File"]);
    }

    /// Everything under a field is read out once when it comes up, after what
    /// VoiceOver is saying. A secret says only that it is hidden, and a pick
    /// says what is picked. Words that something else says for now are not
    /// said twice, and keep their room.
    #[gpui::test]
    fn the_fields_say_what_they_are(cx: &mut TestAppContext) {
        let notes = |away: bool| {
            div()
                .child(EditNote::wrong("wrong", "Two digits."))
                .child(EditNote::hint("hint", "The old one is gone."))
                .child(
                    EditNote::new("strength", "Strong,\n20 characters.")
                        .then("Change it on the website too.")
                        .offers([QuietVerb::new("open", "Open website").leads_out()])
                        .away(away),
                )
        };
        let said = heard::of(cx, move |_, _| {
            div()
                .child(HiddenField::new("password", "Password"))
                .child(SelectField::new("role", "Role", "Production").open(true))
                .child(notes(false))
                .into_any_element()
        });
        let seen: Vec<_> = said
            .iter()
            .map(|node| (node.role, node.name.as_str(), node.value.as_str()))
            .collect();
        let strength = "Strong, 20 characters. Change it on the website too.";
        assert_eq!(
            seen,
            [
                (Role::PasswordInput, "Password, hidden", ""),
                (Role::ComboBox, "Role", "Production"),
                (Role::Label, "", "Two digits."),
                (Role::Label, "", "The old one is gone."),
                (Role::Label, "", strength),
                (Role::Button, "Open website", ""),
            ]
        );
        assert_eq!(said[1].expanded, Some(true));
        assert_eq!(
            heard::read_out(&said),
            [
                ("Two digits.", Live::Polite),
                ("The old one is gone.", Live::Polite),
                (strength, Live::Polite),
            ]
        );
        assert_eq!(
            heard::of(cx, move |_, _| notes(true).into_any_element()).len(),
            2
        );
        let heights = [false, true].map(|away| {
            let cx = probe::window(cx, move |_, _| notes(away).w(px(300.)).into_any_element());
            ["fp-edit-note", "fp-edit-offers"]
                .map(|part| cx.debug_bounds(part).expect("the last one").size)
        });
        assert_eq!(heights[0], heights[1]);
    }

    /// A long hint goes on in its next line although a verb stands behind it. The
    /// verb goes below it then and begins where the words do.
    #[gpui::test]
    fn a_hint_with_a_verb_stays_in_its_field(cx: &mut TestAppContext) {
        const LONG: &str = "Schwer zu erraten, 20 Zeichen, gemischt. Das bisherige bleibt unter \
                            „Frühere Versionen“.";
        for (width, points, words, below) in [
            (460., 13., LONG, true),
            (320., 15., LONG, true),
            (460., 13., "Gilt noch.", false),
        ] {
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(points));
                let open = QuietVerb::new("open", "Website öffnen").leads_out();
                let note = EditNote::new("note", words).then("Kopiere das neue.");
                div()
                    .debug_selector(|| "field".into())
                    .w(px(width))
                    .child(note.offers([open]))
                    .into_any_element()
            });
            let mut of = |name: &'static str| cx.debug_bounds(name).expect(name);
            let (field, note, verb) = (of("field"), of("fp-edit-note"), of("fp-quiet-verb"));
            // The space behind the last word may stand out.
            let end = field.right() + px(dimension::SPACE_8);
            assert!(note.right() <= end, "{width}: {note:?}");
            assert!(verb.right() <= field.right(), "{width}: {verb:?}");
            assert_eq!(verb.top() >= note.bottom(), below, "{width}: {verb:?}");
            if below {
                let padding = px(QuietVerb::PADDING * points / 13.);
                let word = verb.left() + padding - field.left();
                assert!((word - px(INSET)).abs() < px(1.), "{width}: {word:?}");
            }
        }
    }

    /// The fields of the editor stand on the axis with their text: the edge is
    /// 11 further out, and a field is 32 high with or without the focus.
    #[gpui::test]
    fn a_field_keeps_its_place_with_the_focus(cx: &mut TestAppContext) {
        let kept: Kept<InputState> = Rc::default();
        let states = kept.clone();
        let cx = probe::window(cx, move |window, cx| {
            let state = text(&states, "", window, cx);
            let line = EditLine::new(EntryShape::default(), "Number")
                .field(EditField::new("number", "Number", &state).width(82.));
            div().p(px(20.)).w(px(620.)).child(line).into_any_element()
        });
        let rest = cx.debug_bounds("fp-edit-field").expect("the field");
        let unit = points(cx, 1.);
        assert!((rest.size.height - unit * 32.).abs() < px(1.), "{rest:?}");
        assert!((rest.size.width - unit * 82.).abs() < px(1.), "{rest:?}");
        let axis = px(20.) + unit * (EntryShape::default().label() + EntryShape::default().gap());
        assert!((rest.left() + px(INSET) - axis).abs() < px(1.), "{rest:?}");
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
        let state = kept.borrow().clone().expect("the state");
        assert_eq!(cx.update(|_, cx| state.read(cx).value()), "00");
    }

    /// How many surfaces in more than one color the last frame has: the ends
    /// of texts that fade.
    fn fades(cx: &mut VisualTestContext) -> usize {
        cx.update(|window, _| {
            let quads = window.painted_quads().into_iter();
            let solid = |color: Hsla| Background::from(color);
            let surface = crate::ui::ds::tokens::LIGHT.bg_entry.hsla;
            quads
                .filter(|quad| quad.background == fade_right(surface))
                .filter(|quad| quad.background != solid(surface))
                .count()
        })
    }

    /// A text that is too long for its field fades at the end, and not while
    /// somebody is in it: the cursor would fade as well.
    #[gpui::test]
    fn a_long_text_fades_until_somebody_is_in_it(cx: &mut TestAppContext) {
        let long = "customer-portal.utilities.example/sign-in?from=letter";
        for (value, long) in [("nele@post.example", false), (long, true)] {
            let kept: Kept<InputState> = Rc::default();
            let cx = probe::window(cx, move |window, cx| {
                let state = text(&kept, value, window, cx);
                let field = EditField::new("site", "Website", &state).identifier();
                div().p(px(20.)).w(px(280.)).child(field).into_any_element()
            });
            draw(cx);
            assert_eq!(fades(cx), usize::from(long), "{value}");
            let field = cx.debug_bounds("fp-edit-field").expect("the field");
            cx.simulate_click(field.center(), Modifiers::default());
            draw(cx);
            assert_eq!(fades(cx), 0, "{value}");
        }
    }

    /// So does an input the caller brings, in the type it has. A hidden secret
    /// is left alone: nothing measures its text.
    #[gpui::test]
    fn the_input_of_the_caller_fades_as_well(cx: &mut TestAppContext) {
        let long = "correct-horse-battery-staple-22";
        for (value, masked, fading) in [("short", false, 0), (long, false, 1), (long, true, 0)] {
            let kept: Kept<InputState> = Rc::default();
            let cx = probe::window(cx, move |window, cx| {
                let state = text(&kept, value, window, cx);
                state.update(cx, |state, cx| state.set_masked(masked, window, cx));
                let input = Input::new(&state).appearance(false).p_0();
                let field = EditField::framing("p", "Password", input, Some(&state)).secret();
                div().p(px(20.)).w(px(240.)).child(field).into_any_element()
            });
            draw(cx);
            assert_eq!(fades(cx), fading, "{value}, {masked}");
        }
    }

    /// A host or a number is set in mono, and what an empty field says is not:
    /// it is a sentence.
    #[gpui::test]
    fn an_empty_field_speaks_in_the_font_of_the_window(cx: &mut TestAppContext) {
        let kept: Kept<InputState> = Rc::default();
        let styles = probe::in_frame(cx, move |window, cx| {
            let state = text(&kept, "", window, cx);
            let field = || EditField::new("site", "Website", &state);
            [
                field().text_style(false),
                field().identifier().text_style(false),
                field().identifier().text_style(true),
            ]
        });
        assert_eq!(
            styles,
            [TextStyle::Body, TextStyle::Identifier, TextStyle::Body]
        );
    }

    /// A label that needs two lines stands in the middle of its field, and one
    /// that needs a single line has the place of any other.
    #[gpui::test]
    fn a_label_of_two_lines_stands_in_the_middle(cx: &mut TestAppContext) {
        let mut lines = std::collections::BTreeSet::new();
        for words in ["Rolle", "Erst verbinden", "Kundennummer Strom"] {
            let cx = probe::window(cx, move |_, _| {
                let field = SelectField::new("field", "Field", "42");
                let line = EditLine::new(EntryShape::default(), words).field(field);
                div().p(px(20.)).w(px(500.)).child(line).into_any_element()
            });
            let label = format!("fp-label {words}").leak();
            let label = cx.debug_bounds(label).expect("the label");
            let field = cx.debug_bounds("fp-edit-field").expect("the field");
            let off = (label.center().y - field.center().y).abs();
            assert!(off < px(1.5), "{words}: {label:?} {field:?}");
            assert!(label.right() < field.left(), "{words}: {label:?}");
            lines.insert((f32::from(label.size.height) / 16.).round() as u8);
        }
        assert_eq!(lines.len(), 2, "{lines:?}");
    }

    /// What a line offers goes on below where a small entry has no room beside.
    #[gpui::test]
    fn the_offers_are_never_pushed_out(cx: &mut TestAppContext) {
        for width in [455., 230.] {
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(15.));
                let offer = |id: &'static str, words: &'static str| {
                    QuietVerb::new(id, words).on_click(|_, _, _| {})
                };
                let note = EditNote::new("note", "Abgelaufen seit 12.06.2026.").offers([
                    offer("date", "Neues Datum"),
                    offer("none", "Datum entfernen"),
                ]);
                div()
                    .debug_selector(|| "whole".into())
                    .w(px(width))
                    .child(note)
                    .into_any_element()
            });
            let whole = cx.debug_bounds("whole").expect("the room");
            let last = cx.debug_bounds("fp-quiet-verb").expect("the last offer");
            assert!(last.right() <= whole.right() + px(1.), "{last:?}");
            assert!(last.bottom() <= whole.bottom() + px(1.), "{last:?}");
        }
    }

    /// Nothing is copied or cut out of a secret of several lines either.
    #[gpui::test]
    fn a_text_of_several_lines_keeps_its_secret(cx: &mut TestAppContext) {
        const TEXT: &str = "first\nsecond";
        for uncopied in [true, false] {
            let kept: Kept<TextareaState> = Rc::default();
            let made = kept.clone();
            let cx = probe::window(cx, move |window, cx| {
                let mut state = made.borrow_mut();
                let state = state.get_or_insert_with(|| {
                    let state = cx.new(|cx| TextareaState::new(window, cx));
                    state.update(cx, |state, cx| state.set_value(TEXT, window, cx));
                    state
                });
                let field = EditField::area("text", "Key", state);
                if uncopied { field.uncopied() } else { field }.into_any_element()
            });
            let state = kept.borrow().clone().expect("the input");
            cx.update(|window, cx| window.focus(&state.focus_handle(cx), cx));
            cx.simulate_keystrokes("cmd-a cmd-c cmd-x");
            let copied = cx.read_from_clipboard().and_then(|copied| copied.text());
            assert_eq!(copied.is_none(), uncopied);
            let left = cx.update(|_, cx| state.read(cx).value().to_string());
            assert_eq!(left == TEXT, uncopied);
        }
    }

    /// A sentence that is as wide as the field over it has one line: GPUI
    /// counts the space behind a word in when it breaks a text.
    #[gpui::test]
    fn a_note_has_room_for_its_last_word(cx: &mut TestAppContext) {
        let words = "Strong, 20 characters, mixed.";
        let width = probe::in_frame(cx, move |window, _| {
            let text = SharedString::from(words);
            let run = window.text_style().to_run(text.len());
            let points = u(TextStyle::Callout.size()).to_pixels(window.rem_size());
            let line = window.text_system().shape_line(text, points, &[run], None);
            line.width()
        });
        let height = |cx: &mut TestAppContext, words: String| {
            let cx = probe::window(cx, move |_, _| {
                let note = EditNote::new("note", words.clone());
                // The words end with the field.
                div().w(px(INSET) + width).child(note).into_any_element()
            });
            cx.debug_bounds("fp-edit-note")
                .expect("the note")
                .size
                .height
        };
        let one = height(cx, "Strong.".into());
        assert_eq!(height(cx, words.into()), one);
        assert!(height(cx, format!("{words} {words}")) > one);
    }
}
