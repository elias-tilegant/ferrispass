//! What the controls of the main window share: how one is pressed, its focus
//! ring, the tool with a glyph and the quiet verb.
//!
//! A control lies on one of three surfaces, the list, the entry or the
//! ground, and takes its colors from there, [`Underlay`]. On the ground the
//! focus ring is `ground_focus`, since copper reaches only 2.7:1 there.
//!
//! The ring is 2 wide. Around a button it stands outside with a gap of 1, as
//! in `focus_ring.rs`. In a row and in a field there is no room outside, so it
//! lies inside the edge, [`inside_ring`]. It shows for the keyboard only.
//!
//! [`Tool`] and [`QuietVerb`] are what the design calls a tool and a quiet
//! verb. They differ from `IconButton` and `Button::quiet` in the surface
//! they lie on, the medium weight, and the keys, which stand beside the word
//! as plain text and not on a cap: the window has many verbs, and one of them
//! speaks up.
//!
//! Many controls stand in something that takes a click as well: a tool in a
//! line, a chevron in a row. The inner one keeps the whole press, from the
//! moment the button goes down, [`keep_press`]. Someone who presses it, thinks
//! better of it and lets go beside it has pressed nothing.
//!
//! A verb never says less than its name without a way to read it. Where a
//! narrow entry gives it fewer words or its glyph alone, and where even those
//! do not fit, a tooltip has the name and its keys.

use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, FocusHandle, Hsla, InteractiveElement as _,
    IntoElement, MouseButton, ParentElement as _, Pixels, Point, RenderOnce, Role, SharedString,
    Stateful, StatefulInteractiveElement as _, Styled as _, Window, accesskit, div,
    prelude::FluentBuilder as _, px,
};

use super::super::AccessibilityId;
use super::super::button::{ClickHandler, PRESSED_OPACITY, voiceover_press};
use super::super::focus_ring::is_here;
use super::super::keycap::{keys_text, parse_keys};
use super::EntryShape;
use super::name::{CutValue, tip};
use super::nodes::spoken;
use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::aid::AidAction as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::{ColorSet, dimension};
use crate::ui::ds::typography::{MEDIUM, TextStyle, TextStyled as _, u};

/// The group a tool and a quiet verb each make for their glyphs, which change
/// color with the pointer over the whole control.
const GROUP: &str = "fp-control";

/// What a control lies on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Underlay {
    /// The first tone of the sheet.
    List,
    /// The second tone of the sheet.
    #[default]
    Entry,
    /// The ground: the sidebar.
    Ground,
}

impl Underlay {
    /// The surface under the pointer.
    pub(super) fn hover(self, colors: &ColorSet) -> Hsla {
        match self {
            Self::List => colors.bg_hover.hsla,
            Self::Entry => colors.bg_entry_hover.hsla,
            Self::Ground => colors.ground_hover.hsla,
        }
    }

    /// Text and glyphs, at rest and under the pointer.
    fn ink(self, colors: &ColorSet) -> (Hsla, Hsla) {
        match self {
            Self::List | Self::Entry => (colors.text_secondary.hsla, colors.text_primary.hsla),
            Self::Ground => (colors.ground_text_secondary.hsla, colors.ground_text.hsla),
        }
    }

    pub(super) fn focus(self, colors: &ColorSet) -> Hsla {
        match self {
            Self::List | Self::Entry => colors.focus_ring.hsla,
            Self::Ground => colors.ground_focus.hsla,
        }
    }
}

/// How a control is pressed and what VoiceOver knows about it. It makes a
/// button out of a box: Tab reaches it, a click, Space, Return and VoiceOver's
/// press run the handler.
pub(in crate::ui::ds::components) struct Press {
    pub id: ElementId,
    pub role: Role,
    pub name: SharedString,
    pub description: Option<SharedString>,
    pub focus: Option<FocusHandle>,
    /// A click does what it is for and leaves the keyboard where it is.
    pub leaves_the_focus: bool,
    pub accessibility_id: Option<AccessibilityId>,
    pub handler: Option<ClickHandler>,
}

