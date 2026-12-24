//! The two menus of the window: which kinds the list shows, and what else
//! can be done with an entry.
//!
//! A menu hangs under the button that opened it. The arrow keys move in it,
//! Return runs a row, and Escape or a click elsewhere closes it. While it is
//! open it has the keyboard, so that VoiceOver is in it.

use std::time::Instant;

use gpui::{
    Anchor, AnyElement, App, BoxShadow, ClickEvent, Context, FocusHandle, InteractiveElement as _,
    IntoElement as _, ParentElement as _, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, WeakEntity, Window, accesskit, anchored, deferred, div, point,
    prelude::FluentBuilder as _, px,
};

use super::{MainView, on};
use crate::app::actions::{DuplicateEntry, MoveEntryToGroup};
use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::components::Shortcut;
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{TextStyle, TextStyled as _, tabular_figures, u};
use crate::ui::vm::main::{ListKind, Page};

/// How wide a menu is, in points.
pub(super) const WIDTH: f32 = 240.;

/// Which menu is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MenuKind {
    /// The kinds to narrow the list to.
    Kinds,
    /// What else to do with the entry.
    Entry,
}

/// The open menu, and the row the keys are on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct OpenMenu {
    pub kind: MenuKind,
    pub at: usize,
}

/// What a row does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Runs {
    Show(Option<ListKind>),
    Duplicate,
    Move,
    /// Hides the notice of the entry on "Security", or shows it again.
    HideNotice(bool),
    ToTrash,
}

pub(super) struct MenuRow {
    pub label: SharedString,
    pub runs: Runs,
    /// The keys that do the same.
    keys: Option<&'static str>,
    count: Option<usize>,
    chosen: Option<bool>,
}

impl MainView {
    /// The rows of a menu, or none when there is nothing to choose from.
    pub(super) fn menu_rows(&self, kind: MenuKind) -> Vec<MenuRow> {
        match kind {
            MenuKind::Kinds => {
                let kinds = self.vm.list().map(|list| list.head.kinds.as_slice());
                kinds
                    .unwrap_or_default()
                    .iter()
                    .map(|kind| MenuRow {
                        label: kind.word.clone(),
                        runs: Runs::Show(kind.kind),
                        keys: None,
                        count: Some(kind.count),
                        chosen: Some(kind.chosen),
                    })
                    .collect()
            }
            MenuKind::Entry => {
                let live = self
                    .vm
                    .page()
                    .and_then(Page::entry)
                    .is_some_and(|page| !page.in_trash);
                if !live {
                    return Vec::new();
                }
                let row = |label, runs, keys| MenuRow {
                    label,
                    runs,
                    keys,
                    count: None,
                    chosen: None,
                };
                let goes = if self.vm.trash_is_off() {
                    tr!("main.action.delete_forever")
                } else {
                    tr!("main.menu.to_trash")
                };
                let mut rows = vec![
                    row(tr!("main.menu.duplicate"), Runs::Duplicate, None),
                    row(tr!("main.menu.move"), Runs::Move, None),
                ];
                rows.extend(self.vm.hide_notice().map(|hide| MenuRow {
                    chosen: Some(hide.on),
                    ..row(hide.word.clone(), Runs::HideNotice(!hide.on), None)
                }));
                rows.push(row(goes, Runs::ToTrash, Some("cmd-backspace")));
                rows
            }
        }
    }

    pub(super) fn menu_is_open(&self, kind: MenuKind) -> bool {
        self.menu.is_some_and(|menu| menu.kind == kind)
    }

    /// The button of a menu was pressed. A press of the mouse outside an open
    /// menu closes it, also one on its own button. The click such a press
    /// ends in closed the menu and does not open it again.
    pub(super) fn toggle_menu(
        &mut self,
        kind: MenuKind,
        click: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.began(click, cx).over == Some(kind) {
            return;
        }
        if self.menu_is_open(kind) {
            self.close_menu(window, cx);
            return;
        }
        let rows = self.menu_rows(kind);
        if rows.is_empty() {
            return;
        }
        let at = rows
            .iter()
            .position(|row| row.chosen == Some(true))
            .unwrap_or(0);
        self.menu = Some(OpenMenu { kind, at });
        self.opens_over_the_page();
        window.focus(&self.menu_focus, cx);
        self.menu_changed(cx);
    }

