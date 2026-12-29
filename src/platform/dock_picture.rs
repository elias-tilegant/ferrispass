//! What the Dock shows of a window after a lock.
//!
//! macOS takes the picture of a window as it goes to the Dock and keeps that
//! one, whatever is drawn in the window later (`last_picture`). After a lock it
//! would still be the open vault. So a window that is in the Dock then gets a
//! tile of its own there: the lock screen as a small window, with the title in
//! the language of the app and the icon of FerrisPass over its corner, as macOS
//! has it on the windows of other apps. It is light or dark as FerrisPass is at
//! that moment. Nothing that a vault or somebody has a say in reaches it
//! ([`Shows`]).
//!
//! It stays until the window is back on the screen, also if a vault is opened
//! before that. Without it macOS would show the old picture again.
//!
//! On the way to the Dock there may be nothing to draw on yet, which AppKit does
//! not say, and on the way back AppKit says a moment too late that the window has
//! left. So one look is not enough. Each look does both:
//! while no vault is open it covers what is in the Dock, and it always uncovers
//! what is on the screen, so no window can keep a picture that another look put
//! there in between. The looks begin anew with each lock and each unlock, and as
//! a window goes out of sight or comes back. The first one is over before the
//! call is: a Mac that locks can be asleep right after that. So what takes time
//! is done after the unlock and not in the lock: the drawing off the main thread
//! (`drawing`), and what macOS has to read for the tile (`tile`).
//!
//! The calls are safe AppKit calls through objc2-app-kit on the main thread.

#![forbid(unsafe_code)]

use std::iter::{once, repeat_n};
use std::time::Duration;

use gpui::{App, Global, SharedString, Task};

use crate::tr;
use crate::ui::ds::{ActiveTokens as _, Mode};

#[cfg(any(test, target_os = "macos"))]
mod drawing;
#[cfg(all(target_os = "macos", not(test)))]
pub mod tile;

/// All a tile is made of besides the drawing and the icon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shows {
    pub mode: Mode,
    /// What the lock screen says over everything else.
    pub title: SharedString,
}

impl Shows {
    /// As FerrisPass looks now, also where that was chosen in the settings and
    /// macOS looks different.
    fn now(cx: &App) -> Self {
        Self {
            mode: cx.ds().mode,
            title: tr!("lock.title"),
        }
    }
}

/// The pauses before each look after the first one. Most windows get to the Dock
/// within a second, and on a busy Mac it can take many. A look is a matter of a
/// millisecond or two, so there is one every half second for all that time.
fn looks() -> impl Iterator<Item = Duration> {
    once(Duration::from_millis(100)).chain(repeat_n(Duration::from_millis(500), 30))
}

/// What a look covers with while no vault is open.
struct Covering {
    shows: Shows,
    /// The first look of a lock, and not one that comes after it.
    is_a_new_lock: bool,
}

/// Is there from a lock until a vault is open again.
struct Covers;

impl Global for Covers {}