impl Press {
    /// Panics on an empty name, in every build.
    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>) -> Self {
        let name = name.into();
        assert!(!name.is_empty(), "a control needs a name");
        Self {
            id: id.into(),
            role: Role::Button,
            name,
            description: None,
            focus: None,
            leaves_the_focus: false,
            accessibility_id: None,
            handler: None,
        }
    }

    /// What it is to VoiceOver, where that is not a button.
    pub fn acts_as(mut self, role: Role) -> Self {
        self.role = role;
        self
    }

    pub fn handler(mut self, handler: Option<ClickHandler>) -> Self {
        self.handler = handler;
        self
    }

    pub fn identified(mut self, id: AccessibilityId) -> Self {
        self.accessibility_id = Some(id);
        self
    }

    /// The focus handle of the caller, for a control the window moves the
    /// focus to. Without one the control keeps its own.
    pub fn focus(mut self, focus: Option<FocusHandle>) -> Self {
        self.focus = focus;
        self
    }

    /// The focus handle of the control, for a part that asks for it before the
    /// control is made.
    pub fn focus_or_own(&mut self, window: &mut Window, cx: &mut App) -> FocusHandle {
        let own = || {
            window
                .use_keyed_state((self.id.clone(), "focus"), cx, |_, cx| cx.focus_handle())
                .read(cx)
                .clone()
        };
        self.focus.get_or_insert_with(own).clone()
    }

    /// `element` as a button, and whether it shows its focus ring. Without a
    /// handler there is nothing to press: Tab passes it by, and the pointer
    /// stays an arrow.
    pub fn make(
        mut self,
        element: Div,
        window: &mut Window,
        cx: &mut App,
    ) -> (Stateful<Div>, bool) {
        let focus = self.focus_or_own(window, cx);
        let ringed = focus.is_focused(window) && window.last_input_was_keyboard();
        let presses = self.handler.is_some();
        let leaves_the_focus = self.leaves_the_focus;
        let element = element
            .id(self.id)
            .role(self.role)
            .aria_label(self.name)
            .when_some(self.description, |this, text| this.aria_description(text))
            .when_some(self.accessibility_id, |this, id| id.apply(this))
            .track_focus(&focus.clone().tab_stop(presses))
            .when_some(self.handler, |this, handler| {
                let this = match leaves_the_focus {
                    true => this.on_mouse_down(MouseButton::Left, |_, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                    }),
                    false => keep_press(this, focus),
                };
                this.cursor_pointer()
                    .on_aid_action(accesskit::Action::Click, voiceover_press(handler.clone()))
                    .on_click(move |event, window, cx| {
                        // A control inside a row or a line that takes a click
                        // of its own keeps its click to itself.
                        cx.stop_propagation();
                        handler(event, window, cx)
                    })
            });
        (element, ringed)
    }
}

/// `control` keeps a press on it from what it stands in, from the moment the
/// button goes down. GPUI runs a click where the button went down and came up
/// again, so a press that starts on a control and ends beside it would click
/// the row around it. `focus` gets the focus, as it does by itself without
/// this: the control's own, or that of the zone it stands in.
pub(in crate::ui::ds::components) fn keep_press<E: gpui::InteractiveElement>(
    control: E,
    focus: impl Into<Option<FocusHandle>>,
) -> E {
    let focus = focus.into();
    control.on_mouse_down(MouseButton::Left, move |_, window, cx| {
        if let Some(focus) = &focus {
            window.focus(focus, cx);
            window.prevent_default();
        }
        cx.stop_propagation();
    })
}

/// Runs with the place of the pointer when the right mouse button goes down.
pub(super) type MenuHandler = Rc<dyn Fn(&Point<Pixels>, &mut Window, &mut App)>;

/// Opens a menu where the right mouse button goes down on `row`. The menu gets
/// the keyboard then, and not the list or the zone the row stands in.
pub(super) fn opens_menu<E: gpui::InteractiveElement>(
    row: E,
    menu: impl Into<Option<MenuHandler>>,
) -> E {
    let Some(menu) = menu.into() else {
        return row;
    };
    row.on_mouse_down(MouseButton::Right, move |press, window, cx| {
        menu(&press.position, window, cx);
        window.prevent_default();
        cx.stop_propagation();
    })
}

/// The focus ring of a row or a field, inside its edge.
pub(in crate::ui::ds::components) fn inside_ring(color: Hsla, radius: Option<f32>) -> Div {
    inner_ring(color, radius).top_0().left_0().size_full()
}

/// The same around a row something is dragged over, which does not have the
/// keyboard.
pub(super) fn inside_edge(color: Hsla, radius: Option<f32>) -> Div {
    inner_edge(color, radius).top_0().left_0().size_full()
}

/// The same ring without a place: the caller says where its four sides are.
pub(super) fn inner_ring(color: Hsla, radius: Option<f32>) -> Div {
    inner_edge(color, radius).child(is_here())
}

fn inner_edge(color: Hsla, radius: Option<f32>) -> Div {
    div()
        .debug_selector(|| "fp-focus-ring-inside".into())
        .absolute()
        .border(px(dimension::FOCUS_WIDTH))
        .border_color(color)
        .map(|this| match radius {
            Some(radius) => this.rounded(px(radius)),
            None => this.rounded_full(),
        })
}

/// The focus ring of a button, outside it with a gap of 1.
pub(in crate::ui::ds::components) fn outside_ring(color: Hsla, radius: Option<f32>) -> Div {
    outside_edge(color, radius).child(is_here())
}

/// The same around something that is wrong and does not have the keyboard. No
/// page scrolls there for it.
pub(in crate::ui::ds::components) fn outside_edge(color: Hsla, radius: Option<f32>) -> Div {
    let outset = dimension::FOCUS_GAP + dimension::FOCUS_WIDTH;
    div()
        .debug_selector(|| "fp-focus-ring".into())
        .absolute()
        .top(px(-outset))
        .left(px(-outset))
        .right(px(-outset))
        .bottom(px(-outset))
        .border(px(dimension::FOCUS_WIDTH))
        .border_color(color)
        .map(|this| match radius {
            Some(radius) => this.rounded(px(radius + outset)),
            None => this.rounded_full(),
        })
}

