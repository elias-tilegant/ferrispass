//! How a press began. Quick access and the main window both ask it.
//!
//! A click comes when the mouse button or the key is let go, and what counts
//! is what was on the screen when that went down. A question that came up in
//! between was not answered, and a menu that the press itself closed must not
//! open again. So a window notes every press as it goes down, before anything
//! in it hears of the press, and asks here once the click comes.
//!
//! A key that is held down goes down again and again. It began only once.

use std::time::Instant;

use gpui::{ClickEvent, MouseButton, MouseDownEvent};

use crate::platform::key_repeat;
use crate::ui::ds::components::is_voiceover_press;

/// How a click began. `Open` says what was open over the window then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Began<Open> {
    /// On GPUI's clock.
    pub at: Instant,
    /// With Return or Space on the element. VoiceOver's press is no key.
    pub by_key: bool,
    /// The press ran one of the rows of what was open or closed it, and was
    /// not meant for what stands in its place now.
    pub over: Option<Open>,
}

/// The last press of a key and the last one of the mouse in a window.
#[derive(Clone, Copy, Debug)]
pub struct Presses<Open> {
    key: Option<Began<Open>>,
    mouse: Option<Began<Open>>,
    /// The window has asked for another press.
    asked_again: bool,
}

impl<Open> Default for Presses<Open> {
    fn default() -> Self {
        Self {
            key: None,
            mouse: None,
            asked_again: false,
        }
    }
}

impl<Open: Copy> Presses<Open> {
    /// A key went down at `now`. The repeats of one that is held do not count.
    pub fn key_down(&mut self, now: Instant) {
        if !key_repeat::is_a_repeat() {
            self.key = Some(Began {
                at: now,
                by_key: true,
                over: None,
            });
        }
    }

    /// The mouse went down at `now`, with `open` over the window. Only the
    /// left button makes a click. A double click is one press and began with
    /// its first half: the second is meant for what was there then.
    pub fn mouse_down(&mut self, event: &MouseDownEvent, now: Instant, open: Option<Open>) {
        if event.button != MouseButton::Left {
            return;
        }
        let is_answer = std::mem::take(&mut self.asked_again);
        let first_half = (self.mouse).filter(|_| event.click_count > 1 && !is_answer);
        self.mouse = Some(Began {
            at: first_half.map_or(now, |began| began.at),
            by_key: false,
            over: open.or(first_half.and_then(|began| began.over)),
        });
    }

    /// The last press came too early, and the window says so and asks for
    /// another. That one is no second half, however fast it comes.
    pub fn ask_again(&mut self) {
        self.asked_again = true;
    }

    /// How `click`, which comes at `now`, began. For VoiceOver's press nothing
    /// went down, so it begins when it comes.
    pub fn began(&self, click: &ClickEvent, now: Instant) -> Began<Open> {
        let pressed = match click {
            ClickEvent::Mouse(_) => self.mouse,
            ClickEvent::Keyboard(_) if !is_voiceover_press(click) => self.key,
            _ => None,
        };
        pressed.unwrap_or(Began {
            at: now,
            by_key: false,
            over: None,
        })
    }

    /// When the last key went down. That is the key of a command that runs now,
    /// also if it has been held since.
    pub fn key_went_down_at(&self) -> Option<Instant> {
        self.key.map(|key| key.at)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use gpui::{Bounds, KeyboardClickEvent, MouseClickEvent, point, px, size};

    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Menu;

    fn down(click_count: usize) -> MouseDownEvent {
        MouseDownEvent {
            click_count,
            ..MouseDownEvent::default()
        }
    }

    fn mouse() -> ClickEvent {
        ClickEvent::Mouse(MouseClickEvent::default())
    }

    fn key() -> ClickEvent {
        ClickEvent::Keyboard(KeyboardClickEvent {
            bounds: Bounds::new(point(px(0.), px(0.)), size(px(80.), px(30.))),
            ..KeyboardClickEvent::default()
        })
    }

    /// Each click goes by the press that led to it, and a held key by the
    /// moment it went down first.
    #[test]
    fn a_click_began_when_its_button_or_key_went_down() {
        let start = Instant::now();
        let at = |millis| start + Duration::from_millis(millis);
        let mut presses = Presses::<Menu>::default();
        presses.key_down(at(100));
        presses.mouse_down(&down(1), at(200), Some(Menu));
        key_repeat::fake::set_held(true);
        presses.key_down(at(600));
        key_repeat::fake::set_held(false);

        let key = presses.began(&key(), at(900));
        assert_eq!((key.at, key.by_key, key.over), (at(100), true, None));
        let mouse = presses.began(&mouse(), at(900));
        assert_eq!(mouse.at, at(200));
        assert_eq!((mouse.by_key, mouse.over), (false, Some(Menu)));
        let voiceover = presses.began(&ClickEvent::default(), at(900));
        assert_eq!(voiceover.at, at(900), "nothing went down for it");
        assert_eq!((voiceover.by_key, voiceover.over), (false, None));
    }

    /// The first half of a double click closed the menu, and the second half
    /// is no press of what stands there now. It answers no question either that
    /// came up between the two. A click of its own does both.
    #[test]
    fn the_second_half_of_a_double_click_goes_on_with_the_first() {
        let first = Instant::now();
        let now = first + Duration::from_millis(400);
        let mut presses = Presses::default();
        presses.mouse_down(&down(1), first, Some(Menu));
        for more in [2, 3] {
            presses.mouse_down(&down(more), now, None);
            let began = presses.began(&mouse(), now);
            assert_eq!((began.at, began.over), (first, Some(Menu)));
        }
        presses.mouse_down(&down(1), now, None);
        let began = presses.began(&mouse(), now);
        assert_eq!((began.at, began.over), (now, None));

        let later = now + Duration::from_millis(400);
        presses.ask_again();
        presses.mouse_down(&down(2), later, None);
        assert_eq!(presses.began(&mouse(), later).at, later);
        presses.mouse_down(&down(3), later + Duration::from_millis(400), None);
        assert_eq!(presses.began(&mouse(), later).at, later, "only that one");
        let right = MouseDownEvent {
            button: MouseButton::Right,
            ..down(1)
        };
        presses.mouse_down(&right, now, Some(Menu));
        assert_eq!(presses.began(&mouse(), now).over, None, "makes no click");
    }
}
