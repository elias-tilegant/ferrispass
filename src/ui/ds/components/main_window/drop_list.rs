//! The list that hangs under a word or a field of the editor: a raised surface
//! with rows, over everything beside it.
//!
//! There is one mark in a list, and it goes with the arrow keys and with the
//! pointer, whichever moved last. Return takes the marked row, Escape closes
//! the list, and so does a press outside. The caller keeps where the mark is
//! and gives the list the focus when it opens; once it closes the focus goes
//! back to the word that opened it.
//!
//! A list that has no room under its word brings the entry up under it,
//! [`HangRoom`]. The scroll area of the entry cuts off what hangs out of it,
//! so a list is drawn after everything else.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    App, Bounds, Div, ElementId, FocusHandle, HighlightStyle, InteractiveElement as _, IntoElement,
    KeyDownEvent, Keystroke, MouseButton, MouseDownEvent, ParentElement, Pixels, Role,
    ScrollHandle, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Window,
    accesskit, canvas, deferred, div, point, prelude::FluentBuilder as _, px,
};

use super::super::action_list::box_shadows;
use super::super::keycap::{keys_text, parse_keys};
use super::editor::width_of;
use super::mark::VaultMark;
use super::name::{FadingName, Fitting};
use super::nodes::spoken;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::aid::AidAction as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

/// The height of a row, in points.
pub(super) const DROP_ROW: f32 = 28.;

/// How much further in each level of a tree is, in points.
const LEVEL: f32 = 16.;

/// The levels under this one are no further in.
const DEEPEST: usize = 6;

/// How far a list starts left of its word where the tile stands right before
/// that, in points: over everything under the word, and clear of the tile.
pub(super) const BY_TILE: f32 = 8.;

/// The sign a row begins with, and how far apart the parts of a row are, in
/// points. The end of a row stands a little further off, and from the edge.
const SIGN: f32 = 16.;
const APART: f32 = 10.;
const BEFORE_END: f32 = APART + dimension::SPACE_8;
const BY_END: f32 = 10.;

/// Between a list and the lower edge of the entry, in pixels.
const FOOT: f32 = dimension::SPACE_12;

/// What a list asks its caller to do with the row at a place.
pub(in crate::ui::ds::components) type RowHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;
/// What it asks without a row.
pub(in crate::ui::ds::components) type CloseHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// What the keys and the pointer do in a list.
#[derive(Clone, Default)]
pub(in crate::ui::ds::components) struct Hands {
    /// The mark goes to this row.
    pub on_move: Option<RowHandler>,
    /// Somebody takes this row.
    pub on_pick: Option<RowHandler>,
    pub on_close: Option<CloseHandler>,
}

impl Hands {
    pub fn go(&self, to: usize, window: &mut Window, cx: &mut App) {
        if let Some(handler) = self.on_move.clone() {
            handler(to, window, cx);
        }
    }

    pub fn pick(&self, at: usize, window: &mut Window, cx: &mut App) {
        if let Some(handler) = self.on_pick.clone() {
            handler(at, window, cx);
        }
    }

    pub fn close(&self, window: &mut Window, cx: &mut App) {
        if let Some(handler) = self.on_close.clone() {
            handler(window, cx);
        }
    }

    pub fn act(&self, act: Act, window: &mut Window, cx: &mut App) {
        match act {
            Act::Move(to) => self.go(to, window, cx),
            Act::Pick(at) => self.pick(at, window, cx),
            Act::Close => self.close(window, cx),
        }
    }
}

/// What a row begins with.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(in crate::ui::ds::components) enum Sign {
    /// Nothing, but the room for a glyph.
    #[default]
    Room,
    Glyph(FpIcon),
    Vault(VaultMark),
    /// A check while the row is chosen.
    Check,
}

/// What a row ends with.
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::ui::ds::components) enum End {
    #[default]
    Nothing,
    Words(SharedString),
    /// A GPUI key string. The binding lives with the window.
    Keys(&'static str),
    /// The same where the label needs the room. VoiceOver reads the keys.
    KeysUnseen(&'static str),
    /// The key that takes the row, one digit.
    Digit(u8),
    /// What comes out of it, in mono.
    Sample(SharedString),
    /// A check while the row is chosen.
    Check,
}

/// A row of a list.
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::ui::ds::components) struct DropRow {
    pub sign: Sign,
    pub label: SharedString,
    /// The part of the label that was searched for.
    pub marked: Option<Range<usize>>,
    /// Behind the label in gray: where a folder is.
    pub behind: Option<SharedString>,
    pub end: End,
    /// For a row that is one of several to choose from.
    pub chosen: Option<bool>,
    /// How deep the row is in a tree, counted from zero.
    pub level: Option<usize>,
    /// A line parts the row from the one over it.
    pub parted: bool,
}

impl DropRow {
    pub fn new(sign: Sign, label: impl Into<SharedString>) -> Self {
        Self {
            sign,
            label: label.into(),
            ..Self::default()
        }
    }

    pub fn chosen(mut self, chosen: bool) -> Self {
        self.chosen = Some(chosen);
        self
    }

    pub fn end(mut self, end: End) -> Self {
        self.end = end;
        self
    }

    pub fn parted(mut self, parted: bool) -> Self {
        self.parted = parted;
        self
    }

    /// What VoiceOver reads for the label.
    pub fn says(&self) -> SharedString {
        match self.sign {
            Sign::Vault(mark) => mark.says(&self.label),
            _ => self.label.clone(),
        }
    }

    fn is_chosen(&self) -> bool {
        self.chosen == Some(true)
    }

    /// How wide a list has to be for all of the row, with its text in `style`,
    /// in points.
    pub(super) fn width(&self, style: TextStyle, window: &Window) -> f32 {
        let plain = TextStyle::Callout.weight();
        let weight = if self.is_chosen() {
            TextStyle::Headline.weight()
        } else {
            plain
        };
        let caption = |words: &str| {
            let words = width_of(
                words,
                TextStyle::Caption,
                TextStyle::Caption.weight(),
                window,
            );
            BEFORE_END + words + BY_END
        };
        let end = match &self.end {
            End::Words(words) => caption(words),
            End::Keys(keys) => caption(&keys_text(&parse_keys(keys))),
            End::Digit(digit) => caption(&digit.to_string()),
            End::Sample(sample) => caption(sample),
            End::Check if self.is_chosen() => BEFORE_END + SIGN + BY_END,
            End::Check | End::Nothing | End::KeysUnseen(_) => dimension::SPACE_6,
        };
        let behind = self.behind.as_ref();
        let behind = behind.map(|words| APART + width_of(words, TextStyle::Callout, plain, window));
        let begins = dimension::SPACE_8 + LEVEL * steps_in(self.level) + SIGN + APART;
        let label = width_of(&self.label, style, weight, window);
        2. * dimension::SPACE_6 + begins + label + behind.unwrap_or_default() + end
    }

    /// What VoiceOver reads after the label.
    pub fn description(&self) -> Option<SharedString> {
        self.behind.clone().or_else(|| match &self.end {
            End::Words(words) => Some(words.clone()),
            _ => None,
        })
    }
}

/// What a key does in an open list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui::ds::components) enum Act {
    Move(usize),
    Pick(usize),
    Close,
}