    /// The one way a menu ends, whatever ends it: the panes that show it are
    /// cached and have to hear of it, and what had the keyboard is gone.
    pub(super) fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            if self.menu_focus.is_focused(window) {
                self.take_focus(window, cx);
            }
            self.menu_changed(cx);
        }
    }

    fn menu_changed(&self, cx: &mut Context<Self>) {
        self.list_pane.update(cx, |_, cx| cx.notify());
        self.page_pane.update(cx, |_, cx| cx.notify());
    }

    /// The pointer moved over the row `at`. There is one mark for the keys
    /// and the pointer, and it goes with the one that moved last.
    fn point_in_menu(&mut self, kind: MenuKind, at: usize, cx: &mut Context<Self>) {
        let there = OpenMenu { kind, at };
        if self.menu_is_open(kind) && self.menu != Some(there) {
            self.menu = Some(there);
            self.menu_changed(cx);
        }
    }

    /// ↑ and ↓ in the open menu. They stop at its ends.
    pub(super) fn move_in_menu(&mut self, delta: isize, cx: &mut Context<Self>) {
        if let Some(menu) = self.menu {
            let last = self.menu_rows(menu.kind).len().saturating_sub(1);
            let at = menu.at.saturating_add_signed(delta).min(last);
            self.menu = Some(OpenMenu { at, ..menu });
            self.menu_changed(cx);
        }
    }

    /// The row `at` of the menu `kind` was chosen, by a press that began at
    /// `began`.
    pub(super) fn run_menu_row(
        &mut self,
        kind: MenuKind,
        at: usize,
        began: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A menu that is about another entry by now, or has other rows, is
        // not the one that was chosen from.
        let row = |main: &Self| main.menu_rows(kind).get(at).map(|row| row.runs);
        let meant = row(self);
        let means = match kind {
            MenuKind::Kinds => {
                self.catch_up(window, cx);
                true
            }
            MenuKind::Entry => self.means_the_entry(began, window, cx),
        };
        let runs =
            row(self).filter(|runs| means && self.menu_is_open(kind) && meant == Some(*runs));
        self.close_menu(window, cx);
        match runs {
            Some(Runs::Show(kind)) => self.show_kind(kind, window, cx),
            Some(Runs::Duplicate) => self.hand_on(&DuplicateEntry, window, cx),
            Some(Runs::HideNotice(hidden)) => self.hide_shown_notice(hidden, window, cx),
            Some(Runs::Move) => self.hand_on(&MoveEntryToGroup, window, cx),
            // Not by its key: that one waits when nobody has picked the entry,
            // and this menu is the one of the entry it hangs on.
            Some(Runs::ToTrash) => self.delete_shown(window, cx),
            None => {}
        }
    }
}

/// The menu `kind` while it is open, hung with its right upper corner under
/// the place this stands in, which has no size. It is drawn over everything.
pub(super) fn hanging(
    main: &MainView,
    kind: MenuKind,
    this: &WeakEntity<MainView>,
    cx: &App,
) -> Option<AnyElement> {
    let open = main.menu.filter(|menu| menu.kind == kind)?;
    let rows = main.menu_rows(kind);
    if rows.is_empty() {
        return None;
    }
    let menu = list(rows, open, &main.menu_focus, this.clone(), cx);
    let hung = anchored()
        .anchor(Anchor::TopRight)
        .offset(point(px(0.), px(dimension::SPACE_4)))
        .snap_to_window_with_margin(px(dimension::SPACE_8))
        .child(menu);
    Some(
        div()
            .size_0()
            .child(deferred(hung).with_priority(1))
            .into_any_element(),
    )
}

/// The button `anchor` with its menu under it. The right edges of both are
/// the same.
pub(super) fn with_menu(
    anchor: AnyElement,
    main: &MainView,
    kind: MenuKind,
    this: &WeakEntity<MainView>,
    cx: &App,
) -> AnyElement {
    div()
        .debug_selector(|| "fp-menu-button".into())
        .relative()
        .flex_none()
        .child(anchor)
        .children(
            hanging(main, kind, this, cx)
                .map(|menu| div().absolute().right_0().bottom_0().child(menu)),
        )
        .into_any_element()
}

