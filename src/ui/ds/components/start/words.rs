//! The five words of a master password: to read, to type from memory and to
//! copy down on paper.
//!
//! They stand in the same grid each time, three and two, and the free place
//! at the end holds what one can do with them. So a word keeps its place from
//! the first page to the last, and the place helps to remember it.
//!
//! - [`WordTiles`] shows them. VoiceOver reads one text and not five.
//! - [`WordSlots`] is where they are typed. Each is a field with a name of its
//!   own. The part draws a word and a caret and takes no text itself: the
//!   window says where the text goes, so that it never passes through a
//!   string that nobody wipes.
//! - [`WrittenPassword`] is the one tile for an own password.
//!
//! All of them hold a secret only while it shows, and give it to VoiceOver
//! only while VoiceOver runs.

use std::rc::Rc;

use gpui::{
    App, Bounds, ClickEvent, Div, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, RenderOnce, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, div, prelude::FluentBuilder as _,
    px,
};
use zeroize::Zeroizing;

use super::super::button::{ClickHandler, PRESSED_OPACITY};
use super::super::die::{Die, DieFace};
use super::super::main_window::control::{Press, outside_ring};
use super::super::main_window::nodes::spoken;
use super::super::main_window::{fold, more_below};
use super::field::ring;
use super::frame::{BAR, Stage, height_of};
use super::page::text;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::motion;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{MEDIUM, TextStyle, TextStyled as _, u};

const COLUMNS: usize = 3;
const GAP: f32 = dimension::SPACE_8;
const TILE: f32 = 72.;
/// On a page that is higher than its room, once its air is gone.
const TILE_LEAST: f32 = 60.;
/// On the ground there is less room above the sheet.
const TILE_ON_THE_GROUND: f32 = 64.;
const INSET: f32 = 12.;
const NUMBER_ABOVE: f32 = 10.;

/// How far the words on the ground end above the sheet.
const WORDS_BELOW: f32 = 18.;
const PASSWORD: f32 = 80.;
/// The least room between the sheet and an own password.
const PASSWORD_BELOW: f32 = dimension::SPACE_8;
/// An own password with more letters is written smaller. So one of 200 is
/// there as a whole in every window, also in the lowest.
const LONG: usize = 80;

/// How wide what stands on the ground is: as wide as what is on the sheet.
const COLUMN: f32 = 380.;

/// The free place behind the fifth word.
#[derive(IntoElement)]
pub struct SideCell(Side);

enum Side {
    Verb {
        press: Press,
        label: SharedString,
        picture: Picture,
    },
    Words(SharedString),
}

enum Picture {
    Glyph(FpIcon),
    Die,
}

impl SideCell {
    fn verb(id: &'static str, label: SharedString, name: SharedString, picture: Picture) -> Self {
        Self(Side::Verb {
            press: Press::new(id, name),
            label,
            picture,
        })
    }

    /// The die that rolls other words. `name` says more than the label: what
    /// is rolled. It rolls after a click, and the words are new before that.
    pub fn roll(
        id: &'static str,
        label: impl Into<SharedString>,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        let label = label.into();
        Self::verb(id, label.clone(), label, Picture::Die).on_click(Rc::new(handler))
    }

    /// The eye that shows the words again.
    pub fn look(
        id: &'static str,
        label: impl Into<SharedString>,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        let label = label.into();
        Self::verb(id, label.clone(), label, Picture::Glyph(FpIcon::Eye)).on_click(Rc::new(handler))
    }

    /// How the words are typed, beside those on the ground.
    pub fn words(words: impl Into<SharedString>) -> Self {
        Self(Side::Words(words.into()))
    }

    fn on_click(mut self, handler: ClickHandler) -> Self {
        if let Side::Verb { press, .. } = &mut self.0 {
            press.handler = Some(handler);
        }
        self
    }
}