/// Which keys a list takes besides the arrows, Return and Escape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::ui::ds::components) enum Typed {
    #[default]
    Nothing,
    /// A digit takes the row that ends with it.
    Digits,
    /// A letter goes to the next row that begins with it.
    Letters,
}

/// What `key` does in a list of `rows` with the mark on `at`. The mark stops
/// at the ends.
pub(super) fn act(key: &Keystroke, rows: &[DropRow], at: usize, typed: Typed) -> Option<Act> {
    let held = key.modifiers;
    if held.platform || held.control || held.alt || held.function {
        return None;
    }
    // Nothing behind an open list is reached with Tab, not even when there is
    // nothing in it.
    if matches!(key.key.as_str(), "escape" | "tab") {
        return Some(Act::Close);
    }
    let last = rows.len().checked_sub(1)?;
    let at = at.min(last);
    match key.key.as_str() {
        "up" => Some(Act::Move(at.saturating_sub(1))),
        "down" => Some(Act::Move((at + 1).min(last))),
        "home" => Some(Act::Move(0)),
        "end" => Some(Act::Move(last)),
        "enter" | "space" => Some(Act::Pick(at)),
        _ => {
            let typed_char = key.key_char.as_deref()?.chars().next()?;
            match typed {
                Typed::Nothing => None,
                Typed::Digits => {
                    let digit = u8::try_from(typed_char.to_digit(10)?).ok()?;
                    let row = rows.iter().position(|row| row.end == End::Digit(digit))?;
                    Some(Act::Pick(row))
                }
                Typed::Letters => {
                    let begins = |row: &DropRow| {
                        let first = row.label.chars().next();
                        first
                            .is_some_and(|first| first.to_lowercase().eq(typed_char.to_lowercase()))
                    };
                    let after = at + 1..rows.len();
                    after
                        .chain(0..at)
                        .find(|row| begins(&rows[*row]))
                        .map(Act::Move)
                }
            }
        }
    }
}

/// The raised surface of a list, `width` points wide unless there is less
/// room. It keeps the pointer from what is under it.
pub(super) fn raised(width: f32, cx: &App) -> Div {
    let colors = cx.ds().colors;
    div()
        .debug_selector(|| "fp-drop-list".into())
        .occlude()
        .relative()
        .flex()
        .flex_col()
        .flex_none()
        .w(u(width))
        .max_w_full()
        .p(px(dimension::SPACE_6))
        .rounded(px(dimension::RADIUS_LG))
        .bg(colors.bg_elevated.hsla)
        .shadow(box_shadows(&colors.raised))
        .text_style(TextStyle::Body)
        .text_color(colors.text_primary.hsla)
}

/// The line between two groups of rows.
pub(super) fn parting(cx: &App) -> Div {
    div()
        .flex_none()
        .h(px(1.))
        .mx(px(dimension::SPACE_8))
        .my(px(dimension::SPACE_6))
        .bg(cx.ds().colors.border_separator.hsla)
}

/// The mark of the row the keys are on. Its edge shows with increased contrast
/// only, as in quick access.
fn mark_edge(cx: &App) -> Div {
    div()
        .debug_selector(|| "fp-drop-mark".into())
        .absolute()
        .inset_0()
        .rounded(px(dimension::RADIUS_SM))
        .border_1()
        .border_color(cx.ds().colors.row_selected_border.hsla)
}

/// How the rows of a list speak.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui::ds::components) enum Speaks {
    Menu,
    Tree,
    Radios,
    /// A row that belongs to no list, such as the one under a tree.
    Button,
}

/// How many steps a row is in. A folder that is very deep still has room for
/// its name.
fn steps_in(level: Option<usize>) -> f32 {
    level.unwrap_or(0).min(DEEPEST) as f32
}

