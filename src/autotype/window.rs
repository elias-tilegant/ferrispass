//! Read the OS's foreground window.
//!
//! The app in front comes from `NSWorkspace`, which needs no permission. The
//! title of its window comes through the Accessibility API
//! (`crate::platform::front_window`), with the permission typing needs anyway.
//!
//! The two are separate because they are needed at different times. The title
//! is read once per attempt, to pick an entry, and the other app has to answer
//! for it. Whether the app is a browser is asked once too. The focus guard runs
//! before every keystroke operation and asks for the app alone.

use std::path::PathBuf;

use crate::autotype::browser;
use crate::platform::front_window::{self, FrontWindow};

/// The app in front. It does not always have the keyboard: a panel such as
/// Spotlight takes that and leaves the app in front
/// (`crate::platform::front_window::keyboard`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrontApp {
    pub pid: i32,
    /// The name macOS shows for it, e.g. `Safari`.
    pub name: String,
    /// Its bundle identifier, e.g. `com.apple.Safari`. Empty if it has none.
    pub id: String,
    /// Its bundle, e.g. `/Applications/Safari.app`. Empty for a program that
    /// is not in one.
    pub path: PathBuf,
}

/// Distilled foreground-window descriptor. `pid` and `app_name` are those of a
/// [`FrontApp`]. `window_title` is the title of that
/// app's focused window, empty if there is none to go by. `browser` says that
/// the app shows web pages, so the title may come from one
/// (`crate::autotype::browser`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForegroundInfo {
    pub pid: i32,
    pub app_name: String,
    pub window_title: String,
    pub browser: bool,
}

impl ForegroundInfo {
    /// `true` when the foreground belongs to the FerrisPass app itself.
    /// We use this as a guard so the global hotkey doesn't try to
    /// auto-type into our own vault list (which would also be a
    /// security footgun - typing the user's password back into the
    /// password input).
    ///
    /// The process id finds this very process, whatever the bundle is
    /// called. The name finds a second FerrisPass, such as a dev build
    /// (`cargo run`) next to the installed one.
    pub fn is_self(&self) -> bool {
        is_own_process(self.pid) || self.app_name.eq_ignore_ascii_case("ferrispass")
    }

    /// `true` when `now` is the same running app as `self`. The typer's
    /// focus guard uses this to confirm focus hasn't moved to a *different
    /// app* between the hotkey press and keystroke dispatch (or across a
    /// `{DELAY}` pause). Window titles legitimately change mid-sequence -
    /// multi-step logins navigate from a username page to a password page -
    /// so the title is deliberately excluded. Name and path are too: another
    /// program can have the same name, and one that is not in a bundle has
    /// no path.
    pub fn same_app(&self, now: &FrontApp) -> bool {
        self.pid == now.pid
    }
}

pub(super) fn is_own_process(pid: i32) -> bool {
    u32::try_from(pid) == Ok(std::process::id())
}

/// The app in front, or `None` if macOS names none. Cheap: no other app is
/// asked, so the focus guard can call this before every keystroke operation.
///
/// AppKit keeps the answer until the run loop of the main thread turns, also
/// for a caller on another thread. While the main thread is busy this can name
/// an app that has left the front. `front_window::keyboard` keeps nothing.
#[cfg(target_os = "macos")]
pub fn front_app() -> Option<FrontApp> {
    // The guard calls this on a worker thread, which clears its own pool late.
    objc2::rc::autoreleasepool(|_| {
        let app = objc2_app_kit::NSWorkspace::sharedWorkspace().frontmostApplication()?;
        Some(describe_app(&app))
    })
}

/// The name of the app with this process id, empty if macOS knows none.
#[cfg(target_os = "macos")]
pub(super) fn name_of(pid: i32) -> String {
    use objc2_app_kit::NSRunningApplication;

    objc2::rc::autoreleasepool(|_| {
        NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
            .map(|app| describe_app(&app).name)
            .unwrap_or_default()
    })
}

#[cfg(target_os = "macos")]
fn describe_app(app: &objc2_app_kit::NSRunningApplication) -> FrontApp {
    FrontApp {
        pid: app.processIdentifier(),
        name: app
            .localizedName()
            .map(|name| name.to_string())
            .unwrap_or_default(),
        id: app
            .bundleIdentifier()
            .map(|id| id.to_string())
            .unwrap_or_default(),
        path: app
            .bundleURL()
            .and_then(|url| url.path())
            .map(|path| PathBuf::from(path.to_string()))
            .unwrap_or_default(),
    }
}

