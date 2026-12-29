//! The list row: one entry, the same in the quick panel, the command
//! palette and the main window's list.
//!
//! A row shows the type tile, the title with at most one chip, a second
//! line with the customer, the client and the user, and at its end the role
//! of an SAP system as a word and the vault badge. In the panel it also shows
//! the keys that select it, ⌘1 to ⌘9, and a ghost button with its verb while
//! it is selected or under the pointer.
//!
//! For VoiceOver a row is one node, an option in a list box, with its place
//! in the list, whether it is selected, and a name that puts what the row
//! shows into words: [`RowParts::accessible_name`]. The tile, the chip, the
//! role, the badge and the texts write no node of their own: none of them gets an
//! element id or a role, and the texts are plain strings, not GPUI text
//! with an id. The tests render the parts and read the source for the
//! calls that would give one of them a node; only a device session shows
//! the tree VoiceOver gets. The ghost button is a button inside the option.
//!
//! The row draws the selection it is given and never changes it. The
//! pointer over a row changes its color and shows its verb, nothing else; a
//! click goes to the handler the list gives it.
//!
//! The selection is a surface and has no outline: soft copper while the list
//! has the keyboard, neutral while it does not. The focus ring belongs to the
//! element that has the focus, which is the search field above the list, so
//! one view never shows two rings. Only with increased contrast does the
//! selected row get an edge, since a surface alone is too faint there.
//!
//! Right after a copy the row takes a stronger copper for a moment
//! ([`Row::copied`]). The color switches there and back; nothing fades and
//! nothing moves, so it is shown after a key press and with Reduce Motion
//! too. The caller keeps the time, `motion::HOLD_COPY_FLASH`.
//!
//! The selected row of the list that has the keys tells GPUI that it is the
//! active descendant, the element VoiceOver treats as focused while keyboard
//! focus stays where it is. GPUI honours that only while an ancestor of the
//! row holds focus, which is what the search group around the search field
//! and the result list is for (`search_group.rs`); without one the claim has
//! no effect. While another list has the keys, as the action list does over
//! the results, the row makes no claim, so that never two elements do.

use std::rc::Rc;

use gpui::{
    App, ClickEvent, Div, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, Role, SharedString, Stateful, StatefulInteractiveElement as _,
    Styled as _, Window, accesskit, div, prelude::FluentBuilder as _, px, relative,
};

use super::button::{ClickHandler, voiceover_press};
use super::fitted_text::{FittedText, GivesWay};
use super::keycap::{keys_text, parse_keys};
use super::{AccessibilityId, Button, Chip, Tile, VaultBadge};
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::aid::AidAction as _;
use crate::ui::ds::tokens::{ColorSet, dimension};
use crate::ui::ds::typography::{TextStyle, TextStyled as _, tabular_figures, u};

/// Between the parts of a row's name. A comma reads the same in every
/// language the app speaks.
const NAME_SEPARATOR: &str = ", ";

/// Between the parts of the second line.
const LINE_SEPARATOR: &str = " · ";

/// How much of a one-line row the title may take while a second line stands
/// next to it.
const TITLE_SHARE: f32 = 0.75;

/// How much sooner than the title the second line of a one-line row shrinks.
/// So large that the title loses less than a thousandth of a pixel while the
/// second line has room to give: a title short of its width by any more could
/// lose its last character.
const GIVES_WAY: f32 = 1_000_000.;

/// What a row says about its entry, each part in the words VoiceOver reads:
/// from a text key through `tr!`, or from the entry itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RowParts {
    kind_word: SharedString,
    title: SharedString,
    role_word: Option<SharedString>,
    apart: Option<SharedString>,
    customer: Option<SharedString>,
    client: Option<SharedString>,
    user: Option<SharedString>,
    vault: Option<SharedString>,
}

impl RowParts {
    /// `kind_word` is the entry's kind as a word, such as
    /// `tr!("glossary.type.sap_system")`, and `title` is the entry's title,
    /// which the row shows.
    pub fn new(kind_word: impl Into<SharedString>, title: impl Into<SharedString>) -> Self {
        Self {
            kind_word: kind_word.into(),
            title: title.into(),
            ..Self::default()
        }
    }

    /// The system's role as a word, such as "Production system". The row
    /// takes the word as it comes and changes nothing about it, so the
    /// caller passes the word, not the letters of a chip such as "PRD".
    pub fn role_word(mut self, word: impl Into<SharedString>) -> Self {
        self.role_word = Some(word.into());
        self
    }

    pub fn customer(mut self, customer: impl Into<SharedString>) -> Self {
        self.customer = Some(customer.into());
        self
    }

    /// The client as it is read and shown, such as "Client 100".
    pub fn client(mut self, client: impl Into<SharedString>) -> Self {
        self.client = Some(client.into());
        self
    }

    pub fn user(mut self, user: impl Into<SharedString>) -> Self {
        self.user = Some(user.into());
        self
    }

    /// What tells the entry from another one whose row would read the same,
    /// such as the folder it is in. It begins the second line, where a long
    /// user name cannot push it out of the row.
    pub fn apart(mut self, apart: impl Into<SharedString>) -> Self {
        self.apart = Some(apart.into());
        self
    }

    /// The vault's name, such as "Team Beratung".
    pub fn vault(mut self, vault: impl Into<SharedString>) -> Self {
        self.vault = Some(vault.into());
        self
    }

    /// The name VoiceOver reads for the entry: the kind and the title, then
    /// the role, what tells it from a row like it, the customer, the client,
    /// the user and the vault, each after a comma, as in "SAP system NHP 100,
    /// Production system, Nordhafen AG, Client 100, N.WEISS, Team Beratung".
    /// A part that is
    /// missing or empty is left out, without a placeholder and without an
    /// empty comma.
    ///
    /// The row's node takes this name, and any other element that stands
    /// for an entry can take it too.
    pub fn accessible_name(&self) -> SharedString {
        let head = words([&self.kind_word, &self.title]).join(" ");
        let rest = [
            &self.role_word,
            &self.apart,
            &self.customer,
            &self.client,
            &self.user,
            &self.vault,
        ];
        let mut parts = words(rest.into_iter().flatten());
        if !head.is_empty() {
            parts.insert(0, head);
        }
        parts.join(NAME_SEPARATOR).into()
    }

    /// The second line, the customer, the client and the user between
    /// middle dots; a row of one line has room for the customer and the
    /// user. What tells the entry from one like it begins either. A user
    /// name that is an address loses its end and keeps the person. `None` when
    /// there is nothing to show.
    fn second_line(&self, density: RowDensity) -> Option<FittedText> {
        let before = if density.two_lines() {
            vec![&self.apart, &self.customer, &self.client]
        } else {
            vec![&self.apart, &self.customer]
        };
        let mut line = words(before.into_iter().flatten());
        let user = words(&self.user).pop();
        line.extend(user.clone());
        let line = line.join(LINE_SEPARATOR);
        let address = user.and_then(|user| GivesWay::user(&user, line.len() - user.len()));
        (!line.is_empty()).then(|| FittedText::new(line, address))
    }
}

