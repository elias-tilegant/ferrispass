//! One of several: where a new vault lies, and which of the found ones it is.
//!
//! The chosen one lies on the copper tint and has a tick at its end, so that
//! it can be told apart without the color. A click chooses and does nothing
//! else, and the main action goes on with it.
//!
//! The places are a group of radio buttons to VoiceOver, the vaults a list
//! with one that is selected. In both the arrows move the choice, which the
//! window does.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Div, ElementId, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, accesskit, div, point,
    prelude::FluentBuilder as _, px,
};

use super::super::main_window::control::inside_ring;
use super::super::main_window::nodes::spoken;
use super::super::main_window::{FOLD, GONE_ROWS, fold, fold_above, gone_above, more_below};
use super::BLEED;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::aid::AidAction as _;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};

const ROW: f32 = 52.;
const VAULT_ROW: f32 = 46.;

/// The square with a glyph at the begin of a row, on white while the row is
/// the chosen one.
pub(super) fn tile(icon: FpIcon, chosen: bool, cx: &App) -> Div {
    let colors = cx.ds().colors;
    let (surface, ink) = if chosen {
        (colors.tile_sid_bg.hsla, colors.tile_sid_text.hsla)
    } else {
        (colors.tile_bg.hsla, colors.tile_glyph.hsla)
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(u(dimension::HEIGHT_TILE))
        .rounded(px(dimension::RADIUS_MD))
        .border_1()
        .border_color(colors.tile_border.hsla)
        .bg(surface)
        .child(glyph(icon, IconSize::Standard16).text_color(ink))
}

/// The two lines of a row.
pub(super) fn lines(title: AnyElement, text: Option<AnyElement>, cx: &App) -> Div {
    div()
        .flex_1()
        .min_w(px(0.))
        .flex()
        .flex_col()
        .gap(px(1.))
        .child(
            div()
                .text_style(TextStyle::RowTitle)
                .truncate()
                .child(title),
        )
        .children(text.map(|text| {
            div()
                .text_style(TextStyle::Callout)
                .text_color(cx.ds().colors.text_secondary.hsla)
                .truncate()
                .child(text)
        }))
}

type Choose = Rc<dyn Fn(usize, &mut Window, &mut App)>;

struct Choice {
    icon: FpIcon,
    title: SharedString,
    text: SharedString,
}

/// The places for a new vault.
#[derive(IntoElement)]
pub struct Choices {
    name: SharedString,
    focus: FocusHandle,
    chosen: Option<usize>,
    choices: Vec<Choice>,
    choose: Choose,
}

impl Choices {
    /// `name` says what is chosen, "Place". The group has one place in the
    /// order of Tab, as radio buttons have, and `focus` is its.
    pub fn new(
        name: impl Into<SharedString>,
        focus: FocusHandle,
        chosen: Option<usize>,
        choose: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            name: name.into(),
            focus,
            chosen,
            choices: Vec::new(),
            choose: Rc::new(choose),
        }
    }

    pub fn choice(
        mut self,
        icon: FpIcon,
        title: impl Into<SharedString>,
        text: impl Into<SharedString>,
    ) -> Self {
        self.choices.push(Choice {
            icon,
            title: title.into(),
            text: text.into(),
        });
        self
    }
}

impl RenderOnce for Choices {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let has_keyboard = self.focus.is_focused(window);
        let ringed = has_keyboard && window.last_input_was_keyboard();
        let none_chosen = self.chosen.is_none();
        let count = self.choices.len();
        let rows: Vec<_> = (self.choices.into_iter().enumerate())
            .map(|(n, choice)| {
                let chosen = self.chosen == Some(n);
                let (press, choose) = (self.choose.clone(), self.choose.clone());
                spoken(
                    div()
                        .id(("start-choice", n))
                        .role(Role::RadioButton)
                        .aria_label(choice.title.clone())
                        .aria_description(choice.text.clone())
                        .aria_toggled(accesskit::Toggled::from(chosen))
                        .aria_position_in_set(n + 1)
                        .aria_size_of_set(count)
                        // An arrow moves the choice, and VoiceOver goes along.
                        .when(chosen && has_keyboard, |row| row.aria_active_descendant())
                        .on_aid_action(accesskit::Action::Click, move |window, cx| {
                            choose(n, window, cx);
                        }),
                )
                .debug_selector(move || format!("fp-choice-{n}"))
                .on_click(move |_, window, cx| press(n, window, cx))
                .cursor_pointer()
                .relative()
                .flex()
                .items_center()
                .gap(u(dimension::SPACE_12))
                .min_h(u(ROW))
                .pl(u(BLEED))
                .pr(u(dimension::SPACE_12))
                .rounded(px(dimension::RADIUS_MD))
                .map(|row| {
                    if chosen {
                        row.bg(colors.bg_selected.hsla)
                    } else {
                        row.hover(|style| style.bg(colors.bg_entry_hover.hsla))
                    }
                })
                .child(tile(choice.icon, chosen, cx))
                .child(lines(
                    choice.title.into_any_element(),
                    Some(choice.text.into_any_element()),
                    cx,
                ))
                .children(chosen.then(|| {
                    glyph(FpIcon::Check, IconSize::Standard16).text_color(colors.text_primary.hsla)
                }))
                .children(
                    (chosen && ringed)
                        .then(|| inside_ring(colors.focus_ring.hsla, Some(dimension::RADIUS_MD))),
                )
            })
            .collect();
        spoken(
            div()
                .id("start-choices")
                .role(Role::RadioGroup)
                .aria_label(self.name),
        )
        .track_focus(&self.focus.tab_stop(true))
        .relative()
        .flex_none()
        .mx(u(-BLEED))
        .flex()
        .flex_col()
        .gap(u(dimension::SPACE_2))
        .children(rows)
        // Where there is no chosen row to have it.
        .children(
            (none_chosen && ringed)
                .then(|| inside_ring(colors.focus_ring.hsla, Some(dimension::RADIUS_MD))),
        )
    }
}