/// The row `at` of a list with the id `list`.
pub(super) fn row(
    list: &ElementId,
    at: usize,
    row: &DropRow,
    marked: bool,
    speaks: Speaks,
    hands: &Hands,
    cx: &App,
) -> Div {
    let colors = cx.ds().colors;
    let surface = if marked {
        colors.bg_entry_hover.hsla
    } else {
        colors.bg_elevated.hsla
    };
    let sign = |icon: FpIcon| {
        glyph(icon, IconSize::Standard16)
            .flex_none()
            .text_color(colors.text_secondary.hsla)
    };
    let begins = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .w(u(SIGN))
        .mr(u(APART))
        .map(|this| match row.sign {
            Sign::Glyph(icon) => this.child(sign(icon)),
            Sign::Vault(mark) => this.child(mark),
            Sign::Check if row.is_chosen() => {
                this.child(sign(FpIcon::Check).text_color(colors.text_primary.hsla))
            }
            Sign::Check | Sign::Room => this,
        });
    let bold = HighlightStyle {
        font_weight: Some(TextStyle::Headline.weight()),
        ..HighlightStyle::default()
    };
    let label = div()
        .debug_selector(|| "fp-drop-label".into())
        .flex()
        .min_w(px(0.))
        .when(row.is_chosen(), |this| {
            this.font_weight(TextStyle::Headline.weight())
        })
        .child(FadingName::new(row.label.clone(), surface).marked(row.marked.clone(), bold));
    let caption = |words: SharedString| {
        div()
            .flex_none()
            .text_style(TextStyle::Caption)
            .text_color(colors.text_tertiary.hsla)
            .ends_at_edge()
            .child(words)
    };
    let ends = match &row.end {
        End::Nothing | End::Keys(_) | End::KeysUnseen(_) => None,
        End::Words(words) => Some(caption(words.clone())),
        End::Digit(digit) => Some(caption(digit.to_string().into())),
        End::Sample(sample) => Some(
            // A space of mono is as wide as a letter, and two groups would
            // look like two samples.
            div()
                .flex()
                .flex_none()
                .gap(u(5.))
                .text_style(TextStyle::Identifier)
                .text_color(colors.text_secondary.hsla)
                .ends_at_edge()
                .children(
                    sample
                        .split(' ')
                        .map(|group| SharedString::from(group.to_string())),
                ),
        ),
        End::Check => row
            .is_chosen()
            .then(|| div().child(sign(FpIcon::Check).text_color(colors.text_primary.hsla))),
    };
    let keys = match &row.end {
        End::Keys(keys) | End::KeysUnseen(keys) => Some(keys_text(&parse_keys(keys))),
        End::Digit(digit) => Some(digit.to_string().into()),
        _ => None,
    };
    // They are in the menu bar as well, so the words go before them.
    let seen_keys = match &row.end {
        End::Keys(keys) => {
            let keys = caption(keys_text(&parse_keys(keys)))
                .debug_selector(|| "fp-drop-keys".into())
                .pr(u(BY_END - dimension::SPACE_6));
            let height = u(TextStyle::Caption.line_height());
            let keys = Fitting::of([keys], "", height).at_the_end();
            Some(keys.or_nothing(u(BEFORE_END)))
        }
        _ => None,
    };
    let role = match (speaks, row.chosen) {
        (Speaks::Tree, _) => Role::TreeItem,
        (Speaks::Radios, _) => Role::RadioButton,
        (Speaks::Button, _) => Role::Button,
        (Speaks::Menu, Some(_)) => Role::MenuItemRadio,
        (Speaks::Menu, None) => Role::MenuItem,
    };
    let (moves, picks, says) = (hands.clone(), hands.clone(), hands.clone());
    let node = div()
        .id((list.clone(), SharedString::from(format!("row-{at}"))))
        .debug_selector(move || format!("fp-drop-row-{at}"))
        .role(role)
        .aria_label(row.says())
        .when_some(row.description(), |this, words| {
            this.aria_description(words)
        })
        .when_some(keys, |this, keys| this.aria_keyshortcuts(keys))
        .when_some(
            row.level.filter(|_| speaks == Speaks::Tree),
            |this, level| this.aria_level(level + 1),
        )
        .when_some(row.chosen, |this, chosen| {
            if speaks == Speaks::Tree {
                return this.aria_selected(chosen);
            }
            this.aria_toggled(if chosen {
                accesskit::Toggled::True
            } else {
                accesskit::Toggled::False
            })
        })
        .when(marked, |this| this.aria_active_descendant())
        .on_aid_action(accesskit::Action::Click, move |window, cx| {
            says.pick(at, window, cx)
        });
    let row = spoken(node)
        .relative()
        .flex()
        .items_center()
        .min_h(u(DROP_ROW))
        .pl(u(dimension::SPACE_8 + LEVEL * steps_in(row.level)))
        .pr(u(if ends.is_some() {
            BY_END
        } else {
            dimension::SPACE_6
        }))
        .rounded(px(dimension::RADIUS_SM))
        .cursor_pointer()
        .whitespace_nowrap()
        .when(marked, |this| this.bg(surface).child(mark_edge(cx)))
        .when(!marked, |this| {
            this.on_mouse_move(move |_, window, cx| moves.go(at, window, cx))
        })
        // The focus stays with the list.
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            picks.pick(at, window, cx)
        })
        .child(begins)
        .child(label)
        .children(row.behind.clone().map(|words| {
            let mut behind = div();
            // The name is what somebody looks for, so this gives way first.
            behind.style().flex_shrink = Some(1000.);
            behind
                .flex()
                .ml(u(APART))
                .min_w(px(0.))
                .text_style(TextStyle::Callout)
                .text_color(colors.text_secondary.hsla)
                .child(FadingName::new(words, surface))
        }))
        // Without an end the label has all the room.
        .children(ends.map(|end| {
            div()
                .flex()
                .flex_1()
                .flex_shrink_0()
                .pl(u(BEFORE_END))
                .justify_end()
                .child(end)
        }))
        .children(seen_keys);
    div().flex().flex_col().flex_none().w_full().child(row)
}

/// All `rows` one under the other, with a line before each that is parted
/// from the one over it.
pub(super) fn rows(
    list: &ElementId,
    rows: &[DropRow],
    marked: usize,
    speaks: Speaks,
    hands: &Hands,
    cx: &App,
) -> Vec<Div> {
    rows.iter()
        .enumerate()
        .flat_map(|(at, one)| {
            let line = one.parted.then(|| parting(cx));
            line.into_iter()
                .chain([row(list, at, one, at == marked, speaks, hands, cx)])
        })
        .collect()
}

