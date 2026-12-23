//! The sidebar: the places entries are in, on the ground of the window.
//!
//! It has three zones and only the middle one scrolls: places that are always
//! there, then folders and vaults with a head each, then the rest. Below them
//! stands one line with the state of the sync and the lock.
//!
//! A place is one row of 28: a glyph or the mark of a vault, or neither, the
//! name, and on the right one thing at most, a count, a few words, or a sign.
//! The row of the place that is shown is raised, not colored. A name that is
//! too long fades, and the tooltip has all of it.
//!
//! A zone is one stop for Tab. The arrow keys, Home and End move a cursor in
//! it, Return and Space open the row it stands on, and the left and right
//! arrow fold and unfold. Where the cursor stands is the caller's to keep:
//! the zone says where it should go, and scrolls so that the row there is in
//! view and clear of the fade. For VoiceOver a zone is an outline with
//! the row under the cursor as the focused one, and the sidebar around it is
//! a navigation region.

use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, FocusHandle, Hsla, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, Pixels, RenderOnce, Role, ScrollHandle,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Window, accesskit, div,
    point, prelude::FluentBuilder as _, px, transparent_black,
};

use super::super::AccessibilityId;
use super::super::button::{ClickHandler, PRESSED_OPACITY, voiceover_press};
use super::control::{Press, Tool, Underlay, inside_ring, outside_ring};
use super::fold::{FOLD, fold, more_below};
use super::mark::{MarkOn, VaultMark};
use super::name::FadingName;
use super::nodes::spoken;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{MEDIUM, TextStyle, TextStyled as _, tabular_figures, u};

/// The height of a place and of the line at the foot, in points.
const ROW: f32 = 28.;

/// How much deeper a folder stands than the one it is in, in points.
const DEPTH: f32 = 16.;

/// The room over and under the head of a group, in points.
const HEAD_ROOM: (f32, f32) = (dimension::SPACE_20, dimension::SPACE_6);

/// Between the parts of a name VoiceOver reads.
const SEPARATOR: &str = ", ";

/// What stands before the name.
#[derive(Clone)]
enum Lead {
    Nothing,
    Glyph(FpIcon),
    Vault(VaultMark),
}

/// What stands at the right end.
enum End {
    Nothing,
    Words(SharedString),
    Attention(SharedString),
    Drawn(AnyElement, SharedString),
}

/// Whether the folders in a place show, and what changes that.
type Fold = (bool, ClickHandler);

/// Makes a row take what is dropped on it. The group is the row's own; the
/// colors are its surface and its edge while something is over it.
type Accept = Box<dyn FnOnce(Stateful<Div>, SharedString, Hsla, Hsla) -> Stateful<Div>>;

/// A place in the sidebar.
#[derive(IntoElement)]
pub struct PlaceRow {
    id: ElementId,
    name: SharedString,
    lead: Lead,
    end: End,
    depth: usize,
    fold: Option<Fold>,
    current: bool,
    held: bool,
    dropping: bool,
    accept: Option<Accept>,
    ringed: bool,
    cursor: bool,
    place: Option<(usize, usize)>,
    on_open: Option<ClickHandler>,
    accessibility_id: Option<AccessibilityId>,
}

impl PlaceRow {
    /// A place without a glyph, such as a folder at the top level. Panics on
    /// an empty name, in every build.
    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>) -> Self {
        let name = name.into();
        assert!(!name.is_empty(), "a place needs a name");
        Self {
            id: id.into(),
            name,
            lead: Lead::Nothing,
            end: End::Nothing,
            depth: 0,
            fold: None,
            current: false,
            held: false,
            dropping: false,
            accept: None,
            ringed: false,
            cursor: false,
            place: None,
            on_open: None,
            accessibility_id: None,
        }
    }

    pub fn glyph(mut self, icon: FpIcon) -> Self {
        self.lead = Lead::Glyph(icon);
        self
    }

    pub fn vault(mut self, mark: VaultMark) -> Self {
        self.lead = Lead::Vault(mark);
        self
    }

    /// How many there are. Without a source for the number, leave it out.
    pub fn count(self, count: usize) -> Self {
        self.words(count.to_string())
    }

    /// A few words, such as "3 notices".
    pub fn words(mut self, words: impl Into<SharedString>) -> Self {
        self.end = End::Words(words.into());
        self
    }

    /// The sign that something here needs somebody. `says` is what VoiceOver
    /// reads after the name.
    pub fn attention(mut self, says: impl Into<SharedString>) -> Self {
        self.end = End::Attention(says.into());
        self
    }

    /// A sign the caller draws, no larger than 16, such as the shut chest of
    /// a locked vault. `says` is what VoiceOver reads after the name.
    pub fn sign(mut self, drawing: impl IntoElement, says: impl Into<SharedString>) -> Self {
        self.end = End::Drawn(drawing.into_any_element(), says.into());
        self
    }

    /// How deep a folder stands: 0 beside the vaults, 1 in one of them.
    pub fn depth(mut self, depth: usize) -> Self {
        self.depth = depth;
        self
    }

    /// The place has folders in it, which show while `open`. The chevron
    /// takes a click of its own.
    pub fn unfolded(
        mut self,
        open: bool,
        on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.fold = Some((open, Rc::new(on_toggle)));
        self
    }

    /// The place whose entries the list shows.
    pub fn current(mut self, current: bool) -> Self {
        self.current = current;
        self
    }

    /// Keeps the look a row has under the pointer, such as while its menu is
    /// open.
    pub fn held(mut self, held: bool) -> Self {
        self.held = held;
        self
    }

    /// Shows the row as the one something is dragged over.
    pub fn dropping(mut self, dropping: bool) -> Self {
        self.dropping = dropping;
        self
    }

    /// Takes what is dragged as a `T`: the row shows it while the pointer is
    /// over it with one, and runs `on_drop` when it is let go.
    pub fn accepts<T: 'static>(
        mut self,
        on_drop: impl Fn(&T, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.accept = Some(Box::new(move |row, group, surface, edge| {
            row.drag_over::<T>(move |style, _, _, _| style.bg(surface))
                .on_drop::<T>(on_drop)
                .child(
                    inside_ring(transparent_black(), Some(dimension::RADIUS_MD))
                        .debug_selector(|| "fp-place-accept".into())
                        .group_drag_over::<T>(group, move |style| style.border_color(edge)),
                )
        }));
        self
    }

    /// Draws the focus ring without the focus, for a picture of it. In a
    /// zone the zone says which row has it.
    pub fn ringed(mut self, ringed: bool) -> Self {
        self.ringed = ringed;
        self
    }

    pub fn on_open(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open = Some(Rc::new(handler));
        self
    }

    pub fn accessibility_id(mut self, id: AccessibilityId) -> Self {
        self.accessibility_id = Some(id);
        self
    }

    /// The name with what stands at its end.
    fn spoken_name(&self) -> SharedString {
        match &self.end {
            End::Nothing => self.name.clone(),
            End::Words(says) | End::Attention(says) | End::Drawn(_, says) => {
                format!("{}{SEPARATOR}{says}", self.name).into()
            }
        }
    }
}