impl RenderOnce for SideCell {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        const GROUP: &str = "fp-side-cell";
        let colors = cx.ds().colors;
        let (mut press, label, picture) = match self.0 {
            Side::Words(words) => {
                return div()
                    .size_full()
                    .flex()
                    .items_center()
                    .pl(u(INSET))
                    .text_style(TextStyle::Callout)
                    .text_color(colors.ground_text_secondary.hsla)
                    .child(
                        spoken(text("start-how", &words))
                            .flex_1()
                            .min_w(px(0.))
                            .child(words),
                    );
            }
            Side::Verb {
                press,
                label,
                picture,
            } => (press, label, picture),
        };
        let (quiet, ink) = (colors.text_secondary.hsla, colors.text_primary.hsla);
        let drawn = match picture {
            Picture::Glyph(icon) => glyph(icon, IconSize::Words24)
                .text_color(quiet)
                .group_hover(GROUP, |style| style.text_color(ink))
                .into_any_element(),
            Picture::Die => {
                let die =
                    window.use_keyed_state((press.id.clone(), "die"), cx, |_, _| Die::default());
                let face: DieFace = die.read(cx).face().large();
                if let Some(handler) = press.handler.take() {
                    let die = die.clone();
                    press.handler = Some(Rc::new(move |click, window, cx| {
                        handler(click, window, cx);
                        die.read(cx).clone().roll(motion::input_of(click), cx);
                    }));
                }
                face.into_any_element()
            }
        };
        let cell = div()
            .debug_selector(|| "fp-side-cell".into())
            .relative()
            .group(GROUP)
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(u(dimension::SPACE_8))
            .rounded(px(dimension::RADIUS_LG))
            .text_style(TextStyle::Callout)
            .font_weight(MEDIUM)
            .text_color(quiet)
            .hover(|style| style.bg(colors.bg_entry_hover.hsla).text_color(ink))
            .child(drawn)
            .child(label);
        let (cell, ringed) = press.make(cell, window, cx);
        div().size_full().child(
            spoken(cell.active(|style| style.opacity(PRESSED_OPACITY))).children(
                ringed.then(|| outside_ring(colors.focus_ring.hsla, Some(dimension::RADIUS_LG))),
            ),
        )
    }
}

/// How high the grid is with cells of `height`.
const fn grid_of(height: f32) -> f32 {
    2. * height + GAP
}

/// Five cells and the free place, three in a row. The rows share the height of
/// the box they are in.
fn grid(cells: Vec<Div>, side: SideCell) -> Div {
    let mut cells: Vec<Div> = cells;
    cells.push(div().child(side));
    let mut rows = Vec::new();
    while !cells.is_empty() {
        let rest = cells.split_off(cells.len().min(COLUMNS));
        rows.push(
            div()
                .flex_1()
                .min_h(px(0.))
                .flex()
                .w_full()
                .gap(u(GAP))
                .children(
                    (cells.into_iter())
                        .map(|cell| cell.flex_1().flex_basis(px(0.)).min_w(px(0.)).h_full()),
                ),
        );
        cells = rest;
    }
    div()
        .size_full()
        .flex()
        .flex_col()
        .gap(u(GAP))
        .children(rows)
}

/// The number of a word, in the corner of its cell.
fn number(n: usize) -> Div {
    div()
        .absolute()
        .top(u(NUMBER_ABOVE))
        .left(u(INSET))
        .text_style(TextStyle::Caption)
        .child((n + 1).to_string())
}

/// The words to read.
#[derive(IntoElement)]
pub struct WordTiles {
    name: SharedString,
    words: Vec<Zeroizing<String>>,
    side: SideCell,
    assistive: bool,
    on_the_ground: bool,
}

impl WordTiles {
    /// `name` is what VoiceOver calls the words, "Your master password".
    pub fn new(
        name: impl Into<SharedString>,
        words: impl IntoIterator<Item = Zeroizing<String>>,
        side: SideCell,
    ) -> Self {
        Self {
            name: name.into(),
            words: words.into_iter().collect(),
            side,
            assistive: false,
            on_the_ground: false,
        }
    }

    /// Whether assistive technology runs. Only then do the words go into the
    /// tree.
    pub fn assistive(mut self, assistive: bool) -> Self {
        self.assistive = assistive;
        self
    }

    /// Above the sheet, to be copied by hand.
    pub fn on_the_ground(mut self) -> Self {
        self.on_the_ground = true;
        self
    }
}