/// `rows` as a list that has the keyboard itself.
pub(in crate::ui::ds::components) struct DropList {
    pub id: ElementId,
    /// What VoiceOver reads for the list.
    pub name: SharedString,
    /// In points.
    pub width: f32,
    /// That of the word the list hangs under.
    pub style: TextStyle,
    pub rows: Vec<DropRow>,
    /// The row the mark is on.
    pub at: usize,
    pub typed: Typed,
    pub speaks: Speaks,
    pub focus: Option<FocusHandle>,
    pub hands: Hands,
    /// The room it hangs in. Rows without room scroll.
    pub room: Option<HangRoom>,
}

impl DropList {
    pub fn build(self, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        let focus = self.focus.unwrap_or_else(|| {
            window
                .use_keyed_state((self.id.clone(), "focus"), cx, |_, cx| cx.focus_handle())
                .read(cx)
                .clone()
        });
        let role = match self.speaks {
            Speaks::Menu => Role::Menu,
            Speaks::Tree => Role::Tree,
            Speaks::Radios | Speaks::Button => Role::RadioGroup,
        };
        // There may be fewer rows than a moment ago. What Return takes is the
        // row with the mark.
        let at = self.at.min(self.rows.len().saturating_sub(1));
        let drawn = rows(&self.id, &self.rows, at, self.speaks, &self.hands, cx);
        let scroll = in_view(&self.id, None, &self.rows, at, 0, window, cx);
        let most = self.room.and_then(|room| room.height());
        let drawn = div()
            .id((self.id.clone(), "rows"))
            .debug_selector(|| "fp-drop-rows".into())
            .flex()
            .flex_col()
            .when_some(most, |this, most| {
                this.max_h(most - px(2. * dimension::SPACE_6))
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
            })
            .children(drawn);
        let (hands, away) = (self.hands.clone(), self.hands);
        let (list, typed) = (self.rows, self.typed);
        let own_presses = own_presses(&self.id, window, cx);
        spoken(
            raised(self.width, cx)
                .text_style(self.style)
                .id(self.id)
                .role(role)
                .aria_label(self.name)
                .track_focus(&focus.tab_stop(true)),
        )
        .on_key_down(move |press: &KeyDownEvent, window, cx| {
            if let Some(act) = act(&press.keystroke, &list, at, typed) {
                cx.stop_propagation();
                // A key that is held goes on with the mark. It may have been
                // down since before the list, so it takes and closes nothing.
                if !press.is_held || matches!(act, Act::Move(_)) {
                    hands.act(act, window, cx);
                }
            }
        })
        .on_mouse_down_out(move |_, window, cx| only_closes(&away, window, cx))
        .capture_any_mouse_down(own_presses)
        .child(drawn)
    }
}

/// How the rows of the list `id` are scrolled: the mark stays in view, and the
/// list opens with it `under` rows below the top. A caller who has the place in
/// `theirs` looks after it itself.
pub(super) fn in_view(
    id: &ElementId,
    theirs: Option<ScrollHandle>,
    rows: &[DropRow],
    at: usize,
    under: usize,
    window: &mut Window,
    cx: &mut App,
) -> ScrollHandle {
    if let Some(theirs) = theirs {
        return theirs;
    }
    let kept = window.use_keyed_state((id.clone(), "scroll"), cx, |_, _| {
        (ScrollHandle::new(), None::<usize>)
    });
    let (scroll, before) = kept.read(cx).clone();
    if before != Some(at) {
        if before.is_none() {
            let first = at.saturating_sub(under);
            scroll.scroll_to_top_of_item(with_lines(rows, first));
        } else if at < rows.len() {
            scroll.scroll_to_item(with_lines(rows, at));
        }
        kept.update(cx, |kept, _| kept.1 = Some(at));
    }
    scroll
}

/// Where the row `at` is among everything that is drawn: the line between two
/// groups counts as well.
fn with_lines(rows: &[DropRow], at: usize) -> usize {
    at + rows.iter().take(at + 1).filter(|row| row.parted).count()
}

/// A press beside an open list closes it and does nothing else, as with a menu
/// of the system. What is under the pointer cannot be meant: it may move once
/// the entry needs no room for the list any more.
pub(super) fn only_closes(hands: &Hands, window: &mut Window, cx: &mut App) {
    window.prevent_default();
    cx.stop_propagation();
    hands.close(window, cx);
}

/// Keeps presses from the list `id` that did not begin in it. The entry may
/// move up under a list that opens, and the second half of a double click on
/// its word would take the row that is there now.
pub(super) fn own_presses(
    id: &ElementId,
    window: &mut Window,
    cx: &mut App,
) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
    let begun = window.use_keyed_state((id.clone(), "begun"), cx, |_, _| Cell::new(false));
    move |press, window, cx| {
        let begun = begun.read(cx);
        if press.click_count < 2 {
            begun.set(true);
        } else if !begun.get() {
            window.prevent_default();
            cx.stop_propagation();
        }
    }
}

/// Lies over what opened a list while that is open. A press there closes the
/// list, as one beside it does, and must not open it again.
pub(in crate::ui::ds::components) fn cover() -> Div {
    div()
        .absolute()
        .inset_0()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
}

/// Room for a list under the last lines of an entry. The entry and its lists
/// share one: while a list is open that would end below the entry, the entry
/// gets longer and scrolls up as far as the list needs.
#[derive(Clone, Default)]
pub struct HangRoom(Rc<Room>);

#[derive(Default)]
struct Room {
    scroll: RefCell<Option<ScrollHandle>>,
    /// How much longer the column is for the list.
    more: Cell<Pixels>,
    /// Whether a list hangs in the frame that is drawn.
    hangs: Cell<bool>,
    /// Where the last list ended that the entry made room for, from the top
    /// of the column, and how high the entry was. It moves once for a list, and
    /// once more when somebody makes the window lower meanwhile.
    made_for: Cell<Option<(Pixels, Pixels)>>,
}

impl HangRoom {
    /// The column is drawn with this scroll handle; its lists follow. Returns
    /// how much longer it is for them.
    pub(super) fn begin(&self, scroll: &ScrollHandle) -> Pixels {
        *self.0.scroll.borrow_mut() = Some(scroll.clone());
        self.0.hangs.set(false);
        self.0.more.get()
    }