impl RenderOnce for PlaceRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let spoken_name = self.spoken_name();
        let hover = colors.ground_hover.hsla;
        let edge = colors.ground_text.hsla;
        let over = self.held || self.dropping;
        let (surface, text, quiet) = if self.current {
            (
                colors.ground_selected.hsla,
                colors.ground_selected_text.hsla,
                colors.ground_selected_glyph.hsla,
            )
        } else {
            (
                if over { hover } else { colors.ground_bg.hsla },
                colors.ground_text.hsla,
                colors.ground_text_secondary.hsla,
            )
        };
        // The group carries the row's id, so that the pointer over one row
        // does not change the fade of another.
        let group: SharedString = format!("place {}", self.id).into();
        let name = FadingName::new(self.name.clone(), surface).fill();
        let name = if self.current {
            name
        } else {
            name.hover(group.clone(), hover)
        };
        let mark_on = if self.current {
            MarkOn::GroundSelected
        } else {
            MarkOn::Ground
        };
        let lead = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(u(IconSize::Standard16.points()))
            .map(|this| match self.lead {
                Lead::Nothing => this,
                Lead::Glyph(icon) => {
                    this.child(glyph(icon, IconSize::Standard16).text_color(quiet))
                }
                Lead::Vault(mark) => this.child(mark.on(mark_on)),
            });
        let end = match self.end {
            End::Nothing => None,
            End::Words(words) => Some(
                div()
                    .flex_none()
                    .whitespace_nowrap()
                    .text_style(TextStyle::Caption)
                    .font_features(tabular_figures())
                    .text_color(quiet)
                    .child(words)
                    .into_any_element(),
            ),
            End::Attention(_) => Some(
                glyph(FpIcon::StatusAttention, IconSize::Chip12)
                    .text_color(if self.current {
                        colors.status_attention_text.hsla
                    } else {
                        colors.ground_attention.hsla
                    })
                    .into_any_element(),
            ),
            End::Drawn(drawing, _) => Some(div().flex_none().child(drawing).into_any_element()),
        };
        let unfolds = self.fold.as_ref().map(|(open, _)| *open);
        let toggle = self.fold.as_ref().map(|(_, toggle)| toggle.clone());
        let chevron = self.fold.map(|(open, toggle)| {
            div()
                .id("fold")
                .debug_selector(|| "fp-place-fold".into())
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                // Wider than the glyph, to be hit.
                .h_full()
                .px(u(dimension::SPACE_8))
                .mx(u(-dimension::SPACE_8))
                .child(
                    glyph(
                        if open {
                            FpIcon::ChevronDown
                        } else {
                            FpIcon::ChevronRight
                        },
                        IconSize::Chip12,
                    )
                    .text_color(quiet),
                )
                .on_click(move |event, window, cx| {
                    cx.stop_propagation();
                    toggle(event, window, cx)
                })
        });
        let ring = if self.current {
            colors.ground_selected_focus.hsla
        } else {
            colors.ground_focus.hsla
        };
        let row = div()
            .id(self.id)
            .debug_selector(|| "fp-place".into())
            .group(group.clone())
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(10.))
            .w_full()
            .h(u(ROW))
            .pl(u(10. + DEPTH * self.depth as f32))
            .pr(u(10.))
            .rounded(px(dimension::RADIUS_MD))
            .text_style(if self.current {
                TextStyle::Headline
            } else {
                TextStyle::Body
            })
            .text_color(text)
            .cursor_pointer()
            .when(self.current || over, |this| this.bg(surface))
            .when(!self.current, |this| {
                this.hover(move |style| style.bg(hover))
            })
            .active(|style| style.opacity(PRESSED_OPACITY))
            .role(Role::TreeItem)
            .aria_label(spoken_name)
            .aria_selected(self.current)
            .aria_level(self.depth + 1)
            .when_some(unfolds, |this, open| this.aria_expanded(open))
            .when_some(self.place, |this, (at, of)| {
                this.aria_position_in_set(at + 1).aria_size_of_set(of)
            })
            .when_some(self.accessibility_id, |this, id| id.apply(this))
            .when(self.cursor, |this| this.aria_active_descendant())
            .when_some(toggle.zip(unfolds), |this, (toggle, open)| {
                let action = if open {
                    accesskit::Action::Collapse
                } else {
                    accesskit::Action::Expand
                };
                this.on_a11y_action(action, voiceover_press(toggle))
            })
            .when_some(self.on_open, |this, open| {
                this.on_a11y_action(accesskit::Action::Click, voiceover_press(open.clone()))
                    .on_click(move |event, window, cx| open(event, window, cx))
            })
            .child(lead)
            .child(name)
            .children(end)
            .children(chevron)
            .when(self.dropping, |this| {
                this.child(
                    inside_ring(edge, Some(dimension::RADIUS_MD))
                        .debug_selector(|| "fp-place-drop".into()),
                )
            })
            .when(self.ringed, |this| {
                this.child(inside_ring(ring, Some(dimension::RADIUS_MD)))
            });
        let row = match self.accept {
            Some(accept) => accept(row, group, hover, edge),
            None => row,
        };
        spoken(row)
    }
}

