//! What a window tells about its input: that somebody is there, for the
//! auto-lock, and whether it was a key or the pointer, because nothing moves
//! after a key press. And that it came to the front, for the display after
//! typing.
//!
//! Nothing here calls `cx.notify`: only the auto-lock task reads the clock, on
//! its own schedule, and motion reads the kind when something is about to move.

use gpui::{
    App, Context, DispatchPhase, InputEvent as _, IntoElement, MouseDownEvent, MouseMoveEvent,
    ScrollWheelEvent, Styled as _, Subscription, Window, canvas,
};

use crate::app::services::activity::{self, ActivitySource};
use crate::ui::ds::motion::{self, Input};
use crate::ui::windows::hud;

/// Every window of FerrisPass calls this as it is made: its key presses count
/// ([`count_key_presses`]), and the display after typing goes when somebody
/// comes to it. Quick access has its own way for both.
pub fn follow<T: 'static>(window: &mut Window, cx: &mut Context<T>) -> Subscription {
    let front = cx.observe_window_activation(window, |_, window, cx| {
        if window.is_window_active() {
            // The display looks at the main window, and this may be it.
            cx.defer(hud::a_window_came_to_the_front);
        }
    });
    Subscription::join(count_key_presses(window, cx), front)
}

/// Every key press in `window`, typed text and shortcuts alike. The
/// interceptor sees a key before key bindings and text input do; a key
/// listener on an element only gets the keys no action took, so it missed
/// Cmd+C, the arrow keys and Return.
fn count_key_presses(window: &Window, cx: &mut App) -> Subscription {
    let this_window = window.window_handle();
    cx.intercept_keystrokes(move |_, window, cx| {
        if window.window_handle() == this_window {
            note(Input::Keyboard, cx);
        }
    })
}

/// Pointer input anywhere in the window: a click or a scroll at any time,
/// a move only while the window is in front. With another app in front
/// macOS still reports the pointer passing over the window, but that is
/// not input to FerrisPass. The listeners go on the window, painted by an
/// empty canvas, rather than on an element: a dialog that blocks the
/// pointer for everything below it would hide an element's listeners.
///
/// It also lets go of the keyboard for a file from another app.
pub fn pointer_activity() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        |_, _, window, _| {
            window.on_mouse_event(|moved: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                if window.is_window_active() {
                    note(Input::Pointer, cx);
                }
                // After a key nothing counts as under the pointer until it
                // moves, and a file that is held over the window does not
                // count as that. It could be dropped, and nothing would take
                // it. So the same move comes once more, as one of the pointer.
                if window.last_input_was_keyboard() {
                    let moved = moved.clone();
                    window.defer(cx, move |window, cx| {
                        window.dispatch_event(moved.to_platform_input(), cx);
                    });
                }
            });
            window.on_mouse_event(|_: &MouseDownEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    note(Input::Pointer, cx);
                }
            });
            window.on_mouse_event(|_: &ScrollWheelEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    note(Input::Pointer, cx);
                }
            });
        },
    )
    .absolute()
    .size_full()
}

fn note(input: Input, cx: &mut App) {
    activity::touch(ActivitySource::WindowInput);
    motion::note_input(input, cx);
}
