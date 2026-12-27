//! A row of the list in the main window: the tile, two lines, and on the
//! right at most two words.
//!
//! The name and the user stand beside the tile. On the right the first line
//! has the role of an SAP system, and the second at most one word about the
//! entry: new, changed, expires, expired, or the vault when it is not the one
//! most of the list is in. Only production and what expires have a color.
//!
//! What is on the right gets at most half of a line, and in a compact row the
//! name leaves a third to what is behind it, so that neither pushes the other
//! out. Whatever is longer fades, with a tooltip.
//!
//! The row shows four things apart: the pointer over it, that it is selected,
//! that the selection belongs to a list without the keyboard, and the ring of
//! somebody who moves with the arrow keys. The list is one stop for Tab and
//! holds the focus; the row only claims to be the one it stands on.
//!
//! This is not [`Row`](super::super::Row), which belongs to the quick panel:
//! there a row has key hints and chips, here it has words.
//!
//! For VoiceOver the row is one option with one name, from [`RowName`], in
//! which nothing is cut.

use std::ops::Range;
use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext as _, ClickEvent, Div, ElementId, Entity, FocusHandle,
    HighlightStyle, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Point,
    RenderOnce, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    accesskit, div, prelude::FluentBuilder as _, px, relative,
};

use super::super::button::{ClickHandler, voiceover_press};
use super::super::{AccessibilityId, RowParts};
use super::carried::{Carried, CarriedCard};
use super::control::{MenuHandler, inside_ring, opens_menu};
use super::mark::VaultMark;
use super::name::{FADE, FadingName, fade_right};
use super::nodes::spoken;
use super::tile::EntryTile;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::aid::AidAction as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{MEDIUM, TextStyle, TextStyled as _, u};

/// The height of a row of two lines and of a compact one, in points.
pub const ENTRY_ROW: (f32, f32) = (44., 28.);

/// Between two rows of two lines, in points. Compact rows touch.
pub const ENTRY_ROW_GAP: f32 = 2.;

/// The most of a line for what stands at its end, in a compact row for the
/// word and the role together.
const END_SHARE: f32 = 0.5;

/// The most of a compact row for the name, while something is behind it.
const NAME_SHARE: f32 = 0.65;

/// The one word a row may say about its entry, at the end of the second line.
#[derive(Clone)]
pub enum RowWord {
    /// What came in from somebody else: "new", "changed".
    News(SharedString),
    /// What needs attention soon, with a clock: "expires", "expired".
    Due(SharedString),
    /// The vault of an entry that is not in the one most of the list is in.
    Vault(VaultMark, SharedString),
    /// The side somebody took: "from this Mac".
    From(SharedString),
}

impl RowWord {
    fn text(&self) -> &SharedString {
        match self {
            Self::News(word) | Self::Due(word) | Self::Vault(_, word) | Self::From(word) => word,
        }
    }
}

/// The name VoiceOver reads for a row: kind, name, role, customer, client,
/// user, vault, and then what the row says about the entry.
pub struct RowName {
    parts: RowParts,
    state: Option<SharedString>,
}

impl RowName {
    pub fn new(parts: RowParts) -> Self {
        Self { parts, state: None }
    }

    /// The word of [`RowWord::News`] or [`RowWord::Due`]. The vault is one of
    /// the parts already.
    pub fn state(mut self, word: impl Into<SharedString>) -> Self {
        self.state = Some(word.into()).filter(|word: &SharedString| !word.is_empty());
        self
    }

    fn text(&self) -> SharedString {
        let name = self.parts.accessible_name();
        match &self.state {
            Some(state) => format!("{name}, {state}").into(),
            None => name,
        }
    }
}

/// Runs when somebody begins to carry the row somewhere, with the card that
/// goes along.
type CarryHandler = Rc<dyn Fn(&Entity<CarriedCard>, &mut Window, &mut App)>;

/// One entry of the list.
#[derive(IntoElement)]
pub struct EntryRow {
    id: ElementId,
    tile: EntryTile,
    name: SharedString,
    spoken_name: SharedString,
    second: Option<SharedString>,
    marked: Vec<Range<usize>>,
    role: Option<(SharedString, bool)>,
    word: Option<RowWord>,
    done: bool,
    selected: bool,
    list_focused: bool,
    list: Option<FocusHandle>,
    ringed: bool,
    held: bool,
    compact: bool,
    opens: Option<SharedString>,
    place: Option<(usize, usize)>,
    on_click: Option<ClickHandler>,
    on_menu: Option<MenuHandler>,
    carries: Option<(SharedString, CarryHandler)>,
    accessibility_id: Option<AccessibilityId>,
}