/// Runs with the row the cursor should stand on.
type MoveHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// Where a key takes the cursor in a zone of `len` rows, or `None` if the key
/// is not one of them. It stops at both ends.
pub fn moved(key: &str, at: usize, len: usize) -> Option<usize> {
    let last = len.checked_sub(1)?;
    match key {
        "up" => Some(at.saturating_sub(1).min(last)),
        "down" => Some((at + 1).min(last)),
        "home" => Some(0),
        "end" => Some(last),
        _ => None,
    }
}

/// Where row `at` of a zone starts and ends, from the first line of what
/// scrolls. A row is `row` high and a head `head`; each of `groups` has a
/// head or not, and so many rows.
fn span(
    groups: impl IntoIterator<Item = (bool, usize)>,
    at: usize,
    row: Pixels,
    head: Pixels,
) -> (Pixels, Pixels) {
    let (mut top, mut before) = (px(0.), 0);
    for (has_head, rows) in groups {
        if has_head {
            top += head;
        }
        if at < before + rows {
            top += row * (at - before) as f32;
            break;
        }
        top += row * rows as f32;
        before += rows;
    }
    (top, top + row)
}

/// How far a zone of `height` has to be scrolled down so that a row from
/// `top` to `bottom` stands free of both edges by `clear`. It stays at
/// `scrolled` when the row does already.
fn brought_into_view(
    scrolled: Pixels,
    height: Pixels,
    (top, bottom): (Pixels, Pixels),
    clear: Pixels,
) -> Pixels {
    scrolled
        .max(bottom + clear - height)
        .min(top - clear)
        .max(px(0.))
}

/// A zone of the sidebar: its rows, in groups with a head or without one.
#[derive(IntoElement)]
pub struct PlaceZone {
    id: ElementId,
    name: SharedString,
    focus: FocusHandle,
    groups: Vec<(Option<SharedString>, Vec<PlaceRow>)>,
    cursor: usize,
    scroll: Option<ScrollHandle>,
    on_move: Option<MoveHandler>,
}

