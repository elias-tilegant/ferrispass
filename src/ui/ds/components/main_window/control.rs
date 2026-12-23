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

use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, FocusHandle, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, RenderOnce, Role, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, Window, accesskit, div,
    prelude::FluentBuilder as _, px,
};
use gpui_component::tooltip::Tooltip;

use super::super::AccessibilityId;
use super::super::button::{ClickHandler, PRESSED_OPACITY, voiceover_press};
use super::super::keycap::{keys_text, parse_keys};
use super::EntryShape;
use super::nodes::spoken;
use crate::ui::ds::ActiveTokens as _;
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
pub(super) struct Press {
    pub id: ElementId,
    pub role: Role,
    pub name: SharedString,
    pub description: Option<SharedString>,
    pub focus: Option<FocusHandle>,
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

    /// `element` as a button, and whether it shows its focus ring.
    pub fn make(self, element: Div, window: &mut Window, cx: &mut App) -> (Stateful<Div>, bool) {
        let focus = self.focus.unwrap_or_else(|| {
            window
                .use_keyed_state((self.id.clone(), "focus"), cx, |_, cx| cx.focus_handle())
                .read(cx)
                .clone()
        });
        let ringed = focus.is_focused(window) && window.last_input_was_keyboard();
        let element = element
            .id(self.id)
            .role(self.role)
            .aria_label(self.name)
            .when_some(self.description, |this, text| this.aria_description(text))
            .when_some(self.accessibility_id, |this, id| id.apply(this))
            .track_focus(&focus.tab_stop(true))
            .cursor_pointer()
            .when_some(self.handler, |this, handler| {
                this.on_a11y_action(accesskit::Action::Click, voiceover_press(handler.clone()))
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

/// The focus ring of a row or a field, inside its edge.
pub(super) fn inside_ring(color: Hsla, radius: Option<f32>) -> Div {
    inner_ring(color, radius).top_0().left_0().size_full()
}

/// The same ring without a place: the caller says where its four sides are.
pub(super) fn inner_ring(color: Hsla, radius: Option<f32>) -> Div {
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
pub(super) fn outside_ring(color: Hsla, radius: Option<f32>) -> Div {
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
        let tip = self.press.name.clone();
        let tip_keys = keys.clone();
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
                Face::Glyph(icon) => glyph(icon, IconSize::Standard16)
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
            .tooltip(move |window, cx| {
                let line = match &tip_keys {
                    Some(keys) => format!("{tip} {keys}").into(),
                    None => tip.clone(),
                };
                Tooltip::new(line).build(window, cx)
            })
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
    icon: Option<FpIcon>,
    chevron: Option<FpIcon>,
    expanded: Option<bool>,
    short: Option<SharedString>,
    shaped: bool,
    wordless: bool,
}

impl QuietVerb {
    /// `label` is also the name VoiceOver reads.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            press: Press::new(id, label),
            size: VerbSize::Line,
            tone: VerbTone::Secondary,
            on: Underlay::Entry,
            keys: None,
            icon: None,
            chevron: None,
            expanded: None,
            short: None,
            shaped: false,
            wordless: false,
        }
    }

    /// Fewer words for a narrow entry. VoiceOver reads the label.
    pub fn short(mut self, words: impl Into<SharedString>) -> Self {
        self.short = Some(words.into());
        self
    }

    /// The verb as it stands in an entry of `shape`: with the short words
    /// where the entry is narrow, and in a field with its glyph alone. The
    /// part it stands in sets it.
    pub(super) fn in_shape(mut self, shape: EntryShape) -> Self {
        if !shape.narrow() {
            self.short = None;
        }
        self.shaped = true;
        self.wordless = shape.narrow() && self.size == VerbSize::Field && self.icon.is_some();
        self
    }

    pub fn size(mut self, size: VerbSize) -> Self {
        self.size = size;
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

    /// A glyph before the word.
    pub fn icon(mut self, icon: FpIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// A chevron to the right: the verb goes to another place.
    pub fn leads_on(mut self) -> Self {
        self.chevron = Some(FpIcon::ChevronRight);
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

    /// The verb as it is drawn, with its node.
    pub(super) fn build(self, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        let colors = cx.ds().colors;
        let (secondary, primary) = self.on.ink(colors);
        let ink = match self.tone {
            VerbTone::Secondary => secondary,
            VerbTone::Primary => primary,
        };
        let hover = self.on.hover(colors);
        let focus = self.on.focus(colors);
        let (height, radius) = match self.size {
            VerbSize::Line => (dimension::HEIGHT_CONTROL, dimension::RADIUS_MD),
            VerbSize::Field => (dimension::HEIGHT_CONTROL_SM, dimension::RADIUS_MD),
            VerbSize::Head => (22., dimension::RADIUS_SM),
        };
        let small = self.size == VerbSize::Head;
        let keys = self.keys.map(|keys| keys_text(&parse_keys(keys)));
        let label = self
            .short
            .filter(|_| self.shaped)
            .unwrap_or_else(|| self.press.name.clone());
        let drawn = |icon, size| {
            glyph(icon, size)
                .flex_none()
                .text_color(ink)
                .group_hover(GROUP, move |style| style.text_color(primary))
        };
        let body = div()
            .debug_selector(|| "fp-quiet-verb".into())
            .group(GROUP)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(dimension::SPACE_6))
            .h(u(height))
            .px(u(dimension::SPACE_8))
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
            .hover(move |style| style.bg(hover).text_color(primary))
            .children(self.icon.map(|icon| drawn(icon, IconSize::Standard16)))
            .children((!self.wordless).then_some(label))
            // The chevron stands 2 closer than a word would, on both sides.
            // Its box is that much smaller: a negative margin would be left
            // out of the width the verb asks for.
            .children(self.chevron.map(|icon| {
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
            .children(keys.clone().map(|keys| {
                div()
                    .text_style(TextStyle::Caption)
                    .text_color(match self.on {
                        Underlay::Ground => secondary,
                        _ => colors.text_tertiary.hsla,
                    })
                    .child(keys)
            }));
        let (button, ringed) = self.press.make(body, window, cx);
        spoken(
            button
                .active(|style| style.opacity(PRESSED_OPACITY))
                .when_some(keys, |this, keys| this.aria_keyshortcuts(keys))
                .when_some(self.expanded, |this, open| this.aria_expanded(open)),
        )
        .children(ringed.then(|| outside_ring(focus, Some(radius))))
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
    use super::super::EntryStep;
    use super::super::nodes::heard;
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
    }

    /// The controls are reached with Tab, have the ring of a button outside
    /// their shape, and run with Space, Return and a click.
    #[gpui::test]
    fn the_controls_work_from_the_keyboard(cx: &mut TestAppContext) {
        type Build = fn(Rc<Cell<usize>>) -> AnyElement;
        let builds: [(&str, Build); 2] = [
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