impl EntryRow {
    pub fn new(
        id: impl Into<ElementId>,
        tile: EntryTile,
        name: impl Into<SharedString>,
        spoken_name: RowName,
    ) -> Self {
        Self {
            id: id.into(),
            tile,
            name: name.into(),
            spoken_name: spoken_name.text(),
            second: None,
            marked: Vec::new(),
            role: None,
            word: None,
            done: false,
            selected: false,
            list_focused: true,
            list: None,
            ringed: false,
            held: false,
            compact: false,
            opens: None,
            place: None,
            on_click: None,
            on_menu: None,
            carries: None,
            accessibility_id: None,
        }
    }

    /// The second line: the user, or what a program or a note is. In a
    /// compact row it stands behind the name.
    pub fn second(mut self, line: impl Into<SharedString>) -> Self {
        self.second = Some(line.into()).filter(|line: &SharedString| !line.is_empty());
        self
    }

    /// Sets the letters that were searched apart in the second line, as
    /// ranges of bytes.
    pub fn marked(mut self, ranges: impl IntoIterator<Item = Range<usize>>) -> Self {
        self.marked = ranges.into_iter().collect();
        self
    }

    /// The role of an SAP system as a word. Production is colored.
    pub fn role(mut self, word: impl Into<SharedString>, production: bool) -> Self {
        self.role = Some((word.into(), production)).filter(|(word, _)| !word.is_empty());
        self
    }

    pub fn word(mut self, word: RowWord) -> Self {
        self.word = Some(word).filter(|word| !word.text().is_empty());
        self
    }

    /// What there was to do about the entry is done: a check mark ends the
    /// first line. It has no name of its own, the row says it in words.
    pub fn done(mut self, done: bool) -> Self {
        self.done = done;
        self
    }

    /// Whether the entry shows beside the list.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn is_selected(&self) -> bool {
        self.selected
    }

    /// Whether the list holds the selection. It does not while somebody
    /// types in the search or in the editor, and in a window behind another
    /// one. Then the selected row is neutral.
    pub fn list_focused(mut self, focused: bool) -> Self {
        self.list_focused = focused;
        self
    }

    /// The stop of the list the row stands in, the one [`EntryList`] is given.
    /// While it has the focus from the keyboard, the selected row shows the
    /// ring.
    ///
    /// [`EntryList`]: super::EntryList
    pub fn in_list(mut self, focus: &FocusHandle) -> Self {
        self.list = Some(focus.clone());
        self
    }

    /// Draws the focus ring without the focus: where the list has the
    /// keyboard and no row is selected.
    pub fn ringed(mut self, ringed: bool) -> Self {
        self.ringed = ringed;
        self
    }

    /// Keeps the look a row has under the pointer, such as while its menu is
    /// open.
    pub fn held(mut self, held: bool) -> Self {
        self.held = held;
        self
    }

    /// One line of 28, with the glyph alone.
    pub fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }

    /// The row is a way to its entry and stands on the page beside the list,
    /// not in it. It is a button of its own for Tab and VoiceOver, and under
    /// the pointer the role gives way to `verb`, "Open".
    pub fn opens(mut self, verb: impl Into<SharedString>) -> Self {
        self.opens = Some(verb.into());
        self
    }

    /// Which of how many rows this is, counted from 0. The heads of the
    /// groups do not count.
    pub fn place(mut self, at: usize, of: usize) -> Self {
        self.place = Some((at, of));
        self
    }

    /// The row can be dragged to a place that takes a [`Carried`]. `entry` is
    /// what that place is told, and `begins` runs with the card that goes
    /// along. A press that only slipped is still a click.
    pub fn carries(
        mut self,
        entry: impl Into<SharedString>,
        begins: impl Fn(&Entity<CarriedCard>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.carries = Some((entry.into(), Rc::new(begins)));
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

    /// A row without it leads nowhere, and does not light up under the pointer.
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }

    pub fn accessibility_id(mut self, id: AccessibilityId) -> Self {
        self.accessibility_id = Some(id);
        self
    }
}