/// The same around a field with an edge of its own, which is inside of it.
/// The edge has to go meanwhile, or the two stand side by side.
pub(in crate::ui::ds::components) fn ring_instead_of_edge(color: Hsla, radius: f32) -> Div {
    div()
        .absolute()
        .top(px(-1.))
        .left(px(-1.))
        .right(px(-1.))
        .bottom(px(-1.))
        .child(outside_ring(color, Some(radius)))
}

/// `name` and the keys that do the same, for a tooltip.
pub(super) fn with_keys(name: &SharedString, keys: Option<&SharedString>) -> SharedString {
    match keys {
        Some(keys) => format!("{name} {keys}").into(),
        None => name.clone(),
    }
}

/// What a tool shows.
enum Face {
    Glyph(FpIcon),
    Drawn(AnyElement),
}

/// A button with a glyph alone: copy, show, star, plus.
#[derive(IntoElement)]
pub struct Tool {
    press: Press,
    face: Face,
    on: Underlay,
    small: bool,
    done: bool,
    toggled: Option<bool>,
    expanded: Option<bool>,
    keys: Option<&'static str>,
}

/// A chevron is as small at the end of a field that is typed in as at the end
/// of one that is only picked: the two stand side by side.
fn glyph_size(icon: FpIcon) -> IconSize {
    match icon {
        FpIcon::ChevronDown => IconSize::Chip12,
        _ => IconSize::Standard16,
    }
}

impl Tool {
    /// `name` says what the tool does and to what, such as "Copy password".
    /// VoiceOver reads it, and the tooltip shows it.
    pub fn new(id: impl Into<ElementId>, icon: FpIcon, name: impl Into<SharedString>) -> Self {
        Self::of(id, Face::Glyph(icon), name)
    }

    /// A tool with a small drawing instead of a glyph, no larger than the
    /// tool, such as the chest that locks everything. The drawing brings its
    /// own colors.
    pub fn drawn(
        id: impl Into<ElementId>,
        drawing: impl IntoElement,
        name: impl Into<SharedString>,
    ) -> Self {
        Self::of(id, Face::Drawn(drawing.into_any_element()), name)
    }

    fn of(id: impl Into<ElementId>, face: Face, name: impl Into<SharedString>) -> Self {
        Self {
            press: Press::new(id, name),
            face,
            on: Underlay::Entry,
            small: false,
            done: false,
            toggled: None,
            expanded: None,
            keys: None,
        }
    }

    pub fn on(mut self, on: Underlay) -> Self {
        self.on = on;
        self
    }

    /// 24 instead of 28, inside a field.
    pub fn in_field(mut self) -> Self {
        self.small = true;
        self
    }

    /// What the tool did just now shows in patina, such as the check after a
    /// copy.
    pub fn done(mut self, done: bool) -> Self {
        self.done = done;
        self
    }

    /// For a tool that switches something: whether it is on.
    pub fn toggled(mut self, on: bool) -> Self {
        self.toggled = Some(on);
        self
    }

    /// For a tool that opens a menu: whether it is open.
    pub fn expanded(mut self, open: bool) -> Self {
        self.expanded = Some(open);
        self
    }

    /// The keys that do the same, a GPUI key string. The tooltip shows them;
    /// the binding lives with the window.
    pub fn keys(mut self, keys: &'static str) -> Self {
        self.keys = Some(keys);
        self
    }

    pub fn focus_handle(mut self, focus: FocusHandle) -> Self {
        self.press = self.press.focus(Some(focus));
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

    /// The tool as it is drawn, with its node.
    pub(super) fn build(self, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        let colors = cx.ds().colors;
        let (rest, over) = self.on.ink(colors);
        let ink = if self.done {
            match self.on {
                Underlay::Ground => colors.ground_ok.hsla,
                _ => colors.status_ok_text.hsla,
            }
        } else {
            rest
        };
        let hover = self.on.hover(colors);
        let focus = self.on.focus(colors);
        let side = if self.small {
            dimension::HEIGHT_CONTROL_SM
        } else {
            dimension::HEIGHT_CONTROL
        };
        let keys = self.keys.map(|keys| keys_text(&parse_keys(keys)));
        let whole = with_keys(&self.press.name, keys.as_ref());
        let body = div()
            .debug_selector(|| "fp-tool".into())
            .group(GROUP)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(u(side))
            .rounded(px(dimension::RADIUS_MD))
            .hover(move |style| style.bg(hover))
            .child(match self.face {
                Face::Glyph(icon) => glyph(icon, glyph_size(icon))
                    .text_color(ink)
                    .when(!self.done, |icon| {
                        icon.group_hover(GROUP, move |style| style.text_color(over))
                    })
                    .into_any_element(),
                Face::Drawn(drawing) => drawing,
            });
        let (button, ringed) = self.press.make(body, window, cx);
        let button = button
            .active(|style| style.opacity(PRESSED_OPACITY))
            // Over its own menu it would only be in the way.
            .when(self.expanded != Some(true), |this| this.tooltip(tip(whole)))
            .when_some(keys, |this, keys| this.aria_keyshortcuts(keys))
            .when_some(self.toggled, |this, on| {
                this.aria_toggled(if on {
                    accesskit::Toggled::True
                } else {
                    accesskit::Toggled::False
                })
            })
            .when_some(self.expanded, |this, open| this.aria_expanded(open));
        spoken(button).children(ringed.then(|| outside_ring(focus, Some(dimension::RADIUS_MD))))
    }
}

impl RenderOnce for Tool {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.build(window, cx)
    }
}

