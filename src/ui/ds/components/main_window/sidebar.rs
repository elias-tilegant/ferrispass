//! The sidebar: the places entries are in, on the ground of the window.
//!
//! It has three zones and only the middle one scrolls: places that are always
//! there, then folders and vaults with a head each, then the rest. Below them
//! stands one line with the state of the sync, the settings and the lock.
//!
//! The vault that all of this is about stands over everything, in the zone at
//! the top, so that no folder scrolls it away. Where there are others its name
//! stands out ([`PlaceRow::shown`]) and a press on it leads to them
//! ([`PlaceRow::chooses`]).
//!
//! A place is one row of 28: a glyph or the mark of a vault, or neither, the
//! name, and on the right one thing at most, a count, a few words, or a sign.
//! Of words with a number the number stands alone before the name is cut.
//! The row of the place that is shown is raised, not colored. During a search
//! the list shows no place. The row the selected match is in has the surface
//! of a row under the pointer then, and its name stands out
//! ([`PlaceRow::has_match`]).
//!
//! A name that is too long fades, and the tooltip has all of it. A folder
//! stands further in than the one it is in, down to [`DEEPEST`]; deeper ones
//! share a place, and VoiceOver reads how deep each is. With a large text the
//! steps get smaller, so that the name keeps [`NAME_MIN`].
//!
//! A folder gets its name in its row, [`PlaceRow::naming`]: a field stands
//! where the name does, and the row does nothing else meanwhile. What can be
//! added to a group has a button at the end of its head.
//!
//! A row and a head can have a menu for the right mouse button. For the key
//! that opens it a row says where it was drawn ([`PlaceRow::measured`]).
//!
//! A zone is one stop for Tab, and each of those buttons is another. The
//! arrow keys, Home and End move a cursor in it, Return and Space open the row it stands on, and the left and right
//! arrow fold and unfold. Where the cursor stands is the caller's to keep:
//! the zone says where it should go, and scrolls so that the row there is in
//! view and clear of the fade. For VoiceOver a zone is an outline with
//! the row under the cursor as the focused one, and the sidebar around it is
//! a navigation region.

use std::any::Any;
use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, ClickEvent, Div, ElementId, Entity, FocusHandle, Focusable as _, Hsla,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Pixels, Point,
    RenderOnce, Role, ScrollHandle, SharedString, Stateful, StatefulInteractiveElement as _,
    Styled as _, Window, accesskit, canvas, div, point, prelude::FluentBuilder as _, px,
    transparent_black,
};

use gpui_component::FocusableExt as _;
use gpui_component::input::{Input, InputState};

use super::super::button::{ClickHandler, PRESSED_OPACITY, voiceover_press};
use super::super::{AccessibilityId, InputKeys as _, OneLine};
use super::control::{
    MenuHandler, Press, Tool, Underlay, inside_edge, inside_ring, keep_press, opens_menu,
    outside_ring,
};
use super::fold::{FOLD, GONE, fold, fold_above, gone_above, more_below};
use super::in_view::{DRAWN_WHOLE, brought_into_view, rows_to_draw};
use super::mark::{MarkOn, VaultMark};
use super::name::{FadingName, Fitting, tip, yields};
use super::nodes::spoken;
use crate::i18n::fmt;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::aid::AidAction as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::{Mode, dimension};
use crate::ui::ds::typography::{MEDIUM, TextStyle, TextStyled as _, tabular_figures, u};

/// The height of a place and of the line at the foot, in points.
const ROW: f32 = 28.;

/// How much deeper a folder stands than the one it is in, in points.
const DEPTH: f32 = 16.;

/// The deepest a folder stands further in. More would leave no room for its
/// name.
const DEEPEST: usize = 4;

/// What the name of a place keeps, in pixels: the sidebar is no wider with a
/// large text. The words behind the name give way first, then the steps
/// before it.
const NAME_MIN: f32 = 40.;

/// The room over and under the head of a group, in points.
const HEAD_ROOM: (f32, f32) = (dimension::SPACE_20, dimension::SPACE_6);

/// How far the button of a head stands from the edge, and what the head
/// leaves for it, in points. The middle of its glyph is over the middle of the
/// signs at the end of the rows, 12 wide and 10 from the edge.
const ADDS_EDGE: f32 = 10. + 6. - dimension::HEIGHT_CONTROL_SM / 2.;
const ADDS_ROOM: f32 = ADDS_EDGE + dimension::HEIGHT_CONTROL_SM + dimension::SPACE_4;

/// The room between two groups of a zone that does not scroll, in points. None
/// of them has a head.
const GROUP_ROOM: f32 = dimension::SPACE_8;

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
    /// The words, and what stands there alone where they do not fit.
    Words(SharedString, Option<SharedString>),
    Attention(SharedString),
    Drawn(AnyElement, SharedString),
}

/// Where something was drawn last, in the window.
pub type Measured = Rc<Cell<Option<Bounds<Pixels>>>>;

/// Keeps the place of what this is a child of.
fn measure(at: Measured) -> impl IntoElement {
    canvas(move |bounds, _, _| at.set(Some(bounds)), |_, (), _, _| {})
        .absolute()
        .top_0()
        .left_0()
        .size_full()
}

/// Whether the folders in a place show, and what changes that.
type Fold = (bool, ClickHandler);

/// What a drop needs of the name of a row, and of the row itself.
type OverName = Box<dyn FnOnce(FadingName, SharedString, Hsla) -> FadingName>;
type OverRow = Box<dyn FnOnce(Stateful<Div>, SharedString, Hsla, Hsla) -> Stateful<Div>>;

/// Adds to a row what runs while something is over it.
type Under = Box<dyn FnOnce(Stateful<Div>) -> Stateful<Div>>;