/// The parts that hold a word, trimmed.
fn words<'a>(parts: impl IntoIterator<Item = &'a SharedString>) -> Vec<String> {
    parts
        .into_iter()
        .map(|part| part.trim())
        .filter(|part| !part.is_empty())
        .map(str::to_string)
        .collect()
}

/// How tall a row is, and whether its second line has a line of its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RowDensity {
    /// 44 points, two lines, in the main window's list.
    #[default]
    Comfortable44,
    /// 28 points, one line and the glyph without its tile, in the main
    /// window's list.
    Compact28,
    /// 48 points, two lines, in the quick panel. The panel has no other row.
    Panel48,
}

impl RowDensity {
    /// Every density, the panel's row first.
    pub const ALL: [RowDensity; 3] = [Self::Panel48, Self::Comfortable44, Self::Compact28];

    /// The height in points at text size 13.
    pub fn height(self) -> f32 {
        match self {
            Self::Comfortable44 => dimension::HEIGHT_ROW,
            Self::Compact28 => dimension::HEIGHT_ROW_COMPACT,
            Self::Panel48 => dimension::HEIGHT_ROW_PANEL,
        }
    }

    fn two_lines(self) -> bool {
        matches!(self, Self::Comfortable44 | Self::Panel48)
    }
}

/// One entry in a list.
#[derive(IntoElement)]
pub struct Row {
    id: ElementId,
    index: usize,
    count: usize,
    parts: RowParts,
    tile: Tile,
    chip: Option<Chip>,
    role: Option<(SharedString, bool)>,
    badge: Option<VaultBadge>,
    selected: bool,
    focused: bool,
    copied: bool,
    shortcut_index: Option<u8>,
    description: Option<SharedString>,
    density: RowDensity,
    discreet: bool,
    verb: Option<Button>,
    on_click: Option<ClickHandler>,
    accessibility_id: Option<AccessibilityId>,
}

impl Row {
    /// The row at `index`, counted from 0, in a list of `count` rows. The
    /// tile and the badge are the ones of the entry's kind and vault; they
    /// write no node, since `parts` puts what they show into the row's
    /// name.
    pub fn new(
        id: impl Into<ElementId>,
        index: usize,
        count: usize,
        parts: RowParts,
        tile: Tile,
        badge: impl Into<Option<VaultBadge>>,
    ) -> Self {
        debug_assert!(index < count, "row {index} in a list of {count}");
        Self {
            id: id.into(),
            index,
            count,
            parts,
            tile,
            chip: None,
            role: None,
            badge: badge.into(),
            selected: false,
            focused: true,
            copied: false,
            shortcut_index: None,
            description: None,
            density: RowDensity::default(),
            discreet: false,
            verb: None,
            on_click: None,
            accessibility_id: None,
        }
    }

    /// The chip after the title, at most one per row.
    pub fn chip(mut self, chip: Chip) -> Self {
        self.chip = Some(chip);
        self
    }

    /// The role of an SAP system as a word, such as "Quality", at the end of
    /// the row before its keys, where the words of all rows stand under one
    /// another. It is in ochre for a `production` system and quiet for any
    /// other.
    pub fn role_mark(mut self, word: impl Into<SharedString>, production: bool) -> Self {
        self.role = Some((word.into(), production));
        self
    }

    /// Whether this is the selected row. The list sets it; nothing in the
    /// row changes it.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Whether the list has focus, such as while the panel's search field
    /// holds it, which is the default. A selected row without it takes
    /// `row_selected_unfocused_bg`.
    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    /// Whether a value of this entry was copied just now, for as long as
    /// `motion::HOLD_COPY_FLASH`. Only colors change: that of the row, and
    /// its words are all in `text_primary`, since the quieter ones do not
    /// reach 4.5 to 1 on it.
    pub fn copied(mut self, copied: bool) -> Self {
        self.copied = copied;
        self
    }

    /// The number that selects the row with ⌘, 1 to 9. The row shows the
    /// keys and puts them into `aria_keyshortcuts`; the panel binds them.
    pub fn shortcut_index(mut self, number: u8) -> Self {
        debug_assert!((1..=9).contains(&number), "⌘{number} selects no row");
        self.shortcut_index = Some(number);
        self
    }

    /// What VoiceOver reads after the name, such as the action bar's
    /// sentence on the selected row.
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn density(mut self, density: RowDensity) -> Self {
        self.density = density;
        self
    }

    /// A discreet row has no second line, so the customer and the user stay
    /// off the screen.
    pub fn discreet(mut self, discreet: bool) -> Self {
        self.discreet = discreet;
        self
    }

    /// A ghost button with the row's verb, shown while the row is selected
    /// or under the pointer.
    pub fn verb(mut self, verb: Button) -> Self {
        self.verb = Some(verb);
        self
    }