/// One vault that was found.
pub struct VaultRow {
    pub name: SharedString,
    pub place: SharedString,
    /// When it was saved, at the end of the row.
    pub saved: Option<SharedString>,
}

/// The vaults an account can open. The field to search them stands above and
/// keeps the caret; the arrows and Return work from there.
#[derive(IntoElement)]
pub struct VaultRows {
    id: ElementId,
    name: SharedString,
    chosen: usize,
    rows: Vec<VaultRow>,
    scroll: ScrollHandle,
    has_keyboard: bool,
    choose: Choose,
}

impl VaultRows {
    pub fn new(
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        rows: Vec<VaultRow>,
        chosen: usize,
        scroll: &ScrollHandle,
        choose: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            chosen,
            rows,
            scroll: scroll.clone(),
            has_keyboard: false,
            choose: Rc::new(choose),
        }
    }

    /// The arrows move the choice now, since the field above has the keyboard.
    /// VoiceOver goes along.
    pub fn has_keyboard(mut self, has_keyboard: bool) -> Self {
        self.has_keyboard = has_keyboard;
        self
    }
}

/// Scrolls the list of vaults that `scroll` belongs to until row `n` is in view,
/// clear of the fades at its edges. A row in view moves nothing.
pub fn show_vault(scroll: &ScrollHandle, n: usize) {
    let Some(row) = scroll.bounds_for_item(n) else {
        return;
    };
    let (view, now) = (scroll.bounds(), scroll.offset());
    // A row says how large a point is with the text as it is set.
    let points = |points: f32| row.size.height * (points / VAULT_ROW);
    let highest = view.bottom() - points(FOLD) - row.bottom();
    let lowest = view.top() + points(GONE_ROWS) - row.top();
    let next = now.y.min(highest).max(lowest);
    let next = next.clamp(-scroll.max_offset().y, px(0.));
    scroll.set_offset(point(now.x, next));
}

impl RenderOnce for VaultRows {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.ds().colors;
        let count = self.rows.len();
        let rows: Vec<_> = (self.rows.into_iter().enumerate())
            .map(|(n, row)| {
                let chosen = n == self.chosen;
                let (press, choose) = (self.choose.clone(), self.choose.clone());
                let says = [Some(row.place.clone()), row.saved.clone()];
                let says: Vec<SharedString> = (says.into_iter().flatten())
                    .filter(|says| !says.is_empty())
                    .collect();
                spoken(
                    div()
                        .id(("start-vault", n))
                        .role(Role::ListBoxOption)
                        .aria_label(row.name.clone())
                        .aria_description(says.join(", "))
                        .aria_selected(chosen)
                        .aria_position_in_set(n + 1)
                        .aria_size_of_set(count)
                        .when(chosen && self.has_keyboard, |row| {
                            row.aria_active_descendant()
                        })
                        .on_aid_action(accesskit::Action::Click, move |window, cx| {
                            choose(n, window, cx);
                        }),
                )
                .debug_selector(move || format!("fp-vault-{n}"))
                .on_click(move |_, window, cx| press(n, window, cx))
                .cursor_pointer()
                .flex()
                .flex_none()
                .items_center()
                .gap(u(dimension::SPACE_12))
                .h(u(VAULT_ROW))
                .px(u(BLEED))
                .rounded(px(dimension::RADIUS_MD))
                .map(|this| {
                    if chosen {
                        this.bg(colors.bg_selected.hsla)
                    } else {
                        this.hover(|style| style.bg(colors.bg_entry_hover.hsla))
                    }
                })
                .child(tile(FpIcon::File, chosen, cx))
                .child(lines(
                    row.name.into_any_element(),
                    (!row.place.is_empty()).then(|| row.place.into_any_element()),
                    cx,
                ))
                .children(row.saved.map(|saved| {
                    div()
                        .flex_none()
                        .self_start()
                        .pt(u(5.))
                        .text_style(TextStyle::Callout)
                        .text_color(colors.text_secondary.hsla)
                        .ends_at_edge()
                        .child(saved)
                }))
            })
            .collect();
        let (above, below) = (self.scroll.clone(), self.scroll.clone());
        let list = spoken(div().id(self.id).role(Role::ListBox).aria_label(self.name))
            .debug_selector(|| "fp-vault-rows".into())
            .flex_initial()
            .min_h(px(0.))
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .children(rows);
        // As high as its rows, and it scrolls where they do not fit.
        div()
            .relative()
            .flex_initial()
            .min_h(px(0.))
            .mx(u(-BLEED))
            .flex()
            .flex_col()
            .child(list)
            .child(fold_above(colors.bg_entry.hsla, GONE_ROWS, move || {
                gone_above(&above)
            }))
            .child(fold(colors.bg_entry.hsla, move || more_below(&below)))
    }
}
