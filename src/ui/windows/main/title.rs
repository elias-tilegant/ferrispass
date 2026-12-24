//! The upper edge of the window: where the three buttons of macOS are, and
//! what moves the window.
//!
//! The window has no title bar of its own. The first line of the list, of the
//! entry and of the sidebar take its place, and what lies behind them moves
//! the window. The screens that are still the old ones know nothing about
//! that, so they stand below a strip of the same height.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    App, Div, InteractiveElement as _, MouseButton, Pixels, Point, Stateful, Styled as _,
    TitlebarOptions, Window, div, point, px,
};

use crate::ui::ds::components::main_window::{GROUND_MARGIN, ListZone};
use crate::ui::ds::tokens::TEXT_SIZE_STANDARD;
use crate::ui::ds::typography::u;

/// The first line of the sidebar and of the list, in points.
const SIDEBAR_LINE: f32 = 44.;
const LIST_LINE: f32 = ListZone::HEIGHT;

/// How much of the upper edge the screens that are still the old ones leave
/// free for the buttons of the window, in points.
pub const STRIP: f32 = GROUND_MARGIN + SIDEBAR_LINE - 8.;

/// The lowest size of the window. The list and the entry have their least
/// width beside the sidebar then.
pub const LEAST_SIZE: (f32, f32) = (900., 600.);

/// Where the first button begins, how high one is, and where the third one
/// ends, in pixels. macOS draws them, at the same size whatever the text is.
/// The first one stands in the middle over the glyphs of the places.
const BUTTONS_LEFT: f32 = 19.;
const BUTTON_HEIGHT: f32 = 14.;
pub(super) const BUTTONS_END: f32 = BUTTONS_LEFT + 54.;

/// What the window is opened with: no title bar, and the buttons on the
/// ground, in the middle of the first line of the sidebar.
pub fn titlebar(title: impl Into<gpui::SharedString>, text_size: f32) -> TitlebarOptions {
    TitlebarOptions {
        title: Some(title.into()),
        appears_transparent: true,
        traffic_light_position: Some(buttons_at(true, text_size)),
    }
}

/// Where the buttons of the window stand. With the sidebar hidden they are
/// in the first line of the list, which is higher.
pub(super) fn buttons_at(sidebar: bool, text_size: f32) -> Point<Pixels> {
    let line = if sidebar { SIDEBAR_LINE } else { LIST_LINE };
    let middle = GROUND_MARGIN + line / 2. * text_size / TEXT_SIZE_STANDARD;
    point(px(BUTTONS_LEFT), px((middle - BUTTON_HEIGHT / 2.).round()))
}

/// The upper edge of the window, which moves it: a drag moves, a double
/// click does what macOS is set to do. It lies behind everything else, and a
/// press on something that takes the focus, a button or the search field, is
/// not a press on it.
pub fn moves_the_window(id: &'static str, window: &mut Window, cx: &mut App) -> Stateful<Div> {
    let held: Rc<Cell<bool>> = window
        .use_keyed_state(id, cx, |_, _| Rc::new(Cell::new(false)))
        .read(cx)
        .clone();
    let (pressed, moved) = (held.clone(), held.clone());
    div()
        .id(id)
        .debug_selector(move || id.into())
        .w_full()
        .h(u(LIST_LINE + GROUND_MARGIN))
        .on_mouse_down(MouseButton::Left, move |press, window, _| {
            if window.default_prevented() {
                return;
            }
            let twice = press.click_count == 2;
            pressed.set(!twice);
            if twice {
                window.titlebar_double_click();
            }
        })
        .on_mouse_move(move |at, window, _| {
            if at.pressed_button == Some(MouseButton::Left) && moved.replace(false) {
                window.start_window_move();
            }
        })
        .on_mouse_up(MouseButton::Left, move |_, _, _| held.set(false))
}
