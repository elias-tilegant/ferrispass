//! Read the OS's foreground window.
//!
//! The app in front comes from `NSWorkspace`, which needs no permission. The
//! title of its window comes through the Accessibility API
//! (`crate::platform::front_window`), with the permission typing needs anyway.
//!
//! The two are separate because they are needed at different times. The title
//! is read once per attempt, to pick an entry, and the other app has to answer
//! for it. Whether the app is a browser is asked once too. The focus guard runs before every keystroke operation and compares
//! apps only, so it asks for the app alone and waits for nobody.

use std::path::PathBuf;

use crate::autotype::browser;
use crate::platform::front_window::{self, FrontWindow};

/// The app that has the keyboard focus.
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

/// Distilled foreground-window descriptor. `app_name` and `process_path` are
/// the name and path of a [`FrontApp`]. `window_title` is the title of that
/// app's focused window, empty if there is none to go by. `browser` says that
/// the app shows web pages, so the title may come from one
/// (`crate::autotype::browser`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForegroundInfo {
    pub app_name: String,
    pub window_title: String,
    pub process_path: PathBuf,
    pub browser: bool,
}

impl ForegroundInfo {
    /// `true` when the foreground belongs to the FerrisPass app itself.
    /// We use this as a guard so the global hotkey doesn't try to
    /// auto-type into our own vault list (which would also be a
    /// security footgun - typing the user's password back into the
    /// password input).
    ///
    /// Matched on `app_name` rather than process path, because the
    /// dev build (`cargo run`) and the bundled `.app` produce
    /// different process paths but the same display name.
    pub fn is_self(&self) -> bool {
        self.app_name.eq_ignore_ascii_case("ferrispass")
    }

    /// `true` when `now` plausibly refers to the same application as
    /// `self`. The typer's focus guard uses this to confirm focus hasn't
    /// moved to a *different app* between the hotkey press and keystroke
    /// dispatch (or across a `{DELAY}` pause). Window titles legitimately
    /// change mid-sequence - multi-step logins navigate from a username
    /// page to a password page - so the title is deliberately excluded;
    /// the process path is the strongest stable signal we have. Falls
    /// back to the app name when either side lacks a path (a program that
    /// is not in a bundle has none).
    pub fn same_app(&self, now: &FrontApp) -> bool {
        if !self.process_path.as_os_str().is_empty() && !now.path.as_os_str().is_empty() {
            return self.process_path == now.path;
        }
        self.app_name.eq_ignore_ascii_case(&now.name)
    }
}

/// The app in front, or `None` if macOS names none. Cheap: no other app is
/// asked, so the focus guard can call this before every keystroke operation.
#[cfg(target_os = "macos")]
pub fn front_app() -> Option<FrontApp> {
    let app = objc2_app_kit::NSWorkspace::sharedWorkspace().frontmostApplication()?;
    Some(FrontApp {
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
    })
}

#[cfg(not(target_os = "macos"))]
pub fn front_app() -> Option<FrontApp> {
    None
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
        app_name: app.name,
        window_title,
        process_path: app.path,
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
        let info = ForegroundInfo {
            app_name: "ferrispass".into(),
            window_title: String::new(),
            process_path: PathBuf::new(),
            browser: false,
        };
        assert!(info.is_self());
        let info = ForegroundInfo {
            app_name: "FerrisPass".into(),
            window_title: String::new(),
            process_path: PathBuf::new(),
            browser: false,
        };
        assert!(info.is_self());
    }

    #[test]
    fn is_self_rejects_other_apps() {
        let info = ForegroundInfo {
            app_name: "Safari".into(),
            window_title: "Sign in".into(),
            process_path: PathBuf::new(),
            browser: true,
        };
        assert!(!info.is_self());
    }

    fn fg(app: &str, title: &str, path: &str) -> ForegroundInfo {
        ForegroundInfo {
            app_name: app.into(),
            window_title: title.into(),
            process_path: PathBuf::from(path),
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
    fn same_app_compares_process_path_when_both_present() {
        let a = fg(
            "Safari",
            "Sign in",
            "/Applications/Safari.app/Contents/MacOS/Safari",
        );
        // The title may have changed since (multi-step login). It is not part
        // of the comparison.
        let b = app("Safari", "/Applications/Safari.app/Contents/MacOS/Safari");
        assert!(a.same_app(&b));

        let c = app("Safari", "/Applications/Slack.app/Contents/MacOS/Slack");
        // Spoofed/equal app name but different process → different app.
        assert!(!a.same_app(&c));
    }

    #[test]
    fn same_app_falls_back_to_app_name_when_path_missing() {
        let a = fg("Safari", "Sign in", "");
        let b = app("safari", "/Applications/Safari.app/Contents/MacOS/Safari");
        assert!(a.same_app(&b));
        let c = app("Slack", "");
        assert!(!a.same_app(&c));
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
        assert_eq!(
            info,
            Some(fg(
                "TextEdit",
                "ferrispass-autotype.txt",
                "/System/Applications/TextEdit.app"
            ))
        );
    }

    #[test]
    fn an_app_without_a_readable_title_is_still_a_target() {
        let info = describe(
            app("Citrix Viewer", ""),
            OWN_PID,
            |_| FrontWindow::Untitled,
            |_| false,
        );
        assert_eq!(info, Some(fg("Citrix Viewer", "", "")));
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

    /// Prints what Auto-Type sees in front. Run it from a terminal that has
    /// the Accessibility permission; the five seconds are for switching to
    /// another app. It types nothing and brings nothing to the front.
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
    }
}
