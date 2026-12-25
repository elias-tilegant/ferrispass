//! Neither Tab nor an arrow key leads to something out of sight on the right
//! side of the window, on whichever page the keyboard is.

use super::*;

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

    /// Goes through the page with Tab and back again. Returns how many stops it
    /// has.
    #[track_caller]
    fn goes_through_the_page(&self, cx: &mut TestAppContext, case: &str) -> usize {
        let mut stops = 0;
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
            self.assert_the_ring_shows(cx, None, &format!("{case}, {stops} down"));
        }
        for back in 0..stops {
            self.goes_on_with(cx, "shift-tab");
            self.assert_the_ring_shows(cx, None, &format!("{case}, {back} up"));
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