impl PlaceZone {
    /// `name` is what VoiceOver reads for the zone. `focus` is the one stop
    /// for Tab. Panics on an empty name, in every build.
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        focus: FocusHandle,
    ) -> Self {
        let name = name.into();
        assert!(!name.is_empty(), "a zone of places needs a name");
        Self {
            id: id.into(),
            name,
            focus,
            groups: Vec::new(),
            cursor: 0,
            scroll: None,
            on_move: None,
        }
    }

    /// Rows without a head.
    pub fn rows(mut self, rows: impl IntoIterator<Item = PlaceRow>) -> Self {
        self.groups.push((None, rows.into_iter().collect()));
        self
    }

    /// Rows under `head`, such as "Vaults". Without rows there is no head.
    pub fn group(
        mut self,
        head: impl Into<SharedString>,
        rows: impl IntoIterator<Item = PlaceRow>,
    ) -> Self {
        let rows: Vec<PlaceRow> = rows.into_iter().collect();
        if !rows.is_empty() {
            self.groups.push((Some(head.into()), rows));
        }
        self
    }

    /// The row the keys stand on, counted through all groups.
    pub fn cursor(mut self, cursor: usize) -> Self {
        self.cursor = cursor;
        self
    }

    /// The zone takes the height that is left and scrolls, with a fade while
    /// more follows.
    pub fn scrolls(mut self, scroll: &ScrollHandle) -> Self {
        self.scroll = Some(scroll.clone());
        self
    }

    /// Runs with the row an arrow key, Home or End leads to.
    pub fn on_move(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_move = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for PlaceZone {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let count: usize = self.groups.iter().map(|(_, rows)| rows.len()).sum();
        let cursor = self.cursor.min(count.saturating_sub(1));
        let focused = self.focus.is_focused(window);
        let ringed = focused && window.last_input_was_keyboard();
        if let Some(scroll) = &self.scroll {
            // Once for each row the keys come to, so that somebody who
            // scrolls away from it can.
            let shown = window.use_keyed_state((self.id.clone(), "shown"), cx, |_, _| None);
            let height = scroll.bounds().size.height;
            if !ringed {
                shown.update(cx, |shown, _| *shown = None);
            } else if *shown.read(cx) != Some(cursor) && height > px(0.) {
                // As layout does it: each height on its own on whole pixels,
                // which adds up over many rows.
                let whole = |points| window.pixel_snap(u(points).to_pixels(window.rem_size()));
                let line = TextStyle::Caption.line_height();
                let head = whole(HEAD_ROOM.0) + whole(line) + whole(HEAD_ROOM.1);
                let groups = self.groups.iter();
                let groups = groups.map(|(head, rows)| (head.is_some(), rows.len()));
                let row = span(groups, cursor, whole(ROW), head);
                let offset = scroll.offset();
                let to = brought_into_view(-offset.y, height, row, whole(FOLD));
                scroll.set_offset(point(offset.x, -to));
                shown.update(cx, |shown, _| *shown = Some(cursor));
            }
        }
        let mut open: Option<ClickHandler> = None;
        let mut fold_at: Option<Fold> = None;
        let mut at = 0;
        let mut content: Vec<AnyElement> = Vec::new();
        for (head, rows) in self.groups {
            let mut group = Vec::with_capacity(rows.len());
            for mut row in rows {
                if at == cursor {
                    row.cursor = focused;
                    row.ringed |= ringed;
                    open = row.on_open.clone();
                    fold_at = row.fold.clone();
                }
                row.place = Some((at, count));
                at += 1;
                group.push(row);
            }
            match head {
                Some(head) => content.push(
                    spoken(
                        div()
                            .id(head.clone())
                            .role(Role::Group)
                            .aria_label(head.clone())
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .debug_selector(|| "fp-place-head".into())
                                    .pt(u(HEAD_ROOM.0))
                                    .pb(u(HEAD_ROOM.1))
                                    .pl(u(36.))
                                    .pr(u(10.))
                                    .whitespace_nowrap()
                                    .text_style(TextStyle::Caption)
                                    .text_color(colors.ground_text_secondary.hsla)
                                    .child(head),
                            )
                            .children(group),
                    )
                    .into_any_element(),
                ),
                None => content.extend(group.into_iter().map(IntoElement::into_any_element)),
            }
        }
        let on_move = self.on_move;
        let scrolls = self.scroll.clone();
        let zone = spoken(
            div()
                .id(self.id)
                .role(Role::Tree)
                .aria_label(self.name)
                .track_focus(&self.focus.tab_stop(true))
                .on_key_down(move |event: &KeyDownEvent, window, cx| {
                    let stroke = &event.keystroke;
                    if stroke.modifiers.modified() {
                        return;
                    }
                    let click = ClickEvent::default();
                    let key = stroke.key.as_str();
                    if let Some(to) = moved(key, cursor, count) {
                        if let Some(on_move) = &on_move {
                            on_move(to, window, cx);
                        }
                    } else if matches!(key, "enter" | "space") {
                        if let Some(open) = &open {
                            open(&click, window, cx);
                        }
                    } else if let Some((unfolded, toggle)) = &fold_at
                        && ((key == "right" && !unfolded) || (key == "left" && *unfolded))
                    {
                        toggle(&click, window, cx);
                    } else {
                        return;
                    }
                    cx.stop_propagation();
                })
                .flex()
                .flex_col()
                .px(px(dimension::SPACE_8))
                .map(|this| match &self.scroll {
                    Some(scroll) => this.size_full().overflow_y_scroll().track_scroll(scroll),
                    None => this.pt(u(dimension::SPACE_8)),
                })
                .children(content),
        );
        match scrolls {
            Some(scroll) => div()
                .debug_selector(|| "fp-place-middle".into())
                .relative()
                .flex_1()
                .min_h(px(0.))
                .child(zone)
                .child(fold(colors.ground_bg.hsla, move || more_below(&scroll)))
                .into_any_element(),
            None => div().flex_none().child(zone).into_any_element(),
        }
    }
}

/// How the sync stands. Each state somebody has to tell from the others at
/// rest has a glyph of its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SyncState {
    #[default]
    UpToDate,
    /// It is at work, which takes a moment. The cloud, as quiet as the line
    /// that says all is well.
    Running,
    Offline,
    /// Somebody has to sign in again.
    SignInNeeded,
    /// Two versions of an entry are there, and somebody has to choose.
    DecisionNeeded,
    /// A change is on this Mac alone.
    NotSaved,
}

impl SyncState {
    pub const ALL: [SyncState; 6] = [
        Self::UpToDate,
        Self::Running,
        Self::Offline,
        Self::SignInNeeded,
        Self::DecisionNeeded,
        Self::NotSaved,
    ];

    fn glyph(self) -> FpIcon {
        match self {
            Self::UpToDate => FpIcon::Check,
            Self::Running | Self::Offline => FpIcon::Cloud,
            Self::SignInNeeded => FpIcon::StatusAttention,
            Self::DecisionNeeded => FpIcon::StatusDecision,
            Self::NotSaved => FpIcon::StatusDanger,
        }
    }
}

