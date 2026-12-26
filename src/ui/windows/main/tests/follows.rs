//! Neither Tab nor an arrow key leads to something out of sight on the right
//! side of the window, on whichever page the keyboard is.

use std::collections::HashMap;

use super::*;
use crate::ui::vm::main::tests::differences as asked;

impl App {
    /// The ring around what has the keyboard, if that is on the page and not
    /// in the list or among the verbs over the page.
    fn ring_on_the_page(&self, cx: &mut TestAppContext) -> Option<Bounds<Pixels>> {
        let ring = self.at(cx, "fp-focus-ring");
        let ring = ring.or_else(|| self.at(cx, "fp-focus-ring-inside"))?;
        let page = self.at(cx, "fp-sheet-entry").expect("the page");
        (ring.left() >= page.left()).then_some(ring)
    }

    /// Presses a key, and draws the frame after the one in which the page has
    /// found out where to go.
    pub(super) fn goes_on_with(&self, cx: &mut TestAppContext, key: &str) {
        self.keys(cx, key);
        self.with(cx, |_, window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }

    /// All of the ring is on the screen, and over `end` if something covers
    /// the page from there on.
    #[track_caller]
    pub(super) fn assert_the_ring_shows(
        &self,
        cx: &mut TestAppContext,
        end: Option<Pixels>,
        case: &str,
    ) {
        let ring = self.ring_on_the_page(cx).expect("a ring on the page");
        let view = self.view.read_with(cx, |view, cx| {
            view.page_pane.read(cx).scroll_handle().bounds()
        });
        let end = end.unwrap_or(view.bottom());
        assert!(
            ring.top() >= view.top() && ring.bottom() <= end,
            "{case}: {ring:?} between {:?} and {end:?}",
            view.top()
        );
    }

    /// Whether the keyboard is on one of the two that begin the block with the
    /// answers.
    fn is_at_the_answers(&self, cx: &mut TestAppContext) -> bool {
        self.with(cx, |view, window, cx| {
            if view.vm.difference().is_none() {
                return false;
            }
            let stops = view.page_pane.read(cx).decides.stops();
            stops.more.is_focused(window) || stops.first_answer.is_focused(window)
        })
    }

    /// Goes through the page with Tab and back again. Returns how many stops it
    /// has.
    #[track_caller]
    fn goes_through_the_page(&self, cx: &mut TestAppContext, case: &str) -> usize {
        let (mut stops, mut is_over) = (0, true);
        let end = |cx: &mut TestAppContext, is_over: bool| {
            let block = self.at(cx, "fp-held-block").filter(|_| is_over);
            block.map(|block| block.top())
        };
        for _ in 0..200 {
            self.goes_on_with(cx, "tab");
            let ring = self.ring_on_the_page(cx);
            let zone = self.at(cx, "fp-entry-zone").expect("over the page");
            match ring {
                None if stops == 0 => continue,
                None => break,
                Some(ring) if stops == 0 && zone.contains(&ring.center()) => continue,
                Some(_) => stops += 1,
            }
            is_over &= !self.is_at_the_answers(cx);
            let end = end(cx, is_over);
            self.assert_the_ring_shows(cx, end, &format!("{case}, {stops} down"));
        }
        let mut was_there = false;
        for back in 0..stops {
            self.goes_on_with(cx, "shift-tab");
            let is_there = self.is_at_the_answers(cx);
            is_over |= was_there && !is_there;
            was_there = is_there;
            let end = end(cx, is_over);
            self.assert_the_ring_shows(cx, end, &format!("{case}, {back} up"));
        }
        stops
    }
}

/// An entry that is several times as long as the window.
#[gpui::test]
fn a_long_entry_goes_where_the_keyboard_goes(cx: &mut TestAppContext) {
    let mut entry = new("Bookshop")
        .login("nora", "s3cret")
        .url("https://shop.example")
        .code()
        .notes(&"One more line.\n".repeat(30));
    for at in 0..20 {
        entry = entry.field(&format!("Field {at}"), "words");
    }
    let app = open(cx, vault(|root| _ = entry.add(root)));
    app.pick(cx, "Bookshop");
    let stops = app.goes_through_the_page(cx, "an entry");
    assert!(stops > 20, "{stops} stops");
}

/// What Tab leads to is never behind the answers either.
#[gpui::test]
fn nothing_has_the_keyboard_behind_the_answers(cx: &mut TestAppContext) {
    let (vault, _) = asked::one_of_each();
    let app = open(cx, vault);
    app.lock_screen_is_gone(cx);
    app.is_asked(cx, vec![asked::all_different()], HashMap::new());
    for (width, height) in [(1_200., 800.), (900., 600.)] {
        app.see(cx)
            .simulate_resize(gpui::size(px(width), px(height)));
        app.with(cx, |view, window, cx| {
            view.open_differences(None, window, cx);
        });
        app.wait(cx, Duration::from_millis(400));
        let case = format!("{width} x {height}");
        assert!(app.at(cx, "fp-more-below").is_some(), "{case}");
        let stops = app.goes_through_the_page(cx, &case);
        assert!(stops > 10, "{case}: {stops} stops");
    }
}