/// How loud a quiet verb is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VerbTone {
    /// Second to what stands beside it.
    #[default]
    Secondary,
    /// The one thing to do about the sentence before it.
    Primary,
    /// The answer nothing takes back. It is never the only way on: what
    /// stands before it loses nothing.
    Danger,
}

/// The height and the text of a quiet verb.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VerbSize {
    /// 28 high, in a line of the entry.
    #[default]
    Line,
    /// 24 high, inside a field.
    Field,
    /// 22 high and set in `Callout`, in the head of the list.
    Head,
}

/// A verb without a surface until the pointer is over it.
#[derive(IntoElement)]
pub struct QuietVerb {
    press: Press,
    size: VerbSize,
    tone: VerbTone,
    on: Underlay,
    keys: Option<&'static str>,
    keys_unseen: bool,
    /// What stands there instead of the label.
    shown: Option<SharedString>,
    icon: Option<FpIcon>,
    icon_size: IconSize,
    done: bool,
    chevron: Option<FpIcon>,
    expanded: Option<bool>,
    short: Option<SharedString>,
    as_wide_as: Option<SharedString>,
    narrow: bool,
    wordless: bool,
    busy: bool,
    chosen: bool,
    edged: bool,
    boxed: bool,
    at_edge: bool,
    ringed: bool,
    rings_for_any_focus: bool,
    away: bool,
}

impl QuietVerb {
    /// The room at both sides of the word, in points. Where the word stands at
    /// the edge of a page, this much hangs over.
    pub const PADDING: f32 = dimension::SPACE_8;