    /// Runs for a click on the row and for VoiceOver's press. The result
    /// list sets it, [`super::ResultList::on_pick`].
    pub(super) fn on_click(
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

    /// Puts the row at `index` in a list of `count` rows and says whether
    /// it is the selected one. The result list calls it for every row it
    /// draws, so the place, the size of the list and the selection are the
    /// list's, whatever the row was built with.
    pub(super) fn in_list(mut self, index: usize, count: usize, selected: bool) -> Self {
        debug_assert!(index < count, "row {index} in a list of {count}");
        self.index = index;
        self.count = count;
        self.selected = selected;
        self
    }

    /// Whether the row tells GPUI that it is the active descendant: the
    /// selected row does while its list has the keys.
    pub(super) fn claims_active_descendant(&self) -> bool {
        self.selected && self.focused
    }
}

/// The title, in `Headline` on the selected row and in `RowTitle` on the
/// others, cut off at its end where it runs out of room.
fn title(text: SharedString, selected: bool, colors: &ColorSet) -> Div {
    div()
        .debug_selector(|| "fp-row-title".into())
        .min_w(px(0.))
        .truncate()
        .text_style(if selected {
            TextStyle::Headline
        } else {
            TextStyle::RowTitle
        })
        .text_color(colors.text_primary.hsla)
        .child(text)
}

/// The second line, in `Callout`: `text_primary` on a row with a color, one
/// that is selected or was just copied from, and `text_secondary` on the
/// others.
fn second_line(text: FittedText, colored: bool, colors: &ColorSet) -> Div {
    let color = if colored {
        colors.text_primary
    } else {
        colors.text_secondary
    };
    div()
        .debug_selector(|| "fp-row-second-line".into())
        .min_w(px(0.))
        .text_style(TextStyle::Callout)
        .text_color(color.hsla)
        .child(text)
}

/// The role of a system, in the `Callout` of the second line. That it is a
/// production system says the word, not the color alone, and ochre is hard to
/// read on the color of a copy.
fn role_mark(
    word: SharedString,
    production: bool,
    selected: bool,
    copied: bool,
    colors: &ColorSet,
) -> Div {
    let color = if production && !copied {
        colors.prd_chip_text
    } else if selected || copied {
        colors.text_primary
    } else {
        colors.text_secondary
    };
    div()
        .debug_selector(|| "fp-row-role".into())
        .flex_none()
        .whitespace_nowrap()
        .text_style(TextStyle::Callout)
        .text_color(color.hsla)
        .ends_at_edge()
        .child(word)
}

/// The surface of a row: none, `flash_copy_bg` right after a copy,
/// `row_selected_bg` when selected while the list has focus,
/// `row_selected_unfocused_bg` when selected without it.
fn surface(selected: bool, focused: bool, copied: bool, colors: &ColorSet) -> Option<Hsla> {
    if copied {
        return Some(colors.flash_copy_bg.hsla);
    }
    if !selected {
        return None;
    }
    let surface = if focused {
        colors.row_selected_bg
    } else {
        colors.row_selected_unfocused_bg
    };
    Some(surface.hsla)
}

/// The keys that select a row, as a hint in `Caption` and `text_tertiary`.
fn keys_hint(keys: SharedString, copied: bool, colors: &ColorSet) -> Div {
    let color = if copied {
        colors.text_primary
    } else {
        colors.text_tertiary
    };
    div()
        .debug_selector(|| "fp-row-keys".into())
        .flex_none()
        .text_style(TextStyle::Caption)
        .font_features(tabular_figures())
        .text_color(color.hsla)
        .ends_at_edge()
        .child(keys)
}

/// What a row draws inside its node, each part as the row builds it: the
/// tile, the title, the chip, the second line, the role, the vault badge, the
/// keys that select the row, and the verb while it shows. None of them but the verb has
/// an element id or a role, so GPUI writes no node for them and the row's
/// name says what they show; the verb is a button inside the option. The
/// title, the second line and the keys are plain `Div`s: GPUI gives a role
/// only to a `Stateful<Div>`, so a role on one of them, and with it a node,
/// does not compile. An id set through `interactivity()` does, and the render
/// test finds it. A text with an id inside one, which GPUI writes as a label,
/// compiles too, so a test reads this file for the calls that build one.
struct Inside {
    tile: Tile,
    title: Div,
    chip: Option<Chip>,
    role: Option<Div>,
    second_line: Option<Div>,
    badge: Option<VaultBadge>,
    keys: Option<Div>,
    verb: Option<Button>,
}

impl Row {
    /// The keys that select the row, ⌘1 to ⌘9, as a Mac prints them.
    fn keys(&self) -> Option<SharedString> {
        self.shortcut_index
            .filter(|number| (1..=9).contains(number))
            .map(|number| keys_text(&parse_keys(&format!("cmd-{number}"))))
    }

    /// What the row draws inside its node. The verb shows while the row is
    /// selected or `pointer_over` it.
    fn inside(self, pointer_over: bool, colors: &ColorSet) -> Inside {
        let (selected, copied) = (self.selected, self.copied);
        let keys = self.keys().map(|keys| keys_hint(keys, copied, colors));
        let second = (!self.discreet)
            .then(|| self.parts.second_line(self.density))
            .flatten()
            .map(|text| second_line(text, selected || copied, colors));
        Inside {
            tile: self.tile.selected(selected).bare(!self.density.two_lines()),
            title: title(self.parts.title, selected, colors),
            chip: self.chip.map(|chip| chip.on_selection(selected)),
            role: self
                .role
                .map(|(word, production)| role_mark(word, production, selected, copied, colors)),
            second_line: second,
            badge: self.badge,
            keys,
            verb: self.verb.filter(|_| selected || pointer_over),
        }
    }
}

/// Puts what a row draws inside its node in its place: the tile, then the
/// title with the chip and the second line, on two lines or on one, then
/// the role, the badge, the keys and the verb.
fn lay_out(row: Stateful<Div>, inside: Inside, density: RowDensity) -> Stateful<Div> {
    let title_line = div()
        .flex()
        .items_center()
        .gap(u(dimension::SPACE_6))
        .min_w(px(0.))
        // As high as a chip, so the second line stands at the same height in
        // a row without one.
        .min_h(u(dimension::HEIGHT_CHIP))
        .child(inside.title);
    let text = if density.two_lines() {
        div()
            .flex()
            .flex_col()
            .justify_center()
            .flex_1()
            .min_w(px(0.))
            // The panel's row has the room to set its two lines apart.
            .when(density == RowDensity::Panel48, |text| {
                text.gap(u(dimension::SPACE_2))
            })
            .child(title_line.children(inside.chip))
            .children(inside.second_line)
    } else {
        div()
            .flex()
            .items_center()
            .gap(u(dimension::SPACE_8))
            .flex_1()
            .min_w(px(0.))
            // The second line gives way first: in a title such as "NHP 100"
            // the client number stands at the end. Only when it has nothing
            // left to give does the title get shorter, never the chip.
            .child(title_line.when(inside.second_line.is_some(), |line| {
                line.max_w(relative(TITLE_SHARE))
            }))
            .children(inside.second_line.map(|mut line| {
                line.style().flex_shrink = Some(GIVES_WAY);
                line
            }))
            .children(inside.chip.map(|chip| div().flex_none().child(chip)))
    };
    row.child(inside.tile)
        .child(text)
        .children(inside.role)
        .children(inside.badge)
        .children(inside.keys)
        .children(inside.verb.map(|verb| {
            div()
                .debug_selector(|| "fp-row-verb".into())
                .flex_none()
                .child(verb)
        }))
}

impl RenderOnce for Row {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        // Whether the pointer is over the row. It shows the verb and
        // nothing else; the selection stays the one the list gave.
        let hovered = window.use_keyed_state((self.id.clone(), "hovered"), cx, |_, _| false);
        let pointer_over = *hovered.read(cx);
        let selected = self.selected;