/// The line with the state of the sync, which opens what there is to know
/// about it. Without a handler it is a line to read and no button.
#[derive(IntoElement)]
pub struct SyncLine {
    press: Press,
    state: SyncState,
    open: bool,
}

impl SyncLine {
    /// `words` say the state, such as "Up to date, 10:42".
    pub fn new(id: impl Into<ElementId>, state: SyncState, words: impl Into<SharedString>) -> Self {
        Self {
            press: Press::new(id, words),
            state,
            open: false,
        }
    }

    /// Whether the popover over the line is open.
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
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
}

impl RenderOnce for SyncLine {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let (ink, text, weight) = match self.state {
            SyncState::UpToDate => (
                colors.ground_ok.hsla,
                colors.ground_text_secondary.hsla,
                TextStyle::Callout.weight(),
            ),
            SyncState::Running => (
                colors.ground_text_secondary.hsla,
                colors.ground_text_secondary.hsla,
                TextStyle::Callout.weight(),
            ),
            SyncState::Offline => (
                colors.ground_text_secondary.hsla,
                colors.ground_text.hsla,
                MEDIUM,
            ),
            SyncState::SignInNeeded | SyncState::DecisionNeeded | SyncState::NotSaved => (
                colors.ground_attention.hsla,
                colors.ground_text.hsla,
                MEDIUM,
            ),
        };
        let hover = colors.ground_hover.hsla;
        let pressable = self.press.handler.is_some();
        let words = self.press.name.clone();
        let surface = if self.open {
            hover
        } else {
            colors.ground_bg.hsla
        };
        let body = div()
            .debug_selector(|| "fp-sync-line".into())
            .group("fp-sync-line")
            .relative()
            .flex()
            .flex_1()
            .min_w(px(0.))
            .items_center()
            .gap(u(10.))
            .h(u(ROW))
            .px(u(10.))
            .rounded(px(dimension::RADIUS_MD))
            .text_style(TextStyle::Callout)
            .font_features(tabular_figures())
            .font_weight(weight)
            .text_color(text)
            .when(self.open, |this| this.bg(hover))
            .when(pressable, |this| this.hover(move |style| style.bg(hover)))
            .child(glyph(self.state.glyph(), IconSize::Standard16).text_color(ink))
            .child(
                FadingName::new(words, surface)
                    .hover("fp-sync-line", hover)
                    .fill(),
            );
        if !pressable {
            // While it syncs there is nothing to press, so it is a line of
            // text: no hand, no surface under the pointer, no stop for Tab.
            return spoken(
                body.id(self.press.id)
                    .role(Role::Label)
                    .aria_value(self.press.name),
            );
        }
        let (line, ringed) = self.press.make(body, window, cx);
        spoken(line.aria_expanded(self.open)).children(
            ringed.then(|| outside_ring(colors.ground_focus.hsla, Some(dimension::RADIUS_MD))),
        )
    }
}

/// The sidebar: a navigation region with its three zones and its foot.
#[derive(IntoElement)]
pub struct Sidebar {
    id: ElementId,
    name: SharedString,
    tool: Option<Tool>,
    top: Option<PlaceZone>,
    middle: Option<PlaceZone>,
    bottom: Option<PlaceZone>,
    sync: Option<SyncLine>,
    lock: Option<Tool>,
}

impl Sidebar {
    /// `name` is what VoiceOver reads for the region, such as "Places".
    /// Panics on an empty name, in every build.
    pub fn new(id: impl Into<ElementId>, name: impl Into<SharedString>) -> Self {
        let name = name.into();
        assert!(!name.is_empty(), "a region needs a name");
        Self {
            id: id.into(),
            name,
            tool: None,
            top: None,
            middle: None,
            bottom: None,
            sync: None,
            lock: None,
        }
    }

    /// The button at the end of the title zone that hides the sidebar. The
    /// start of the zone belongs to the buttons of the window.
    pub fn tool(mut self, tool: Tool) -> Self {
        self.tool = Some(tool.on(Underlay::Ground));
        self
    }

    /// What is always there: all entries, favorites, recently used.
    pub fn top(mut self, zone: PlaceZone) -> Self {
        self.top = Some(zone);
        self
    }

    /// Folders and vaults, the zone that scrolls.
    pub fn middle(mut self, zone: PlaceZone) -> Self {
        self.middle = Some(zone);
        self
    }

    /// Security and the trash.
    pub fn bottom(mut self, zone: PlaceZone) -> Self {
        self.bottom = Some(zone);
        self
    }

    pub fn sync(mut self, line: SyncLine) -> Self {
        self.sync = Some(line);
        self
    }

    /// The button beside the sync line that locks everything.
    pub fn lock(mut self, tool: Tool) -> Self {
        self.lock = Some(tool.on(Underlay::Ground));
        self
    }
}