    /// `label` is also the name VoiceOver reads.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            press: Press::new(id, label),
            size: VerbSize::Line,
            tone: VerbTone::Secondary,
            on: Underlay::Entry,
            keys: None,
            keys_unseen: false,
            shown: None,
            icon: None,
            icon_size: IconSize::Standard16,
            done: false,
            chevron: None,
            expanded: None,
            short: None,
            as_wide_as: None,
            narrow: false,
            wordless: false,
            busy: false,
            chosen: false,
            edged: false,
            boxed: false,
            at_edge: false,
            ringed: false,
            rings_for_any_focus: false,
            away: false,
        }
    }

    /// Fewer words, for a narrow entry and for wherever the label does not
    /// fit. VoiceOver reads the label, and a tooltip shows it.
    pub fn short(mut self, words: impl Into<SharedString>) -> Self {
        self.short = Some(words.into());
        self
    }

    /// At least as wide as with `words`, which stand there at other times. So
    /// nothing moves when they change.
    pub fn as_wide_as(mut self, words: impl Into<SharedString>) -> Self {
        self.as_wide_as = Some(words.into());
        self
    }

    /// The same words wherever it stands. The label is there for VoiceOver and
    /// in the tooltip.
    pub fn always_short(self, words: impl Into<SharedString>) -> Self {
        self.short(words).in_few_words()
    }

    /// With the short words from the start, if it has any.
    pub(super) fn in_few_words(mut self) -> Self {
        self.narrow = true;
        self
    }

    /// The verb as it stands in an entry of `shape`: with the short words
    /// where the entry is narrow, and in a field with its glyph alone. Every
    /// part of the entry sets it for the verbs it is given.
    pub(in crate::ui::ds::components) fn in_shape(mut self, shape: EntryShape) -> Self {
        self.narrow |= shape.narrow();
        self.wordless = shape.narrow() && self.size == VerbSize::Field && self.icon.is_some();
        self
    }

    pub fn size(mut self, size: VerbSize) -> Self {
        self.size = size;
        self
    }

    /// Draws the focus ring without the focus, for a picture of it.
    pub fn ringed(mut self, ringed: bool) -> Self {
        self.ringed = ringed;
        self
    }

    /// The ring shows whenever the verb has the focus, also after a click:
    /// something brought the focus here that the pointer did not ask for, and
    /// Return would take an answer nobody sees.
    pub(in crate::ui::ds::components) fn rings_for_any_focus(mut self) -> Self {
        self.rings_for_any_focus = true;
        self
    }

    pub fn tone(mut self, tone: VerbTone) -> Self {
        self.tone = tone;
        self
    }

    pub fn on(mut self, on: Underlay) -> Self {
        self.on = on;
        self
    }

    /// The keys that do the same, a GPUI key string such as `shift-enter`.
    /// They stand behind the word as plain text.
    pub fn keys(mut self, keys: &'static str) -> Self {
        self.keys = Some(keys);
        self
    }

    /// Where the narrow bar of the editor has no room for the keys. VoiceOver
    /// reads them all the same.
    pub(super) fn keys_unseen(mut self) -> Self {
        self.keys_unseen = true;
        self
    }

    /// What is seen of the label, where the line around it says the rest.
    /// VoiceOver reads all of it.
    pub fn shows(mut self, words: impl Into<SharedString>) -> Self {
        self.shown = Some(words.into());
        self
    }

    /// A glyph before the word.
    pub fn icon(mut self, icon: FpIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// The same, no higher than the letters.
    pub(super) fn small_icon(mut self, icon: FpIcon) -> Self {
        self.icon_size = IconSize::Chip12;
        self.icon(icon)
    }

    /// A green check before the word, which then says what has been done.
    pub fn done(mut self) -> Self {
        self.icon = Some(FpIcon::Check);
        self.done = true;
        self
    }

    /// A chevron to the right: the verb goes to another place.
    pub fn leads_on(mut self) -> Self {
        self.chevron = Some(FpIcon::ChevronRight);
        self
    }

    /// An arrow out of a box: the verb opens another program.
    pub fn leads_out(mut self) -> Self {
        self.chevron = Some(FpIcon::OpenExternal);
        self
    }

    /// A chevron downwards: the verb goes to what stands further below.
    pub(super) fn leads_down(mut self) -> Self {
        self.chevron = Some(FpIcon::ChevronDown);
        self
    }

    /// Draws an edge around the verb, for the one way out of a page that asks
    /// something, and for the verbs of the settings, which stand among words of
    /// the same weight. It takes no room.
    pub fn edged(mut self) -> Self {
        self.edged = true;
        self
    }

    /// A button beside other buttons, and not a word in a line: it has its
    /// surface at rest, with a hairline around it. The edge of a field is
    /// stronger, so nobody takes the one for the other.
    pub(super) fn boxed(mut self) -> Self {
        self.boxed = true;
        self
    }

    /// The id for UI tests, where a part of this folder hands on the one it got.
    pub(super) fn identified(mut self, id: Option<AccessibilityId>) -> Self {
        self.press.accessibility_id = id;
        self
    }

    /// The verb stands at the end of a line, and the last letter of what it
    /// shows is as far from its own end as [`Self::PADDING`] says. What is
    /// before that keeps its place.
    pub fn ends_at_edge(mut self) -> Self {
        self.at_edge = true;
        self
    }

    /// A chevron downwards: the verb opens a pick, and whether it is open.
    pub fn opens(mut self, open: bool) -> Self {
        self.chevron = Some(FpIcon::ChevronDown);
        self.expanded = Some(open);
        self
    }

    /// What VoiceOver reads after the label.
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.press.description = Some(description.into());
        self
    }

    pub fn focus_handle(mut self, focus: FocusHandle) -> Self {
        self.press = self.press.focus(Some(focus));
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

    /// What the verb does is running. It keeps its place, says so, and takes
    /// no other press until that is over.
    pub fn busy(mut self, busy: bool) -> Self {
        self.busy = busy;
        self
    }

    /// What the verb opens is on the screen already. It has the surface of a
    /// selected row then and takes no press.
    pub fn chosen(mut self, chosen: bool) -> Self {
        self.chosen = chosen;
        self
    }

    /// Only the room for the verb, for as long as something else is there.
    /// Nobody sees, hears or presses it.
    pub(super) fn away(mut self, away: bool) -> Self {
        self.away = away;
        self
    }

    /// The verb as it is drawn, with its node.
    pub(super) fn build(mut self, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        let focused = self.press.focus_or_own(window, cx).is_focused(window);
        let shows_ring = self.ringed || (self.rings_for_any_focus && focused);
        let colors = cx.ds().colors;
        let (secondary, primary) = self.on.ink(colors);
        let ink = match self.tone {
            _ if self.busy => colors.button_disabled_text.hsla,
            VerbTone::Secondary => secondary,
            VerbTone::Primary => primary,
            VerbTone::Danger => colors.status_danger_text.hsla,
        };
        let (busy, chosen) = (self.busy, self.chosen);
        if busy {
            self.press.description = Some(tr!("a11y.in_progress"));
        }
        let rests = busy || chosen;
        if rests {
            self.press.handler = None;
        }
        let paper = self.on.hover(colors);
        let boxed = self.boxed;
        let (surface, hover) = if boxed {
            (Some(paper), paper.blend(primary.opacity(0.06)))
        } else {
            (None, paper)
        };
        let focus = self.on.focus(colors);
        let (height, radius) = match self.size {
            VerbSize::Line => (dimension::HEIGHT_CONTROL, dimension::RADIUS_MD),
            VerbSize::Field => (dimension::HEIGHT_CONTROL_SM, dimension::RADIUS_MD),
            VerbSize::Head => (22., dimension::RADIUS_SM),
        };
        let small = self.size == VerbSize::Head;
        let keys = self.keys.map(|keys| keys_text(&parse_keys(keys)));
        // Short from the start in a narrow entry, or only if it has to be.
        let (short, fewer) = if self.narrow {
            (self.short, None)
        } else {
            (None, self.short)
        };
        // The keys take room as well, so a verb without its word loses them.
        let shown_keys = keys.clone().filter(|_| !self.wordless && !self.keys_unseen);
        let word_is_last = self.chevron.is_none() && shown_keys.is_none();
        let whole = (self.wordless || short.is_some() || self.keys_unseen)
            .then(|| with_keys(&self.press.name, keys.as_ref()));
        let label = short
            .or(self.shown)
            .unwrap_or_else(|| self.press.name.clone());
        let drawn = |icon, size| {
            glyph(icon, size)
                .flex_none()
                .text_color(ink)
                .group_hover(GROUP, move |style| style.text_color(primary))
        };
        let body = div()
            .debug_selector(move || {
                if boxed {
                    "fp-boxed-verb".into()
                } else {
                    "fp-quiet-verb".into()
                }
            })
            .group(GROUP)
            .relative()
            .flex()
            // What stands beside it gives way first.
            .min_w(px(0.))
            .items_center()
            .gap(u(dimension::SPACE_6))
            .h(u(height))
            .px(u(QuietVerb::PADDING))
            .rounded(px(radius))
            .whitespace_nowrap()
            .map(|this| {
                if small {
                    this.text_style(TextStyle::Callout).font_weight(MEDIUM)
                } else {
                    this.text_style(TextStyle::RowTitle)
                }
            })
            .text_color(ink)
            .when_some(surface, |this, surface| this.bg(surface))
            .when(self.at_edge && word_is_last, |this| this.ends_at_edge())
            .when(chosen, |this| this.bg(colors.row_selected_bg.hsla))
            .when(!rests, |this| {
                this.hover(move |style| style.bg(hover).text_color(primary))
            })
            .children(self.icon.map(|icon| {
                if self.done {
                    let ok = colors.status_ok_text.hsla;
                    return glyph(icon, IconSize::Standard16).flex_none().text_color(ok);
                }
                drawn(icon, self.icon_size)
            }))
            .children((!self.wordless).then(|| {
                let words = CutValue::at_end(label).or(fewer).into_any_element();
                let Some(others) = self.as_wide_as else {
                    return words;
                };
                let others = div().h_0().overflow_hidden().invisible().child(others);
                div()
                    .flex()
                    .flex_col()
                    .min_w(px(0.))
                    .items_center()
                    .child(words)
                    .child(others)
                    .into_any_element()
            }))
            // The chevron stands 2 closer than a word would, on both sides.
            // Its box is that much smaller: a negative margin would be left
            // out of the width the verb asks for.
            .children(self.chevron.map(|icon| {
                if icon == FpIcon::OpenExternal {
                    // This one fills its box.
                    return div().flex_none().child(drawn(icon, IconSize::Chip12));
                }
                div()
                    .flex_none()
                    .relative()
                    .w(u(dimension::SPACE_8))
                    .h(u(dimension::SPACE_12))
                    .child(
                        drawn(icon, IconSize::Chip12)
                            .absolute()
                            .top_0()
                            .left(u(-dimension::SPACE_2)),
                    )
            }))
            .children(shown_keys.map(|keys| {
                div()
                    .flex_none()
                    .text_style(TextStyle::Caption)
                    .text_color(match self.on {
                        Underlay::Ground => secondary,
                        _ => colors.text_tertiary.hsla,
                    })
                    .when(self.at_edge, |this| this.ends_at_edge())
                    .child(keys)
            }));
        if self.away {
            return body.id(self.press.id).invisible();
        }
        let (button, ringed) = self.press.make(body, window, cx);
        spoken(
            button
                .when(!rests, |this| {
                    this.active(|style| style.opacity(PRESSED_OPACITY))
                })
                .when(chosen, |this| this.aria_toggled(accesskit::Toggled::True))
                .when_some(
                    whole.filter(|_| self.expanded != Some(true)),
                    |this, whole| this.tooltip(tip(whole)),
                )
                .when_some(keys, |this, keys| this.aria_keyshortcuts(keys))
                .when_some(self.expanded, |this, open| this.aria_expanded(open)),
        )
        .children((self.edged || boxed).then(|| {
            div()
                .debug_selector(|| "fp-verb-edge".into())
                .absolute()
                .inset_0()
                .rounded(px(radius))
                .border_1()
                .border_color(if boxed {
                    colors.entry_line.hsla
                } else {
                    colors.border_control.hsla
                })
        }))
        .children((ringed || shows_ring).then(|| outside_ring(focus, Some(radius))))
    }
}

