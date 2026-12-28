//! What the Dock shows of a window after a lock.
//!
//! macOS takes the picture of a window as it goes to the Dock and keeps that
//! one, whatever is drawn in the window later (`last_picture`). After a lock it
//! would still be the open vault. So a window that is in the Dock then gets a
//! picture of its own there: the closed chest on the ground of FerrisPass.
//!
//! It stays until the window is back on the screen, also if a vault is opened
//! before that. Without it macOS would show the old picture again.
//!
//! AppKit says a moment too late that a window has got to the Dock, and a moment
//! too late that it has left it. So one look is not enough. Each look does both:
//! while no vault is open it covers what is in the Dock, and it always uncovers
//! what is on the screen, so no window can keep a picture that another look put
//! there in between. The looks begin anew with each lock and each unlock, and as
//! a window goes out of sight or comes back. The first one is over before the
//! call is: a Mac that locks can be asleep right after that.
//!
//! The calls are safe AppKit calls through objc2-app-kit on the main thread.

#![forbid(unsafe_code)]

use std::iter::once;
use std::time::Duration;

use gpui::{App, Global, Task};

use super::minimized::TO_THE_DOCK;

/// Is there from a lock until a vault is open again.
struct Covers;

impl Global for Covers {}

/// The looks that are still to come. New ones take their place.
struct Looks(#[allow(dead_code)] Task<()>);

impl Global for Looks {}

/// After a lock: every window that is in the Dock, or gets there as long as
/// nothing is open, shows the closed chest.
pub fn cover(cx: &mut App) {
    cx.set_global(Covers);
    look(cx);
}

/// A vault is open again. A window that goes to the Dock now may show it, and
/// must not go there with the chest.
pub fn a_vault_is_open(cx: &mut App) {
    if cx.has_global::<Covers>() {
        cx.remove_global::<Covers>();
    }
    look(cx);
}

/// A window shows again: what has come out of the Dock shows itself the next
/// time it goes there.
pub fn came_back(cx: &mut App) {
    look(cx);
}

/// Nothing of a window shows any more, and it may be on its way to the Dock.
/// That can be long after the lock, when the Mac went to sleep on the way.
pub fn went_out_of_sight(cx: &mut App) {
    if cx.has_global::<Covers>() {
        look(cx);
    }
}

fn look(cx: &mut App) {
    system::look(cx.has_global::<Covers>());
    let looks = cx.spawn(async move |cx| {
        for pause in once(Duration::from_millis(100)).chain(TO_THE_DOCK) {
            cx.background_executor().timer(pause).await;
            let covers = cx.update(|cx| cx.has_global::<Covers>());
            system::look(covers);
        }
    });
    cx.set_global(Looks(looks));
}

#[cfg(all(target_os = "macos", not(test)))]
mod system {
    use objc2::rc::Retained;
    use objc2::{AnyThread as _, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSImage, NSWindow};
    use objc2_foundation::{NSData, NSSize};

    use super::drawing;

    /// None away from the main thread.
    fn windows() -> Vec<Retained<NSWindow>> {
        MainThreadMarker::new().map_or_else(Vec::new, |mtm| {
            let windows = NSApplication::sharedApplication(mtm).windows();
            windows.iter().collect()
        })
    }

    /// Takes the chest from every window that is not in the Dock. If it
    /// `covers`, every other one gets it.
    pub(super) fn look(covers: bool) {
        // Nobody else gives a window such a picture.
        let (covered, bare): (Vec<_>, Vec<_>) =
            (windows().into_iter()).partition(|it| it.miniwindowImage().is_some());
        for back in covered.iter().filter(|it| !it.isMiniaturized()) {
            back.setMiniwindowImage(None);
        }
        let bare = bare.into_iter().filter(|it| covers && it.isMiniaturized());
        let bare: Vec<_> = bare.collect();
        if bare.is_empty() {
            return;
        }
        let png = NSData::with_bytes(drawing::png());
        let Some(chest) = NSImage::initWithData(NSImage::alloc(), &png) else {
            return;
        };
        let (width, height) = drawing::SIZE;
        chest.setSize(NSSize::new(f64::from(width), f64::from(height)));
        for window in bare {
            window.setMiniwindowImage(Some(&chest));
        }
    }
}

/// Elsewhere no Dock keeps a picture that we know of.
#[cfg(all(not(target_os = "macos"), not(test)))]
mod system {
    pub(super) fn look(_: bool) {}
}

#[cfg(test)]
use fake as system;

/// The stand-in for AppKit in the test build. GPUI's own window for tests can't
/// be minimized, so a test says which windows there are.
#[cfg(test)]
pub(crate) mod fake {
    use std::cell::RefCell;

    #[derive(Clone, Copy)]
    struct Window {
        name: &'static str,
        is_in_the_dock: bool,
        is_covered: bool,
    }

    thread_local! {
        static WINDOWS: RefCell<Vec<Window>> = const { RefCell::new(Vec::new()) };
    }

    /// The window called `name` is in the Dock, or on the screen.
    pub(crate) fn put(name: &'static str, is_in_the_dock: bool) {
        WINDOWS.with_borrow_mut(
            |windows| match windows.iter_mut().find(|it| it.name == name) {
                Some(window) => window.is_in_the_dock = is_in_the_dock,
                None => windows.push(Window {
                    name,
                    is_in_the_dock,
                    is_covered: false,
                }),
            },
        );
    }

    /// There are no windows, as at the start of a test.
    pub(crate) fn clear() {
        WINDOWS.take();
    }

    /// The windows that have the chest.
    pub(crate) fn covered() -> Vec<&'static str> {
        WINDOWS.with_borrow(|windows| {
            let covered = windows.iter().filter(|it| it.is_covered);
            covered.map(|it| it.name).collect()
        })
    }

    pub(super) fn look(covers: bool) {
        WINDOWS.with_borrow_mut(|windows| {
            for window in windows {
                window.is_covered = window.is_in_the_dock && (window.is_covered || covers);
            }
        });
    }
}

