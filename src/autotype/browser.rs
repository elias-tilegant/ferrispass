//! Is the app in front one that shows web pages?
//!
//! A web page chooses the title of its window, so in such an app a title says
//! nothing about who receives a password, and the hotkey picks no entry
//! there. That makes this a security rule, and it errs on the side of
//! "browser": the only cost is that the user selects the entry.
//!
//! macOS knows every app that has registered to open https addresses, without
//! a permission. The app in front counts if it is one of them, by its bundle
//! identifier or its path. A display name proves nothing, since macOS
//! translates it and other apps may share it. A list of names stands beside
//! that for a browser macOS has not registered yet.
//!
//! A web app saved to the Dock is an app of its own with an identifier below
//! that of its browser, for example `com.google.Chrome.app.` and a code, or
//! `com.apple.Safari.WebApp.` and a code. Identifiers below a registered one
//! count too.
//!
//! What this cannot see is an app that shows web pages in a window of its own
//! and is not registered for them. SECURITY.md says so.

use std::path::{Path, PathBuf};

use crate::autotype::window::FrontApp;

/// An app that has registered to open web pages.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Handler {
    /// Its bundle identifier, empty if it has none.
    id: String,
    path: PathBuf,
}

/// `true` when `app` shows web pages, or when that cannot be ruled out. Asks
/// macOS, which takes a few milliseconds the first time.
pub(super) fn is_browser(app: &FrontApp) -> bool {
    shows_web_pages(app, registered_for_web_pages)
}

fn shows_web_pages(app: &FrontApp, registered: impl FnOnce() -> Vec<Handler>) -> bool {
    if is_known_name(&app.name) || bundle_name(&app.path).is_some_and(is_known_name) {
        return true;
    }
    let registered = registered();
    // Safari is on every Mac. An empty list means that macOS did not answer.
    registered.is_empty()
        || registered
            .iter()
            .any(|handler| is_or_belongs_to(app, handler))
}

fn is_or_belongs_to(app: &FrontApp, handler: &Handler) -> bool {
    // The whole path, not its beginning: SAP GUI carries a Chromium inside its
    // bundle, and that does not make SAP GUI a browser.
    if !app.path.as_os_str().is_empty() && app.path == handler.path {
        return true;
    }
    if handler.id.is_empty() {
        return false;
    }
    // macOS does not tell upper and lower case apart in identifiers.
    let app_id = app.id.to_ascii_lowercase();
    app_id
        .strip_prefix(&handler.id.to_ascii_lowercase())
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

/// `Brave Browser` for `/Applications/Brave Browser.app`.
fn bundle_name(path: &Path) -> Option<&str> {
    let is_bundle = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("app"));
    if is_bundle {
        path.file_stem()?.to_str()
    } else {
        path.file_name()?.to_str()
    }
}

#[cfg(target_os = "macos")]
fn registered_for_web_pages() -> Vec<Handler> {
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSBundle, NSString, NSURL};

    let Some(web_page) = NSURL::URLWithString(&NSString::from_str("https://example.com")) else {
        return Vec::new();
    };
    NSWorkspace::sharedWorkspace()
        .URLsForApplicationsToOpenURL(&web_page)
        .iter()
        .map(|url| Handler {
            id: NSBundle::bundleWithURL(&url)
                .and_then(|bundle| bundle.bundleIdentifier())
                .map(|id| id.to_string())
                .unwrap_or_default(),
            path: url
                .path()
                .map(|path| PathBuf::from(path.to_string()))
                .unwrap_or_default(),
        })
        .collect()
}

#[cfg(not(target_os = "macos"))]
fn registered_for_web_pages() -> Vec<Handler> {
    Vec::new()
}