        let row = div()
            .id(self.id.clone())
            .role(Role::ListBoxOption)
            .aria_label(self.parts.accessible_name())
            .aria_selected(selected)
            .aria_position_in_set(self.index + 1)
            .aria_size_of_set(self.count)
            .when_some(self.description.clone(), |this, text| {
                this.aria_description(text)
            })
            .when_some(self.keys(), |this, keys| this.aria_keyshortcuts(keys))
            .when(self.claims_active_descendant(), |this| {
                this.aria_active_descendant()
            })
            .when_some(self.on_click.clone(), |this, handler| {
                this.on_aid_action(accesskit::Action::Click, voiceover_press(handler.clone()))
                    .on_click(move |event, window, cx| handler(event, window, cx))
            })
            .on_hover(move |over, _, cx| {
                hovered.update(cx, |state, cx| {
                    if *state != *over {
                        *state = *over;
                        cx.notify();
                    }
                });
            })
            .debug_selector(|| "fp-row".into())
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(dimension::SPACE_8))
            .w_full()
            .h(u(self.density.height()))
            .px(u(dimension::SPACE_8))
            .rounded(px(dimension::RADIUS_MD))
            .map(
                |this| match surface(selected, self.focused, self.copied, colors) {
                    Some(surface) => this.bg(surface),
                    None => {
                        let hover = colors.bg_hover.hsla;
                        this.hover(move |style| style.bg(hover))
                    }
                },
            );
        let row = match &self.accessibility_id {
            Some(id) => id.apply(row),
            None => row,
        };
        let density = self.density;
        // The color of the edge is transparent but for increased contrast.
        let edge = colors.row_selected_border.hsla;
        let edge = (selected && !edge.is_transparent()).then(|| {
            div()
                .debug_selector(|| "fp-row-edge".into())
                .absolute()
                .inset_0()
                .border_1()
                .border_color(edge)
                .rounded(px(dimension::RADIUS_MD))
        });
        lay_out(row, self.inside(pointer_over, colors), density).children(edge)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui::{
        AbsoluteLength, Bounds, Modifiers, Pixels, Rgba, Styled, TestAppContext, VisualTestContext,
        accesskit, point,
    };
    use gpui_component::IconName;

    use super::super::{ChipTone, probe};
    use super::*;
    use crate::ui::ds::tokens::Mode;
    use crate::ui::ds::tokens::contrast::{over, ratio};

    fn text(value: &'static str) -> SharedString {
        SharedString::new_static(value)
    }

    /// The example of the naming rule, in English.
    fn nhp() -> RowParts {
        RowParts::new(text("SAP system"), text("NHP 100"))
            .role_word(text("Production system"))
            .customer(text("Nordhafen AG"))
            .client(text("Client 100"))
            .user(text("N.WEISS"))
            .vault(text("Team Beratung"))
    }

    /// A neutral chip has the surface of the tile on a selected row, and its
    /// own on any other: the row tells it which of the two it is on.
    #[gpui::test]
    fn the_chip_knows_whether_its_row_is_selected(cx: &mut TestAppContext) {
        for selected in [false, true] {
            let cx = probe::window(cx, move |_, _| {
                Row::new("row", 0, 1, nhp(), Tile::new(IconName::Globe), None)
                    .chip(Chip::new(ChipTone::Neutral, text("QAS")))
                    .selected(selected)
                    .into_any_element()
            });
            let chip = cx.debug_bounds("fp-chip").expect("the chip");
            let (painted, own, on_selection) = cx.update(|window, cx| {
                let scale = window.scale_factor();
                let painted: Vec<_> = window
                    .painted_quads()
                    .into_iter()
                    .filter(|quad| quad.bounds.map(|side| gpui::px(side.0 / scale)) == chip)
                    .filter_map(|quad| quad.background.as_solid())
                    .collect();
                let colors = cx.ds().colors;
                (
                    painted,
                    colors.chip_neutral_bg.hsla,
                    colors.tile_selected_bg.hsla,
                )
            });
            assert_ne!(own, on_selection, "the test needs two surfaces");
            let expected = if selected { on_selection } else { own };
            assert!(painted.contains(&expected), "{selected}: {painted:?}");
        }
    }

    const NHP_NAME: &str =
        "SAP system NHP 100, Production system, Nordhafen AG, Client 100, N.WEISS, Team Beratung";

    fn row(index: usize, count: usize) -> Row {
        row_of(nhp(), index, count)
    }

    /// The row of `parts`, with a production chip that says "PRD".
    fn row_of(parts: RowParts, index: usize, count: usize) -> Row {
        Row::new(
            ("row", index),
            index,
            count,
            parts,
            Tile::new(IconName::Globe),
            VaultBadge::team(text("B"), crate::ui::ds::tokens::LIGHT.team_teal.hsla),
        )
        .chip(Chip::new(ChipTone::Production, text("PRD")))
    }

    /// The node the row writes, and its element id.
    fn row_node(
        cx: &mut TestAppContext,
        build: impl Fn() -> Row + 'static,
    ) -> (Option<Role>, accesskit::Node, Option<ElementId>) {
        probe::in_frame(cx, move |window, cx| {
            let element = RenderOnce::render(build(), window, cx).into_element();
            let (role, node) = probe::node_of(&element);
            (role, node, probe::element_id(element))
        })
    }

    fn near(a: Bounds<Pixels>, b: Bounds<Pixels>) -> bool {
        [
            (a.left(), b.left()),
            (a.top(), b.top()),
            (a.right(), b.right()),
            (a.bottom(), b.bottom()),
        ]
        .into_iter()
        .all(|(x, y)| (x - y).abs() <= px(1.))
    }