    /// The column is laid out, and so are its lists. Without one it has its
    /// own length again.
    pub(super) fn end(&self, window: &mut Window) {
        if !self.0.hangs.get() {
            self.0.made_for.set(None);
            if self.0.more.replace(px(0.)) > px(0.) {
                window.request_animation_frame();
            }
        }
    }

    /// Whether a list is open. The entry does not scroll under it then, as
    /// nothing does under a menu: the list would slide over the bar, away from
    /// the word it belongs to.
    pub(super) fn is_open(&self) -> bool {
        self.0.hangs.get()
    }

    /// How high a list can be and still be seen as a whole. Nobody knows
    /// before the entry was drawn once.
    pub(super) fn height(&self) -> Option<Pixels> {
        let scroll = self.0.scroll.borrow();
        let entry = scroll.as_ref()?.bounds().size.height;
        (entry > px(0.)).then(|| entry - px(2. * FOOT))
    }

    /// A list takes part in this frame. It says so before anything is laid
    /// out.
    fn claim(&self) {
        self.0.hangs.set(true);
    }

    /// The list lies at `list`.
    fn reach(&self, list: Bounds<Pixels>, window: &mut Window) {
        let Some(scroll) = self.0.scroll.borrow().clone() else {
            return;
        };
        let (entry, offset) = (scroll.bounds(), scroll.offset());
        let now = (list.bottom() - entry.top() - offset.y, entry.size.height);
        let is_same = |known: Pixels, now: Pixels| (known - now).abs() < px(0.5);
        let known = self.0.made_for.get();
        if known.is_some_and(|known| is_same(known.0, now.0) && is_same(known.1, now.1)) {
            return;
        }
        self.0.made_for.set(Some(now));
        // The upper edge of a list that is higher than the entry stays.
        let over = list.bottom() + px(FOOT) - entry.bottom();
        let up = over.min(list.top() - entry.top()).max(px(0.));
        if up <= px(0.) {
            return;
        }
        let to = offset.y - up;
        let short = -to - scroll.max_offset().y;
        if short > px(0.) {
            self.0.more.set(self.0.more.get() + short);
        }
        scroll.set_offset(point(offset.x, to));
        window.request_animation_frame();
    }
}

/// Where a list hangs from the box it belongs to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Hangs {
    /// From the left edge, so many points further left, and up to the right
    /// edge at most.
    Left(f32),
    /// From the right edge, so many points further right.
    Right(f32),
    /// From the right edge, and as far as the start of the column, which is so
    /// many points left of the box.
    Across(f32),
}

/// `list` over everything else, `top` points below the upper edge of the box
/// it is put in, which is `relative`.
pub(super) fn hang(
    list: impl IntoElement + ParentElement,
    hangs: Hangs,
    top: f32,
    room: Option<&HangRoom>,
) -> Div {
    let list = match room.cloned() {
        Some(room) => {
            room.claim();
            let reach = canvas(
                move |bounds, window, _| room.reach(bounds, window),
                |_, _, _, _| {},
            );
            list.child(reach.absolute().top_0().left_0().size_full())
        }
        None => list,
    };
    let place = div().absolute().top(u(top)).flex();
    let place = match hangs {
        Hangs::Left(by) => place.left(u(-by)).right_0(),
        Hangs::Right(by) => place.right(u(-by)),
        Hangs::Across(by) => place.right_0().left(u(-by)).justify_end(),
    };
    place.child(deferred(list).with_priority(1))
}

#[cfg(test)]
mod tests {
    use gpui::{AppContext as _, Entity, Modifiers, TestAppContext, VisualTestContext};

    use super::super::super::probe;
    use super::super::nodes::heard;
    use super::*;

    fn choices() -> Vec<DropRow> {
        let row = |label: &'static str| DropRow::new(Sign::Glyph(FpIcon::Folder), label);
        vec![
            row("Familie").end(End::Digit(1)),
            row("Finanzen").end(End::Digit(2)),
            row("Übersicht").end(End::Digit(3)),
            row("Zuhause").end(End::Digit(4)),
        ]
    }

    fn key(key: &str) -> Keystroke {
        Keystroke::parse_with_os(key, gpui::OperatingSystem::Mac)
            .expect("a key")
            .with_simulated_ime()
    }

    /// What is asked for in an open list: the mark, a row, and to close.
    #[test]
    fn the_keys_of_a_list() {
        let rows = choices();
        let does = |text: &str, at, typed| act(&key(text), &rows, at, typed);
        for typed in [Typed::Nothing, Typed::Digits, Typed::Letters] {
            assert_eq!(does("down", 0, typed), Some(Act::Move(1)));
            assert_eq!(does("down", 3, typed), Some(Act::Move(3)), "it stops");
            assert_eq!(does("up", 2, typed), Some(Act::Move(1)));
            assert_eq!(does("up", 0, typed), Some(Act::Move(0)), "it stops");
            assert_eq!(does("home", 2, typed), Some(Act::Move(0)));
            assert_eq!(does("end", 1, typed), Some(Act::Move(3)));
            assert_eq!(does("enter", 2, typed), Some(Act::Pick(2)));
            assert_eq!(does("space", 2, typed), Some(Act::Pick(2)));
            assert_eq!(does("escape", 2, typed), Some(Act::Close));
            assert_eq!(does("tab", 2, typed), Some(Act::Close));
            // A mark that is out of the list counts as one on the last row.
            assert_eq!(does("enter", 9, typed), Some(Act::Pick(3)));
        }
        assert_eq!(does("3", 0, Typed::Digits), Some(Act::Pick(2)));
        assert_eq!(does("7", 0, Typed::Digits), None);
        assert_eq!(does("z", 0, Typed::Digits), None);
        assert_eq!(does("z", 0, Typed::Letters), Some(Act::Move(3)));
        assert_eq!(does("ü", 0, Typed::Letters), Some(Act::Move(2)));
        // The next one with the letter, and from the last one the first.
        assert_eq!(does("f", 0, Typed::Letters), Some(Act::Move(1)));
        assert_eq!(does("f", 1, Typed::Letters), Some(Act::Move(0)));
        assert_eq!(does("1", 0, Typed::Letters), None);
        assert_eq!(does("z", 0, Typed::Nothing), None);
        let empty = |text: &str| act(&key(text), &[], 0, Typed::Nothing);
        assert_eq!(empty("enter"), None);
        assert_eq!(empty("escape"), Some(Act::Close), "there is a way out");
        assert_eq!(empty("tab"), Some(Act::Close));
    }