fn is_known_name(raw: &str) -> bool {
    let name = raw.trim().to_ascii_lowercase();
    matches!(
        name.as_str(),
        "safari"
            | "safari technology preview"
            | "google chrome"
            | "google chrome canary"
            | "google chrome beta"
            | "google chrome dev"
            | "google chrome for testing"
            | "chromium"
            | "ungoogled chromium"
            | "firefox"
            | "firefox developer edition"
            | "firefox nightly"
            | "librewolf"
            | "waterfox"
            | "floorp"
            | "tor browser"
            | "mullvad browser"
            | "arc"
            | "arc browser"
            | "brave browser"
            | "brave browser beta"
            | "brave browser nightly"
            | "microsoft edge"
            | "microsoft edge beta"
            | "microsoft edge dev"
            | "microsoft edge canary"
            | "opera"
            | "opera gx"
            | "opera air"
            | "vivaldi"
            | "vivaldi snapshot"
            | "orion"
            | "duckduckgo"
            | "duckduckgo browser"
            | "zen"
            | "zen browser"
            | "dia"
            | "comet"
            | "chatgpt atlas"
            | "helium"
            | "ladybird"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str, id: &str, path: &str) -> FrontApp {
        FrontApp {
            pid: 42,
            name: name.into(),
            id: id.into(),
            path: PathBuf::from(path),
        }
    }

    fn handler(id: &str, path: &str) -> Handler {
        Handler {
            id: id.into(),
            path: PathBuf::from(path),
        }
    }

    /// What macOS might list: browsers, one of them unknown to the list of
    /// names, and the one inside SAP GUI.
    fn registered() -> Vec<Handler> {
        vec![
            handler("org.example.surf", "/Applications/Surf.app"),
            handler("com.apple.Safari", "/Applications/Safari.app"),
            handler("com.google.Chrome", "/Applications/Google Chrome.app"),
            handler(
                "org.chromium.Chromium",
                "/Applications/SAPGUI.app/Contents/Resources/bin/Chromium.app",
            ),
        ]
    }

    #[test]
    fn a_browser_on_the_list_counts_by_its_name_or_its_bundle() {
        for known in [
            app("Safari", "", ""),
            app("Firefox Developer Edition", "", ""),
            app("LibreWolf", "", ""),
            app("Tor Browser", "", ""),
            app("Renamed", "", "/Applications/Brave Browser.app"),
            app("Renamed", "", "/Applications/Mullvad Browser.app"),
            app("Renamed", "", "/opt/bin/Chromium"),
        ] {
            assert!(
                shows_web_pages(&known, || panic!("the list is enough")),
                "expected a browser: {known:?}"
            );
        }
    }

    #[test]
    fn an_app_registered_for_web_pages_counts_whatever_its_name() {
        // By path, without an identifier.
        let by_path = app("Surf", "", "/Applications/Surf.app");
        assert!(shows_web_pages(&by_path, registered));
        // By identifier, from another place (a second copy, or one that macOS
        // runs from a protected folder after the download).
        let by_id = app("Surf", "org.example.Surf", "/private/var/x/Wave.app");
        assert!(shows_web_pages(&by_id, registered));
    }

    #[test]
    fn a_web_app_from_the_dock_counts_as_its_browser() {
        for id in [
            "com.google.Chrome.app.fmpnliohjhemenmnlpbfagaolkdacoja",
            "com.apple.Safari.WebApp.0F0E0D0C-0000-4000-8000-000000000000",
        ] {
            let web_app = app("Claude", id, "/Users/a/Applications/Claude.app");
            assert!(shows_web_pages(&web_app, registered), "{id}");
        }
    }

    #[test]
    fn an_ordinary_app_does_not_count() {
        for ordinary in [
            // Carries a registered browser inside its bundle.
            app("SAPGUI", "com.sap.platin", "/Applications/SAPGUI.app"),
            // The identifier only begins alike.
            app("Notes", "com.apple.SafariNotes", "/Applications/Notes.app"),
            app("github.com", "", "/Applications/GitHub"),
            app("Tool", "", ""),
        ] {
            assert!(!shows_web_pages(&ordinary, registered), "{ordinary:?}");
        }
    }

    #[test]
    fn without_an_answer_from_macos_every_app_counts() {
        let app = app(
            "TextEdit",
            "com.apple.TextEdit",
            "/Applications/TextEdit.app",
        );
        assert!(shows_web_pages(&app, Vec::new));
    }

    #[test]
    fn a_handler_without_an_identifier_covers_its_own_path_only() {
        let nameless = || vec![handler("", "/Applications/Surf.app")];
        assert!(!shows_web_pages(&app("Tool", "", ""), nameless));
        assert!(!shows_web_pages(
            &app("Tool", "org.example.tool", "/Applications/Tool.app"),
            nameless
        ));
        assert!(shows_web_pages(
            &app("Surf", "", "/Applications/Surf.app"),
            nameless
        ));
        // Nor does an unknown path match an unknown path.
        assert!(!shows_web_pages(&app("Tool", "", ""), || vec![handler(
            "", ""
        )]));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_lists_safari() {
        let registered = registered_for_web_pages();
        assert!(
            registered.iter().any(|it| it.id == "com.apple.Safari"),
            "{registered:?}"
        );
    }
}