impl RenderOnce for WordTiles {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let (surface, quiet, ink, height) = if self.on_the_ground {
            (
                colors.ground_selected.hsla,
                colors.ground_selected_glyph.hsla,
                colors.ground_selected_text.hsla,
                TILE_ON_THE_GROUND,
            )
        } else {
            (
                colors.bg_entry_hover.hsla,
                colors.text_tertiary.hsla,
                colors.text_primary.hsla,
                TILE,
            )
        };
        // One text over all of them. The tiles write no node.
        let said = self.assistive.then(|| {
            let words: Vec<&str> = self.words.iter().map(|word| word.as_str()).collect();
            SharedString::from(words.join(" "))
        });
        let read = spoken(
            div()
                .id("start-words")
                .role(Role::Label)
                .aria_label(self.name)
                .when_some(said, |this, said| this.aria_value(said))
                .absolute()
                .inset_0(),
        );
        let cells = (self.words.iter().enumerate())
            .map(|(n, word)| {
                div()
                    .debug_selector(move || format!("fp-word-{n}"))
                    .relative()
                    .rounded(px(dimension::RADIUS_LG))
                    .bg(surface)
                    .child(number(n).text_color(quiet))
                    .child(
                        div()
                            .absolute()
                            .left(u(INSET))
                            .bottom(u(INSET))
                            .text_style(TextStyle::MonogramMd)
                            .text_color(ink)
                            .child(SharedString::from(word.as_str().to_owned())),
                    )
            })
            .collect();
        div()
            .debug_selector(|| "fp-word-tiles".into())
            .relative()
            .h(u(grid_of(height)))
            .map(|this| {
                if self.on_the_ground {
                    this.flex_none().w(u(COLUMN)).mb(u(WORDS_BELOW))
                } else {
                    let least = u(grid_of(TILE_LEAST));
                    this.flex_shrink(1.).min_h(least).w_full()
                }
            })
            .child(read)
            .child(grid(cells, self.side))
    }
}

/// An own password above the sheet, to be copied by hand. It is in the middle
/// between the bar and the sheet, and never behind one of them. What has no
/// room there scrolls.
#[derive(IntoElement)]
pub struct WrittenPassword {
    name: SharedString,
    password: Zeroizing<String>,
    assistive: bool,
}

impl WrittenPassword {
    pub fn new(name: impl Into<SharedString>, password: Zeroizing<String>) -> Self {
        Self {
            name: name.into(),
            password,
            assistive: false,
        }
    }

    /// Whether assistive technology runs. Only then does the password go
    /// into the tree.
    pub fn assistive(mut self, assistive: bool) -> Self {
        self.assistive = assistive;
        self
    }
}

impl RenderOnce for WrittenPassword {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let password = SharedString::from(self.password.as_str().to_owned());
        let (letters, air) = if self.password.chars().count() > LONG {
            (TextStyle::Identifier, dimension::SPACE_8)
        } else {
            (TextStyle::MonogramMd, dimension::SPACE_12)
        };
        let scroll =
            window.use_keyed_state("start-password-scroll", cx, |_, _| ScrollHandle::default());
        let scroll = scroll.read(cx).clone();
        let more = scroll.clone();
        let written = div()
            .relative()
            .w_full()
            .min_h(px(0.))
            .flex()
            .flex_col()
            .child(
                div()
                    .id("start-password-text")
                    .w_full()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .child(
                        div()
                            .debug_selector(|| "fp-written-text".into())
                            .flex_none()
                            .text_style(letters)
                            .text_color(colors.ground_selected_text.hsla)
                            .child(password.clone()),
                    ),
            )
            .child(fold(colors.ground_selected.hsla, move || more_below(&more)));
        let tile = spoken(
            div()
                .id("start-password")
                .debug_selector(|| "fp-written-password".into())
                .role(Role::Label)
                .aria_label(self.name.clone())
                .when(self.assistive, |this| this.aria_value(password)),
        )
        .w_full()
        .min_h(u(PASSWORD))
        .px(u(dimension::SPACE_16))
        .py(u(air))
        .rounded(px(dimension::RADIUS_LG))
        .bg(colors.ground_selected.hsla)
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(u(dimension::SPACE_6))
        .text_center()
        .child(
            div()
                .flex_none()
                .text_style(TextStyle::Caption)
                .text_color(colors.ground_selected_glyph.hsla)
                .child(self.name),
        )
        .child(written);
        let room = Stage::High.height_in(height_of(window)) - BAR;
        div()
            .flex_none()
            .w(u(COLUMN))
            .h(u(room))
            .pb(u(PASSWORD_BELOW))
            .flex()
            .flex_col()
            .justify_center()
            .child(tile)
    }
}

/// What is known about a word that was typed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SlotMark {
    #[default]
    None,
    Right,
    Wrong,
}

/// One word to type.
pub struct Slot {
    /// "Word 3 of 5".
    pub name: SharedString,
    pub word: Zeroizing<String>,
    pub mark: SlotMark,
    pub focus: FocusHandle,
    /// What the mark means, for VoiceOver.
    pub says: Option<SharedString>,
}