impl RenderOnce for QuietVerb {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.build(window, cx)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use gpui::{Modifiers, TestAppContext};

    use super::super::super::probe;
    use super::super::nodes::heard;
    use super::super::{EntryStep, KindWord, MainAction};
    use super::*;

    /// A tool says its name and its state, never the name of its glyph.
    #[gpui::test]
    fn a_tool_says_its_name_and_its_state(cx: &mut TestAppContext) {
        let said = heard::of(cx, |_, _| {
            div()
                .child(Tool::new("star", FpIcon::Star, "Favorite").toggled(true))
                .child(
                    Tool::new("lock", FpIcon::LockClosed, "Lock")
                        .keys("cmd-l")
                        .expanded(false),
                )
                .into_any_element()
        });
        assert_eq!(heard::names(&said), ["Favorite", "Lock"]);
        assert_eq!(said[0].toggled, Some(gpui::accesskit::Toggled::True));
        assert_eq!(said[1].expanded, Some(false));
        assert!(!said[1].keys.is_empty());
    }

    /// A narrow entry shows fewer words, and VoiceOver reads all of them.
    #[gpui::test]
    fn a_short_verb_keeps_its_name(cx: &mut TestAppContext) {
        let said = heard::of(cx, |_, _| {
            QuietVerb::new("discard", "Discard the changes")
                .short("Discard")
                .in_shape(EntryShape::of(EntryStep::Narrow))
                .into_any_element()
        });
        assert_eq!(heard::names(&said), ["Discard the changes"]);

        let said = heard::of(cx, |_, _| {
            QuietVerb::new("pick", "#a-tag-that-has-no-room-there")
                .always_short("#a-tag-that-has…")
                .into_any_element()
        });
        assert_eq!(heard::names(&said), ["#a-tag-that-has-no-room-there"]);
    }