    /// What a row ends with ends at one edge to the letter, which only what is
    /// painted shows: the box of a text is wider than its letters.
    #[gpui::test]
    fn the_ends_are_at_one_edge(cx: &mut TestAppContext) {
        let cx = probe::window(cx, |window, cx| {
            window.set_rem_size(px(13.));
            let ends = [
                End::Digit(1),
                End::Words("a".into()),
                End::Words("abc".into()),
                End::Sample("ab".into()),
                End::Sample("abc abcd".into()),
            ];
            let list = DropList {
                id: "list".into(),
                name: "List".into(),
                width: 200.,
                style: TextStyle::Body,
                rows: ends
                    .map(|end| DropRow::new(Sign::Room, "Row").end(end))
                    .into(),
                at: 0,
                typed: Typed::Nothing,
                speaks: Speaks::Menu,
                focus: None,
                hands: Hands::default(),
                room: None,
            };
            let list = list.build(window, cx);
            div().underline().child(list).into_any_element()
        });
        let rows = cx.debug_bounds("fp-drop-rows").expect("the rows");
        let edge = rows.right() - px(BY_END);
        let lines = probe::painted_lines(cx);
        let ends: Vec<_> = lines.iter().map(|(line, _)| line.right()).collect();
        let at_edge = ends.iter().filter(|end| **end == edge).count();
        assert_eq!(at_edge, 5, "{ends:?} and the edge at {edge:?}");
    }

    /// A key with a modifier belongs to the window: Cmd-1 is another vault,
    /// not the first row.
    #[test]
    fn a_list_leaves_the_keys_of_the_window() {
        let rows = choices();
        for held in ["cmd-1", "ctrl-1", "alt-1", "cmd-down", "cmd-enter"] {
            assert_eq!(act(&key(held), &rows, 0, Typed::Digits), None, "{held}");
        }
    }

    /// What a list in a test did, and where its mark is.
    #[derive(Default)]
    struct Kept {
        at: usize,
        did: Vec<Act>,
        /// Presses on what is beside the list.
        behind: usize,
    }

    /// A list over a button, both in a window. The button opens it again.
    fn list(cx: &mut TestAppContext) -> (Entity<Kept>, FocusHandle, &mut VisualTestContext) {
        let kept = cx.new(|_| Kept::default());
        let focus = cx.update(|cx| cx.focus_handle());
        let (state, handle) = (kept.clone(), focus.clone());
        let cx = probe::window(cx, move |window, cx| {
            let does = |act: fn(usize) -> Act| -> RowHandler {
                let state = state.clone();
                Rc::new(move |at, _, cx| {
                    state.update(cx, |kept, _| {
                        let act = act(at);
                        if let Act::Move(to) = act {
                            kept.at = to;
                        }
                        kept.did.push(act);
                    })
                })
            };
            let closes = state.clone();
            let hands = Hands {
                on_move: Some(does(Act::Move)),
                on_pick: Some(does(Act::Pick)),
                on_close: Some(Rc::new(move |_, cx| {
                    closes.update(cx, |kept, _| kept.did.push(Act::Close))
                })),
            };
            let list = DropList {
                id: "list".into(),
                name: "Folder".into(),
                width: 240.,
                style: TextStyle::Body,
                rows: choices(),
                at: state.read(cx).at,
                typed: Typed::Digits,
                speaks: Speaks::Menu,
                focus: Some(handle.clone()),
                hands,
                room: None,
            }
            .build(window, cx);
            let behind = state.clone();
            let opener = div()
                .id("opener")
                .debug_selector(|| "opener".into())
                .relative()
                .on_click(move |_, _, cx| behind.update(cx, |kept, _| kept.behind += 1))
                .w(px(100.))
                .h(px(30.));
            div()
                .p(px(20.))
                .w(px(500.))
                .h(px(400.))
                .child(opener)
                .child(
                    div()
                        .relative()
                        .child(hang(list, Hangs::Left(0.), 0., None)),
                )
                .into_any_element()
        });
        cx.update(|window, cx| window.focus(&focus, cx));
        draw(cx);
        (kept, focus, cx)
    }

    fn draw(cx: &mut VisualTestContext) {
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }

    fn did(kept: &Entity<Kept>, cx: &mut VisualTestContext) -> Vec<Act> {
        kept.update(cx, |kept, _| std::mem::take(&mut kept.did))
    }

    /// The keyboard and the pointer move the same mark, and a press takes a
    /// row without taking the focus from the list.
    #[gpui::test]
    fn one_mark_for_the_keys_and_the_pointer(cx: &mut TestAppContext) {
        let (kept, focus, cx) = list(cx);
        cx.simulate_keystrokes("down");
        draw(cx);
        assert_eq!(did(&kept, cx), [Act::Move(1)]);
        let third = cx.debug_bounds("fp-drop-row-2").expect("the third row");
        cx.simulate_mouse_move(third.center(), None, Modifiers::default());
        draw(cx);
        assert_eq!(did(&kept, cx), [Act::Move(2)]);
        // The row under a pointer that rests does not take the mark back.
        cx.simulate_keystrokes("down");
        draw(cx);
        assert_eq!(did(&kept, cx), [Act::Move(3)]);
        cx.simulate_keystrokes("enter 2");
        assert_eq!(did(&kept, cx), [Act::Pick(3), Act::Pick(1)]);
        cx.simulate_click(third.center(), Modifiers::default());
        assert!(did(&kept, cx).contains(&Act::Pick(2)));
        assert!(cx.update(|window, _| focus.is_focused(window)));
    }