/// The looks that are still to come. New ones take their place.
struct Looks(#[allow(dead_code)] Task<()>);

impl Global for Looks {}

/// What the next lock needs is being made ready.
#[cfg(all(target_os = "macos", not(test)))]
struct MakesReady(#[allow(dead_code)] Task<()>);

#[cfg(all(target_os = "macos", not(test)))]
impl Global for MakesReady {}

/// What a look does with one window.
#[cfg(any(test, target_os = "macos"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// Also a window that is covered since an earlier lock: the look and the
    /// language can have changed.
    Cover,
    /// The Dock may not have had a tile for the window at the last look. Nothing
    /// says so, and until it is drawn the vault is still there.
    DrawAgain,
    Uncover,
}

/// The one place that decides what a look does with a window. `can_go_there`
/// says whether the window has a way to the Dock. A panel, a sheet, an open menu
/// and the item in the menu bar are windows for AppKit too and have none. Nobody
/// asks `is_covered` about those: AppKit would make a tile only to answer it.
#[cfg(any(test, target_os = "macos"))]
fn step(
    is_in_the_dock: bool,
    can_go_there: bool,
    is_covered: impl FnOnce() -> bool,
    covers: Option<&Covering>,
) -> Option<Step> {
    if !is_in_the_dock && !can_go_there {
        return None;
    }
    match (is_in_the_dock, is_covered(), covers) {
        (false, true, _) => Some(Step::Uncover),
        (true, true, Some(covering)) if covering.is_a_new_lock => Some(Step::Cover),
        (true, true, _) => Some(Step::DrawAgain),
        (true, false, Some(_)) => Some(Step::Cover),
        (_, false, _) => None,
    }
}

/// After a lock: every window that is in the Dock, or gets there as long as
/// nothing is open, shows the locked window there.
pub fn cover(cx: &mut App) {
    cx.set_global(Covers);
    look(true, cx);
}

/// A vault is open again. A window that goes to the Dock now may show it, and
/// must not go there as a locked one.
pub fn a_vault_is_open(cx: &mut App) {
    if cx.has_global::<Covers>() {
        cx.remove_global::<Covers>();
    }
    look(false, cx);
    system::make_ready(cx);
}

/// A window shows again: what has come out of the Dock shows itself the next
/// time it goes there.
pub fn came_back(cx: &mut App) {
    look(false, cx);
}

/// Nothing of a window shows any more, and it may be on its way to the Dock.
/// That can be long after the lock, when the Mac went to sleep on the way.
pub fn went_out_of_sight(cx: &mut App) {
    if cx.has_global::<Covers>() {
        look(false, cx);
    }
}

fn look(is_a_new_lock: bool, cx: &mut App) {
    look_now(is_a_new_lock, cx);
    let looks = cx.spawn(async move |cx| {
        for pause in looks() {
            cx.background_executor().timer(pause).await;
            cx.update(|cx| look_now(false, cx));
        }
    });
    cx.set_global(Looks(looks));
}

fn look_now(is_a_new_lock: bool, cx: &mut App) {
    let covers = cx.has_global::<Covers>().then(|| Covering {
        shows: Shows::now(cx),
        is_a_new_lock,
    });
    system::look(covers.as_ref());
}

#[cfg(all(target_os = "macos", not(test)))]
mod system {
    use std::time::Duration;

    use gpui::App;
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSWindowStyleMask};

    use super::{Covering, MakesReady, Shows, Step, drawing, step, tile};

    /// By then what the unlock moves on the screen stands still.
    const AFTER_THE_UNLOCK: Duration = Duration::from_secs(2);

    /// Gives every window that is not in the Dock its own tile back. The ones
    /// there get the locked window, if they `cover`. Away from the main thread
    /// there are none.
    pub(super) fn look(covers: Option<&Covering>) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        for window in NSApplication::sharedApplication(mtm).windows() {
            let can_go_there = window
                .styleMask()
                .contains(NSWindowStyleMask::Miniaturizable);
            let is_covered = || tile::is_covered(&window.dockTile(), mtm);
            match step(window.isMiniaturized(), can_go_there, is_covered, covers) {
                Some(Step::Cover) => {
                    if let Some(covering) = covers {
                        tile::cover(&window.dockTile(), &covering.shows, mtm);
                    }
                }
                Some(Step::DrawAgain) => tile::draw(&window.dockTile()),
                Some(Step::Uncover) => tile::uncover(&window.dockTile()),
                None => {}
            }
        }
    }

    /// A lock before that is slower, and does the same.
    pub(super) fn make_ready(cx: &mut App) {
        let task = cx.spawn(async move |cx| {
            let background = cx.background_executor();
            background.timer(AFTER_THE_UNLOCK).await;
            background.spawn(async { drawing::draw_all() }).await;
            cx.update(|cx| {
                if let Some(mtm) = MainThreadMarker::new() {
                    tile::prepare(&Shows::now(cx), mtm);
                }
            });
        });
        cx.set_global(MakesReady(task));
    }
}

/// Elsewhere no Dock keeps a picture that we know of.
#[cfg(all(not(target_os = "macos"), not(test)))]
mod system {
    pub(super) fn look(_: Option<&super::Covering>) {}