    /// The controls are reached with Tab, have the ring of a button outside
    /// their shape, and run with Space, Return and a click.
    #[gpui::test]
    fn the_controls_work_from_the_keyboard(cx: &mut TestAppContext) {
        type Build = fn(Rc<Cell<usize>>) -> AnyElement;
        let builds: [(&str, Build); 4] = [
            ("fp-tool", |count| {
                Tool::new("copy", FpIcon::Copy, "Copy")
                    .on_click(move |_, _, _| count.set(count.get() + 1))
                    .into_any_element()
            }),
            ("fp-quiet-verb", |count| {
                QuietVerb::new("show", "Show")
                    .on_click(move |_, _, _| count.set(count.get() + 1))
                    .into_any_element()
            }),
            ("fp-kind-word", |count| {
                KindWord::new("kind", "Logins", 12)
                    .on_click(move |_, _, _| count.set(count.get() + 1))
                    .into_any_element()
            }),
            ("fp-main-action", |count| {
                MainAction::new("act", EntryShape::default(), "Sign in")
                    .on_click(move |_, _, _| count.set(count.get() + 1))
                    .into_any_element()
            }),
        ];
        for (part, build) in builds {
            let runs = Rc::new(Cell::new(0));
            let count = runs.clone();
            let after = cx.update(|cx| cx.focus_handle());
            let cx = probe::window(cx, move |_, _| {
                div()
                    .p(px(20.))
                    .flex()
                    .child(build(count.clone()))
                    .child(div().id("after").track_focus(&after.clone().tab_stop(true)))
                    .into_any_element()
            });
            let control = probe::assert_keyboard_focus_ring(cx, part);
            let before = runs.get();
            heard::press(cx, "enter");
            heard::press(cx, "space");
            cx.simulate_click(control.center(), Modifiers::default());
            assert_eq!(runs.get(), before + 3, "{part}");
        }
    }

    /// A verb without its word has its name and its keys in a tooltip, and so
    /// has one with fewer words. A verb that says its name has none. The keys
    /// do not take the room the word gave up.
    #[gpui::test]
    fn a_verb_that_says_less_has_a_tooltip(cx: &mut TestAppContext) {
        type Look = fn(QuietVerb) -> QuietVerb;
        let looks: [(&str, bool, f32, Look); 4] = [
            ("all of it", false, 90., |verb| verb),
            ("short", true, 50., |verb| verb.short("Roll")),
            ("a glyph alone", true, 16., |verb| {
                verb.size(VerbSize::Field).icon(FpIcon::Dice)
            }),
            ("a glyph, not in a field", false, 90., |verb| {
                verb.icon(FpIcon::Dice)
            }),
        ];
        for (what, tips, widest, look) in looks {
            let cx = probe::window(cx, move |_, _| {
                let verb = QuietVerb::new("roll", "Roll a new password").keys("cmd-r");
                div()
                    .flex()
                    .child(look(verb).in_shape(EntryShape::of(EntryStep::Narrow)))
                    .into_any_element()
            });
            let verb = cx.debug_bounds("fp-quiet-verb").expect("the verb");
            if tips {
                // Its padding is 8 on both sides.
                assert!(verb.size.width <= px(widest + 34.), "{what}: {verb:?}");
            }
            let tip = heard::tooltip_at(cx, verb.center());
            assert_eq!(tip.is_some(), tips, "{what}");
        }
    }

    /// What opens a menu says nothing over it while it is open.
    #[gpui::test]
    fn an_open_menu_has_no_tooltip_over_it(cx: &mut TestAppContext) {
        for open in [false, true] {
            let cx = probe::window(cx, move |_, _| {
                let more = Tool::new("more", FpIcon::More, "More").expanded(open);
                div().flex().child(more).into_any_element()
            });
            let more = cx.debug_bounds("fp-tool").expect("the button");
            let tip = heard::tooltip_at(cx, more.center());
            assert_eq!(tip.is_some(), !open);
        }
    }