    /// Escape closes, and so does a press outside, which does nothing else:
    /// one on the word that opened the list must not open it again.
    #[gpui::test]
    fn a_list_closes(cx: &mut TestAppContext) {
        let (kept, _, cx) = list(cx);
        cx.simulate_keystrokes("escape");
        assert_eq!(did(&kept, cx), [Act::Close]);
        cx.simulate_click(point(px(450.), px(380.)), Modifiers::default());
        assert_eq!(did(&kept, cx), [Act::Close]);
        let opener = cx.debug_bounds("opener").expect("the opener");
        cx.simulate_click(opener.center(), Modifiers::default());
        assert_eq!(did(&kept, cx), [Act::Close]);
        assert_eq!(kept.read_with(cx, |kept, _| kept.behind), 0);
    }

    /// The list opens under a pointer that is in the middle of a double click
    /// on its word. That takes no row.
    #[gpui::test]
    fn half_a_double_click_takes_no_row(cx: &mut TestAppContext) {
        let (kept, _, cx) = list(cx);
        let third = cx.debug_bounds("fp-drop-row-2").expect("the third row");
        let press = |cx: &mut VisualTestContext, count: usize| {
            let (position, button) = (third.center(), MouseButton::Left);
            cx.simulate_event(MouseDownEvent {
                position,
                button,
                click_count: count,
                ..MouseDownEvent::default()
            });
            cx.simulate_event(gpui::MouseUpEvent {
                position,
                button,
                click_count: count,
                ..gpui::MouseUpEvent::default()
            });
            did(&kept, cx).contains(&Act::Pick(2))
        };
        assert!(!press(cx, 2), "it began on the word");
        assert!(press(cx, 1));
        assert!(press(cx, 2), "it began in the list");
    }

    /// There may be fewer rows than before while the list is open. The one
    /// that Return takes is the one with the mark.
    #[gpui::test]
    fn the_mark_is_on_the_row_that_is_taken(cx: &mut TestAppContext) {
        let (kept, _, cx) = list(cx);
        kept.update(cx, |kept, _| kept.at = 9);
        draw(cx);
        let last = cx.debug_bounds("fp-drop-row-3").expect("the last row");
        cx.simulate_mouse_move(last.center(), None, Modifiers::default());
        assert_eq!(did(&kept, cx), [], "the mark is there already");
        cx.simulate_keystrokes("enter");
        assert_eq!(did(&kept, cx), [Act::Pick(3)]);
    }

    /// The lines between the groups are drawn among the rows, so a row is
    /// further down than its number.
    #[test]
    fn the_lines_between_groups_count() {
        let row = |parted| DropRow::new(Sign::Room, "row").parted(parted);
        let rows = [false, false, true, false, true].map(row);
        let at: Vec<_> = (0..rows.len()).map(|at| with_lines(&rows, at)).collect();
        assert_eq!(at, [0, 1, 3, 4, 6]);
    }

    /// A list that is higher than the entry shows as a whole, and its rows
    /// scroll with the mark.
    #[gpui::test]
    fn a_list_is_never_higher_than_the_entry(cx: &mut TestAppContext) {
        let (at, focus) = (Rc::new(Cell::new(0)), cx.update(|cx| cx.focus_handle()));
        let (room, scroll) = (HangRoom::default(), ScrollHandle::new());
        let (mark, handle, kept) = (at.clone(), focus.clone(), scroll.clone());
        let cx = probe::window(cx, move |window, cx| {
            let more = room.begin(&kept);
            let moved = mark.clone();
            let hands = Hands {
                on_move: Some(Rc::new(move |to, _, _| moved.set(to))),
                ..Hands::default()
            };
            let list = DropList {
                id: "list".into(),
                name: "Role".into(),
                width: 200.,
                style: TextStyle::Body,
                rows: (0..30)
                    .map(|at| DropRow::new(Sign::Check, format!("Role {at}")))
                    .collect(),
                at: mark.get(),
                typed: Typed::Nothing,
                speaks: Speaks::Menu,
                focus: Some(handle.clone()),
                hands,
                room: Some(room.clone()),
            }
            .build(window, cx);
            let ends = room.clone();
            div()
                .debug_selector(|| "entry".into())
                .id("entry")
                .relative()
                .w(px(300.))
                .h(px(300.))
                .overflow_y_scroll()
                .track_scroll(&kept)
                .child(
                    div()
                        .h(px(300.) + more)
                        .flex_none()
                        .child(div().relative().child(hang(
                            list,
                            Hangs::Left(0.),
                            20.,
                            Some(&room),
                        ))),
                )
                .child(canvas(move |_, window, _| ends.end(window), |_, _, _, _| {}).absolute())
                .into_any_element()
        });
        cx.update(|window, cx| window.focus(&focus, cx));
        for key in ["", "end", "home"] {
            if !key.is_empty() {
                cx.simulate_keystrokes(key);
            }
            for _ in 0..4 {
                draw(cx);
            }
            let entry = cx.debug_bounds("entry").expect("the entry");
            let list = cx.debug_bounds("fp-drop-list").expect("the list");
            assert!(list.top() >= entry.top(), "{key}: {list:?}");
            assert!(list.bottom() <= entry.bottom(), "{key}: {list:?}");
            let row = if at.get() == 0 {
                "fp-drop-row-0"
            } else {
                "fp-drop-row-29"
            };
            let row = cx.debug_bounds(row).expect("the row with the mark");
            assert!(row.top() >= list.top(), "{key}: {row:?} in {list:?}");
            assert!(row.bottom() <= list.bottom(), "{key}: {row:?} in {list:?}");
        }
    }