    pub(super) fn make_ready(_: &mut gpui::App) {}
}

#[cfg(test)]
use fake as system;

/// The stand-in for AppKit in the test build. GPUI's own window for tests can't
/// be minimized, so a test says which windows there are.
#[cfg(test)]
pub(crate) mod fake {
    use std::cell::RefCell;

    use super::{Covering, Shows, Step, step};

    #[derive(Clone)]
    struct Window {
        name: &'static str,
        is_in_the_dock: bool,
        /// Not so for a panel and the like.
        can_go_there: bool,
        /// Whether somebody wanted to know what its tile shows.
        was_asked: bool,
        /// Whether the Dock has a tile for it, so that something can be drawn.
        has_a_tile: bool,
        shows: Option<Shows>,
        is_drawn: bool,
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
                    can_go_there: true,
                    was_asked: false,
                    has_a_tile: true,
                    shows: None,
                    is_drawn: false,
                }),
            },
        );
    }

    /// A window on the screen that has no way to the Dock.
    pub(crate) fn put_a_panel(name: &'static str) {
        put(name, false);
        WINDOWS.with_borrow_mut(|windows| {
            for window in windows.iter_mut().filter(|it| it.name == name) {
                window.can_go_there = false;
            }
        });
    }

    /// The windows whose tile somebody has asked for.
    pub(crate) fn asked() -> Vec<&'static str> {
        WINDOWS.with_borrow(|windows| {
            let asked = windows.iter().filter(|it| it.was_asked);
            asked.map(|it| it.name).collect()
        })
    }

    /// There are no windows, as at the start of a test.
    pub(crate) fn clear() {
        WINDOWS.take();
    }

    /// The Dock has no tile for the window yet, or has one now.
    pub(crate) fn has_a_tile(name: &str, has_one: bool) {
        WINDOWS.with_borrow_mut(|windows| {
            for window in windows.iter_mut().filter(|it| it.name == name) {
                window.has_a_tile = has_one;
            }
        });
    }

    /// The windows that show the locked one instead of themselves.
    pub(crate) fn covered() -> Vec<&'static str> {
        WINDOWS.with_borrow(|windows| {
            let covered = windows.iter().filter(|it| it.is_drawn);
            covered.map(|it| it.name).collect()
        })
    }

    /// What the window called `name` shows in the Dock, if it is not itself.
    pub(crate) fn shown(name: &str) -> Option<Shows> {
        WINDOWS.with_borrow(|windows| windows.iter().find(|it| it.name == name)?.shows.clone())
    }

    pub(super) fn look(covers: Option<&Covering>) {
        WINDOWS.with_borrow_mut(|windows| {
            for window in windows {
                let is_covered = || {
                    window.was_asked = true;
                    window.shows.is_some()
                };
                match step(
                    window.is_in_the_dock,
                    window.can_go_there,
                    is_covered,
                    covers,
                ) {
                    Some(Step::Cover) => {
                        window.shows = covers.map(|covering| covering.shows.clone());
                        window.is_drawn = window.has_a_tile;
                    }
                    Some(Step::DrawAgain) => window.is_drawn |= window.has_a_tile,
                    Some(Step::Uncover) => {
                        window.shows = None;
                        window.is_drawn = false;
                    }
                    None => {}
                }
            }
        });
    }

    pub(super) fn make_ready(_: &mut gpui::App) {}
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;
    use crate::app::settings::{TextSize, ThemeChoice};
    use crate::i18n::{Language, shown_in};
    use crate::ui::ds;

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
        wait(cx, looks().sum());
        assert_eq!(fake::covered(), ["main", "settings", "connect"]);
    }

    /// Most windows arrive within the second after the lock, some much later, and
    /// nobody is to see the vault for long.
    #[gpui::test]
    fn a_window_that_has_just_arrived_is_covered_soon(cx: &mut TestAppContext) {
        for arrives_after in [450, 1_150, 3_150, 7_150, 14_500] {
            fake::clear();
            fake::put("main", false);
            cx.update(cover);
            wait(cx, Duration::from_millis(arrives_after));
            fake::put("main", true);
            wait(cx, Duration::from_millis(500));
            assert_eq!(fake::covered(), ["main"], "after {arrives_after} ms");
        }
    }

    /// AppKit makes a tile for whoever is asked for one, also for the item in the
    /// menu bar, a panel, a sheet and an open menu. None of them gets there.
    #[gpui::test]
    fn only_a_window_with_a_way_to_the_dock_is_asked(cx: &mut TestAppContext) {
        fake::clear();
        fake::put("main", true);
        fake::put("settings", false);
        fake::put_a_panel("panel");
        cx.update(cover);
        wait(cx, LATER);
        cx.update(a_vault_is_open);
        wait(cx, LATER);
        assert_eq!(fake::asked(), ["main", "settings"]);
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
    /// reason to show a locked one.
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

    /// On its way a window is in the Dock for macOS before the Dock has a tile
    /// for it. Nothing can be drawn then, and macOS does not say so.
    #[gpui::test]
    fn a_tile_that_comes_after_the_first_look_is_drawn(cx: &mut TestAppContext) {
        fake::clear();
        fake::put("main", true);
        fake::has_a_tile("main", false);
        cx.update(cover);
        assert_eq!(fake::covered(), [""; 0], "there is nothing to draw on");

        fake::has_a_tile("main", true);
        wait(cx, LATER);
        assert_eq!(fake::covered(), ["main"]);
    }

    /// The tile looks as FerrisPass does at the moment of the lock, whatever
    /// macOS looks like, and keeps that as long as it is there.
    #[gpui::test]
    fn the_tile_is_light_or_dark_as_the_app_is_at_the_lock(cx: &mut TestAppContext) {
        cx.update(gpui_component::init);
        let look = |choice: ThemeChoice, cx: &mut TestAppContext| {
            cx.update(|cx| ds::apply_choice(choice, TextSize::Standard, None, cx));
        };
        for (choice, other, is_dark) in [
            (ThemeChoice::Dark, ThemeChoice::Light, true),
            (ThemeChoice::Light, ThemeChoice::Dark, false),
        ] {
            fake::clear();
            fake::put("main", true);
            look(choice, cx);
            cx.update(cover);
            look(other, cx);
            wait(cx, LATER);
            let shows = fake::shown("main").expect("it is covered");
            assert_eq!(shows.mode.is_dark(), is_dark, "{choice:?}");
        }
    }

    /// Quick Access opens a vault while the window stays in the Dock. The next
    /// lock covers it anew, and what the settings say by then holds.
    #[gpui::test]
    fn the_next_lock_covers_anew(cx: &mut TestAppContext) {
        cx.update(gpui_component::init);
        let look = |choice: ThemeChoice, cx: &mut TestAppContext| {
            cx.update(|cx| ds::apply_choice(choice, TextSize::Standard, None, cx));
        };
        fake::clear();
        fake::put("main", true);
        look(ThemeChoice::Light, cx);
        cx.update(cover);
        wait(cx, LATER);
        cx.update(a_vault_is_open);
        wait(cx, LATER);

        look(ThemeChoice::Dark, cx);
        shown_in::with(Language::German, || cx.update(cover));
        let shows = fake::shown("main").expect("it is covered");
        assert!(shows.mode.is_dark());
        assert_eq!(shows.title, "FerrisPass ist gesperrt");
    }

    /// The words are those of the lock screen, in the language of the app.
    #[gpui::test]
    fn the_title_is_the_one_of_the_lock_screen(cx: &mut TestAppContext) {
        for (language, title) in [
            (Language::English, "FerrisPass is locked"),
            (Language::German, "FerrisPass ist gesperrt"),
        ] {
            fake::clear();
            fake::put("main", true);
            shown_in::with(language, || cx.update(cover));
            let shows = fake::shown("main").expect("it is covered");
            assert_eq!(shows.title, title);
        }
    }
}