#[cfg(target_os = "windows")]
pub fn front_app() -> Option<FrontApp> {
    let process = front_window::foreground_process()?;
    Some(FrontApp {
        pid: process.pid,
        name: process
            .path
            .file_stem()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
        id: String::new(),
        path: process.path,
    })
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn front_app() -> Option<FrontApp> {
    None
}

#[cfg(target_os = "windows")]
pub(super) fn name_of(pid: i32) -> String {
    front_window::process_path(pid)
        .and_then(|path| {
            path.file_stem()
                .map(|name| name.to_string_lossy().into_owned())
        })
        .unwrap_or_default()
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(super) fn name_of(_pid: i32) -> String {
    String::new()
}

/// Read the current foreground window, or `None` if no window is in front.
/// Waits for the other app to name its window, half a second at most.
pub fn foreground() -> Option<ForegroundInfo> {
    describe(
        front_app()?,
        std::process::id(),
        front_window::of_app,
        browser::is_browser,
    )
}

/// Joins the app and the title of its window. The title is asked of the
/// process the app was read from, so the two always belong together. If the
/// user moves on to another app meanwhile, the focus guard stops the typing.
fn describe(
    app: FrontApp,
    own_pid: u32,
    window_of: impl FnOnce(i32) -> FrontWindow,
    is_browser: impl FnOnce(&FrontApp) -> bool,
) -> Option<ForegroundInfo> {
    // Never ask FerrisPass itself. The answer would have to come from the
    // thread that waits for it, and Auto-Type refuses its own window anyway.
    let window_title = if u32::try_from(app.pid) == Ok(own_pid) {
        String::new()
    } else {
        match window_of(app.pid) {
            FrontWindow::Titled(title) => title,
            // Not a reason to stop: a missing permission is reported on its
            // own, and typing a chosen entry needs no title.
            FrontWindow::Untitled => String::new(),
            FrontWindow::Missing => return None,
        }
    };
    Some(ForegroundInfo {
        browser: is_browser(&app),
        pid: app.pid,
        app_name: app.name,
        window_title,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_self_is_case_insensitive() {
        // The bundled .app reports "FerrisPass", but the dev build
        // running via `cargo run` reports "ferrispass" - both must
        // resolve to the same self-detection branch or we'd accept a
        // self-target on dev builds.
        assert!(fg("ferrispass", "").is_self());
        assert!(fg("FerrisPass", "").is_self());
    }

    #[test]
    fn is_self_rejects_other_apps() {
        assert!(!fg("Safari", "Sign in").is_self());
    }

    #[test]
    fn is_self_finds_a_renamed_ferrispass() {
        let mut info = fg("FerrisPass-2", "");
        assert!(!info.is_self());
        info.pid = i32::try_from(std::process::id()).expect("a process id");
        assert!(info.is_self());
    }

    fn fg(app: &str, title: &str) -> ForegroundInfo {
        ForegroundInfo {
            pid: 42,
            app_name: app.into(),
            window_title: title.into(),
            browser: false,
        }
    }

    fn app(name: &str, path: &str) -> FrontApp {
        FrontApp {
            pid: 42,
            name: name.into(),
            id: String::new(),
            path: PathBuf::from(path),
        }
    }

    #[test]
    fn same_app_means_the_same_process() {
        // The title may have changed since (multi-step login). It is not part
        // of the comparison.
        let before = fg("Terminal", "Sign in");
        let mut now = app("Terminal", "/Applications/Terminal.app");
        assert!(before.same_app(&now));
        // Another program with the same name, in a bundle or not.
        now.pid = 43;
        assert!(!before.same_app(&now));
        now.path = PathBuf::new();
        assert!(!before.same_app(&now));
    }

    const OWN_PID: u32 = 7;

    #[test]
    fn the_title_is_asked_of_the_process_in_front() {
        let front = app("TextEdit", "/System/Applications/TextEdit.app");
        let info = describe(
            front,
            OWN_PID,
            |pid| {
                assert_eq!(pid, 42);
                FrontWindow::Titled("ferrispass-autotype.txt".into())
            },
            |_| false,
        );
        assert_eq!(info, Some(fg("TextEdit", "ferrispass-autotype.txt")));
    }

    #[test]
    fn an_app_without_a_readable_title_is_still_a_target() {
        let info = describe(
            app("Citrix Viewer", ""),
            OWN_PID,
            |_| FrontWindow::Untitled,
            |_| false,
        );
        assert_eq!(info, Some(fg("Citrix Viewer", "")));
    }

    #[test]
    fn an_app_without_a_window_is_no_target() {
        let info = describe(
            app("Finder", ""),
            OWN_PID,
            |_| FrontWindow::Missing,
            |_| false,
        );
        assert_eq!(info, None);
    }

    #[test]
    fn ferrispass_is_never_asked_for_its_own_window() {
        let info = describe(
            app("FerrisPass", ""),
            42,
            |_| panic!("FerrisPass would wait for its own answer"),
            |_| false,
        );
        assert!(info.is_some_and(|info| info.is_self()));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_process_nobody_knows_has_no_name() {
        assert_eq!(name_of(-1), "");
    }

    /// The entry the hotkey would pick: one with a web address, and with a
    /// window association if there is one.
    fn picks(front: FrontApp, window: FrontWindow, association: Option<&str>) -> bool {
        use crate::autotype::matcher::{rank, select_automatic};
        use crate::domain::{VaultEntry, VaultGroup, VaultSnapshot};

        let mut entry = VaultEntry::new("id", "GitHub", "alice", "https://github.com", true);
        entry.auto_type_windows = association.map(String::from).into_iter().collect();
        let root = VaultGroup::new("root", "Root", Vec::new(), vec![entry]);
        let info =
            describe(front, OWN_PID, |_| window, browser::is_browser).expect("a window in front");
        select_automatic(&rank(&VaultSnapshot::new(root), &info)).is_some()
    }

    #[test]
    fn the_title_that_was_read_picks_the_entry_with_the_association() {
        let title = || FrontWindow::Titled("ferrispass-autotype.txt".into());
        let association = Some("ferrispass-autotype*");
        assert!(picks(app("TextEdit", ""), title(), association));
        assert!(!picks(
            app("TextEdit", ""),
            FrontWindow::Untitled,
            association
        ));
    }

    #[test]
    fn a_title_alone_picks_nothing_in_any_app() {
        for name in ["Safari", "Google Chrome", "TextEdit", "Some New Browser"] {
            for title in ["GitHub", "github.com", "https://github.com", "alice"] {
                let window = FrontWindow::Titled(title.into());
                assert!(
                    !picks(app(name, ""), window, None),
                    "{title:?} in {name} picked an entry"
                );
            }
        }
    }

    #[test]
    fn an_association_picks_nothing_in_a_browser() {
        let window = || FrontWindow::Titled("Sign in to GitHub".into());
        for association in ["*GitHub*", "Sign in to GitHub", "*"] {
            assert!(picks(app("TextEdit", ""), window(), Some(association)));
            assert!(!picks(app("Safari", ""), window(), Some(association)));
            // Known by its bundle alone.
            let renamed = app("Surf", "/Applications/LibreWolf.app");
            assert!(!picks(renamed, window(), Some(association)));
        }
    }

    /// Prints what Auto-Type sees in front and who has the keyboard. Run it
    /// from a terminal that has the Accessibility permission; the five seconds
    /// are for switching to another app. It types nothing and brings nothing
    /// to the front.
    ///
    /// `cargo test --lib prints_the_window_in_front -- --ignored --nocapture`
    #[test]
    #[ignore = "reads the screen of a real Mac and needs the Accessibility permission"]
    fn prints_the_window_in_front() {
        assert!(
            crate::autotype::permissions::is_trusted(),
            "this terminal has no Accessibility permission"
        );
        std::thread::sleep(std::time::Duration::from_secs(5));
        let started = std::time::Instant::now();
        let info = foreground();
        println!("{info:?} in {:?}", started.elapsed());
        if let Some(info) = info {
            let started = std::time::Instant::now();
            let keyboard = front_window::keyboard();
            println!("keyboard: {keyboard:?} in {:?}", started.elapsed());
            if let Some(pid) = keyboard {
                let part = front_window::is_part_of(pid, info.pid);
                println!("{}, part of the app in front: {part}", name_of(pid));
            }
        }
    }
}