    /// Every folder has room for its name, however deep it is.
    #[test]
    fn a_deep_folder_is_not_pushed_out() {
        let widest = LEVEL * steps_in(Some(40));
        assert_eq!(widest, LEVEL * DEEPEST as f32);
        assert_eq!(steps_in(Some(3)), 3.);
        assert_eq!(steps_in(None), 0.);
    }

    /// The mark is told to VoiceOver by the list, which keeps the focus, and
    /// each row says what it is and what it ends with.
    #[gpui::test]
    fn the_rows_say_what_they_are(cx: &mut TestAppContext) {
        let said = heard::of(cx, |_, cx| {
            let rows = [
                DropRow::new(Sign::Glyph(FpIcon::TypeWeb), "Web login")
                    .chosen(true)
                    .end(End::Digit(1)),
                DropRow::new(Sign::Room, "Mail").chosen(false),
                DropRow::new(Sign::Glyph(FpIcon::Plus), "New folder").end(End::Keys("shift-cmd-n")),
                DropRow::new(Sign::Glyph(FpIcon::Message), "From a message")
                    .end(End::KeysUnseen("shift-cmd-v")),
                DropRow::new(Sign::Room, "Personal").end(End::Words("no folder".into())),
            ];
            let hands = Hands::default();
            div()
                .children(super::rows(
                    &"list".into(),
                    &rows,
                    1,
                    Speaks::Menu,
                    &hands,
                    cx,
                ))
                .into_any_element()
        });
        let seen: Vec<_> = said
            .iter()
            .map(|row| {
                let texts = [&*row.name, &*row.description, &*row.keys];
                (row.role, texts, row.toggled)
            })
            .collect();
        let (on, off) = (accesskit::Toggled::True, accesskit::Toggled::False);
        let (radio, item) = (Role::MenuItemRadio, Role::MenuItem);
        assert_eq!(
            seen,
            [
                (radio, ["Web login", "", "1"], Some(on)),
                (radio, ["Mail", "", ""], Some(off)),
                (item, ["New folder", "", "⇧⌘N"], None),
                (item, ["From a message", "", "⇧⌘V"], None),
                (item, ["Personal", "no folder", ""], None),
            ]
        );
        assert!(said.iter().all(|row| row.pressable));
    }

    /// Keys leave their room to the label, drawn or not, and what stands behind
    /// a name gives way before the name does.
    #[gpui::test]
    fn the_name_of_a_row_is_cut_last(cx: &mut TestAppContext) {
        let mut drawn = |width: Pixels, end: End, behind: Option<&'static str>| {
            let cx = probe::window(cx, move |_, cx| {
                let mut folder = DropRow::new(Sign::Glyph(FpIcon::Folder), "Testsysteme und mehr")
                    .end(end.clone());
                folder.behind = behind.map(Into::into);
                let hands = Hands::default();
                let list = row(&"list".into(), 0, &folder, false, Speaks::Menu, &hands, cx);
                div().w(width).child(list).into_any_element()
            });
            cx.debug_bounds("fp-drop-label").expect("the name")
        };
        // As wide as the name needs, and a little more.
        let name = drawn(px(900.), End::Nothing, None);
        let width = name.right() + px(30.);
        let mut is_cut =
            |end, behind| drawn(width, end, behind).size.width < name.size.width - px(0.5);
        assert!(!is_cut(End::Nothing, None));
        assert!(!is_cut(End::KeysUnseen("shift-cmd-n"), None));
        assert!(!is_cut(End::Keys("shift-cmd-n"), None), "they go first");
        assert!(is_cut(End::Words("no folder".into()), None));
        let long = "Nordhafen AG, S/4HANA und noch viel weiter innen";
        assert!(!is_cut(End::Nothing, Some(long)));
    }

    /// An entry gets longer and scrolls for a list that would end below it,
    /// once, and has its own length again when the list is gone. In a window
    /// that gets lower the list is brought into view again.
    #[gpui::test]
    fn an_entry_makes_room_for_its_list(cx: &mut TestAppContext) {
        let (open, height) = (Rc::new(Cell::new(false)), Rc::new(Cell::new(300.)));
        let scroll = ScrollHandle::new();
        let (shown, kept, high) = (open.clone(), scroll.clone(), height.clone());
        let room = HangRoom::default();
        let cx = probe::window(cx, move |_, _| {
            let list = div()
                .debug_selector(|| "hung".into())
                .flex_none()
                .w(px(200.))
                .h(px(180.));
            let more = room.begin(&kept);
            let ends = room.clone();
            let word = div().relative().mt(px(250.)).h(px(20.)).children(
                shown
                    .get()
                    .then(|| hang(list, Hangs::Left(0.), 20., Some(&room))),
            );
            div()
                .debug_selector(|| "entry".into())
                .id("entry")
                .relative()
                .w(px(300.))
                .h(px(high.get()))
                .overflow_y_scroll()
                .track_scroll(&kept)
                .child(div().h(px(300.) + more).flex_none().child(word))
                .child(canvas(move |_, window, _| ends.end(window), |_, _, _, _| {}).absolute())
                .into_any_element()
        });
        let settle = |cx: &mut VisualTestContext| {
            for _ in 0..3 {
                draw(cx);
            }
        };
        settle(cx);
        assert_eq!(scroll.offset().y, px(0.));
        open.set(true);
        settle(cx);
        let ends_in_it = |cx: &mut VisualTestContext| {
            let entry = cx.debug_bounds("entry").expect("the entry");
            let list = cx.debug_bounds("hung").expect("the list");
            let left = entry.bottom() - list.bottom() - px(FOOT);
            assert!(left.abs() < px(1.), "{list:?}");
        };
        ends_in_it(cx);
        // It moves once for a list.
        scroll.set_offset(point(px(0.), px(-20.)));
        settle(cx);
        assert_eq!(scroll.offset().y, px(-20.));
        height.set(250.);
        settle(cx);
        ends_in_it(cx);
        open.set(false);
        settle(cx);
        assert_eq!(scroll.max_offset().y, px(50.), "its own length");
    }
}