impl RenderOnce for EntryRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let has_focus = self.selected
            && self.list.is_some_and(|list| list.is_focused(window))
            && window.last_input_was_keyboard();
        let own = self.opens.is_some().then(|| {
            window
                .use_keyed_state((self.id.clone(), "focus"), cx, |_, cx| cx.focus_handle())
                .read(cx)
                .clone()
        });
        let colors = cx.ds().colors;
        let own_focus = own.as_ref().is_some_and(|focus| focus.is_focused(window))
            && window.last_input_was_keyboard();
        let ringed = self.ringed || has_focus || own_focus;
        let (rest, hover) = if own.is_some() {
            (colors.bg_entry.hsla, colors.bg_entry_hover.hsla)
        } else {
            (colors.bg_window.hsla, colors.bg_hover.hsla)
        };
        let surface = match (self.selected, self.list_focused) {
            (true, true) => colors.row_selected_bg.hsla,
            (true, false) => colors.row_selected_unfocused_bg.hsla,
            (false, _) if self.held => hover,
            (false, _) => rest,
        };
        let group: SharedString = format!("entry {}", self.id).into();
        let lights_up = !self.selected && self.on_click.is_some();
        let fading = |text: SharedString| {
            let name = FadingName::new(text, surface);
            if lights_up {
                name.hover(group.clone(), hover)
            } else {
                name
            }
        };
        let links = self.opens.is_some();
        let opens = self.opens.clone().map(|verb| {
            // It lies on what the row says there, on the surface the row has
            // under the pointer, and what is before it fades into that.
            div()
                .debug_selector(|| "fp-entry-opens".into())
                .absolute()
                .top_0()
                .right(px(dimension::SPACE_8))
                .h_full()
                .flex()
                .items_center()
                .text_style(TextStyle::Callout)
                .font_weight(MEDIUM)
                .text_color(colors.text_primary.hsla)
                .opacity(0.)
                .group_hover(group.clone(), |style| style.opacity(1.))
                .child(div().w(u(FADE)).h_full().bg(fade_right(hover)))
                .child(
                    div()
                        .debug_selector(|| "fp-entry-opens-word".into())
                        .h_full()
                        .flex()
                        .items_center()
                        .pl(u(dimension::SPACE_4))
                        .bg(hover)
                        .ends_at_edge()
                        .child(verb),
                )
        });
        let carried_name = self.name.clone();
        let compact = self.compact;
        let share = |part: Div| {
            part.flex()
                .min_w(px(0.))
                .when(!compact, |this| this.max_w(relative(END_SHARE)))
                .ends_at_edge()
        };
        let role = self.role.map(|(word, production)| {
            share(div())
                .debug_selector(|| "fp-entry-role".into())
                .text_style(TextStyle::Caption)
                .line_height(u(16.))
                .when(links, |this| {
                    this.group_hover(group.clone(), |style| style.opacity(0.))
                })
                .map(|this| {
                    if production {
                        this.font_weight(TextStyle::Headline.weight())
                            .text_color(colors.status_attention_text.hsla)
                    } else {
                        this.text_color(colors.text_secondary.hsla)
                    }
                })
                .child(fading(word))
        });
        let word = self.word.map(|word| {
            let text = word.text().clone();
            let (color, before): (_, Option<AnyElement>) = match word {
                RowWord::News(_) => (colors.text_primary.hsla, None),
                RowWord::Due(_) => (
                    colors.status_attention_text.hsla,
                    Some(
                        glyph(FpIcon::Clock, IconSize::Chip12)
                            .flex_none()
                            .text_color(colors.status_attention_text.hsla)
                            .into_any_element(),
                    ),
                ),
                RowWord::From(_) => (colors.text_secondary.hsla, None),
                RowWord::Vault(mark, _) => {
                    (colors.text_secondary.hsla, Some(mark.into_any_element()))
                }
            };
            share(div())
                .debug_selector(|| "fp-entry-word".into())
                .items_center()
                .gap(u(dimension::SPACE_4))
                .text_style(TextStyle::Caption)
                .line_height(u(16.))
                .text_color(color)
                .children(before)
                .child(fading(text))
        });
        let done = self.done.then(|| {
            glyph(FpIcon::Check, IconSize::Chip12)
                .debug_selector(|| "fp-entry-done".into())
                .flex_none()
                .text_color(colors.status_ok_text.hsla)
        });
        let line = || {
            div()
                .flex()
                .items_center()
                .w_full()
                .gap(u(dimension::SPACE_8))
                .line_height(u(16.))
        };
        let title = if self.selected {
            TextStyle::Headline
        } else {
            TextStyle::RowTitle
        };
        let marked = HighlightStyle {
            color: Some(colors.text_primary.hsla),
            font_weight: Some(MEDIUM),
            ..HighlightStyle::default()
        };
        let texts = if self.compact {
            let share = if self.second.is_some() {
                NAME_SHARE
            } else {
                1.
            };
            // Without a name what is behind it starts in its place.
            let first = (!self.name.is_empty()).then(|| {
                div()
                    .debug_selector(|| "fp-entry-name".into())
                    .flex_none()
                    .max_w(relative(share))
                    .flex()
                    .text_style(title)
                    .child(fading(self.name.clone()))
            });
            let second = self.second.map(|second| {
                div()
                    .debug_selector(|| "fp-entry-second".into())
                    .flex()
                    .flex_1()
                    .min_w(px(0.))
                    .text_style(TextStyle::Body)
                    .text_color(colors.text_secondary.hsla)
                    .child(fading(second).marked(self.marked, marked).fill())
            });
            let ends = word.is_some() || role.is_some();
            line()
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_w(px(0.))
                        .items_center()
                        .gap(u(dimension::SPACE_8))
                        .children(first)
                        .children(second),
                )
                .when(ends, |this| {
                    this.child(
                        div()
                            .flex()
                            .min_w(px(0.))
                            .max_w(relative(END_SHARE))
                            .items_center()
                            .gap(u(dimension::SPACE_8))
                            .children(word)
                            .children(role),
                    )
                })
        } else if word.is_some() && self.second.is_none() && role.is_none() && done.is_none() {
            // The word would be alone on a second line. It stands at the end
            // of the only one, and below where the name needs that for itself.
            let name = div()
                .debug_selector(|| "fp-entry-name".into())
                .flex()
                .flex_grow_1()
                .min_w(px(0.))
                .max_w_full()
                .child(fading(self.name.clone()));
            line()
                .flex_wrap()
                .gap_y(u(1.))
                .text_style(title)
                .child(name)
                .children(word.map(|word| word.ml_auto()))
        } else {
            // Without anything to say on the second line the first stands in
            // the middle.
            let has_second = self.second.is_some() || word.is_some();
            let second = fading(self.second.unwrap_or_default())
                .marked(self.marked, marked)
                .fill();
            div()
                .w_full()
                .child(
                    line()
                        .text_style(title)
                        .child(fading(self.name.clone()).fill())
                        .children(role)
                        .children(done),
                )
                .when(has_second, |this| {
                    this.child(
                        line()
                            .pt(u(1.))
                            .text_style(TextStyle::Callout)
                            .text_color(colors.text_secondary.hsla)
                            .child(second)
                            .children(word),
                    )
                })
        };
        let tile = self.tile.clone().selected(self.selected);
        let row = div()
            .id(self.id)
            .debug_selector(|| "fp-entry-row".into())
            .group(group.clone())
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .w_full()
            .h(u(if self.compact {
                ENTRY_ROW.1
            } else {
                ENTRY_ROW.0
            }))
            .gap(u(if self.compact {
                10.
            } else {
                dimension::SPACE_12
            }))
            .px(px(dimension::SPACE_8))
            .rounded(px(dimension::RADIUS_MD))
            .text_color(colors.text_primary.hsla)
            .when(self.selected || self.held, |this| this.bg(surface))
            .when(lights_up, |this| this.hover(move |style| style.bg(hover)))
            .role(if own.is_some() {
                Role::Button
            } else {
                Role::ListBoxOption
            })
            .aria_label(self.spoken_name)
            .map(|this| match own {
                Some(focus) => this.track_focus(&focus.tab_stop(true)).cursor_pointer(),
                None => this.aria_selected(self.selected),
            })
            .when_some(self.place, |this, (at, of)| {
                this.aria_position_in_set(at + 1).aria_size_of_set(of)
            })
            .when_some(self.accessibility_id, |this, id| id.apply(this))
            .when(self.selected && self.list_focused, |this| {
                this.aria_active_descendant()
            })
            .when_some(self.carries, |this, (entry, begins)| {
                let carried = Carried::new(entry.clone(), carried_name, self.tile.clone());
                let click = self.on_click.clone();
                this.on_drag(carried, move |carried, grip, window, cx| {
                    let began = window.mouse_position();
                    let card = cx.new(|_| CarriedCard::new(carried.clone(), grip, began));
                    begins(&card, window, cx);
                    card
                })
                .can_drop(move |what, _, _| {
                    what.downcast_ref::<Carried>()
                        .is_some_and(|carried| *carried.entry() == *entry)
                })
                .on_drop::<Carried>(move |carried, window, cx| {
                    if let Some(click) = click.as_ref().filter(|_| !carried.is_on_its_way()) {
                        click(&ClickEvent::default(), window, cx);
                    }
                })
            })
            .when_some(self.on_click, |this, handler| {
                this.on_aid_action(accesskit::Action::Click, voiceover_press(handler.clone()))
                    .on_click(move |event, window, cx| handler(event, window, cx))
            })
            .map(|this| opens_menu(this, self.on_menu))
            .child(if self.compact { tile.bare() } else { tile })
            .child(div().flex_1().min_w(px(0.)).child(texts))
            .children(opens)
            .when(self.selected, |this| {
                // Shows with increased contrast only.
                this.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .rounded(px(dimension::RADIUS_MD))
                        .border_1()
                        .border_color(colors.row_selected_border.hsla),
                )
            })
            .children(
                ringed.then(|| inside_ring(colors.focus_ring.hsla, Some(dimension::RADIUS_MD))),
            );
        spoken(row)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use gpui::{Modifiers, TestAppContext};

    use super::super::super::probe;
    use super::super::nodes::heard;
    use super::*;
    use crate::app::kinds::Sid;
    use crate::ui::ds::tokens::TEXT_SIZE_STANDARD;

    fn parts() -> RowParts {
        RowParts::new("SAP system", "NHP 100")
            .role_word("Production system")
            .customer("Nordhafen AG")
            .client("SAP client 100")
            .user("N.WEISS")
            .vault("Team Beratung")
    }

    fn row(id: &'static str) -> EntryRow {
        let sid = Sid::parse("NHP").expect("a system id");
        EntryRow::new(
            id,
            EntryTile::monogram(&sid),
            "NHP 100",
            RowName::new(parts()),
        )
        .second("N.WEISS")
        .role("Production", true)
    }

    /// Only a row that leads somewhere answers to the pointer.
    #[gpui::test]
    fn a_row_that_leads_nowhere_does_not_light_up(cx: &mut TestAppContext) {
        let lights_up = [true, false].map(|leads| {
            let cx = probe::window(cx, move |_, _| {
                let row = row("a").when(leads, |row| row.on_click(|_, _, _| {}));
                div().w(u(300.)).child(row).into_any_element()
            });
            let row = cx.debug_bounds("fp-entry-row").expect("the row");
            cx.simulate_mouse_move(row.center(), None, Modifiers::default());
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
                let hover = cx.ds().colors.bg_hover.hsla;
                let mut painted = window.painted_quads().into_iter();
                painted.any(|quad| quad.background == hover.into())
            })
        });
        assert_eq!(lights_up, [true, false]);
    }

    /// A check mark ends the first line, behind the role, and leaves the
    /// second one to what the row says.
    #[gpui::test]
    fn a_check_mark_ends_the_first_line(cx: &mut TestAppContext) {
        let cx = probe::window(cx, |_, _| {
            let name = RowName::new(RowParts::new("", "BRQ 200"));
            let row = EntryRow::new("row", EntryTile::new(FpIcon::Key), "BRQ 200", name)
                .second("new password, 10:42")
                .role("Quality", false)
                .done(true);
            div().w(px(300.)).child(row).into_any_element()
        });
        let of = |cx: &mut gpui::VisualTestContext, name| cx.debug_bounds(name).expect(name);
        let (row, role, done) = (
            of(cx, "fp-entry-row"),
            of(cx, "fp-entry-role"),
            of(cx, "fp-entry-done"),
        );
        assert_eq!(done.right(), row.right() - px(8.));
        assert!(role.right() <= done.left(), "{role:?} {done:?}");
        assert!(done.center().y < row.center().y, "{done:?} {row:?}");
    }

    /// A row says kind, name, role, customer, client, user, vault and what is
    /// new, in this order, also when it has no room for all of it. Tile and
    /// words write no node of their own.
    #[gpui::test]
    fn a_row_says_everything_in_one_name(cx: &mut TestAppContext) {
        let said = heard::of(cx, |_, _| {
            let named = RowName::new(parts()).state("changed");
            let sid = Sid::parse("NHP").expect("a system id");
            div()
                .w(px(120.))
                .child(
                    EntryRow::new("row", EntryTile::monogram(&sid), "NHP 100", named)
                        .role("Production", true)
                        .word(RowWord::News("changed".into()))
                        .selected(true)
                        .place(2, 10),
                )
                .into_any_element()
        });
        assert_eq!(said.len(), 1, "{said:?}");
        let row = &said[0];
        assert_eq!(row.role, Role::ListBoxOption);
        assert_eq!(
            row.name,
            "SAP system NHP 100, Production system, Nordhafen AG, SAP client 100, N.WEISS, \
             Team Beratung, changed"
        );
        assert_eq!((row.selected, row.place), (Some(true), Some((3, 10))));
    }

    /// A row whose letters were searched in another text, or that has no
    /// second line for them, is drawn all the same.
    #[gpui::test]
    fn marks_that_fit_nothing_are_left_out(cx: &mut TestAppContext) {
        for compact in [false, true] {
            for second in [None, Some("üö")] {
                let cx = probe::window(cx, move |_, _| {
                    let sid = Sid::parse("NHP").expect("a system id");
                    let row = EntryRow::new(
                        "row",
                        EntryTile::monogram(&sid),
                        "NHP 100",
                        RowName::new(parts()),
                    )
                    .marked([1..3, 0..9])
                    .word(RowWord::Due("expired".into()))
                    .compact(compact);
                    let row = match second {
                        Some(second) => row.second(second),
                        None => row,
                    };
                    div().w(px(304.)).child(row).into_any_element()
                });
                assert!(cx.debug_bounds("fp-entry-row").is_some());
            }
        }
    }

    /// Nothing a row says pushes something else out of it: a long name of a
    /// vault leaves half of its line to the user, a long name in a compact
    /// row leaves room for what is behind it, and each fades with a tooltip.
    #[gpui::test]
    fn every_word_of_a_row_keeps_its_room(cx: &mut TestAppContext) {
        const VAULT: &str = "Gemeinschaftstresor Hauptverwaltung Nord";
        const NAME: &str = "Musterhandel Verwaltungsgesellschaft mbH und Co. KG";
        for (compact, name) in [(false, NAME), (true, NAME), (true, "NHP")] {
            let cx = probe::window(cx, move |_, _| {
                let sid = Sid::parse("NHP").expect("a system id");
                let named = RowName::new(parts());
                let row = EntryRow::new("row", EntryTile::monogram(&sid), name, named)
                    .second("nathalie.weissenberger@nordhafen.example")
                    .role("Qualitätssicherungssystem", false)
                    .word(RowWord::Vault(VaultMark::own(), VAULT.into()))
                    .compact(compact);
                div().w(px(300.)).child(row).into_any_element()
            });
            let row = cx.debug_bounds("fp-entry-row").expect("the row");
            for part in ["fp-entry-role", "fp-entry-word"] {
                let place = cx.debug_bounds(part).expect(part);
                assert!(place.right() <= row.right(), "{part}, compact {compact}");
                assert!(place.size.width > px(30.), "{part}, compact {compact}");
            }
            let word = cx.debug_bounds("fp-entry-word").expect("the word");
            let at = gpui::point(word.right() - px(12.), word.center().y);
            assert!(heard::tooltip_at(cx, at).is_some(), "compact {compact}");
            if compact {
                let second = cx.debug_bounds("fp-entry-second").expect("the user");
                assert!(second.size.width > px(10.), "{name}: {second:?}");
                assert!(second.right() <= word.left(), "{name}: {second:?}");
            } else {
                // The user has the other half of the line.
                let user = gpui::point(word.left() - px(20.), word.center().y);
                assert!(heard::tooltip_at(cx, user).is_some());
            }
        }
    }

    /// What a row says about an entry without a user stands beside the name,
    /// in the middle of the row, as long as the whole name has room there.
    #[gpui::test]
    fn a_word_alone_stands_beside_the_name(cx: &mut TestAppContext) {
        let lines = |cx: &mut TestAppContext, width: f32, name: &'static str| {
            let cx = probe::window(cx, move |window, _| {
                window.set_rem_size(px(TEXT_SIZE_STANDARD));
                let named = RowName::new(RowParts::new("", name));
                let row = EntryRow::new("row", EntryTile::new(FpIcon::Key), name, named)
                    .word(RowWord::Due("expired".into()));
                div().w(px(width)).child(row).into_any_element()
            });
            let of = |cx: &mut gpui::VisualTestContext, part| cx.debug_bounds(part).expect(part);
            let (row, first, word) = (
                of(cx, "fp-entry-row"),
                of(cx, "fp-entry-name"),
                of(cx, "fp-entry-word"),
            );
            assert_eq!(word.right(), row.right() - px(8.), "{width}: {word:?}");
            let above = row.center().y - first.center().y;
            let below = word.center().y - row.center().y;
            assert!((above - below).abs() < px(1.), "{width}: {above} {below}");
            if above >= px(1.) {
                return false;
            }
            assert!(first.right() + px(8.) <= word.left(), "{width}: beside it");
            // In tests a letter is as wide as 0.6 of the size.
            let whole = px(name.len() as f32 * 0.6 * TextStyle::RowTitle.size());
            assert!(first.size.width >= whole, "{width}: the whole name");
            true
        };
        assert!(lines(cx, 300., "Passport"));
        assert!(!lines(cx, 130., "Passport"));
        assert!(!lines(cx, 300., "Membership of the allotment garden club"));
    }

    /// In a compact row without a name the user starts where the name would.
    #[gpui::test]
    fn an_empty_name_takes_no_room(cx: &mut TestAppContext) {
        let starts = ["", "NHP"].map(|name| {
            let cx = probe::window(cx, move |_, _| {
                let sid = Sid::parse("NHP").expect("a system id");
                let named = RowName::new(parts());
                let row = EntryRow::new("row", EntryTile::monogram(&sid), name, named)
                    .second("N.WEISS")
                    .compact(true);
                div().w(px(300.)).child(row).into_any_element()
            });
            let part = if name.is_empty() {
                "fp-entry-second"
            } else {
                "fp-entry-name"
            };
            cx.debug_bounds(part).expect(part).left()
        });
        assert_eq!(starts[0], starts[1]);
    }

    /// The ring of the arrow keys lies inside the edge of the row, and the
    /// row is no stop for Tab: the list is.
    /// The word that comes up under the pointer covers what the row says in
    /// its place, on both lines, and does not stand on top of it.
    #[gpui::test]
    fn the_word_under_the_pointer_covers_what_is_there(cx: &mut TestAppContext) {
        let cx = probe::window(cx, |_, _| {
            div()
                .w(u(200.))
                .child(row("a").second("somebody@somewhere.example").opens("Open"))
                .into_any_element()
        });
        let row = cx.debug_bounds("fp-entry-row").expect("the row");
        let word = cx.debug_bounds("fp-entry-opens-word").expect("the word");
        assert_eq!((word.top(), word.bottom()), (row.top(), row.bottom()));
        let faded = cx.debug_bounds("fp-entry-opens").expect("its fade");
        assert!(faded.left() < word.left(), "what is before it fades");
    }

    #[gpui::test]
    fn the_ring_lies_inside_and_the_row_is_no_stop(cx: &mut TestAppContext) {
        let cx = probe::window(cx, |_, _| {
            div()
                .w(px(304.))
                .child(row("a").selected(true).ringed(true))
                .into_any_element()
        });
        let bounds = cx.debug_bounds("fp-entry-row").expect("the row");
        let unit = cx.update(|window, _| u(1.).to_pixels(window.rem_size()));
        assert!((bounds.size.height - unit * ENTRY_ROW.0).abs() < px(1.));
        assert_eq!(cx.debug_bounds("fp-focus-ring-inside"), Some(bounds));
        cx.update(|window, cx| window.focus_next(cx));
        assert!(cx.update(|window, cx| window.focused(cx)).is_none());
    }

    #[gpui::test]
    fn a_click_reaches_the_row_it_hits(cx: &mut TestAppContext) {
        let log: Rc<RefCell<Vec<&str>>> = Rc::default();
        let noted = log.clone();
        let cx = probe::window(cx, move |_, _| {
            let row = |id: &'static str| {
                let log = noted.clone();
                row(id).on_click(move |_, _, _| log.borrow_mut().push(id))
            };
            div()
                .w(px(304.))
                .child(row("a").compact(true))
                .child(row("b"))
                .into_any_element()
        });
        let last = cx.debug_bounds("fp-entry-row").expect("the last row");
        cx.simulate_click(last.center(), Modifiers::default());
        assert_eq!(*log.borrow(), ["b"]);
    }
}