/// Takes the text for the slot with the focus, which lies at these bounds.
type Listens = Rc<dyn Fn(Bounds<Pixels>, &FocusHandle, &mut Window, &mut App)>;

/// The words to type.
#[derive(IntoElement)]
pub struct WordSlots {
    slots: Vec<Slot>,
    side: SideCell,
    assistive: bool,
    listens: Listens,
}

impl WordSlots {
    /// `listens` runs while a frame is painted, for the slot with the focus.
    /// It hands the window's text input to GPUI, which is allowed at no other
    /// time.
    pub fn new(
        slots: Vec<Slot>,
        side: SideCell,
        listens: impl Fn(Bounds<Pixels>, &FocusHandle, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            slots,
            side,
            assistive: false,
            listens: Rc::new(listens),
        }
    }

    /// Whether assistive technology runs. Only then do the words go into the
    /// tree.
    pub fn assistive(mut self, assistive: bool) -> Self {
        self.assistive = assistive;
        self
    }
}

impl RenderOnce for WordSlots {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let assistive = self.assistive;
        let listens = self.listens;
        let cells = (self.slots.into_iter().enumerate())
            .map(|(n, slot)| {
                let focused = slot.focus.is_focused(window);
                let (edge, tick) = match slot.mark {
                    SlotMark::Wrong => (colors.field_border_error.hsla, false),
                    SlotMark::Right => (colors.field_border.hsla, true),
                    SlotMark::None => (colors.field_border.hsla, false),
                };
                let shown = SharedString::from(slot.word.as_str().to_owned());
                let word = div()
                    .absolute()
                    .left(u(INSET))
                    .right(u(INSET))
                    .bottom(u(INSET))
                    .h(u(TextStyle::MonogramMd.line_height()))
                    .overflow_hidden()
                    // Something too long for the field shows its end, where
                    // the caret is.
                    .flex()
                    .justify_end()
                    .child(
                        div()
                            .debug_selector(move || format!("fp-slot-text-{n}"))
                            .flex_none()
                            .h_full()
                            .flex()
                            .items_center()
                            .whitespace_nowrap()
                            .text_style(TextStyle::MonogramMd)
                            .text_color(colors.text_primary.hsla)
                            .child(shown.clone())
                            .children(focused.then(|| {
                                div()
                                    .debug_selector(|| "fp-slot-caret".into())
                                    .flex_none()
                                    .ml(px(1.))
                                    .w(px(1.5))
                                    .h(u(TextStyle::MonogramMd.size()))
                                    .bg(colors.text_primary.hsla)
                            })),
                    )
                    // Keeps every other word at the beginning.
                    .child(div().flex_1());
                let (listens, handle) = (listens.clone(), slot.focus.clone());
                let input = canvas(
                    |bounds, _, _| bounds,
                    move |_, bounds, window, cx| {
                        if handle.is_focused(window) {
                            listens(bounds, &handle, window, cx);
                        }
                    },
                )
                .absolute()
                .inset_0();
                let field = spoken(
                    div()
                        .id(("start-slot", n))
                        .role(Role::TextInput)
                        .aria_label(slot.name)
                        .when(assistive && !shown.is_empty(), |this| {
                            this.aria_value(shown)
                        })
                        .when_some(slot.says, |this, says| this.aria_description(says)),
                )
                .debug_selector(move || format!("fp-slot-{n}"))
                .track_focus(&slot.focus.tab_stop(true))
                .relative()
                .size_full()
                .cursor_text()
                .rounded(px(dimension::RADIUS_LG))
                .border_1()
                .border_color(edge)
                .bg(colors.field_bg.hsla)
                .child(number(n).text_color(colors.text_tertiary.hsla))
                .children(tick.then(|| {
                    div().absolute().top(u(9.)).right(u(10.)).child(
                        glyph(FpIcon::Check, IconSize::Standard16)
                            .text_color(colors.status_ok_text.hsla),
                    )
                }))
                .child(word)
                .child(input)
                .children(ring(focused, slot.mark == SlotMark::Wrong, cx));
                div().child(field)
            })
            .collect();
        div()
            .debug_selector(|| "fp-word-slots".into())
            .w_full()
            .h(u(grid_of(TILE)))
            .flex_none()
            .child(grid(cells, self.side))
    }
}