impl RenderOnce for Sidebar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let zone = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_end()
            // The sheet starts 8 below the edge of the window, the sidebar at
            // the edge itself, so its zone is as far down as the sheet's.
            .mt(px(dimension::SPACE_8))
            .h(u(44.))
            .pr(u(dimension::SPACE_12))
            .children(self.tool);
        let foot = div()
            .debug_selector(|| "fp-sidebar-foot".into())
            .flex()
            .flex_none()
            .items_center()
            .gap(u(dimension::SPACE_2))
            .h(u(44.))
            .mt(u(dimension::SPACE_4))
            .pl(px(dimension::SPACE_8))
            .pr(u(dimension::SPACE_12))
            .mb(px(dimension::SPACE_8))
            .map(|this| match self.sync {
                Some(line) => this.child(line),
                None => this.child(div().flex_1()),
            })
            .children(self.lock);
        spoken(
            div()
                .id(self.id)
                .debug_selector(|| "fp-sidebar".into())
                .role(Role::Navigation)
                .aria_label(self.name)
                .flex()
                .flex_col()
                .size_full()
                .text_color(colors.ground_text.hsla)
                .child(zone)
                .children(self.top)
                .map(|this| match self.middle {
                    Some(middle) => this.child(middle),
                    None => this.child(div().flex_1()),
                })
                .children(self.bottom)
                .child(foot),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use gpui::{AppContext as _, Modifiers, TestAppContext, VisualTestContext};

    use super::super::super::probe;
    use super::super::nodes::heard;
    use super::*;

    fn draw(cx: &mut VisualTestContext) {
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }

    fn focus(cx: &mut TestAppContext) -> FocusHandle {
        cx.update(|cx| cx.focus_handle())
    }

    #[test]
    fn the_arrow_keys_stop_at_both_ends_of_a_zone() {
        for (key, at, to) in [
            ("down", 0, Some(1)),
            ("down", 4, Some(4)),
            ("up", 4, Some(3)),
            ("up", 0, Some(0)),
            ("home", 3, Some(0)),
            ("end", 1, Some(4)),
            ("a", 1, None),
        ] {
            assert_eq!(moved(key, at, 5), to, "{key} from {at}");
        }
        assert_eq!(moved("up", 7, 5), Some(4), "from a row that is gone");
        assert_eq!(moved("down", 0, 0), None, "an empty zone");
    }

    /// The sidebar is a region with three trees. A row says its place in the
    /// zone, its level and what stands at its end, in full when the name is
    /// cut on the screen. Glyphs, dots and the chest's drawing say nothing.
    #[gpui::test]
    fn the_sidebar_reads_as_places(cx: &mut TestAppContext) {
        let handles = [focus(cx), focus(cx)];
        let long = "Musterhandel Verwaltungsgesellschaft mbH";
        let said = heard::of(cx, move |_, _| {
            let [top, middle] = handles.clone();
            div()
                .size(px(224.))
                .child(
                    Sidebar::new("side", "Places")
                        .top(
                            PlaceZone::new("top", "Overview", top).rows([
                                PlaceRow::new("all", "All entries")
                                    .glyph(FpIcon::AllEntries)
                                    .current(true)
                                    .on_open(|_, _, _| {}),
                                PlaceRow::new("trash", "Trash").count(4),
                            ]),
                        )
                        .middle(
                            PlaceZone::new("middle", "Folders and vaults", middle)
                                .group(
                                    "Folders",
                                    [
                                        PlaceRow::new("one", long).unfolded(true, |_, _, _| {}),
                                        PlaceRow::new("two", "Hafen").depth(1),
                                    ],
                                )
                                .group("Nothing", [])
                                .group(
                                    "Vaults",
                                    [
                                        PlaceRow::new("own", "Personal").vault(VaultMark::own()),
                                        PlaceRow::new("locked", "Team Hafen")
                                            .vault(VaultMark::other())
                                            .sign(div(), "locked"),
                                    ],
                                ),
                        )
                        .sync(
                            SyncLine::new("sync", SyncState::Offline, "Offline")
                                .on_click(|_, _, _| {}),
                        ),
                )
                .into_any_element()
        });
        let rows: Vec<_> = said
            .iter()
            .filter(|node| node.role == Role::TreeItem)
            .map(|node| (node.name.as_str(), node.place, node.level))
            .collect();
        assert_eq!(
            rows,
            [
                ("All entries", Some((1, 2)), Some(1)),
                ("Trash, 4", Some((2, 2)), Some(1)),
                (long, Some((1, 4)), Some(1)),
                ("Hafen", Some((2, 4)), Some(2)),
                ("Personal", Some((3, 4)), Some(1)),
                ("Team Hafen, locked", Some((4, 4)), Some(1)),
            ]
        );
        let of = |role| -> Vec<&str> {
            said.iter()
                .filter(|node| node.role == role)
                .map(|node| node.name.as_str())
                .collect()
        };
        assert_eq!(of(Role::Navigation), ["Places"]);
        assert_eq!(of(Role::Tree), ["Overview", "Folders and vaults"]);
        assert_eq!(
            of(Role::Group),
            ["Folders", "Vaults"],
            "no head without rows"
        );
        assert_eq!(of(Role::Button), ["Offline"]);
        let all = said.iter().find(|node| node.name == "All entries").unwrap();
        assert_eq!((all.selected, all.pressable), (Some(true), true));
        let unfolded = said.iter().find(|node| node.name == long).unwrap();
        assert_eq!(
            (unfolded.selected, unfolded.expanded),
            (Some(false), Some(true))
        );
    }

    /// Tab stops once in a zone. The arrow keys ask for another row, Return
    /// opens the row they stand on, and right and left unfold and fold it.
    /// Its ring lies inside the row and shows for the keyboard only.
    #[gpui::test]
    fn a_zone_is_one_stop_and_its_keys_move_in_it(cx: &mut TestAppContext) {
        let zone = focus(cx);
        let after = focus(cx);
        let cursor = Rc::new(Cell::new(0));
        let log: Rc<RefCell<Vec<String>>> = Rc::default();
        let (at, noted, handles) = (cursor.clone(), log.clone(), (zone.clone(), after.clone()));
        let cx = probe::window(cx, move |_, _| {
            let row = |id: &'static str| {
                let log = noted.clone();
                PlaceRow::new(id, id)
                    .on_open(move |_, _, _| log.borrow_mut().push(format!("open {id}")))
            };
            let (cursor, log) = (at.clone(), noted.clone());
            div()
                .w(px(224.))
                .child(
                    PlaceZone::new("zone", "Zone", handles.0.clone())
                        .rows([
                            row("a"),
                            row("b").unfolded(false, move |_, _, _| {
                                log.borrow_mut().push("fold b".into())
                            }),
                            row("c"),
                        ])
                        .cursor(at.get())
                        .on_move(move |to, window, _| {
                            cursor.set(to);
                            window.refresh();
                        }),
                )
                .child(
                    div()
                        .id("after")
                        .size(px(10.))
                        .track_focus(&handles.1.clone().tab_stop(true)),
                )
                .into_any_element()
        });
        // A key first, so that the focus comes from the keyboard.
        cx.simulate_keystrokes("tab");
        cx.update(|window, cx| window.focus_next(cx));
        draw(cx);
        assert!(
            cx.update(|window, _| zone.is_focused(window)),
            "the zone is the stop"
        );
        let ring = cx.debug_bounds("fp-focus-ring-inside").expect("a ring");
        assert_eq!(ring.size.width, px(224. - 16.), "as wide as the row");
        assert_eq!(cx.debug_bounds("fp-focus-ring"), None, "none outside");
        let first = ring.top();

        cx.simulate_keystrokes("enter down");
        draw(cx);
        let ring = cx.debug_bounds("fp-focus-ring-inside").expect("a ring");
        assert!(ring.top() > first, "the ring went down");
        cx.simulate_keystrokes("right left space end down cmd-up");
        assert_eq!(
            cursor.get(),
            2,
            "the end, and a key with command does nothing"
        );
        assert_eq!(*log.borrow(), ["open a", "fold b", "open b"]);

        cx.update(|window, cx| window.focus_next(cx));
        assert!(
            cx.update(|window, _| after.is_focused(window)),
            "one stop for the zone"
        );

        cx.update(|window, cx| window.blur(cx));
        draw(cx);
        let row = cx.debug_bounds("fp-place").expect("a row");
        cx.simulate_click(row.center(), Modifiers::default());
        draw(cx);
        assert_eq!(
            log.borrow().last().map(String::as_str),
            Some("open c"),
            "the last row"
        );
        assert_eq!(
            cx.debug_bounds("fp-focus-ring-inside"),
            None,
            "no ring after a click"
        );
    }

    #[test]
    fn a_row_is_brought_clear_of_both_edges() {
        // Two rows without a head, then a head and its rows.
        let groups = [(false, 2), (true, 3)];
        let at = |row| span(groups, row, px(28.), px(40.));
        assert_eq!(at(1), (px(28.), px(56.)));
        assert_eq!(at(2), (px(96.), px(124.)));
        assert_eq!(at(4), (px(152.), px(180.)));
        for (scrolled, top, to) in [
            (0., 0., 0.),
            (0., 100., 0.),
            (0., 180., 36.),
            (300., 300., 272.),
            (300., 0., 0.),
        ] {
            let row = (px(top), px(top + 28.));
            let view = brought_into_view(px(scrolled), px(200.), row, px(28.));
            assert_eq!(view, px(to), "{top} from {scrolled}");
        }
    }

    /// A long zone in a low window follows the keys: the ring is inside the
    /// zone after every key, and clear of the fade while more follows. Tab
    /// brings the row back that was scrolled away, and the wheel may leave
    /// it.
    #[gpui::test]
    fn the_row_the_keys_come_to_is_in_view(cx: &mut TestAppContext) {
        let zone = focus(cx);
        let scroll = ScrollHandle::new();
        let cursor = Rc::new(Cell::new(0));
        let (at, handle, scrolled) = (cursor.clone(), zone.clone(), scroll.clone());
        let cx = probe::window(cx, move |_, _| {
            let place = |n: usize| PlaceRow::new(("place", n), format!("Folder {n}"));
            let to = at.clone();
            div()
                .w(px(224.))
                .h(px(500.))
                .child(
                    Sidebar::new("side", "Places").middle(
                        PlaceZone::new("middle", "Folders", handle.clone())
                            .scrolls(&scrolled)
                            .group("Folders", (0..20).map(place))
                            .group("Vaults", (20..30).map(place))
                            .cursor(at.get())
                            .on_move(move |row, window, _| {
                                to.set(row);
                                window.refresh();
                            }),
                    ),
                )
                .into_any_element()
        });
        cx.simulate_keystrokes("tab");
        cx.update(|window, cx| window.focus_next(cx));
        draw(cx);
        let free = |cx: &mut VisualTestContext, step: &str| {
            draw(cx);
            // What layout rounds.
            let slack = px(1.);
            let zone = cx.debug_bounds("fp-place-middle").expect("the zone");
            let ring = cx.debug_bounds("fp-focus-ring-inside").expect("a ring");
            let fold = cx.update(|window, _| u(FOLD).to_pixels(window.rem_size()));
            let bottom = if more_below(&scroll) {
                zone.bottom() - fold
            } else {
                zone.bottom()
            };
            assert!(ring.top() >= zone.top(), "{step}: {ring:?} in {zone:?}");
            assert!(
                ring.bottom() <= bottom + slack,
                "{step}: {ring:?} in {zone:?}"
            );
        };
        free(cx, "the first row");
        cx.simulate_keystrokes("end");
        free(cx, "the last row");
        assert_eq!(cursor.get(), 29);
        for n in 0..14 {
            cx.simulate_keystrokes("up");
            free(cx, &format!("{n} up"));
        }
        cx.simulate_keystrokes("home");
        free(cx, "the first row again");
        for n in 0..29 {
            cx.simulate_keystrokes("down");
            free(cx, &format!("{n} down"));
        }

        scroll.set_offset(point(px(0.), px(0.)));
        draw(cx);
        assert_eq!(scroll.offset().y, px(0.), "scrolled away, it stays away");
        cx.update(|window, cx| {
            window.blur(cx);
            window.draw(cx).clear(cx);
            window.focus(&zone, cx);
        });
        free(cx, "back in the zone");
    }

    /// The fixed zones and the foot keep their height in a low window, and
    /// the zone in the middle gives way and scrolls under its fade.
    #[gpui::test]
    fn only_the_middle_scrolls(cx: &mut TestAppContext) {
        for (rows, fades) in [(2_usize, false), (30, true)] {
            let handles: [FocusHandle; 3] = std::array::from_fn(|_| focus(cx));
            let scroll = ScrollHandle::new();
            let scrolled = scroll.clone();
            let cx = probe::window(cx, move |_, _| {
                let [top, middle, bottom] = handles.clone();
                let place = |name: String| PlaceRow::new(SharedString::from(name.clone()), name);
                div()
                    .w(px(224.))
                    .h(px(500.))
                    .child(
                        Sidebar::new("side", "Places")
                            .top(PlaceZone::new("top", "Top", top).rows([place("all".into())]))
                            .middle(
                                PlaceZone::new("middle", "Middle", middle)
                                    .scrolls(&scroll)
                                    .group("Folders", (0..rows).map(|n| place(format!("f{n}")))),
                            )
                            .bottom(
                                PlaceZone::new("bottom", "Bottom", bottom)
                                    .rows([place("trash".into())]),
                            )
                            .sync(SyncLine::new("sync", SyncState::UpToDate, "Up to date")),
                    )
                    .into_any_element()
            });
            draw(cx);
            let line = cx.debug_bounds("fp-sync-line").expect("the foot");
            assert!(
                line.bottom() < px(500.),
                "{rows} rows: the foot stays: {line:?}"
            );
            assert!(
                line.bottom() > px(470.),
                "{rows} rows: at the bottom: {line:?}"
            );
            assert_eq!(more_below(&scrolled), fades, "{rows} rows");
        }
    }

    /// Every state of the sync that stays has a glyph of its own, so that
    /// color never carries it alone. One that is over in a moment shares the
    /// cloud.
    #[test]
    fn each_sync_state_has_its_glyph() {
        let glyphs: std::collections::HashSet<_> = SyncState::ALL
            .iter()
            .filter(|state| **state != SyncState::Running)
            .map(|state| gpui_component::IconNamed::path(state.glyph()))
            .collect();
        assert_eq!(glyphs.len(), SyncState::ALL.len() - 1);
    }

    struct Dragged;

    impl gpui::Render for Dragged {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            div()
        }
    }

    /// An entry dropped on a row reaches the row's handler, and the row shows
    /// that it takes it while the pointer is over it.
    #[gpui::test]
    fn a_row_takes_what_is_dropped_on_it(cx: &mut TestAppContext) {
        let dropped = Rc::new(Cell::new(0));
        let count = dropped.clone();
        let cx = probe::window(cx, move |_, _| {
            let count = count.clone();
            div()
                .w(px(224.))
                .child(
                    PlaceRow::new("folder", "Folder")
                        .accepts::<u32>(move |entry, _, _| count.set(*entry)),
                )
                .child(
                    div()
                        .id("entry")
                        .debug_selector(|| "entry".into())
                        .size(px(40.))
                        .on_drag(7_u32, |_, _, _, cx| cx.new(|_| Dragged)),
                )
                .into_any_element()
        });
        let row = cx.debug_bounds("fp-place").expect("the row").center();
        let entry = cx.debug_bounds("entry").expect("the entry").center();
        let button = gpui::MouseButton::Left;
        cx.simulate_mouse_down(entry, button, Modifiers::default());
        cx.simulate_mouse_move(
            entry + gpui::point(px(5.), px(5.)),
            button,
            Modifiers::default(),
        );
        cx.simulate_mouse_move(row, button, Modifiers::default());
        cx.simulate_mouse_up(row, button, Modifiers::default());
        assert_eq!(dropped.get(), 7);
    }
}