/// Makes a row take what is dropped on it. The group is the row's own; the
/// colors are its surface and its edge while something is over it.
struct Accept {
    name: OverName,
    row: OverRow,
}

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
    shared: Option<SharedString>,
    shown: Option<SharedString>,
    chooses: Option<SharedString>,
    has_match: Option<SharedString>,
    held: bool,
    dropping: bool,
    accept: Option<Accept>,
    under: Option<Under>,
    ringed: bool,
    cursor: bool,
    zone: Option<FocusHandle>,
    place: Option<(usize, usize)>,
    on_open: Option<ClickHandler>,
    on_menu: Option<MenuHandler>,
    measured: Vec<Measured>,
    naming: Option<Entity<InputState>>,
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
            shared: None,
            shown: None,
            chooses: None,
            has_match: None,
            held: false,
            dropping: false,
            accept: None,
            under: None,
            ringed: false,
            cursor: false,
            zone: None,
            place: None,
            on_open: None,
            on_menu: None,
            measured: Vec::new(),
            naming: None,
            accessibility_id: None,
        }
    }

    /// Somebody writes the name of the place into `field`, which stands where
    /// the name does. The name the row was made with is what VoiceOver reads
    /// for the field.
    pub fn naming(mut self, field: &Entity<InputState>) -> Self {
        self.naming = Some(field.clone());
        self
    }

    pub fn glyph(mut self, icon: FpIcon) -> Self {
        self.lead = Lead::Glyph(icon);
        self
    }

    pub fn vault(mut self, mark: VaultMark) -> Self {
        self.lead = Lead::Vault(mark);
        self
    }

    /// A vault that others get to as well. `says` is what VoiceOver reads after
    /// the name, since the mark says it to the eye alone.
    pub fn shared_vault(mut self, says: impl Into<SharedString>) -> Self {
        self.shared = Some(says.into());
        self.vault(VaultMark::shared())
    }

    /// How many there are. Without a source for the number, leave it out.
    pub fn count(self, count: usize) -> Self {
        self.words(fmt::count(count))
    }

    /// A few words, such as "3 notices".
    pub fn words(mut self, words: impl Into<SharedString>) -> Self {
        let words = words.into();
        self.end = if words.is_empty() {
            End::Nothing
        } else {
            End::Words(words, None)
        };
        self
    }

    /// The number in the words. It stands there alone where the words and the
    /// whole name do not fit. VoiceOver reads the words all the same, and the
    /// tooltip has them.
    pub fn or_count(mut self, count: usize) -> Self {
        if let End::Words(_, short) = &mut self.end {
            *short = Some(fmt::count(count).into());
        }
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

    /// How deep a folder stands: 0 beside the vaults, 1 in one of them. There
    /// is no limit, but from the fifth on they stand no further in.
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

    /// The vault whose places the sidebar shows. Its name stands out. The
    /// surface is for the place in it. `says` is what VoiceOver reads after the
    /// name.
    pub fn shown(mut self, says: impl Into<SharedString>) -> Self {
        self.shown = Some(says.into());
        self
    }

    /// A press leads to others that can stand here instead. The sign for that
    /// is the last one of the row, behind what needs somebody. `says` is what
    /// VoiceOver reads at the end.
    pub fn chooses(mut self, says: impl Into<SharedString>) -> Self {
        self.chooses = Some(says.into());
        self
    }

    /// The place the selected match of a search is in. The list shows matches
    /// from everywhere and not this place, so the row is not raised: it is
    /// marked in a quieter way. `says` is what VoiceOver reads after the name.
    pub fn has_match(mut self, says: impl Into<SharedString>) -> Self {
        self.has_match = Some(says.into());
        self
    }

    /// Which place the row has among its neighbors, and how many they are, for
    /// a zone that does not get all of them ([`neighbors`]).
    pub fn among(mut self, (at, of): (usize, usize)) -> Self {
        self.place = Some((at, of));
        self
    }

    /// Runs with the edges of the row for each move of the pointer over it
    /// with a `T`.
    pub fn under<T: 'static>(
        mut self,
        on_move: impl Fn(Bounds<Pixels>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.under = Some(Box::new(move |row| {
            row.on_drag_move::<T>(move |moved, window, cx| {
                if moved.bounds.contains(&moved.event.position) {
                    on_move(moved.bounds, window, cx);
                }
            })
        }));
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
    /// over it with one, and runs `on_drop` when it is let go. With one that
    /// `can` turns down the row looks and does as with nothing.
    pub fn accepts<T: 'static>(
        mut self,
        can: impl Fn(&T, &App) -> bool + 'static,
        on_drop: impl Fn(&T, &mut Window, &mut App) + 'static,
    ) -> Self {
        let can = Rc::new(can);
        let may = move |what: &dyn Any, cx: &App| what.downcast_ref().is_some_and(|it| can(it, cx));
        self.accept = Some(Accept {
            name: Box::new(|name, group, surface| name.dragged_over::<T>(group, surface)),
            row: Box::new(move |row, group, surface, edge| {
                row.drag_over::<T>(move |style, _, _, _| style.bg(surface))
                    .can_drop({
                        let may = may.clone();
                        move |what, _, cx| may(what, cx)
                    })
                    .on_drop::<T>(on_drop)
                    .child(
                        inside_edge(transparent_black(), Some(dimension::RADIUS_MD))
                            .debug_selector(|| "fp-place-accept".into())
                            .can_drop(move |what, _, cx| may(what, cx))
                            // GPUI looks at the style for a drag only where an
                            // element asks for the pointer, which this does.
                            .group_hover(group.clone(), |style| style)
                            .group_drag_over::<T>(group, move |style| style.border_color(edge)),
                    )
            }),
        });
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

    /// Runs with the place of the pointer when the right mouse button goes
    /// down on the row.
    pub fn on_menu(
        mut self,
        handler: impl Fn(&Point<Pixels>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_menu = Some(Rc::new(handler));
        self
    }

    /// Writes into `at` where the row is drawn, as into every other one it was
    /// given.
    pub fn measured(mut self, at: &Measured) -> Self {
        self.measured.push(at.clone());
        self
    }

    pub fn accessibility_id(mut self, id: AccessibilityId) -> Self {
        self.accessibility_id = Some(id);
        self
    }

    /// The place the window shows and its vault stand out, and so does the
    /// place a match is in.
    fn style_of_the_name(&self) -> TextStyle {
        if self.current || self.shown.is_some() || self.has_match.is_some() {
            TextStyle::Headline
        } else {
            TextStyle::Body
        }
    }

    /// The name with what stands at its end.
    fn spoken_name(&self) -> SharedString {
        let end = match &self.end {
            End::Words(says, _) | End::Attention(says) | End::Drawn(_, says) => Some(says),
            End::Nothing => None,
        };
        let says = [
            self.shared.as_ref(),
            self.shown.as_ref(),
            self.has_match.as_ref(),
            end,
            self.chooses.as_ref(),
        ];
        let says: Vec<&str> = std::iter::once(Some(&self.name))
            .chain(says)
            .flatten()
            .map(|says| &**says)
            .filter(|says| !says.is_empty())
            .collect();
        says.join(SEPARATOR).into()
    }
}

/// How far the box of a name reaches past it to both sides, in points.
const NAME_BOX: f32 = dimension::SPACE_6;

/// The field a name is written in, as wide as it gets. The text stands where
/// the name did, with a box around it.
fn name_box(
    id: ElementId,
    name: SharedString,
    field: &Entity<InputState>,
    style: TextStyle,
    window: &Window,
    cx: &App,
) -> Div {
    let colors = cx.ds().colors;
    let focus = field.focus_handle(cx);
    let input = Input::new(field)
        .id(id)
        .aria_label(name)
        .appearance(false)
        .focus_ring(false)
        .px_0()
        .text_style(style)
        .text_color(colors.text_primary.hsla);
    keep_press(div(), focus.clone())
        .debug_selector(|| "fp-place-field".into())
        .keys_of_one_line(field, OneLine::Words)
        .cursor_text()
        .relative()
        .flex()
        .flex_1()
        .min_w(px(NAME_MIN))
        .items_center()
        .h(u(ROW - 2.))
        .px(u(NAME_BOX))
        .rounded(px(dimension::RADIUS_SM))
        .bg(colors.bg_entry.hsla)
        .child(div().flex_1().min_w(px(0.)).child(input))
        .children(
            focus
                .is_focused(window)
                .then(|| inside_ring(colors.focus_ring.hsla, Some(dimension::RADIUS_SM))),
        )
}

/// The row while its name is written. What is at its end waits.
fn naming_row(
    id: ElementId,
    name: SharedString,
    lead: Div,
    field: &Entity<InputState>,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let own = ElementId::from((id.clone(), "name"));
    div()
        .id(id)
        .debug_selector(|| "fp-place-naming".into())
        .flex()
        .flex_none()
        .items_center()
        .gap(u(10. - NAME_BOX))
        .w_full()
        .h(u(ROW))
        .pl(u(10.))
        .pr(u(10. - NAME_BOX))
        .child(lead)
        .child(name_box(own, name, field, TextStyle::Body, window, cx))
        .into_any_element()
}

impl RenderOnce for PlaceRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let spoken_name = self.spoken_name();
        let hover = colors.ground_hover.hsla;
        let over = self.held || self.dropping || self.has_match.is_some();
        // What a row looks like with something over it that it takes. The
        // current one keeps its surface, which its colors are made for.
        let (landing, edge) = if self.current {
            (
                colors.ground_selected.hsla,
                colors.ground_selected_text.hsla,
            )
        } else {
            (hover, colors.ground_text.hsla)
        };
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
        // A name asks for all of its room only beside words that can do with
        // less.
        let words_give_way = matches!(self.end, End::Words(_, Some(_)));
        let style = self.style_of_the_name();
        let name = FadingName::new(self.name.clone(), surface);
        let name = if words_give_way { name } else { name.fill() };
        let name = if self.current {
            name
        } else {
            name.hover(group.clone(), hover)
        };
        let (accept_name, accept) = self.accept.map(|it| (it.name, it.row)).unzip();
        let name = match accept_name {
            Some(accept) => accept(name, group.clone(), landing),
            None => name,
        };
        let mark_on = if self.current {
            MarkOn::GroundSelected
        } else {
            MarkOn::Ground
        };
        let glyph_width = IconSize::Standard16.points();
        let lead = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(u(glyph_width))
            .map(|this| match self.lead {
                Lead::Nothing => this,
                Lead::Glyph(icon) => {
                    this.child(glyph(icon, IconSize::Standard16).text_color(quiet))
                }
                Lead::Vault(mark) => this.child(mark.on(mark_on)),
            });
        // How far in the place stands, with the glyph at the end.
        let lead = div()
            .flex()
            .justify_end()
            .w(u(DEPTH * self.depth.min(DEEPEST) as f32 + glyph_width))
            .min_w(u(glyph_width))
            .child(lead);
        if let Some(field) = &self.naming {
            return naming_row(self.id, self.name, lead, field, window, cx);
        }
        let end = match self.end {
            End::Nothing => None,
            End::Words(words, short) => {
                let words = match short {
                    Some(short) => {
                        let line = u(TextStyle::Caption.line_height());
                        Fitting::new([words, short], line)
                            .saying_less()
                            .asking()
                            .or_nothing(u(0.))
                            .at_the_end()
                            .into_any_element()
                    }
                    None => {
                        let words = FadingName::new(words, surface);
                        let words = if self.current {
                            words
                        } else {
                            words.hover(group.clone(), hover)
                        };
                        words.into_any_element()
                    }
                };
                Some(
                    yields(div())
                        .debug_selector(|| "fp-place-end".into())
                        .flex()
                        .min_w(px(0.))
                        .text_style(TextStyle::Caption)
                        .font_features(tabular_figures())
                        .text_color(quiet)
                        .ends_at_edge()
                        .child(words)
                        .into_any_element(),
                )
            }
            End::Attention(_) => Some(
                glyph(FpIcon::StatusAttention, IconSize::Chip12)
                    .flex_none()
                    .text_color(if self.current {
                        colors.status_attention_text.hsla
                    } else {
                        colors.ground_attention.hsla
                    })
                    .into_any_element(),
            ),
            End::Drawn(drawing, _) => Some(div().flex_none().child(drawing).into_any_element()),
        };
        let chooses = self.chooses.map(|_| {
            div()
                .debug_selector(|| "fp-place-chooses".into())
                .flex_none()
                .child(glyph(FpIcon::ChevronDown, IconSize::Chip12).text_color(quiet))
        });
        let unfolds = self.fold.as_ref().map(|(open, _)| *open);
        let toggle = self.fold.as_ref().map(|(_, toggle)| toggle.clone());
        let zone = self.zone;
        let chevron = self.fold.map(|(open, toggle)| {
            keep_press(div(), zone)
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
            .px(u(10.))
            .rounded(px(dimension::RADIUS_MD))
            .text_style(style)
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
                this.on_aid_action(action, voiceover_press(toggle))
            })
            .when_some(self.on_open, |this, open| {
                this.on_aid_action(accesskit::Action::Click, voiceover_press(open.clone()))
                    .on_click(move |event, window, cx| open(event, window, cx))
            })
            .map(|this| opens_menu(this, self.on_menu))
            .children(self.measured.into_iter().map(measure))
            .child(lead)
            .child(
                div()
                    .debug_selector(|| "fp-place-name".into())
                    .flex()
                    .map(|this| {
                        if words_give_way {
                            this.flex_auto()
                        } else {
                            this.flex_1()
                        }
                    })
                    .min_w(px(NAME_MIN))
                    .child(name),
            )
            .children(end)
            .children(chooses)
            .children(chevron)
            .when(self.dropping, |this| {
                this.child(
                    inside_edge(edge, Some(dimension::RADIUS_MD))
                        .debug_selector(|| "fp-place-drop".into()),
                )
            })
            .when(self.ringed, |this| {
                this.child(inside_ring(ring, Some(dimension::RADIUS_MD)))
            });
        let row = match accept {
            Some(accept) => accept(row, group, landing, edge),
            None => row,
        };
        let row = match self.under {
            Some(under) => under(row),
            None => row,
        };
        spoken(row).into_any_element()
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

/// Which place among its neighbors each row of a group has and how many they
/// are: the rows as deep as it is and in the same folder. `depths` has how
/// deep each row stands.
pub fn neighbors(depths: &[usize]) -> Vec<(usize, usize)> {
    // The folders that are open at a row, from the outside in: how deep the
    // rows in each stand, and which set of neighbors they are.
    let mut open: Vec<(usize, usize)> = Vec::new();
    let mut sets: Vec<usize> = Vec::new();
    let placed: Vec<(usize, usize)> = depths
        .iter()
        .map(|depth| {
            while open.last().is_some_and(|(deep, _)| deep > depth) {
                open.pop();
            }
            let set = match open.last() {
                Some((deep, set)) if deep == depth => *set,
                _ => {
                    sets.push(0);
                    open.push((*depth, sets.len() - 1));
                    sets.len() - 1
                }
            };
            sets[set] += 1;
            (sets[set] - 1, set)
        })
        .collect();
    let with_all = |(at, set): (usize, usize)| (at, sets[set]);
    placed.into_iter().map(with_all).collect()
}

/// How high a row and a head of a zone are. As layout does it: each height on
/// its own on whole pixels, which adds up over many rows.
fn heights(window: &Window) -> (Pixels, Pixels) {
    let whole = |points| window.pixel_snap(u(points).to_pixels(window.rem_size()));
    let line = TextStyle::Caption.line_height();
    let head = whole(HEAD_ROOM.0) + whole(line) + whole(HEAD_ROOM.1);
    (whole(ROW), head)
}

/// The rows to draw of a zone that scrolls, as pieces in their order: all of a
/// few, and of many those that can show in the next frame ([`rows_to_draw`]).
/// Each of `groups` has a head or not, and so many rows, which are counted
/// through all of them. The row the `cursor` is on is always among them, and
/// the one that is `named`: the zone scrolls to either before its rows are
/// drawn, and the keys act on what the first of them does.
pub fn places_to_draw(
    groups: &[(bool, usize)],
    cursor: usize,
    named: Option<usize>,
    scroll: &ScrollHandle,
    window: &Window,
) -> Vec<Range<usize>> {
    let count = groups.iter().map(|(_, rows)| rows).sum();
    if count <= DRAWN_WHOLE {
        return Vec::from_iter((count > 0).then_some(0..count));
    }
    let (row, head) = heights(window);
    let span = |at| span(groups.iter().copied(), at, row, head);
    // The zone is not as high as the window. How high it gets is known once
    // it is laid out.
    let height = window.viewport_size().height;
    let end = span(count - 1).1;
    let scrolled = (-scroll.offset().y).min(end - height).max(px(0.));
    let clear = window.pixel_snap(u(FOLD).to_pixels(window.rem_size()));
    let follows = named.unwrap_or(cursor).min(count - 1);
    let followed = brought_into_view(scrolled, height, span(follows), clear);
    rows_to_draw(
        count,
        |at| span(at).0,
        [scrolled, followed].map(|from| from..from + height),
        [Some(cursor), named].into_iter().flatten(),
    )
}

/// What stands over a group of rows: its name, and what adds to it. A word
/// alone is a head as well.
pub struct ZoneHead {
    name: SharedString,
    adds: Option<Tool>,
    adds_at: Option<Measured>,
    on_menu: Option<MenuHandler>,
    measured: Option<Measured>,
    naming: Option<(SharedString, Entity<InputState>)>,
}

impl ZoneHead {
    pub fn new(name: impl Into<SharedString>) -> Self {
        Self {
            name: name.into(),
            adds: None,
            adds_at: None,
            on_menu: None,
            measured: None,
            naming: None,
        }
    }

    /// Runs with the place of the pointer when the right mouse button goes
    /// down on the head.
    pub fn on_menu(
        mut self,
        handler: impl Fn(&Point<Pixels>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_menu = Some(Rc::new(handler));
        self
    }

    /// Writes into `at` where the head is drawn.
    pub fn measured(mut self, at: &Measured) -> Self {
        self.measured = Some(at.clone());
        self
    }

    /// The tool that adds another row to the group stands at the end of the
    /// head. It is a stop for Tab of its own.
    pub fn adds(mut self, tool: Tool) -> Self {
        self.adds = Some(tool);
        self
    }

    /// Writes into `at` where the tool that adds a row is drawn.
    pub fn adds_measured(mut self, at: &Measured) -> Self {
        self.adds_at = Some(at.clone());
        self
    }

    /// Somebody writes the name of the group into `field`, which VoiceOver
    /// calls `says`.
    pub fn naming(mut self, says: impl Into<SharedString>, field: &Entity<InputState>) -> Self {
        self.naming = Some((says.into(), field.clone()));
        self
    }
}

impl<T: Into<SharedString>> From<T> for ZoneHead {
    fn from(name: T) -> Self {
        Self::new(name)
    }
}

/// Rows of a zone that belong together.
struct PlaceGroup {
    head: Option<ZoneHead>,
    count: usize,
    /// Those that are drawn, each with its number in the group.
    rows: Vec<(usize, PlaceRow)>,
}

/// A zone of the sidebar: its rows, in groups with a head or without one.
#[derive(IntoElement)]
pub struct PlaceZone {
    id: ElementId,
    name: SharedString,
    focus: FocusHandle,
    groups: Vec<PlaceGroup>,
    cursor: usize,
    scroll: Option<ScrollHandle>,
    brings: Option<(usize, Rc<Cell<bool>>)>,
    first: bool,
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
            brings: None,
            first: false,
            on_move: None,
        }
    }

    /// Rows without a head.
    pub fn rows(self, rows: impl IntoIterator<Item = PlaceRow>) -> Self {
        let rows: Vec<_> = rows.into_iter().enumerate().collect();
        let count = rows.len();
        self.some_rows(None, count, rows)
    }

    /// A group of `count` rows of which only `rows` are drawn, each with its
    /// number in the group. The others leave their room. [`places_to_draw`]
    /// says which it takes, and [`PlaceRow::among`] what each has to say of
    /// the rows that are not there.
    pub fn some_rows(
        mut self,
        head: Option<ZoneHead>,
        count: usize,
        rows: Vec<(usize, PlaceRow)>,
    ) -> Self {
        let head = head.filter(|head| !head.name.trim().is_empty());
        if count > 0 {
            self.groups.push(PlaceGroup { head, count, rows });
        }
        self
    }

    /// Rows under `head`, such as "Vaults". Without rows there is no head,
    /// and without a word in it the rows stand as in [`Self::rows`].
    pub fn group(
        self,
        head: impl Into<ZoneHead>,
        rows: impl IntoIterator<Item = PlaceRow>,
    ) -> Self {
        let rows: Vec<_> = rows.into_iter().enumerate().collect();
        let count = rows.len();
        self.some_rows(Some(head.into()), count, rows)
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

    /// Scrolls so that `row` is in view, and only as far as it takes. `once`
    /// says that it is still to happen, and is put out by the frame that does
    /// it. While a row has the ring the zone stays with that.
    pub fn brings(mut self, row: usize, once: &Rc<Cell<bool>>) -> Self {
        self.brings = Some((row, once.clone()));
        self
    }

    /// A zone that scrolls and is the first one of its sidebar. It keeps the
    /// room over its rows that the zone at the top has.
    pub fn first(mut self) -> Self {
        self.first = true;
        self
    }

    /// Runs with the row an arrow key, Home or End leads to.
    pub fn on_move(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_move = Some(Rc::new(handler));
        self
    }
}

fn drawn_head(index: usize, head: ZoneHead, window: &Window, cx: &App) -> Div {
    let colors = cx.ds().colors;
    let line = TextStyle::Caption.line_height();
    let middle = HEAD_ROOM.0 + line / 2.;
    let drawn = div()
        .debug_selector(|| "fp-place-head".into())
        .relative()
        .flex()
        .pt(u(HEAD_ROOM.0))
        .pb(u(HEAD_ROOM.1));
    if let Some((says, field)) = &head.naming {
        // As high as without the field, which reaches past the line.
        let id = ElementId::from(("fp-place-head-name", index));
        return drawn.child(div().h(u(line))).child(
            div()
                .absolute()
                .flex()
                .left(u(36. - NAME_BOX))
                .right(u(10. - NAME_BOX))
                .top(u(middle - (ROW - 2.) / 2.))
                .child(name_box(
                    id,
                    says.clone(),
                    field,
                    TextStyle::Caption,
                    window,
                    cx,
                )),
        );
    }
    opens_menu(drawn, head.on_menu)
        .children(head.measured.map(measure))
        .pl(u(36.))
        .pr(u(if head.adds.is_some() { ADDS_ROOM } else { 10. }))
        .text_style(TextStyle::Caption)
        .text_color(colors.ground_text_secondary.hsla)
        .child(FadingName::new(head.name, colors.ground_bg.hsla).fill())
        // On the line of the name, its glyph over the signs at the end of
        // the rows.
        .children(head.adds.map(|tool| {
            div()
                .debug_selector(move || format!("fp-place-adds-{index}"))
                .absolute()
                .right(u(ADDS_EDGE))
                .top(u(middle - dimension::HEIGHT_CONTROL_SM / 2.))
                .children(head.adds_at.map(measure))
                .child(tool.in_field().on(Underlay::Ground))
        }))
}

impl RenderOnce for PlaceZone {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let count: usize = self.groups.iter().map(|group| group.count).sum();
        let cursor = self.cursor.min(count.saturating_sub(1));
        let focused = self.focus.is_focused(window);
        let ringed = focused && window.last_input_was_keyboard();
        let groups: Vec<_> = self
            .groups
            .iter()
            .map(|group| (group.head.is_some(), group.count))
            .collect();
        // The keyboard is in the row that gets a name, if there is one, or in
        // the head of a group: the first row of that comes with its head.
        let mut named = None;
        let mut before = 0;
        for PlaceGroup { head, count, rows } in &self.groups {
            if head.as_ref().is_some_and(|head| head.naming.is_some()) {
                named = Some((before, true));
            } else if let Some((at, _)) = rows.iter().find(|(_, row)| row.naming.is_some()) {
                named = Some((before + at, false));
            }
            before += count;
        }
        let follows = named.or(ringed.then_some((cursor, false)));
        let brings = self.brings;
        let room = if self.first { dimension::SPACE_8 } else { 0. };
        let follow = self.scroll.clone().map(|scroll| {
            // Once for each row the keys come to, so that somebody who
            // scrolls away from it can, and again in a zone of another
            // height. How high it is is known once it is laid out, and it
            // scrolls before its rows are drawn.
            let shown = window.use_keyed_state((self.id.clone(), "shown"), cx, |_, _| None);
            canvas(
                move |bounds, window, cx| {
                    let height = bounds.size.height;
                    let now = follows.map(|row| (row, height));
                    let is_another = *shown.read(cx) != now;
                    if is_another {
                        shown.update(cx, |shown, _| *shown = now);
                    }
                    let brought = brings.filter(|(_, once)| once.take());
                    let to = match (follows, brought) {
                        (Some(follows), _) => is_another.then_some(follows),
                        (None, brought) => brought.map(|(row, _)| (row, false)),
                    };
                    let Some((to, with_head)) = to else {
                        return;
                    };
                    let (row, head) = heights(window);
                    let (top, bottom) = span(groups, to, row, head);
                    let top = if with_head { top - head } else { top };
                    let room = window.pixel_snap(u(room).to_pixels(window.rem_size()));
                    let row = (top + room, bottom + room);
                    let offset = scroll.offset();
                    let clear = window.pixel_snap(u(FOLD).to_pixels(window.rem_size()));
                    let to = brought_into_view(-offset.y, height, row, clear);
                    scroll.set_offset(point(offset.x, -to));
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
        });
        let mut open: Option<ClickHandler> = None;
        let mut fold_at: Option<Fold> = None;
        let mut before = 0;
        let mut content: Vec<AnyElement> = Vec::new();
        let (row_height, _) = heights(window);
        for (index, PlaceGroup { head, count, rows }) in self.groups.into_iter().enumerate() {
            let mut group: Vec<AnyElement> = Vec::with_capacity(rows.len() + 1);
            let depths: Vec<_> = rows.iter().map(|(_, row)| row.depth).collect();
            let mut next = 0;
            // The room of the rows that are not drawn.
            let room = |rows: usize| {
                let room = div().flex_none().h(row_height * rows as f32);
                (rows > 0).then(|| room.into_any_element())
            };
            for ((at, mut row), place) in rows.into_iter().zip(neighbors(&depths)) {
                group.extend(room(at - next));
                next = at + 1;
                if before + at == cursor {
                    row.cursor = focused;
                    row.ringed |= ringed;
                    open = row.on_open.clone();
                    fold_at = row.fold.clone();
                }
                row.place = row.place.or(Some(place));
                row.zone = Some(self.focus.clone());
                group.push(row.into_any_element());
            }
            group.extend(room(count - next));
            before += count;
            match head {
                Some(head) => content.push(
                    spoken(
                        div()
                            // Not by its name: two may have the same.
                            .id(("fp-place-group", index))
                            .role(Role::Group)
                            .aria_label(head.name.clone())
                            .flex()
                            .flex_col()
                            .child(drawn_head(index, head, window, cx))
                            .children(group),
                    )
                    .into_any_element(),
                ),
                None => {
                    // What scrolls has a head over every group but the first,
                    // which `span` counts on.
                    let apart = index > 0 && self.scroll.is_none();
                    let room = div().flex_none().h(u(GROUP_ROOM));
                    content.extend(apart.then(|| room.into_any_element()));
                    content.extend(group);
                }
            }
        }
        let on_move = self.on_move;
        let scrolls = self.scroll.clone();
        let own_focus = self.focus.clone();
        let zone = spoken(
            div()
                .id(self.id)
                .role(Role::Tree)
                .aria_label(self.name)
                // Without a row nothing would show the ring.
                .track_focus(&self.focus.tab_stop(count > 0))
                .on_key_down(move |event: &KeyDownEvent, window, cx| {
                    let stroke = &event.keystroke;
                    // A name that is written in one of the rows, and the
                    // button of a head, have their keys to themselves.
                    if stroke.modifiers.modified() || !own_focus.is_focused(window) {
                        return;
                    }
                    let click = ClickEvent::default();
                    let key = stroke.key.as_str();
                    // Only the cursor runs on while a key is held down.
                    let once = !event.is_held;
                    if let Some(to) = moved(key, cursor, count) {
                        if let Some(on_move) = &on_move {
                            on_move(to, window, cx);
                        }
                    } else if matches!(key, "enter" | "space") {
                        if let Some(open) = open.as_ref().filter(|_| once) {
                            open(&click, window, cx);
                        }
                    } else if let Some((unfolded, toggle)) = &fold_at
                        && ((key == "right" && !unfolded) || (key == "left" && *unfolded))
                    {
                        if once {
                            toggle(&click, window, cx);
                        }
                    } else {
                        return;
                    }
                    cx.stop_propagation();
                })
                .flex()
                .flex_col()
                .px(px(dimension::SPACE_8))
                .map(|this| match &self.scroll {
                    Some(scroll) => this
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(scroll)
                        .pt(u(room)),
                    None => this.pt(u(dimension::SPACE_8)),
                })
                .children(content),
        );
        match scrolls {
            Some(scroll) => {
                let above = scroll.clone();
                div()
                    .debug_selector(|| "fp-place-middle".into())
                    .relative()
                    .flex_1()
                    .min_h(px(0.))
                    .children(follow)
                    .child(zone)
                    .child(fold_above(colors.ground_bg.hsla, GONE, move || {
                        gone_above(&above)
                    }))
                    .child(fold(colors.ground_bg.hsla, move || more_below(&scroll)))
                    .into_any_element()
            }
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
    /// It goes on by itself, but not before something else has happened.
    Waiting,
    Offline,
    /// Somebody has to sign in again.
    SignInNeeded,
    /// Two versions of an entry are there, and somebody has to choose.
    DecisionNeeded,
    /// A change is on this Mac alone.
    NotSaved,
}

impl SyncState {
    pub const ALL: [SyncState; 7] = [
        Self::UpToDate,
        Self::Running,
        Self::Waiting,
        Self::Offline,
        Self::SignInNeeded,
        Self::DecisionNeeded,
        Self::NotSaved,
    ];

    fn glyph(self) -> FpIcon {
        match self {
            Self::UpToDate => FpIcon::Check,
            Self::Running | Self::Offline => FpIcon::Cloud,
            Self::Waiting => FpIcon::Clock,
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
    shorter: Vec<SharedString>,
    open: bool,
    measured: Option<Measured>,
}

impl SyncLine {
    /// `words` say the state, such as "Up to date, 10:42".
    pub fn new(id: impl Into<ElementId>, state: SyncState, words: impl Into<SharedString>) -> Self {
        Self {
            press: Press::new(id, words),
            state,
            shorter: Vec::new(),
            open: false,
            measured: None,
        }
    }

    /// What the line says where the whole words have no room, the longest
    /// first. The tooltip and VoiceOver still have the whole ones. Some words
    /// are short enough in one language and not in the other.
    pub fn or_shorter(mut self, words: impl IntoIterator<Item = SharedString>) -> Self {
        self.shorter = words.into_iter().collect();
        self.shorter.dedup();
        self.shorter.retain(|words| *words != self.press.name);
        self
    }

    /// Keeps in `at` where the line is, for what hangs over it.
    pub fn measured(mut self, at: &Measured) -> Self {
        self.measured = Some(at.clone());
        self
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
            SyncState::Running | SyncState::Waiting => (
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
            .pl(u(10.))
            // The glyph of the tool after it has room of its own.
            .pr(u(dimension::SPACE_4))
            .rounded(px(dimension::RADIUS_MD))
            .text_style(TextStyle::Callout)
            .font_features(tabular_figures())
            .font_weight(weight)
            .text_color(text)
            .when(self.open, |this| this.bg(hover))
            .when(pressable, |this| this.hover(move |style| style.bg(hover)))
            .children(self.measured.map(measure))
            .child(glyph(self.state.glyph(), IconSize::Standard16).text_color(ink))
            .map(|this| {
                if self.shorter.is_empty() {
                    let words = FadingName::new(words, surface);
                    return this.child(words.hover("fp-sync-line", hover).fill());
                }
                let line = u(TextStyle::Callout.line_height());
                let words = std::iter::once(words).chain(self.shorter);
                this.child(Fitting::new(words, line).saying_less())
            });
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

/// One line above the foot about FerrisPass itself: a new version. It is
/// there only while somebody has something to do about it or waits for it, or
/// has not read what is new, and speaks no louder than a place. Without a
/// handler it is a line to read. Large text can need a second line of words in
/// the smallest window: what to press is not cut off.
#[derive(IntoElement)]
pub struct HintLine {
    press: Press,
    sign: Sign,
    current: bool,
    hide: Option<Tool>,
}

/// What the line has in front of its words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sign {
    /// An arrow: a version is there, or on its way.
    Offered,
    /// A check: it is about the version that runs.
    Installed,
    /// The triangle: something did not work. Nothing is lost, so it is not red.
    Failed,
}

impl Sign {
    fn icon(self) -> FpIcon {
        match self {
            Self::Offered => FpIcon::Update,
            Self::Installed => FpIcon::Check,
            Self::Failed => FpIcon::StatusAttention,
        }
    }

    /// The chosen place is a light surface by day, where the inks of the ground
    /// are too pale.
    fn ink(self, current: bool, mode: Mode) -> Hsla {
        let colors = mode.colors();
        match (self, current) {
            (Self::Failed, true) => colors.status_attention_text.hsla,
            (Self::Failed, false) => colors.ground_attention.hsla,
            (_, true) if !mode.is_dark() => colors.status_ok_text.hsla,
            _ => colors.ground_ok.hsla,
        }
    }
}

/// Before the text of the line and after it, in points.
const HINT_ROOM: f32 = 10.;

/// How high a line of its words is, in points.
const HINT_WORDS: f32 = 16.;

/// `words` for two lines if they need them: a number stays with the word it
/// belongs to, and the last of four words and more is not alone.
fn in_pairs(words: &str) -> SharedString {
    let last = words.matches(' ').count();
    let mut pairs = String::with_capacity(words.len());
    for (number, word) in words.split(' ').enumerate() {
        let is_number = word.starts_with(|c: char| c.is_ascii_digit());
        if number > 0 {
            pairs.push(if is_number || (number == last && last >= 3) {
                '\u{a0}'
            } else {
                ' '
            });
        }
        pairs.push_str(word);
    }
    pairs.into()
}

impl HintLine {
    pub fn new(id: impl Into<ElementId>, words: impl Into<SharedString>) -> Self {
        Self {
            press: Press::new(id, words),
            sign: Sign::Offered,
            current: false,
            hide: None,
        }
    }

    /// It is about the version that runs: a check, and no arrow.
    pub fn installed(mut self) -> Self {
        self.sign = Sign::Installed;
        self
    }

    /// The version could not be installed: the sign that something needs a
    /// look.
    pub fn failed(mut self) -> Self {
        self.sign = Sign::Failed;
        self
    }

    /// What a press brings with it, for the pointer that rests on the line
    /// and for VoiceOver.
    pub fn explains(mut self, sentence: impl Into<SharedString>) -> Self {
        self.press.description = Some(sentence.into());
        self
    }

    /// Its page is open: it looks like the place somebody is at. There is
    /// nothing to press then.
    pub fn current(mut self, current: bool) -> Self {
        self.current = current;
        self
    }

    /// The × at the end of the line, below the + of the folders and the vaults.
    /// It is a button of its own beside it.
    pub fn hide(mut self, tool: Tool) -> Self {
        self.hide = Some(tool.on(Underlay::Ground).in_field());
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

impl RenderOnce for HintLine {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (colors, mode) = (cx.ds().colors, cx.ds().mode);
        let (current, sign) = (self.current, self.sign);
        let pressable = self.press.handler.is_some();
        let words = self.press.name.clone();
        let explains = self.press.description.clone();
        let (ink, text) = if current {
            (sign.ink(true, mode), colors.ground_selected_text.hsla)
        } else if pressable {
            (sign.ink(false, mode), colors.ground_text.hsla)
        } else {
            let quiet = colors.ground_text_secondary.hsla;
            (quiet, quiet)
        };
        // The words end before the ×.
        let after = if self.hide.is_some() {
            ADDS_ROOM
        } else {
            HINT_ROOM
        };
        let line = div()
            .debug_selector(|| "fp-hint-line".into())
            .relative()
            .flex()
            .w_full()
            .gap(u(10.))
            .min_h(u(ROW))
            .py(u((ROW - HINT_WORDS) / 2.))
            .pl(u(HINT_ROOM))
            .pr(u(after))
            .rounded(px(dimension::RADIUS_MD))
            .text_style(TextStyle::Callout)
            .font_features(tabular_figures())
            .text_color(text)
            .when(current, |line| line.bg(colors.ground_selected.hsla))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .h(u(HINT_WORDS))
                    .debug_selector(move || format!("fp-hint-sign {sign:?}"))
                    .child(glyph(sign.icon(), IconSize::Standard16).text_color(ink)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .line_clamp(2)
                    .text_ellipsis()
                    .child(in_pairs(&words)),
            );
        let line = if pressable {
            let line = line
                .font_weight(MEDIUM)
                .hover(move |style| style.bg(colors.ground_hover.hsla));
            let (line, ringed) = self.press.make(line, window, cx);
            let ring =
                ringed.then(|| outside_ring(colors.ground_focus.hsla, Some(dimension::RADIUS_MD)));
            let line = line.when_some(explains, |this, sentence| this.tooltip(tip(sentence)));
            spoken(line.children(ring))
        } else {
            let line = line.when(current, |line| line.font_weight(MEDIUM));
            let line = line.id(self.press.id).role(Role::Label).aria_value(words);
            spoken(line.when(current, |line| line.aria_selected(true)))
        };
        let hide = self.hide.map(|tool| {
            div()
                .debug_selector(|| "fp-hint-hide".into())
                .absolute()
                .right(u(ADDS_EDGE))
                .top(u((ROW - dimension::HEIGHT_CONTROL_SM) / 2.))
                .child(tool)
        });
        div()
            .flex_none()
            .px(px(dimension::SPACE_8))
            .pb(u(dimension::SPACE_4))
            .child(div().relative().child(line).children(hide))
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
    hint: Option<HintLine>,
    bottom: Option<PlaceZone>,
    sync: Option<SyncLine>,
    settings: Option<Tool>,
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
            hint: None,
            bottom: None,
            sync: None,
            settings: None,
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

    /// The line about FerrisPass itself. It takes its room from the zone that
    /// scrolls, so the foot does not move when it comes.
    pub fn hint(mut self, line: HintLine) -> Self {
        self.hint = Some(line);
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

    /// The button before the lock that opens the settings.
    pub fn settings(mut self, tool: Tool) -> Self {
        self.settings = Some(tool.on(Underlay::Ground));
        self
    }

    /// The button at the end of the foot that locks everything.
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
            .children(self.settings.map(|tool| {
                let place = div().flex_none();
                place
                    .debug_selector(|| "fp-foot-settings".into())
                    .child(tool)
            }))
            .children(self.lock.map(|tool| {
                let place = div().flex_none();
                place.debug_selector(|| "fp-foot-lock".into()).child(tool)
            }));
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
                .children(self.hint)
                .children(self.bottom)
                .child(foot),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use gpui::{AppContext as _, Modifiers, TestAppContext, VisualTestContext};
    use proptest::prelude::*;

    use super::super::super::probe;
    use super::super::measure::sidebar_width;
    use super::super::name::fade_right;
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
    fn the_shown_vault_stands_out_and_says_so() {
        let row = || PlaceRow::new("own", "Personal");
        assert_eq!(row().style_of_the_name(), TextStyle::Body);
        assert_eq!(row().spoken_name(), "Personal");
        let shown = row().shown("shown");
        assert_eq!(shown.style_of_the_name(), TextStyle::Headline);
        assert_eq!(shown.spoken_name(), "Personal, shown");
        let asked = shown.attention("needs you");
        assert_eq!(asked.spoken_name(), "Personal, shown, needs you");
        let all = asked.shared_vault("shared").chooses("opens the list");
        assert_eq!(
            all.spoken_name(),
            "Personal, shared, shown, needs you, opens the list"
        );
    }

    /// The way to the others is the last thing of the row, with what needs
    /// somebody before it, and both stand in the row to the pixel.
    #[gpui::test]
    fn the_way_to_the_others_is_the_end_of_the_row(cx: &mut TestAppContext) {
        let cx = probe::window(cx, |_, _| {
            let sign = div().debug_selector(|| "sign".into()).size(px(16.));
            let row = PlaceRow::new("own", "Musterhandel Verwaltungsgesellschaft mbH")
                .vault(VaultMark::own())
                .shown("shown")
                .sign(sign, "needs you")
                .chooses("opens the list");
            div().w(px(224.)).child(row).into_any_element()
        });
        let [row, sign, chevron] =
            ["fp-place", "sign", "fp-place-chooses"].map(|it| cx.debug_bounds(it).expect(it));
        assert!(sign.right() <= chevron.left(), "{sign:?} {chevron:?}");
        assert!(chevron.right() <= row.right());
        for it in [sign, chevron] {
            let off = it.center().y - row.center().y;
            assert!(off.abs() <= px(0.5), "{off:?}");
        }
    }

    /// The place of a match is not the one the list shows: it is not raised,
    /// and VoiceOver does not call it selected but hears what it is.
    #[gpui::test]
    fn the_place_of_a_match_is_marked_but_not_shown(cx: &mut TestAppContext) {
        let row = |id: &'static str| PlaceRow::new(id, id);
        assert_eq!(row("a").style_of_the_name(), TextStyle::Body);
        let marked = row("a").has_match("has it");
        assert_eq!(marked.style_of_the_name(), TextStyle::Headline);

        let zone = focus(cx);
        let said = heard::of(cx, move |_, _| {
            let rows = [
                row("Hafen").current(true),
                row("Reisen").has_match("has it"),
                row("Familie").has_match("has it").sign(div(), "folded"),
            ];
            let zone = PlaceZone::new("zone", "Folders", zone.clone()).rows(rows);
            div().size(px(224.)).child(zone).into_any_element()
        });
        let rows: Vec<_> = said
            .iter()
            .filter(|node| node.role == Role::TreeItem)
            .map(|node| (node.name.as_str(), node.selected))
            .collect();
        assert_eq!(
            rows,
            [
                ("Hafen", Some(true)),
                ("Reisen, has it", Some(false)),
                ("Familie, has it, folded", Some(false)),
            ]
        );
    }

    /// It has the surface of a row under the pointer, and a long name fades
    /// into that.
    #[gpui::test]
    fn the_place_of_a_match_has_a_quiet_surface(cx: &mut TestAppContext) {
        use crate::ui::ds::tokens::LIGHT;
        let cx = probe::window(cx, |_, _| {
            let name = "Musterhandel Verwaltungsgesellschaft mbH und Co. KG";
            let row = PlaceRow::new("folder", name).has_match("has it");
            // Not under the pointer, which is in the corner of the window.
            let row = div().w(px(224.)).child(row);
            div().p(px(40.)).child(row).into_any_element()
        });
        let painted = cx.update(|window, _| {
            let quads = window.painted_quads();
            quads.iter().map(|quad| quad.background).collect::<Vec<_>>()
        });
        let quiet = LIGHT.ground_hover.hsla;
        for want in [gpui::Background::from(quiet), fade_right(quiet)] {
            assert!(painted.contains(&want), "{want:?}");
        }
        assert!(!painted.contains(&LIGHT.ground_selected.hsla.into()));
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

    /// The sidebar is a region with three trees. A row says its place among
    /// the rows beside it, its level and what stands at its end, in full when the name is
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
                (long, Some((1, 1)), Some(1)),
                ("Hafen", Some((1, 1)), Some(2)),
                ("Personal", Some((1, 2)), Some(1)),
                ("Team Hafen, locked", Some((2, 2)), Some(1)),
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
        cx.simulate_keystrokes("tab");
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
    fn a_row_counts_among_its_neighbors() {
        assert_eq!(neighbors(&[]), []);
        assert_eq!(
            neighbors(&[0, 1, 2, 2, 1, 0, 1]),
            [(0, 2), (0, 2), (0, 2), (1, 2), (1, 2), (1, 2), (0, 1)]
        );
    }

    proptest! {
        /// The same as looking at the rows around each one.
        #[test]
        fn neighbors_are_the_rows_as_deep_in_the_same_folder(
            depths in proptest::collection::vec(0_usize..4, 0..40),
        ) {
            let slowly: Vec<_> = (0..depths.len())
                .map(|at| {
                    let own = depths[at];
                    let near = |row: &usize| depths[*row] >= own;
                    let same = |row: &usize| depths[*row] == own;
                    let before = (0..at).rev().take_while(near).filter(same).count();
                    let after = (at + 1..depths.len()).take_while(near).filter(same);
                    (before, before + 1 + after.count())
                })
                .collect();
            prop_assert_eq!(neighbors(&depths), slowly);
        }
    }

    /// Where things stand after a step.
    #[derive(Debug, PartialEq)]
    struct Stands {
        scrolled: Pixels,
        to_scroll: Pixels,
        ring: Option<Bounds<Pixels>>,
        in_view: Vec<(usize, Bounds<Pixels>)>,
    }

    /// Goes through a zone of 300 rows with the keys and the wheel, once with
    /// `all` rows in it and once with those that [`places_to_draw`] takes.
    fn walk(cx: &mut TestAppContext, all: bool) -> Vec<Stands> {
        const GROUPS: [usize; 2] = [220, 80];
        let (zone, scroll) = (focus(cx), ScrollHandle::new());
        let cursor = Rc::new(Cell::new(0));
        let places: Rc<[Measured]> = (0..300).map(|_| Measured::default()).collect();
        let (at, handle, scrolled, rows) =
            (cursor.clone(), zone.clone(), scroll.clone(), places.clone());
        let cx = probe::window(cx, move |window, _| {
            rows.iter().for_each(|row| row.set(None));
            let heads = GROUPS.map(|rows| (true, rows));
            let pieces = if all {
                vec![0..150, 150..300]
            } else {
                places_to_draw(&heads, at.get(), None, &scrolled, window)
            };
            let to = at.clone();
            let mut middle = PlaceZone::new("middle", "Folders", handle.clone())
                .scrolls(&scrolled)
                .cursor(at.get())
                .on_move(move |row, window, _| {
                    to.set(row);
                    window.refresh();
                });
            let mut before = 0;
            for count in GROUPS {
                let end = before + count;
                let numbers = pieces
                    .iter()
                    .flat_map(|piece| piece.start.max(before)..piece.end.min(end));
                let drawn = numbers.map(|n| {
                    let row = PlaceRow::new(("place", n), format!("Folder {n}"));
                    (n - before, row.measured(&rows[n]))
                });
                middle = middle.some_rows(Some("Folders".into()), count, drawn.collect());
                before = end;
            }
            div()
                .w(px(224.))
                .h(px(500.))
                .child(Sidebar::new("side", "Places").middle(middle))
                .into_any_element()
        });
        cx.simulate_keystrokes("tab");
        cx.update(|window, cx| window.focus(&zone, cx));
        let mut stands = Vec::new();
        let steps = "start end up up up up up up up up up up up up up up up up up up up up \
                     wheel:-3000 wheel:-90 down home wheel:2500 down down wheel:99999 \
                     wheel:-17 up wheel:-99999 end wheel:-400 home down down down down";
        for step in steps.split_whitespace() {
            draw(cx);
            if let Some(by) = step.strip_prefix("wheel:") {
                let by: f32 = by.parse().expect("a number");
                let zone = cx.debug_bounds("fp-place-middle").expect("the zone");
                cx.simulate_event(gpui::ScrollEvent {
                    position: zone.center(),
                    delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-by))),
                    ..Default::default()
                });
            } else if step != "start" {
                cx.simulate_keystrokes(step);
            }
            draw(cx);
            let zone = cx.debug_bounds("fp-place-middle").expect("the zone");
            let drawn = places.iter().enumerate();
            let drawn: Vec<_> = drawn
                .filter_map(|(at, place)| Some((at, place.get()?)))
                .collect();
            assert!(all || drawn.len() <= DRAWN_WHOLE, "{step}: {}", drawn.len());
            let shows =
                |place: &Bounds<Pixels>| place.bottom() > zone.top() && place.top() < zone.bottom();
            stands.push(Stands {
                scrolled: scroll.offset().y,
                to_scroll: scroll.max_offset().y,
                ring: cx.debug_bounds("fp-focus-ring-inside"),
                in_view: drawn
                    .into_iter()
                    .filter(|(_, place)| shows(place))
                    .collect(),
            });
        }
        stands
    }

    /// Whoever looks at a long zone sees the same as with all its rows in it,
    /// wherever the keys and the wheel lead.
    #[gpui::test]
    fn a_long_zone_looks_as_if_all_rows_were_drawn(cx: &mut TestAppContext) {
        let whole = walk(cx, true);
        let some = walk(cx, false);
        for (step, (some, whole)) in some.iter().zip(&whole).enumerate() {
            assert!(whole.in_view.len() > 8, "step {step}");
            assert_eq!(some, whole, "step {step}");
        }
    }

    /// VoiceOver hears of a row that is drawn how many there are in all.
    #[gpui::test]
    fn a_row_of_a_long_zone_has_its_place_among_all(cx: &mut TestAppContext) {
        let zone = focus(cx);
        let said = heard::of(cx, move |_, _| {
            let row = |n: usize| PlaceRow::new(("place", n), format!("Folder {n}"));
            let drawn = vec![(7, row(7).among((7, 400))), (8, row(8).among((8, 400)))];
            PlaceZone::new("zone", "Zone", zone.clone())
                .some_rows(None, 400, drawn)
                .into_any_element()
        });
        let rows = said.iter().filter(|node| node.role == Role::TreeItem);
        let places: Vec<_> = rows.map(|row| row.place).collect();
        assert_eq!(places, [Some((8, 400)), Some((9, 400))]);
    }

    /// A key that is held down moves the cursor on and on, and opens and
    /// folds once.
    #[gpui::test]
    fn a_key_that_is_held_opens_once(cx: &mut TestAppContext) {
        let zone = focus(cx);
        let log: Rc<RefCell<Vec<String>>> = Rc::default();
        let (noted, handle) = (log.clone(), zone.clone());
        let cx = probe::window(cx, move |_, _| {
            let note = |what: &'static str| {
                let log = noted.clone();
                move || log.borrow_mut().push(what.to_string())
            };
            let (open, fold, moved) = (note("open"), note("fold"), note("move"));
            let row = PlaceRow::new("a", "a")
                .on_open(move |_, _, _| open())
                .unfolded(false, move |_, _, _| fold());
            PlaceZone::new("zone", "Zone", handle.clone())
                .rows([row, PlaceRow::new("b", "b")])
                .on_move(move |_, _, _| moved())
                .into_any_element()
        });
        cx.update(|window, cx| window.focus(&zone, cx));
        for key in ["enter", "space", "right", "down"] {
            for is_held in [false, true, true] {
                let keystroke =
                    gpui::Keystroke::parse_with_os(key, gpui::OperatingSystem::Mac).expect("a key");
                cx.simulate_event(KeyDownEvent {
                    keystroke,
                    is_held,
                    prefer_character_input: false,
                });
            }
        }
        assert_eq!(
            *log.borrow(),
            ["open", "open", "fold", "move", "move", "move"]
        );
    }

    /// A zone without rows is no stop: nothing in it could show the ring.
    #[gpui::test]
    fn an_empty_zone_is_no_stop(cx: &mut TestAppContext) {
        for rows in [0_usize, 1] {
            let zone = focus(cx);
            let handle = zone.clone();
            let cx = probe::window(cx, move |_, _| {
                let places = (0..rows).map(|n| PlaceRow::new(("place", n), "Place"));
                PlaceZone::new("zone", "Zone", handle.clone())
                    .rows(places)
                    .into_any_element()
            });
            cx.update(|window, cx| window.focus_next(cx));
            let stops = cx.update(|window, _| zone.is_focused(window));
            assert_eq!(stops, rows > 0, "{rows} rows");
        }
    }

    /// A press that goes down on the chevron and up on the row is neither:
    /// nothing opens and nothing folds. The focus goes to the zone, as it
    /// does with a press on the row.
    #[gpui::test]
    fn a_press_that_leaves_the_chevron_opens_nothing(cx: &mut TestAppContext) {
        let zone = focus(cx);
        let log: Rc<RefCell<Vec<&str>>> = Rc::default();
        let (noted, handle) = (log.clone(), zone.clone());
        let cx = probe::window(cx, move |_, _| {
            let (opened, folded) = (noted.clone(), noted.clone());
            let row = PlaceRow::new("a", "a")
                .on_open(move |_, _, _| opened.borrow_mut().push("open"))
                .unfolded(false, move |_, _, _| folded.borrow_mut().push("fold"));
            let zone = PlaceZone::new("zone", "Zone", handle.clone()).rows([row]);
            div().w(px(224.)).child(zone).into_any_element()
        });
        let row = cx.debug_bounds("fp-place").expect("the row").center();
        let fold = cx.debug_bounds("fp-place-fold").expect("the chevron");
        let button = gpui::MouseButton::Left;
        cx.simulate_mouse_down(fold.center(), button, Modifiers::default());
        cx.simulate_mouse_move(row, button, Modifiers::default());
        cx.simulate_mouse_up(row, button, Modifiers::default());
        assert!(log.borrow().is_empty(), "{log:?}");
        assert!(cx.update(|window, _| zone.is_focused(window)));
        cx.simulate_click(fold.center(), Modifiers::default());
        cx.simulate_click(row, Modifiers::default());
        assert_eq!(*log.borrow(), ["fold", "open"]);
    }

    /// However deep a folder is and whatever stands at the end of its row, the
    /// name keeps some room, and nothing leaves the row. Up to four deep each
    /// folder stands further in than the one it is in.
    #[gpui::test]
    fn a_name_keeps_its_room_at_every_depth(cx: &mut TestAppContext) {
        for points in [13., 19.5, 26.] {
            let mut starts = Vec::new();
            for depth in [0, 1, 2, 3, 4, 8, 30] {
                for (at, words) in ["12", "Anmeldung nötig, seit gestern"]
                    .into_iter()
                    .enumerate()
                {
                    let cx = probe::window(cx, move |window, _| {
                        window.set_rem_size(px(points));
                        let row = PlaceRow::new("folder", "Musterhandel Verwaltungsgesellschaft")
                            .depth(depth)
                            .words(words)
                            .unfolded(false, |_, _, _| {});
                        // As wide as in the sidebar, at every size.
                        div().w(px(208.)).child(row).into_any_element()
                    });
                    let row = cx.debug_bounds("fp-place").expect("the row");
                    let name = cx.debug_bounds("fp-place-name").expect("the name");
                    let end = cx.debug_bounds("fp-place-end").expect("the words");
                    let fold = cx.debug_bounds("fp-place-fold").expect("the chevron");
                    let what = format!("{depth} deep at {points}");
                    assert!(fold.right() <= row.right(), "{what}: {fold:?}");
                    assert!(end.right() <= fold.right(), "{what}: {end:?}");
                    assert!(end.left() >= name.right(), "{what}: {name:?} {end:?}");
                    let width = name.size.width;
                    assert!(width >= px(NAME_MIN - 0.5), "{what}: {name:?}");
                    if at == 0 {
                        starts.push(name.left());
                    }
                }
            }
            assert!(starts.is_sorted(), "{points}: {starts:?}");
            if points == 13. {
                assert!(starts[..5].is_sorted_by(|a, b| a < b), "{starts:?}");
            }
            assert_eq!(starts[5], starts[6], "from some depth on in one place");
        }
    }

    /// "10 Hinweise" stands beside "Sicherheit" while both are whole. With
    /// large text the word goes before the name is cut, and the number stands
    /// where it stood, at the end of the row. VoiceOver reads all of it.
    #[gpui::test]
    fn a_number_stays_when_its_word_has_no_room(cx: &mut TestAppContext) {
        const NAME: &str = "Sicherheit";
        for (points, window, count, says, has_word) in [
            (13., 900., 10, "10 Hinweise", true),
            (13., 900., 113, "113 Hinweise", false),
            (15., 900., 7, "7 Hinweise", false),
            (15., 900., 10, "10 Hinweise", false),
            (15., 1600., 10, "10 Hinweise", true),
            (26., 900., 113, "113 Hinweise", false),
        ] {
            let what = format!("{says} at {points} in {window}");
            let row = move || {
                let row = PlaceRow::new("security", NAME).current(true);
                row.glyph(FpIcon::Security).words(says).or_count(count)
            };
            // As in the sidebar, without the margins of the zone.
            let wide = sidebar_width(px(window), px(points)) - px(16.);
            let shown = probe::window(cx, move |window, _| {
                window.set_rem_size(px(points));
                div().w(wide).child(row()).into_any_element()
            });
            let whole = shown.debug_bounds("fp-wording-0");
            assert_eq!(whole.is_some(), has_word, "{what}");
            if points < 26. {
                let fade = shown.debug_bounds("fp-name-fade");
                assert!(fade.is_none(), "{what}");
                let words = whole.or(shown.debug_bounds("fp-wording-last"));
                let row = shown.debug_bounds("fp-place").expect("the row");
                let edge = row.right() - px(10. * points / 13.);
                let off = words.expect("the number").right() - edge;
                assert!(off.abs() < px(0.6), "{what}: {off:?}");
            }
            let said = heard::of(cx, move |_, _| row().into_any_element());
            let name = format!("{NAME}{SEPARATOR}{says}");
            assert!(said.iter().any(|node| node.name == name), "{said:?}");
        }
    }

    /// The line of the sync runs with Return, Space and a click, with the ring
    /// of the ground. Without a handler there is nothing to press.
    #[gpui::test]
    fn the_line_of_the_sync_works_from_the_keyboard(cx: &mut TestAppContext) {
        let runs = Rc::new(Cell::new(0));
        let count = runs.clone();
        let cx = probe::window(cx, move |_, _| {
            let count = count.clone();
            let line = SyncLine::new("sync", SyncState::UpToDate, "Up to date")
                .on_click(move |_, _, _| count.set(count.get() + 1));
            div().flex().p(px(20.)).child(line).into_any_element()
        });
        cx.simulate_keystrokes("a");
        cx.update(|window, cx| window.focus_next(cx));
        draw(cx);
        assert!(cx.debug_bounds("fp-focus-ring").is_some());
        heard::press(cx, "enter");
        heard::press(cx, "space");
        let line = cx.debug_bounds("fp-sync-line").expect("the line");
        cx.simulate_click(line.center(), Modifiers::default());
        assert_eq!(runs.get(), 3);
    }

    /// Without room for all of it the line says less. The tooltip and
    /// VoiceOver have the whole words.
    #[gpui::test]
    fn the_line_of_the_sync_says_less_without_room(cx: &mut TestAppContext) {
        const WORDS: [&str; 3] = ["Up to date, 10:20", "Up to date", "Now"];
        for (wide, wording) in [(200., 0), (130., 1), (70., 2)] {
            let line = move || {
                let line = SyncLine::new("sync", SyncState::UpToDate, WORDS[0]);
                // What says the same as the whole is no shorter one.
                let line = line.or_shorter([WORDS[0], WORDS[1], WORDS[2]].map(Into::into));
                div().flex().w(px(wide)).child(line).into_any_element()
            };
            let said = heard::of(cx, move |_, _| line());
            assert_eq!(said[0].value, WORDS[0]);
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(13.));
                line()
            });
            let wordings = ["fp-wording-0", "fp-wording-1", "fp-wording-last"];
            let shown = wordings.map(|words| cx.debug_bounds(words));
            assert_eq!(shown.iter().flatten().count(), 1, "{wide}");
            let at = shown[wording].expect("the words").center();
            let is_whole = wording == 0;
            assert_eq!(heard::tooltip_at(cx, at).is_none(), is_whole, "{wide}");
        }
    }

    /// The head of a group that is too long fades with a tooltip, two groups
    /// may have the same one, and one without a word has no head.
    #[gpui::test]
    fn a_head_can_be_any_name(cx: &mut TestAppContext) {
        let handle = focus(cx);
        let zone = move |heads: [&'static str; 2]| {
            let mut zone = PlaceZone::new("zone", "Zone", handle.clone());
            for (at, head) in heads.into_iter().enumerate() {
                zone = zone.group(head, [PlaceRow::new(("place", at), "Place")]);
            }
            div().w(px(224.)).child(zone).into_any_element()
        };
        const LONG: &str = "Gemeinschaftstresor Hauptverwaltung Nord";
        let build = zone.clone();
        let said = heard::of(cx, move |_, _| build([LONG, LONG]));
        let groups: Vec<_> = said
            .iter()
            .filter(|node| node.role == Role::Group)
            .collect();
        let [one, two] = groups[..] else {
            panic!("two groups: {groups:?}")
        };
        assert_eq!([&one.name, &two.name], [LONG; 2]);
        assert_ne!(one.key, two.key, "VoiceOver gets both");
        let build = zone.clone();
        let cx2 = probe::window(cx, move |_, _| build([LONG, LONG]));
        let head = cx2.debug_bounds("fp-place-head").expect("a head");
        let at = point(head.left() + px(60.), head.bottom() - px(14.));
        assert!(heard::tooltip_at(cx2, at).is_some());
        let said = heard::of(cx, move |_, _| zone(["", " "]));
        assert!(said.iter().all(|node| node.role != Role::Group));
        assert_eq!(said.len(), 3, "the zone and its two rows");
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
        // In a zone too low for a row with room on both sides it is still in
        // view, whole if it fits.
        for height in [84., 60., 28., 20.] {
            for scrolled in [0., 500.] {
                let row = (px(336.), px(364.));
                let view = brought_into_view(px(scrolled), px(height), row, px(28.));
                assert!(view <= row.0, "{height} high: {view:?}");
                assert!(view + px(height) >= row.1.min(row.0 + px(height)));
            }
        }
    }

    /// The first frame of a sidebar that comes back shows the row the keys
    /// stand on, and so does the first in a window that got lower.
    #[gpui::test]
    fn the_first_frame_has_the_row_in_view(cx: &mut TestAppContext) {
        let zone = focus(cx);
        let (shows, height) = (Rc::new(Cell::new(false)), Rc::new(Cell::new(400.)));
        let scroll = ScrollHandle::new();
        let (handle, there, high) = (zone.clone(), shows.clone(), height.clone());
        let cx = probe::window(cx, move |_, _| {
            let place = |n: usize| PlaceRow::new(("place", n), format!("Folder {n}"));
            let middle = PlaceZone::new("middle", "Folders", handle.clone())
                .scrolls(&scroll)
                .rows((0..30).map(place))
                .cursor(22);
            let side = Sidebar::new("side", "Places").middle(middle);
            div()
                .w(px(224.))
                .h(px(high.get()))
                .children(there.get().then_some(side))
                .into_any_element()
        });
        cx.simulate_keystrokes("a");
        cx.update(|window, cx| window.focus(&zone, cx));
        shows.set(true);
        for points in [400., 260., 200., 500.] {
            height.set(points);
            draw(cx);
            let zone = cx.debug_bounds("fp-place-middle").expect("the zone");
            let ring = cx.debug_bounds("fp-focus-ring-inside").expect("a ring");
            assert!(ring.top() >= zone.top(), "{points}: {ring:?} in {zone:?}");
            let below = ring.bottom() - zone.bottom();
            assert!(below <= px(1.), "{points}: {ring:?} in {zone:?}");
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

    /// A row that is marked anew comes into view once, no further than it
    /// takes, and not while the keys are in the zone.
    #[gpui::test]
    fn a_marked_row_comes_into_view_once(cx: &mut TestAppContext) {
        let zone = focus(cx);
        let scroll = ScrollHandle::new();
        let (marked, once) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(false)));
        let (handle, scrolled) = (zone.clone(), scroll.clone());
        let (at, still) = (marked.clone(), once.clone());
        let cx = probe::window(cx, move |_, _| {
            let place = |n: usize| PlaceRow::new(("place", n), format!("Folder {n}"));
            let middle = PlaceZone::new("middle", "Folders", handle.clone())
                .scrolls(&scrolled)
                .rows((0..40).map(place))
                .brings(at.get(), &still);
            div()
                .w(px(224.))
                .h(px(400.))
                .child(Sidebar::new("side", "Places").middle(middle))
                .into_any_element()
        });
        let goes_to = |cx: &mut VisualTestContext, row: usize| {
            marked.set(row);
            once.set(true);
            draw(cx);
            assert!(!once.get(), "it is done");
            -scroll.offset().y
        };
        assert_eq!(goes_to(cx, 3), px(0.), "it is in view");
        let down = goes_to(cx, 30);
        assert!(down > px(0.));
        assert_eq!(goes_to(cx, 29), down, "so is the one above");
        let up = goes_to(cx, 5);
        assert!(px(0.) < up && up < down);

        // Somebody scrolls on.
        let away = point(px(0.), px(-300.));
        scroll.set_offset(away);
        draw(cx);
        assert_eq!(scroll.offset(), away);

        cx.simulate_keystrokes("tab");
        cx.update(|window, cx| window.focus(&zone, cx));
        draw(cx);
        let keys = -scroll.offset().y;
        assert_eq!(goes_to(cx, 35), keys, "the keys are on the first row");
        cx.update(|window, cx| window.blur(cx));
        draw(cx);
        assert_eq!(-scroll.offset().y, keys, "and it does not come later");
    }

    /// The settings stand right before the lock, as large as it and with the
    /// gap of the foot between them. Neither moves the lock, nor does the line
    /// of the sync: without one the two stand where they stand with it.
    #[gpui::test]
    fn the_two_tools_of_the_foot_keep_their_places(cx: &mut TestAppContext) {
        for text in [13., 15.] {
            let foot = |sync: bool, settings: bool, cx: &mut TestAppContext| {
                let cx = probe::window(cx, move |window, _| {
                    window.set_rem_size(px(text));
                    let mut side = Sidebar::new("side", "Places").lock(Tool::new(
                        "lock",
                        FpIcon::Trash,
                        "Lock everything",
                    ));
                    if sync {
                        side = side.sync(SyncLine::new("sync", SyncState::Offline, "Offline"));
                    }
                    if settings {
                        let tool = Tool::new("settings", FpIcon::Settings, "Settings");
                        side = side.settings(tool);
                    }
                    let room = div().w(px(224.)).h(px(300.));
                    room.child(side).into_any_element()
                });
                draw(cx);
                let gear = cx.debug_bounds("fp-foot-settings");
                let lock = cx.debug_bounds("fp-foot-lock").expect("the lock");
                (gear, lock, cx.debug_bounds("fp-sync-line"))
            };
            let (none, alone, _) = foot(true, false, cx);
            assert!(none.is_none());
            let scale = text / 13.;
            assert_eq!(alone.right(), px((224. - 12. * scale).round()), "{text}");
            for sync in [true, false] {
                let (gear, lock, line) = foot(sync, true, cx);
                let gear = gear.expect("the settings");
                assert_eq!(lock, alone, "{text}, {sync}: the lock moved");
                assert_eq!(gear.size, lock.size, "{text}, {sync}");
                assert_eq!(gear.top(), lock.top(), "{text}, {sync}");
                let gap = lock.left() - gear.right();
                assert!((gap - px(2. * scale)).abs() <= px(0.5), "{text}: {gap:?}");
                assert_eq!(line.is_some(), sync);
                if let Some(line) = line {
                    let before = gear.left() - line.right();
                    assert!((before - gap).abs() <= px(0.5), "{text}: {before:?}");
                }
            }
        }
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

    /// While something is over a row it takes, the row has an edge, and the
    /// end of a long name fades into what the row looks like then. The current
    /// row keeps its surface.
    #[gpui::test]
    fn a_name_fades_into_the_row_something_is_over(cx: &mut TestAppContext) {
        use crate::ui::ds::tokens::LIGHT;
        for (current, surface, edge) in [
            (false, LIGHT.ground_hover.hsla, LIGHT.ground_text.hsla),
            (
                true,
                LIGHT.ground_selected.hsla,
                LIGHT.ground_selected_text.hsla,
            ),
        ] {
            let cx = probe::window(cx, move |_, _| {
                let name = "Musterhandel Verwaltungsgesellschaft mbH und Co. KG";
                let row = PlaceRow::new("folder", name)
                    .current(current)
                    .accepts::<u32>(|_, _| true, |_, _, _| {});
                let entry = div()
                    .id("entry")
                    .debug_selector(|| "entry".into())
                    .size(px(40.))
                    .on_drag(7_u32, |_, _, _, cx| cx.new(|_| Dragged));
                div().w(px(224.)).child(row).child(entry).into_any_element()
            });
            let row = cx.debug_bounds("fp-place").expect("the row").center();
            let entry = cx.debug_bounds("entry").expect("the entry").center();
            let button = gpui::MouseButton::Left;
            cx.simulate_mouse_down(entry, button, Modifiers::default());
            let near = entry + gpui::point(px(5.), px(5.));
            cx.simulate_mouse_move(near, button, Modifiers::default());
            let edges = |cx: &mut gpui::VisualTestContext| {
                let quads = cx.update(|window, _| window.painted_quads());
                let edges = quads.iter().filter(|quad| quad.border_color == edge);
                edges.count()
            };
            draw(cx);
            assert_eq!(edges(cx), 0, "nothing is over it yet");
            cx.simulate_mouse_move(row, button, Modifiers::default());
            draw(cx);
            assert_ne!(edges(cx), 0, "current {current}");
            let painted = cx.update(|window, _| {
                let quads = window.painted_quads();
                quads.iter().map(|quad| quad.background).collect::<Vec<_>>()
            });
            for want in [gpui::Background::from(surface), fade_right(surface)] {
                assert!(painted.contains(&want), "current {current}: {want:?}");
            }
            let other = LIGHT.ground_hover.hsla;
            if current {
                assert!(!painted.contains(&other.into()));
            }
            cx.simulate_mouse_up(entry, button, Modifiers::default());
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
                        .accepts::<u32>(|_, _| true, move |entry, _, _| count.set(*entry)),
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

    /// What to press is not cut off: more words than fit in a line take a
    /// second one, and the sign stays beside the first.
    #[gpui::test]
    fn the_line_about_ferrispass_can_have_two_lines(cx: &mut TestAppContext) {
        let mut heights = Vec::new();
        for words in ["Short", "Restart for version 1.0.2 and what comes after"] {
            let cx = probe::window(cx, move |_, _| {
                let line = HintLine::new("line", words).on_click(|_, _, _| {});
                div().w(px(224.)).child(line).into_any_element()
            });
            let line = cx.debug_bounds("fp-hint-line").expect("the line");
            let point = cx.update(|window, _| u(1.).to_pixels(window.rem_size()));
            heights.push((line.size.height / point).round());
        }
        assert_eq!(heights, [ROW, ROW + HINT_WORDS]);
    }

    #[test]
    fn two_lines_of_words_are_cut_between_pairs() {
        for (words, pairs) in [
            ("Version 1.0.2 wird geladen", "Version~1.0.2 wird~geladen"),
            ("Neustart für Version 1.0.2", "Neustart für Version~1.0.2"),
            ("Downloading version 1.0.2", "Downloading version~1.0.2"),
            ("Version 1.0.2 installieren", "Version~1.0.2 installieren"),
            ("Install security update", "Install security update"),
            (
                "Sicherheitsupdate installieren",
                "Sicherheitsupdate installieren",
            ),
            ("", ""),
        ] {
            assert_eq!(in_pairs(words).replace('\u{a0}', "~"), pairs);
        }
    }

    /// An update that could not be installed has the sign of an open security
    /// hole, in the color that says "Not saved" on the ground, and never the
    /// green one of a version that is there.
    #[gpui::test]
    fn what_failed_has_a_sign_of_its_own(cx: &mut TestAppContext) {
        for (failed, sign) in [
            (false, "fp-hint-sign Offered"),
            (true, "fp-hint-sign Failed"),
        ] {
            let cx = probe::window(cx, move |_, _| {
                let line = HintLine::new("line", "Update not installed");
                let line = if failed { line.failed() } else { line };
                line.into_any_element()
            });
            assert!(cx.debug_bounds(sign).is_some(), "{sign}");
        }
        assert_eq!(Sign::Failed.icon(), FpIcon::StatusAttention);
        for mode in Mode::ALL {
            let colors = mode.colors();
            for (current, ink) in [
                (false, colors.ground_attention),
                (true, colors.status_attention_text),
            ] {
                assert_eq!(Sign::Failed.ink(current, mode), ink.hsla, "{mode:?}");
            }
        }
    }

    /// The line and its × are two buttons, and × ends where the words do. While
    /// its page is open the line is the chosen place without ×, as high and as
    /// wide as before, and a line that only says something is no button.
    #[gpui::test]
    fn the_line_about_ferrispass_says_what_it_is(cx: &mut TestAppContext) {
        let hide = || Tool::new("hide", FpIcon::Close, "Hide line").on_click(|_, _, _| {});
        let line = || HintLine::new("line", "New in version 1.0");
        type Built = Box<dyn Fn() -> HintLine>;
        let built: [Built; 3] = [
            Box::new(move || {
                let line = line().installed().explains("Opens a page");
                line.on_click(|_, _, _| {}).hide(hide())
            }),
            Box::new(move || line().installed().current(true)),
            Box::new(line),
        ];
        let mut places = Vec::new();
        for (number, build) in built.into_iter().enumerate() {
            let cx = probe::window(cx, move |_, _| {
                div().w(px(300.)).child(build()).into_any_element()
            });
            let said = heard::again(cx);
            let nodes: Vec<_> = said
                .iter()
                .map(|node| (node.role, node.name.as_str(), node.selected))
                .collect();
            let cross = cx.debug_bounds("fp-hint-hide");
            match number {
                0 => {
                    let buttons = [
                        (Role::Button, "New in version 1.0", None),
                        (Role::Button, "Hide line", None),
                    ];
                    assert_eq!(nodes, buttons);
                    assert_eq!(said[0].description, "Opens a page");
                    let line = cx.debug_bounds("fp-hint-line").expect("the line");
                    let cross = cross.expect("the cross");
                    let off = (cross.center().y - line.center().y).abs();
                    assert!(cross.right() <= line.right() && off <= px(0.5), "{off:?}");
                }
                _ => {
                    assert_eq!(nodes.len(), 1, "case {number}");
                    assert_eq!(said[0].value, "New in version 1.0", "case {number}");
                    assert_eq!(said[0].selected, (number == 1).then_some(true));
                    assert_eq!(cross, None, "case {number}");
                }
            }
            places.push(cx.debug_bounds("fp-hint-line"));
        }
        assert!(places.iter().all(|place| *place == places[0]), "{places:?}");
    }
}