fn list(
    rows: Vec<MenuRow>,
    open: OpenMenu,
    focus: &FocusHandle,
    this: WeakEntity<MainView>,
    cx: &App,
) -> AnyElement {
    let colors = cx.ds().colors;
    let shadows: Vec<BoxShadow> = colors
        .raised
        .iter()
        .map(|layer| BoxShadow {
            color: layer.color.hsla,
            offset: point(px(0.), px(layer.offset_y)),
            blur_radius: px(layer.blur),
            spread_radius: px(layer.spread),
            inset: layer.inset,
        })
        .collect();
    let name = match open.kind {
        MenuKind::Kinds => tr!("main.kind.any"),
        MenuKind::Entry => tr!("main.tools.more"),
    };
    let of = rows.len();
    // One row with a check mark moves all of them in.
    let marks = rows.iter().any(|row| row.chosen == Some(true));
    let kind = open.kind;
    div()
        .id("main-menu")
        .debug_selector(|| "fp-main-menu".into())
        .role(Role::Menu)
        .aria_label(name)
        .track_focus(focus)
        .occlude()
        .flex()
        .flex_col()
        .w(u(WIDTH))
        .p(u(dimension::SPACE_6))
        .rounded(px(dimension::RADIUS_LG))
        .bg(colors.bg_elevated.hsla)
        .shadow(shadows)
        .on_mouse_down_out(on(&this, move |main, _, window, cx| {
            main.close_menu(window, cx);
        }))
        .children(rows.into_iter().enumerate().map(|(at, row)| {
            let label = match row.count {
                Some(count) => SharedString::from(format!("{}, {count}", row.label)),
                None => row.label.clone(),
            };
            let keys = row
                .keys
                .map(|keys| Shortcut::from_keystroke(keys, row.label.clone()).keys_text());
            div()
                .id(("main-menu-row", at))
                .debug_selector(move || format!("fp-main-menu-row-{at}"))
                .role(Role::MenuItem)
                .aria_label(label)
                .aria_position_in_set(at + 1)
                .aria_size_of_set(of)
                .when_some(keys.clone(), |this, keys| this.aria_keyshortcuts(keys))
                .when_some(row.chosen, |this, chosen| {
                    this.aria_toggled(if chosen {
                        accesskit::Toggled::True
                    } else {
                        accesskit::Toggled::False
                    })
                })
                .flex()
                .items_center()
                .gap(u(dimension::SPACE_8))
                .h(u(dimension::HEIGHT_ACTION))
                .px(u(dimension::SPACE_8))
                .rounded(px(dimension::RADIUS_SM))
                .cursor_pointer()
                .text_style(TextStyle::Body)
                .text_color(colors.text_primary.hsla)
                .relative()
                // The mark of the list in quick access. Its edge shows with
                // increased contrast only.
                .when(at == open.at, |this| {
                    this.bg(colors.action_selected_bg.hsla).child(
                        div()
                            .absolute()
                            .inset_0()
                            .border_1()
                            .border_color(colors.row_selected_border.hsla)
                            .rounded(px(dimension::RADIUS_SM)),
                    )
                })
                .on_mouse_move(on(&this, move |main, _, _, cx| {
                    main.point_in_menu(kind, at, cx);
                }))
                .on_a11y_action(accesskit::Action::Click, {
                    let this = this.clone();
                    move |_, window, cx| {
                        let _ = this.update(cx, |main, cx| {
                            let now = cx.background_executor().now();
                            main.run_menu_row(kind, at, now, window, cx);
                        });
                    }
                })
                .on_click(on(&this, move |main, click: &ClickEvent, window, cx| {
                    let began = main.began(click, cx);
                    main.run_menu_row(kind, at, began.at, window, cx);
                }))
                .when(marks, |this| {
                    let chosen = row.chosen == Some(true);
                    this.child(div().flex_none().w(u(16.)).children(chosen.then(|| {
                        glyph(FpIcon::Check, IconSize::Standard16)
                            .text_color(colors.text_primary.hsla)
                    })))
                })
                .child(div().flex_1().min_w(px(0.)).child(row.label.clone()))
                // As beside every other verb of this window.
                .children(keys.map(|keys| {
                    div()
                        .flex_none()
                        .text_style(TextStyle::Caption)
                        .text_color(colors.text_tertiary.hsla)
                        .child(keys)
                }))
                .children(row.count.map(|count| {
                    div()
                        .flex_none()
                        .font_features(tabular_figures())
                        .text_color(colors.text_secondary.hsla)
                        .child(count.to_string())
                }))
        }))
        .into_any_element()
}