    /// While what it does is running, a verb keeps its place and its name, says
    /// so, and takes no press.
    #[gpui::test]
    fn a_busy_verb_stays_where_it_is_and_takes_no_press(cx: &mut TestAppContext) {
        let presses = Rc::new(Cell::new(0));
        let busy = Rc::new(Cell::new(false));
        let (pressed, is_busy) = (presses.clone(), busy.clone());
        let cx = probe::window(cx, move |_, _| {
            let pressed = pressed.clone();
            div()
                .flex()
                .child(
                    QuietVerb::new("again", "Save again")
                        .on_click(move |_, _, _| pressed.set(pressed.get() + 1))
                        .busy(is_busy.get()),
                )
                .into_any_element()
        });
        let place = cx.debug_bounds("fp-quiet-verb").expect("the verb");
        cx.simulate_click(place.center(), Modifiers::none());
        assert_eq!(presses.get(), 1);

        busy.set(true);
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        assert_eq!(cx.debug_bounds("fp-quiet-verb"), Some(place));
        cx.simulate_click(place.center(), Modifiers::none());
        assert_eq!(presses.get(), 1, "a second try over the first");
    }

    /// A verb that is longer than its place ends there, with a tooltip.
    #[gpui::test]
    fn a_verb_never_leaves_its_place(cx: &mut TestAppContext) {
        for short in [None, Some("Type in")] {
            let cx = probe::window(cx, move |_, _| {
                let verb = QuietVerb::new("open", "Open in the browser and type");
                let verb = match short {
                    Some(short) => verb.short(short),
                    None => verb,
                };
                div()
                    .w(px(100.))
                    .flex()
                    .child(verb.keys("shift-enter"))
                    .into_any_element()
            });
            let verb = cx.debug_bounds("fp-quiet-verb").expect("the verb");
            assert!(verb.right() <= px(100.), "{verb:?}");
            let at = verb.left() + px(20.);
            let tip = heard::tooltip_at(cx, gpui::point(at, verb.center().y));
            assert!(tip.is_some(), "{short:?}");
        }
    }

    /// Without something to do there is nothing to press: Tab passes by.
    #[gpui::test]
    fn a_control_without_a_handler_is_no_stop(cx: &mut TestAppContext) {
        let cx = probe::window(cx, |_, _| {
            div()
                .child(QuietVerb::new("nothing", "Nothing"))
                .child(QuietVerb::new("one", "One").on_click(|_, _, _| {}))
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
        assert_eq!(stops.len(), 1);
    }

    /// Someone who presses a control in a row and lets go on the row beside
    /// it has pressed neither. The control still takes the focus.
    #[gpui::test]
    fn a_press_that_leaves_a_control_is_none(cx: &mut TestAppContext) {
        type Build = fn(FocusHandle, Rc<Cell<usize>>) -> AnyElement;
        let builds: [(&str, Build); 2] = [
            ("fp-tool", |focus, runs| {
                Tool::new("copy", FpIcon::Copy, "Copy")
                    .focus_handle(focus)
                    .on_click(move |_, _, _| runs.set(runs.get() + 1))
                    .into_any_element()
            }),
            ("fp-quiet-verb", |focus, runs| {
                QuietVerb::new("clear", "Clear")
                    .focus_handle(focus)
                    .on_click(move |_, _, _| runs.set(runs.get() + 1))
                    .into_any_element()
            }),
        ];
        for (part, build) in builds {
            let [row, control] = [(); 2].map(|()| Rc::new(Cell::new(0)));
            let (opened, ran) = (row.clone(), control.clone());
            let focus = cx.update(|cx| cx.focus_handle());
            let inner = focus.clone();
            let cx = probe::window(cx, move |_, _| {
                let opened = opened.clone();
                div()
                    .id("row")
                    .w(px(300.))
                    .p(px(20.))
                    .on_click(move |_, _, _| opened.set(opened.get() + 1))
                    .child(build(inner.clone(), ran.clone()))
                    .into_any_element()
            });
            let at = cx.debug_bounds(part).expect("the control").center();
            let beside = gpui::point(px(280.), at.y);
            let none = Modifiers::default();
            cx.simulate_mouse_down(at, MouseButton::Left, none);
            cx.simulate_mouse_move(beside, Some(MouseButton::Left), none);
            cx.simulate_mouse_up(beside, MouseButton::Left, none);
            assert_eq!((row.get(), control.get()), (0, 0), "{part}");
            assert!(cx.update(|window, _| focus.is_focused(window)), "{part}");
            cx.simulate_click(at, none);
            assert_eq!((row.get(), control.get()), (0, 1), "{part}");
            cx.simulate_click(beside, none);
            assert_eq!((row.get(), control.get()), (1, 1), "{part}");
        }
    }

    /// A control inside something that takes a click keeps its own.
    #[gpui::test]
    fn a_click_on_a_control_stays_there(cx: &mut TestAppContext) {
        let around = Rc::new(Cell::new(0));
        let count = around.clone();
        let cx = probe::window(cx, move |_, _| {
            let count = count.clone();
            div()
                .id("around")
                .p(px(20.))
                .on_click(move |_, _, _| count.set(count.get() + 1))
                .child(Tool::new("copy", FpIcon::Copy, "Copy").on_click(|_, _, _| {}))
                .into_any_element()
        });
        let tool = cx.debug_bounds("fp-tool").expect("the tool");
        cx.simulate_click(tool.center(), Modifiers::default());
        assert_eq!(around.get(), 0);
    }
}