    /// The surface painted in the bounds of the element marked `selector`.
    fn surface_of(cx: &mut VisualTestContext, selector: &'static str) -> Option<Hsla> {
        let bounds = cx.debug_bounds(selector).expect(selector);
        cx.update(|window, _| {
            let scale = window.scale_factor();
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| near(quad.bounds.map(|value| px(value.0 / scale)), bounds))
                .filter_map(|quad| quad.background.as_solid())
                .find(|color| !color.is_transparent())
        })
    }

    /// A window that draws `build`'s row and keeps the node of every row it
    /// drew, read from the element it drew.
    fn drawn_rows(
        cx: &mut TestAppContext,
        build: impl Fn() -> Row + 'static,
    ) -> (&mut VisualTestContext, Rc<RefCell<Vec<accesskit::Node>>>) {
        let nodes = Rc::new(RefCell::new(Vec::new()));
        let seen = nodes.clone();
        let cx = probe::window(cx, move |window, cx| {
            let element = RenderOnce::render(build(), window, cx).into_element();
            seen.borrow_mut().push(probe::node_of(&element).1);
            element.into_any_element()
        });
        (cx, nodes)
    }

    fn redraw(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    /// Below the rows, which the windows draw at their top. A test window
    /// starts with the pointer at its corner, over the first row.
    fn below_the_rows() -> gpui::Point<Pixels> {
        point(px(1.), px(400.))
    }

    /// Moves the pointer off the rows and draws the window again.
    fn pointer_away(cx: &mut VisualTestContext) {
        cx.simulate_mouse_move(below_the_rows(), None, Modifiers::default());
        redraw(cx);
    }

    /// A row is an option in a list box: its node has the role, the name
    /// from its parts, its place in the list counted from 1, the size of
    /// the list, whether it is selected, and the ⌘ number that selects it.
    /// The selected row says it is selected while its list has no focus
    /// too.
    #[gpui::test]
    fn a_row_is_a_list_box_option_with_its_place_in_the_set(cx: &mut TestAppContext) {
        let (role, node, id) = row_node(cx, || row(2, 7).selected(true).shortcut_index(3));
        assert_eq!(role, Some(Role::ListBoxOption));
        assert_eq!(
            id,
            Some(ElementId::from(("row", 2usize))),
            "an id, so it reaches the tree"
        );
        assert_eq!(node.label(), Some(NHP_NAME));
        assert_eq!(node.position_in_set(), Some(3), "counted from 1");
        assert_eq!(node.size_of_set(), Some(7));
        assert_eq!(node.is_selected(), Some(true));
        assert_eq!(node.keyboard_shortcut(), Some("⌘3"));

        let (_, node, _) = row_node(cx, || row(2, 7).selected(true).focused(false));
        assert_eq!(
            node.is_selected(),
            Some(true),
            "selected while the list has no focus"
        );

        let (_, node, _) = row_node(cx, || row(0, 1));
        assert_eq!(node.position_in_set(), Some(1));
        assert_eq!(node.size_of_set(), Some(1));
        assert_eq!(node.is_selected(), Some(false), "not selected says so");
        assert_eq!(node.keyboard_shortcut(), None, "no keys without a number");

        let (_, node, _) = row_node(cx, || row(0, 1).focused(false));
        assert_eq!(node.is_selected(), Some(false));
    }

    /// Each part of `inside`, with the role and the element id of the
    /// element it renders to. GPUI writes a node only for an element with
    /// both.
    fn nodes_inside(
        inside: Inside,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<(&'static str, Option<Role>, Option<ElementId>)> {
        fn read(
            part: &'static str,
            element: impl IntoElement,
        ) -> (&'static str, Option<Role>, Option<ElementId>) {
            let element = element.into_element();
            (
                part,
                probe::node_of(&element).0,
                gpui::Element::id(&element),
            )
        }
        let mut nodes = vec![
            read("tile", RenderOnce::render(inside.tile, window, cx)),
            read("title", inside.title),
        ];
        if let Some(chip) = inside.chip {
            nodes.push(read("chip", RenderOnce::render(chip, window, cx)));
        }
        if let Some(line) = inside.second_line {
            nodes.push(read("second line", line));
        }
        if let Some(badge) = inside.badge {
            nodes.push(read("badge", RenderOnce::render(badge, window, cx)));
        }
        if let Some(keys) = inside.keys {
            nodes.push(read("keys", keys));
        }
        nodes
    }

    /// Inside a row the tile, the title, the chip, the second line, the
    /// vault badge and the keys have neither a role nor an element id, as
    /// the row builds them, selected or not and with each kind of badge,
    /// so GPUI writes no node for them: the row's name says what they show.
    /// This reads the element each part renders to; what the tile, the
    /// chip and the badge draw inside it is read in their source, by
    /// `the_tile_the_chip_and_the_badge_give_no_node_to_what_they_draw`.
    /// The verb is a button of its own, which the button's tests read.
    #[gpui::test]
    fn the_tile_the_chip_and_the_badge_write_no_node_in_a_row(cx: &mut TestAppContext) {
        let teal = crate::ui::ds::tokens::LIGHT.team_teal.hsla;
        let badges = [
            VaultBadge::Personal,
            VaultBadge::team(text("B"), teal),
            VaultBadge::other(text("K")),
        ];
        for badge in badges {
            for selected in [false, true] {
                let shown = badge.clone();
                let found = probe::in_frame(cx, move |window, cx| {
                    let inside = Row::new(
                        "row",
                        0,
                        2,
                        nhp(),
                        Tile::new(IconName::Globe),
                        shown.clone(),
                    )
                    .chip(Chip::new(ChipTone::Production, text("PRD")).glyph(IconName::Info))
                    .selected(selected)
                    .shortcut_index(1)
                    .verb(Button::ghost("sign-in", text("Sign in")))
                    .inside(true, cx.ds().colors);
                    nodes_inside(inside, window, cx)
                });
                let parts: Vec<&str> = found.iter().map(|(part, ..)| *part).collect();
                assert_eq!(
                    parts,
                    ["tile", "title", "chip", "second line", "badge", "keys"],
                    "every part is read"
                );
                for (part, role, id) in found {
                    assert_eq!(
                        (role, id),
                        (None, None),
                        "{badge:?}, selected: {selected}: the {part} writes a node"
                    );
                }
            }
        }
    }

    /// A node needs an element id and a role. `row.rs` has one call that
    /// gives an element an id and one that gives it a role, written as a
    /// method or through its trait, and both are on the row's own node, so
    /// neither the parts the test above reads nor the boxes that line them
    /// up get a role, and with it a node. An id set through `interactivity()`
    /// is no call this test looks for; on a part the test above finds it.
    /// `row.rs` calls none of `Text::new`, `text!`, `with_id` and
    /// `InteractiveText`, which build a text with an id that GPUI writes as
    /// a label, so the title, the second line and the keys stay plain text
    /// in the row's node, and it shows no part of the row on its own, which
    /// would give it a node inside the option. The source is read through
    /// `code_only`, so comments and these tests do not count. The test reads
    /// text, not the tree: such a call made by a macro or a function from
    /// another file or written through a renamed import, an element that
    /// reports a role through `a11y_role`, and a Kit control are past it.
    #[test]
    fn a_row_gives_an_id_and_a_role_to_its_own_node_only() {
        let mut wrong = Vec::new();
        for (call, allowed) in [
            ("id(", 1),
            ("role(", 1),
            ("Text::new(", 0),
            ("text!(", 0),
            ("with_id(", 0),
            ("InteractiveText", 0),
            ("standalone(", 0),
            ("Standalone", 0),
        ] {
            let found = probe::calls_in("row.rs", call);
            if found.len() != allowed {
                wrong.push(format!("{call} in row.rs, {allowed} allowed: {found:#?}"));
            }
        }
        assert!(
            wrong.is_empty(),
            "a row writes one node, its own:\n{}",
            wrong.join("\n")
        );
    }

    /// What the tile, the chip and the badge draw inside the element the
    /// tests above read gets no node either, so the tile's glyph, the
    /// chip's text and the badge's initial stay out of the tree inside a
    /// row. Their files give no element an id or a role, in either way of
    /// writing the call, build no text with an id, which GPUI writes as a
    /// label, and build one `Standalone` each, in the constructor of the
    /// part on its own, which nothing in the file calls. The files are read
    /// through `code_only`, so comments and their tests do not count.
    #[test]
    fn the_tile_the_chip_and_the_badge_give_no_node_to_what_they_draw() {
        let mut wrong = Vec::new();
        // The icon in a tile has no form on its own.
        for (file, alone) in [
            ("tile.rs", 1),
            ("chip.rs", 1),
            ("vault_badge.rs", 1),
            ("custom_icon.rs", 0),
        ] {
            for (call, allowed) in [
                ("id(", 0),
                ("role(", 0),
                ("Text::new(", 0),
                ("text!(", 0),
                ("with_id(", 0),
                ("InteractiveText", 0),
                ("Standalone::new(", alone),
                ("standalone(", alone),
            ] {
                let found = probe::calls_in(file, call);
                if found.len() != allowed {
                    wrong.push(format!("{call} in {file}, {allowed} allowed: {found:#?}"));
                }
            }
        }
        assert!(
            wrong.is_empty(),
            "the tile, the chip and the badge draw nothing with a node of its own:\n{}",
            wrong.join("\n")
        );
    }

    /// The naming rule: the kind and the title, then the role, the
    /// customer, the client, the user and the vault, after commas. A part
    /// that is missing or holds no word is left out without a trace.
    #[test]
    fn accessible_name_follows_the_naming_pattern() {
        let sap = || RowParts::new(text("SAP-System"), text("NHP 100"));
        for (parts, name) in [
            (
                sap()
                    .role_word(text("Produktivsystem"))
                    .customer(text("Nordhafen AG"))
                    .client(text("Mandant 100"))
                    .user(text("N.WEISS"))
                    .vault(text("Team Beratung")),
                "SAP-System NHP 100, Produktivsystem, Nordhafen AG, Mandant 100, N.WEISS, Team Beratung",
            ),
            (nhp(), NHP_NAME),
            (
                sap()
                    .customer(text("Nordhafen AG"))
                    .client(text("Mandant 100"))
                    .user(text("N.WEISS"))
                    .vault(text("Team Beratung")),
                "SAP-System NHP 100, Nordhafen AG, Mandant 100, N.WEISS, Team Beratung",
            ),
            (
                RowParts::new(text("Web login"), text("Salesforce"))
                    .user(text("petra.engel@example.com"))
                    .vault(text("Team Vertrieb")),
                "Web login Salesforce, petra.engel@example.com, Team Vertrieb",
            ),
            (
                RowParts::new(text("Note"), text("Door codes")),
                "Note Door codes",
            ),
            // Empty and blank parts are missing parts.
            (
                sap()
                    .role_word(text(""))
                    .customer(text("  "))
                    .client(text("Mandant 100"))
                    .user(text(""))
                    .vault(text(" Team Beratung ")),
                "SAP-System NHP 100, Mandant 100, Team Beratung",
            ),
            (
                RowParts::new(text("Note"), text("")).vault(text("Personal")),
                "Note, Personal",
            ),
            (
                RowParts::new(text(""), text("NHP 100")).user(text("N.WEISS")),
                "NHP 100, N.WEISS",
            ),
            (RowParts::new(text(""), text("")), ""),
        ] {
            assert_eq!(parts.accessible_name(), name);
        }
    }

    /// The row puts the role word into the name as the caller gives it and
    /// adds nothing of its own: not the letters on its chip, whatever the
    /// chip says. A row with a "PRD" chip reads the name its parts give,
    /// with a role word, without one and with a blank one, and nothing its
    /// node says spells "PRD".
    #[gpui::test]
    fn accessible_name_takes_the_role_word_as_given(cx: &mut TestAppContext) {
        for word in ["Production system", "Produktivsystem", "Production"] {
            let parts = RowParts::new(text("SAP system"), text("NHP 100")).role_word(word);
            assert_eq!(
                parts.accessible_name().to_string(),
                format!("SAP system NHP 100, {word}")
            );
        }
        let without_role = || {
            RowParts::new(text("SAP system"), text("NHP 100"))
                .customer(text("Nordhafen AG"))
                .client(text("Client 100"))
                .user(text("N.WEISS"))
                .vault(text("Team Beratung"))
        };
        for (case, parts) in [
            ("a role word", nhp()),
            ("no role word", without_role()),
            ("a blank role word", without_role().role_word(text("  "))),
        ] {
            let name = parts.accessible_name();
            let (_, node, _) = row_node(cx, move || row_of(parts.clone(), 0, 3).selected(true));
            assert_eq!(
                node.label(),
                Some(&*name),
                "{case}: the name is the parts' name"
            );
            for (part, said) in [
                ("label", node.label()),
                ("value", node.value()),
                ("description", node.description()),
            ] {
                assert!(
                    !said.is_some_and(|said| said.contains("PRD")),
                    "{case}: the {part} spells the chip's letters: {said:?}"
                );
            }
        }
    }

    /// The selected row tells GPUI that it is the active descendant while
    /// its list has the keys. Without them, while the action list over it has
    /// them, it does not, and neither does a row that is not selected. GPUI keeps the claim inside the element and acts on it only
    /// while accessibility is on, which the test platform never turns on,
    /// so the test reads the decision, `claims_active_descendant`, and the
    /// source: `row.rs` makes the claim once, on the row's own node, under
    /// that decision. The source is read through `code_only`; what that
    /// cannot see is the same as for the other scans of this file.
    #[test]
    fn the_selected_row_claims_to_be_the_active_descendant() {
        for selected in [false, true] {
            for focused in [false, true] {
                let row = row(0, 2).selected(selected).focused(focused);
                assert_eq!(
                    row.claims_active_descendant(),
                    selected && focused,
                    "selected: {selected}, focused: {focused}"
                );
            }
        }
        let claims = probe::calls_in("row.rs", "aria_active_descendant(");
        assert_eq!(claims.len(), 1, "one claim: {claims:#?}");
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui/ds/components/row.rs");
        let code = probe::code_only(&std::fs::read_to_string(path).expect("row.rs"));
        let call = ".when(self.claims_active_descendant(),";
        let at = code
            .find(call)
            .expect("the claim is made under the decision");
        let arguments = probe::call_arguments(&code, at + ".when".len());
        assert_eq!(arguments.len(), 2, "{arguments:?}");
        assert!(
            arguments[1].contains("aria_active_descendant()"),
            "the claim is what the decision does: {arguments:?}"
        );
    }

    /// The bar's sentence reaches VoiceOver as the row's description;
    /// without one the row has none.
    #[gpui::test]
    fn a_row_description_carries_the_bars_text(cx: &mut TestAppContext) {
        const BAR: &str = "Return: sign in to NHP, client 100, as N.WEISS. Command C: password.";
        let (_, node, _) = row_node(cx, || row(0, 2).selected(true).description(text(BAR)));
        assert_eq!(node.description(), Some(BAR));
        let (_, node, _) = row_node(cx, || row(1, 2));
        assert_eq!(node.description(), None);
    }

    /// The pointer over a row gives it `bg_hover` and shows its verb, and
    /// leaves the selection as it was: the node still says not selected,
    /// and neither the row nor its tile takes a color of the selection.
    /// When the pointer leaves, so do the color and the verb.
    #[gpui::test]
    fn hover_changes_the_color_not_the_selection(cx: &mut TestAppContext) {
        let (cx, nodes) = drawn_rows(cx, || {
            row(0, 2).verb(Button::ghost("sign-in", text("Sign in")))
        });
        let colors = cx.update(|_, cx| cx.ds().colors);
        pointer_away(cx);
        assert_eq!(surface_of(cx, "fp-row"), None, "no surface yet");
        assert_eq!(cx.debug_bounds("fp-row-verb"), None, "no verb yet");

        let over = cx.debug_bounds("fp-row").expect("the row").center();
        cx.simulate_mouse_move(over, None, Modifiers::default());
        redraw(cx);
        assert_eq!(
            surface_of(cx, "fp-row"),
            Some(colors.bg_hover.hsla),
            "the hover color"
        );
        assert!(cx.debug_bounds("fp-row-verb").is_some(), "the verb shows");
        assert_eq!(surface_of(cx, "fp-tile"), Some(colors.tile_bg.hsla));
        let node = nodes.borrow().last().cloned().expect("a drawn row");
        assert_eq!(node.is_selected(), Some(false), "hover selects nothing");

        pointer_away(cx);
        assert_eq!(surface_of(cx, "fp-row"), None, "the color goes");
        assert_eq!(cx.debug_bounds("fp-row-verb"), None, "and the verb");
        let node = nodes.borrow().last().cloned().expect("a drawn row");
        assert_eq!(node.is_selected(), Some(false));
    }

    /// The selected row sets its title in `Headline` and its second line in
    /// `text_primary`, the others in `RowTitle` and `text_secondary`. It
    /// takes `row_selected_bg`, or `row_selected_unfocused_bg` while the
    /// list has no focus, its tile `tile_selected_bg`, and it shows its
    /// verb without the pointer.
    #[gpui::test]
    fn a_selected_row_title_is_headline_the_others_row_title(cx: &mut TestAppContext) {
        let colors = &crate::ui::ds::tokens::LIGHT;
        for (selected, style, line) in [
            (true, TextStyle::Headline, colors.text_primary.hsla),
            (false, TextStyle::RowTitle, colors.text_secondary.hsla),
        ] {
            let mut heading = title(text("NHP 100"), selected, colors);
            let heading = Styled::text_style(&mut heading).clone();
            assert_eq!(
                heading.font_weight,
                Some(style.weight()),
                "selected: {selected}"
            );
            assert_eq!(
                heading.font_size,
                Some(AbsoluteLength::Rems(u(style.size()))),
                "selected: {selected}"
            );
            let line_of = FittedText::new(text("Nordhafen AG"), None);
            let mut second = second_line(line_of, selected, colors);
            let second = Styled::text_style(&mut second).clone();
            assert_eq!(second.color, Some(line), "selected: {selected}");
        }

        for (focused, expected) in [
            (true, colors.row_selected_bg.hsla),
            (false, colors.row_selected_unfocused_bg.hsla),
        ] {
            let cx = probe::window(cx, move |_, _| {
                row(0, 2)
                    .selected(true)
                    .focused(focused)
                    .verb(Button::ghost("sign-in", text("Sign in")))
                    .into_any_element()
            });
            assert_eq!(
                surface_of(cx, "fp-row"),
                Some(expected),
                "focused: {focused}"
            );
            assert_eq!(
                surface_of(cx, "fp-tile"),
                Some(colors.tile_selected_bg.hsla),
                "focused: {focused}"
            );
            assert!(cx.debug_bounds("fp-row-verb").is_some(), "the verb shows");
        }
        let cx = probe::window(cx, |_, _| row(1, 2).into_any_element());
        pointer_away(cx);
        assert_eq!(surface_of(cx, "fp-row"), None);
        assert_eq!(surface_of(cx, "fp-tile"), Some(colors.tile_bg.hsla));
    }

    /// Right after a copy the row has the color of the flash, selected or
    /// not, and it differs from the selection. Nothing about it is animated:
    /// neither the row nor the field card starts an animation.
    #[gpui::test]
    fn a_copy_changes_the_color_of_the_row_and_moves_nothing(cx: &mut TestAppContext) {
        let colors = &crate::ui::ds::tokens::LIGHT;
        assert_ne!(colors.flash_copy_bg.hsla, colors.row_selected_bg.hsla);
        for selected in [false, true] {
            let mut bounds = Vec::new();
            for (copied, expected) in [
                (false, selected.then_some(colors.row_selected_bg.hsla)),
                (true, Some(colors.flash_copy_bg.hsla)),
            ] {
                let cx = probe::window(cx, move |_, _| {
                    row(0, 2)
                        .selected(selected)
                        .copied(copied)
                        .into_any_element()
                });
                pointer_away(cx);
                assert_eq!(surface_of(cx, "fp-row"), expected, "copied: {copied}");
                bounds.push((cx.debug_bounds("fp-row"), cx.debug_bounds("fp-row-title")));
            }
            assert_eq!(bounds[0], bounds[1], "nothing moves");
        }
        for file in ["row.rs", "field_card.rs"] {
            for call in ["with_animation(", "with_spring("] {
                let found = probe::calls_in(file, call);
                assert!(found.is_empty(), "{found:#?}");
            }
        }
    }

    /// A discreet row shows no second line, in every density: the customer
    /// and the user stay off the screen. A row with nothing for its second
    /// line has none either.
    #[gpui::test]
    fn a_discreet_row_has_no_second_line(cx: &mut TestAppContext) {
        for density in RowDensity::ALL {
            for discreet in [false, true] {
                let cx = probe::window(cx, move |_, _| {
                    row(0, 1)
                        .density(density)
                        .discreet(discreet)
                        .into_any_element()
                });
                assert_eq!(
                    cx.debug_bounds("fp-row-second-line").is_some(),
                    !discreet,
                    "{density:?}, discreet: {discreet}"
                );
                assert!(cx.debug_bounds("fp-row-title").is_some(), "{density:?}");
            }
        }
        let cx = probe::window(cx, |_, _| {
            Row::new(
                "note",
                0,
                1,
                RowParts::new(text("Note"), text("Door codes")).vault(text("Personal")),
                Tile::new(IconName::Globe),
                VaultBadge::Personal,
            )
            .into_any_element()
        });
        assert_eq!(cx.debug_bounds("fp-row-second-line"), None);
        let line = |parts: RowParts, density| {
            parts
                .second_line(density)
                .map(|line| line.text().to_string())
        };
        let note = RowParts::new(text("Note"), text("Door codes"));
        assert_eq!(line(note, RowDensity::Panel48), None);
        assert_eq!(
            line(nhp(), RowDensity::Panel48).as_deref(),
            Some("Nordhafen AG · Client 100 · N.WEISS")
        );
        assert_eq!(
            line(nhp(), RowDensity::Compact28).as_deref(),
            Some("Nordhafen AG · N.WEISS"),
            "one line has room for the customer and the user"
        );
    }

    /// A user name that is an address loses its end, wherever it stands in the
    /// second line. Any other user name does not.
    #[test]
    fn an_address_in_the_second_line_loses_its_end() {
        for (density, start) in [
            (RowDensity::Panel48, "Nordhafen AG · Client 100 · "),
            (RowDensity::Compact28, "Nordhafen AG · "),
        ] {
            let address = "petra.engel@nordhafen.example";
            let line = nhp().user(address).second_line(density).expect("a line");
            assert_eq!(line.text().as_ref(), format!("{start}{address}"));
            let gives = GivesWay::user(address, start.len()).expect("an address");
            assert_eq!(line.gives(), [gives], "{density:?}");
            let line = nhp().second_line(density).expect("a line");
            assert_eq!(line.gives(), [], "{density:?}");
        }
    }

    /// The role of a system stands at the end of the row, next to its keys
    /// and at their height, and under the one of the row above, whatever the
    /// titles are. A long title ends before it. It is in ochre for a
    /// production system only.
    #[gpui::test]
    fn the_role_is_a_word_at_the_end_of_the_row(cx: &mut TestAppContext) {
        const LONG: &str = "NHP 100 Nordhafen Logistik Gruppe Europa Lagerverwaltung";
        let mut ends = Vec::new();
        for (title, number) in [("NHQ 100", 1), (LONG, 9)] {
            let cx = probe::window(cx, move |_, _| {
                let parts = RowParts::new(text("SAP system"), text(title)).user(text("N.WEISS"));
                let row = Row::new("row", 0, 1, parts, Tile::new(IconName::Globe), None)
                    .density(RowDensity::Panel48)
                    .role_mark(text("Production"), true)
                    .shortcut_index(number);
                div().w(px(404.)).child(row).into_any_element()
            });
            let mut part = |name| cx.debug_bounds(name).expect(name);
            let (heading, role) = (part("fp-row-title"), part("fp-row-role"));
            assert!(heading.right() < role.left(), "{title}: the title is cut");
            let keys = part("fp-row-keys");
            assert!(role.right() < keys.left(), "{title}");
            let apart = role.center().y - keys.center().y;
            assert!(apart.abs() < px(1.), "{title}: {apart:?} off the keys");
            ends.push(role.right());
        }
        assert_eq!(ends[0], ends[1], "the words stand under one another");

        let colors = &crate::ui::ds::tokens::LIGHT;
        for (production, selected, color) in [
            (true, true, colors.prd_chip_text),
            (true, false, colors.prd_chip_text),
            (false, true, colors.text_primary),
            (false, false, colors.text_secondary),
        ] {
            let mut word = role_mark(text("Quality"), production, selected, false, colors);
            assert_eq!(word.style().text.color, Some(color.hsla));
        }
    }

    /// While a row has the color of a copy every word on it can be read, in
    /// both looks and with increased contrast, whether the row is selected or
    /// the arrows have moved on: the title, the second line, the role, which
    /// is in ochre otherwise, and the keys.
    #[test]
    fn the_words_of_a_row_that_was_copied_can_be_read() {
        for mode in Mode::ALL {
            let colors = mode.colors();
            let ground = over(colors.flash_copy_bg, colors.bg_surface.rgb);
            let least = if mode.increased_contrast() { 7. } else { 4.5 };
            for (selected, production) in
                [(false, false), (false, true), (true, false), (true, true)]
            {
                let row = Row::new("row", 0, 1, nhp(), Tile::new(IconName::Globe), None)
                    .role_mark(text("Production"), production)
                    .shortcut_index(1)
                    .selected(selected)
                    .copied(true);
                let inside = row.inside(false, colors);
                for (what, part) in [
                    ("the title", Some(inside.title)),
                    ("the second line", inside.second_line),
                    ("the role", inside.role),
                    ("the keys", inside.keys),
                ] {
                    let color = part.expect(what).style().text.color.expect("a color");
                    let reached = ratio(u32::from(Rgba::from(color)) >> 8, ground);
                    assert!(reached >= least, "{what} in {mode:?}: {reached:.2}");
                }
            }
        }
    }

    /// Rows are 44 points high in the main window's list and 28 in its
    /// compact form, 48 in the panel, at text size 13. The compact row has
    /// room for the glyph only, not for the tile.
    #[gpui::test]
    fn rows_are_44_28_or_48_high(cx: &mut TestAppContext) {
        for (density, points, tile) in [
            (RowDensity::Comfortable44, 44., 32.),
            (RowDensity::Compact28, 28., 16.),
            (RowDensity::Panel48, 48., 32.),
        ] {
            assert_eq!(density.height(), points, "{density:?}");
            let cx = probe::window(cx, move |_, _| {
                row(0, 1).density(density).into_any_element()
            });
            for (part, points) in [("fp-row", points), ("fp-tile", tile)] {
                let bounds = cx.debug_bounds(part).expect(part);
                // Layout snaps to device pixels.
                let height = cx.update(|window, _| u(points).to_pixels(window.rem_size()));
                assert!(
                    (bounds.size.height - height).abs() <= px(1.),
                    "{density:?}, {part}: {:?}, not {height:?}",
                    bounds.size.height
                );
            }
        }
    }

    /// The id the caller gives lands in the node as its author id, the
    /// identifier UI tests read; without one the row has none.
    #[gpui::test]
    fn a_row_applies_the_id_it_was_given(cx: &mut TestAppContext) {
        let (_, node, _) = row_node(cx, || {
            row(3, 5).accessibility_id(AccessibilityId::new("quick", "row", 3))
        });
        assert_eq!(node.author_id(), Some("fp.quick.row.3"));
        let (_, node, _) = row_node(cx, || row(3, 5));
        assert_eq!(node.author_id(), None);
    }

    /// A selected row has no outline, whether the keyboard is in use or not:
    /// the ring is the search field's. What changes with the focus of the
    /// list is the surface, soft copper with it and neutral without. With
    /// increased contrast the row gets an edge of its own.
    #[gpui::test]
    fn the_selection_is_a_surface_without_an_outline(cx: &mut TestAppContext) {
        for focused in [true, false] {
            let cx = probe::window(cx, move |_, _| {
                row(0, 1).selected(true).focused(focused).into_any_element()
            });
            cx.simulate_keystrokes("down");
            redraw(cx);
            assert_eq!(cx.debug_bounds("fp-focus-ring"), None, "focused: {focused}");
            assert_eq!(cx.debug_bounds("fp-row-edge"), None, "focused: {focused}");
        }
        for colors in [
            &crate::ui::ds::tokens::LIGHT_HC,
            &crate::ui::ds::tokens::DARK_HC,
        ] {
            assert!(!colors.row_selected_border.hsla.is_transparent());
        }
    }
}