/// The closed chest, drawn from the parts Ferris has on the lock screen.
#[cfg(any(test, target_os = "macos"))]
mod drawing {
    use std::sync::OnceLock;

    use tiny_skia::{Pixmap, Transform};

    use crate::ui::ds::tokens::{Color, LIGHT};

    /// As wide for its height as the main window usually is. The Dock draws
    /// it at 256 pixels at most.
    pub(super) const SIZE: (u32, u32) = (480, 320);

    /// The corners of a window that is as small as this.
    const RADIUS: u32 = 12;

    /// How large the chest is, and where its canvas of 1000 by 800 begins. Its
    /// middle is the middle of the picture.
    const SCALE: f32 = 0.36;
    const MIDDLE: (f32, f32) = (500.0, 613.75);

    /// The ground is green in the light and in the dark. This is the light one
    /// for both, since the picture stays while the Mac changes from one to the
    /// other.
    fn svg() -> String {
        let hex = |color: Color| format!("#{:06X}", color.rgb);
        let part = |svg: &str, color: Color| svg.replace("currentColor", &hex(color));
        let (width, height) = SIZE;
        let x = width as f32 / 2.0 - MIDDLE.0 * SCALE;
        let y = height as f32 / 2.0 - MIDDLE.1 * SCALE;
        let (chest, metal) = (LIGHT.brand_ferris_chest, LIGHT.brand_ferris_metal);
        let ground = hex(LIGHT.ground_bg);
        let parts = [
            part(
                include_str!("../../assets/brand/ferris/chest-base.svg"),
                chest,
            ),
            part(
                include_str!("../../assets/brand/ferris/chest-lid.svg"),
                chest,
            ),
            part(
                include_str!("../../assets/brand/ferris/metal-base.svg"),
                metal,
            ),
            part(
                include_str!("../../assets/brand/ferris/metal-lid.svg"),
                metal,
            ),
        ];
        // Each part is an SVG of its own, 1000 by 800 with nothing around it.
        let parts = parts
            .concat()
            .replace("<svg ", "<svg width=\"1000\" height=\"800\" ");
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\">\
             <rect width=\"{width}\" height=\"{height}\" rx=\"{RADIUS}\" fill=\"{ground}\"/>\
             <g transform=\"translate({x} {y}) scale({SCALE})\">{parts}</g></svg>"
        )
    }

    /// Drawn the first time it is asked for.
    pub(super) fn png() -> &'static [u8] {
        static DRAWN: OnceLock<Vec<u8>> = OnceLock::new();
        DRAWN.get_or_init(|| {
            let (width, height) = SIZE;
            let mut picture = Pixmap::new(width, height).expect("a fixed size");
            let tree = usvg::Tree::from_str(&svg(), &usvg::Options::default());
            let tree = tree.expect("our own SVG");
            resvg::render(&tree, Transform::identity(), &mut picture.as_mut());
            picture.encode_png().expect("a small picture")
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// The colors of the design are in it and no others but the blends at
        /// the edges, the chest stands in the middle, and the picture has the
        /// corners of a window.
        #[test]
        fn the_picture_is_the_closed_chest_on_the_ground() {
            let picture = Pixmap::decode_png(png()).expect("a PNG");
            assert_eq!((picture.width(), picture.height()), SIZE);
            let at = |x: u32, y: u32| {
                let color = picture.pixel(x, y).expect("inside").demultiply();
                let [r, g, b] = [color.red(), color.green(), color.blue()].map(u32::from);
                (color.alpha() == 255).then_some(r << 16 | g << 8 | b)
            };
            let (width, height) = SIZE;
            for corner in [
                (0, 0),
                (width - 1, 0),
                (0, height - 1),
                (width - 1, height - 1),
            ] {
                assert_eq!(at(corner.0, corner.1), None, "{corner:?}");
            }
            let all = || (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
            let count = |color: Color| all().filter(|(x, y)| at(*x, *y) == Some(color.rgb)).count();
            let shares = [
                LIGHT.ground_bg,
                LIGHT.brand_ferris_chest,
                LIGHT.brand_ferris_metal,
            ]
            .map(|color| count(color) as f32 / (width * height) as f32);
            assert!(
                shares[0] > 0.7 && shares[1] > 0.08 && shares[2] > 0.02,
                "{shares:?}"
            );
            assert!(shares.iter().sum::<f32>() > 0.96, "{shares:?}");

            let chest = || all().filter(|(x, y)| at(*x, *y) == Some(LIGHT.brand_ferris_chest.rgb));
            let left = chest().map(|(x, _)| x).min().expect("a chest");
            let right = width - 1 - chest().map(|(x, _)| x).max().expect("a chest");
            let above = chest().map(|(_, y)| y).min().expect("a chest");
            let below = height - 1 - chest().map(|(_, y)| y).max().expect("a chest");
            assert!(left.abs_diff(right) <= 1, "{left} and {right}");
            assert!(above.abs_diff(below) <= 1, "{above} and {below}");
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;

    fn wait(cx: &mut TestAppContext, time: Duration) {
        cx.executor().advance_clock(time);
        cx.run_until_parked();
    }

    /// Longer than all looks take.
    const LATER: Duration = Duration::from_secs(60);

    /// Only a window in the Dock gets the picture, and one that has not got
    /// there yet as soon as it has. What is there has it before the lock is over:
    /// after that the Mac can be asleep.
    #[gpui::test]
    fn a_lock_covers_what_is_in_the_dock(cx: &mut TestAppContext) {
        fake::clear();
        for (name, there) in [("main", true), ("settings", false), ("connect", false)] {
            fake::put(name, there);
        }
        cx.update(|cx| {
            cover(cx);
            assert_eq!(fake::covered(), ["main"]);
        });
        fake::put("settings", true);
        wait(cx, Duration::from_millis(1200));
        assert_eq!(fake::covered(), ["main", "settings"]);
        // The slowest way there is.
        fake::put("connect", true);
        wait(cx, TO_THE_DOCK.iter().sum());
        assert_eq!(fake::covered(), ["main", "settings", "connect"]);
    }

    /// The Mac can sleep in the middle of the way, and then the window arrives
    /// when all looks after the lock are over. It goes out of sight then.
    #[gpui::test]
    fn a_window_that_arrives_much_later_is_covered_too(cx: &mut TestAppContext) {
        fake::clear();
        fake::put("main", false);
        cx.update(cover);
        wait(cx, LATER);
        cx.update(went_out_of_sight);
        wait(cx, Duration::from_millis(500));
        fake::put("main", true);
        wait(cx, LATER);
        assert_eq!(fake::covered(), ["main"]);
    }

    /// Going to the Dock with a vault that was opened after the lock is no
    /// reason for the chest.
    #[gpui::test]
    fn an_open_vault_goes_to_the_dock_as_it_is(cx: &mut TestAppContext) {
        fake::clear();
        fake::put("main", false);
        cx.update(cover);
        wait(cx, Duration::from_millis(500));
        cx.update(a_vault_is_open);
        cx.update(went_out_of_sight);
        fake::put("main", true);
        wait(cx, LATER);
        assert!(fake::covered().is_empty());
    }

    /// The picture goes with the way back, also while macOS takes its time, and
    /// not before: another window that comes to the front changes nothing for
    /// the one in the Dock.
    #[gpui::test]
    fn a_window_that_is_back_shows_itself_the_next_time(cx: &mut TestAppContext) {
        fake::clear();
        fake::put("main", true);
        fake::put("settings", true);
        cx.update(cover);
        cx.update(a_vault_is_open);
        assert_eq!(fake::covered(), ["main", "settings"]);

        // It comes, and is there a moment later.
        cx.update(came_back);
        wait(cx, Duration::ZERO);
        assert_eq!(fake::covered(), ["main", "settings"]);
        fake::put("main", false);
        wait(cx, Duration::from_millis(1200));
        assert_eq!(fake::covered(), ["settings"]);
        fake::put("main", true);
        wait(cx, LATER);
        assert_eq!(fake::covered(), ["settings"], "the vault is open again");
    }

    /// A lock while the window is on its way back: for AppKit it is still in the
    /// Dock, and gets the picture after the look that would have taken it away.
    #[gpui::test]
    fn a_lock_on_the_way_back_leaves_no_picture(cx: &mut TestAppContext) {
        fake::clear();
        fake::put("main", true);
        cx.update(came_back);
        wait(cx, Duration::ZERO);
        cx.update(cover);
        assert_eq!(fake::covered(), ["main"]);
        fake::put("main", false);
        wait(cx, LATER);
        assert!(fake::covered().is_empty());
    }

    /// Whatever has kept the picture until then: an open vault goes to the Dock
    /// as it is.
    #[gpui::test]
    fn an_unlock_uncovers_what_is_on_the_screen(cx: &mut TestAppContext) {
        fake::clear();
        fake::put("main", true);
        fake::put("settings", true);
        cx.update(cover);
        wait(cx, LATER);
        fake::put("main", false);
        cx.update(|cx| {
            a_vault_is_open(cx);
            assert_eq!(fake::covered(), ["settings"]);
        });
    }
}
