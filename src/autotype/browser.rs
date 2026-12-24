//! Is the app in front one that shows web pages?
//!
//! A web page chooses the title of its window, so in such an app a title says
//! nothing about who receives a password, and the hotkey picks no entry
//! there. That makes this a security rule, and it errs on the side of
//! "browser": the only cost is that the user selects the entry.
//!
//! macOS knows every app that has registered to open https addresses, without
//! a permission. The app in front counts if it is one of them, by its path or
//! its bundle identifier. A display name proves nothing, since macOS
//! translates it and other apps may share it.
//!
//! macOS does not list every browser. One that was started from a disk image
//! may be missing, so the app's own `Info.plist` is read too. Tor Browser
//! leaves web addresses out of that on purpose, and the window that macOS opens
//! for the sign-in page of a Wi-Fi network never had them. A short list of
//! names and identifiers stands beside the rest for those.
//!
//! A web app saved to the Dock is an app of its own with an identifier below
//! that of its browser, for example `com.google.Chrome.app.` and a code, or
//! `com.apple.Safari.WebApp.` and a code. Identifiers below a registered one
//! count too.
//!
//! All of this runs on the main thread. macOS answers from its own database,
//! and the only bundle opened is that of the app in front, which is running.
//! The bundles of the other browsers stay closed: one may be on a network
//! drive that does not answer.
//!
//! What this cannot see is an app that shows web pages in a window of its own
//! and is not registered for them. SECURITY.md says so.

use std::path::Path;
#[cfg(target_os = "macos")]
use std::path::PathBuf;

use crate::autotype::window::FrontApp;

/// What macOS knows about apps and web pages.
#[cfg(target_os = "macos")]
trait Registry {
    /// `true` if the app's own `Info.plist` names http or https addresses.
    fn declares_web_pages(&self, app: &Path) -> bool;
    /// The apps that have registered to open https addresses.
    fn for_web_pages(&self) -> Vec<PathBuf>;
    /// The apps with this bundle identifier. macOS does not tell upper and
    /// lower case apart in it.
    fn with_identifier(&self, id: &str) -> Vec<PathBuf>;
}

/// `true` when `app` shows web pages, or when that cannot be ruled out. Asks
/// macOS, which takes a few milliseconds the first time.
#[cfg(target_os = "macos")]
pub(super) fn is_browser(app: &FrontApp) -> bool {
    shows_web_pages(app, &MacOs)
}

/// Windows has no registry of apps that open web addresses. The process path
/// gives the executable name, which the same known-browser list covers.
#[cfg(target_os = "windows")]
pub(super) fn is_browser(app: &FrontApp) -> bool {
    is_known_name(&app.name) || is_known_name(bundle_name(&app.path).unwrap_or_default())
}

/// Other platforms have no browser discovery yet; err on the safe side.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(super) fn is_browser(app: &FrontApp) -> bool {
    is_known_name(&app.name) || is_known_name(bundle_name(&app.path).unwrap_or_default())
}

#[cfg(target_os = "macos")]
fn shows_web_pages(app: &FrontApp, macos: &impl Registry) -> bool {
    if is_known_name(&app.name)
        || bundle_name(&app.path).is_some_and(is_known_name)
        || is_known_identifier(&app.id)
        || macos.declares_web_pages(&app.path)
    {
        return true;
    }
    let registered = macos.for_web_pages();
    // Safari is on every Mac. An empty list means that macOS did not answer.
    //
    // The whole path counts, not its beginning: SAP GUI carries a Chromium
    // inside its bundle, and that does not make SAP GUI a browser.
    registered.is_empty()
        || registered.contains(&app.path)
        || itself_and_above(&app.id).any(|id| {
            macos
                .with_identifier(id)
                .iter()
                .any(|path| registered.contains(path))
        })
}

/// `com.google.Chrome.app.code`, `com.google.Chrome.app`, `com.google.Chrome`,
/// `com.google` and `com`.
#[cfg(target_os = "macos")]
fn itself_and_above(id: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(id).filter(|id| !id.is_empty()), |id| {
        id.rsplit_once('.').map(|(above, _)| above)
    })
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
struct MacOs;

#[cfg(target_os = "macos")]
impl Registry for MacOs {
    fn declares_web_pages(&self, app: &Path) -> bool {
        use objc2_foundation::{NSArray, NSBundle, NSDictionary, NSString};

        let Some(path) = app.to_str().filter(|path| !path.is_empty()) else {
            return false;
        };
        let Some(types) = NSBundle::bundleWithPath(&NSString::from_str(path))
            .and_then(|it| it.objectForInfoDictionaryKey(&NSString::from_str("CFBundleURLTypes")))
            .and_then(|it| it.downcast::<NSArray>().ok())
        else {
            return false;
        };
        types
            .iter()
            .filter_map(|it| it.downcast::<NSDictionary>().ok())
            .filter_map(|it| it.objectForKey(&NSString::from_str("CFBundleURLSchemes")))
            .filter_map(|it| it.downcast::<NSArray>().ok())
            .flat_map(|schemes| schemes.to_vec())
            .filter_map(|it| it.downcast::<NSString>().ok())
            .any(|scheme| {
                let scheme = scheme.to_string();
                scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http")
            })
    }

    fn for_web_pages(&self) -> Vec<PathBuf> {
        use objc2_foundation::{NSString, NSURL};

        NSURL::URLWithString(&NSString::from_str("https://example.com"))
            .map(|page| {
                paths(
                    &objc2_app_kit::NSWorkspace::sharedWorkspace()
                        .URLsForApplicationsToOpenURL(&page),
                )
            })
            .unwrap_or_default()
    }

    fn with_identifier(&self, id: &str) -> Vec<PathBuf> {
        use objc2_foundation::NSString;

        paths(
            &objc2_app_kit::NSWorkspace::sharedWorkspace()
                .URLsForApplicationsWithBundleIdentifier(&NSString::from_str(id)),
        )
    }
}

#[cfg(target_os = "macos")]
fn paths(urls: &objc2_foundation::NSArray<objc2_foundation::NSURL>) -> Vec<PathBuf> {
    urls.iter()
        .filter_map(|url| url.path())
        .map(|path| PathBuf::from(path.to_string()))
        .collect()
}

/// Browsers that do not say they are one. The test versions of the first two
/// have the same beginning.
#[cfg(target_os = "macos")]
fn is_known_identifier(id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    [
        "org.torproject.torbrowser",
        "net.mullvad.mullvadbrowser",
        "com.apple.captivenetworkassistant",
    ]
    .iter()
    .any(|known| id.starts_with(known))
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
            // Windows executable names, read from the process path.
            | "chrome"
            | "msedge"
            | "msedgewebview2"
            | "brave"
            | "iexplore"
            | "tor"
            | "mullvad-browser"
    )
}

#[cfg(all(test, target_os = "macos"))]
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

    /// A Mac with these apps, by identifier and path. All but the last have
    /// registered for web pages.
    #[derive(Default)]
    struct Fake {
        registered: Vec<(&'static str, &'static str)>,
        others: Vec<(&'static str, &'static str)>,
        /// The apps with https in their own `Info.plist`.
        declares: Vec<&'static str>,
    }

    impl Registry for Fake {
        fn declares_web_pages(&self, app: &Path) -> bool {
            self.declares.iter().any(|path| Path::new(path) == app)
        }

        fn for_web_pages(&self) -> Vec<PathBuf> {
            let path = |(_, path): &(_, &str)| PathBuf::from(path);
            self.registered.iter().map(path).collect()
        }

        fn with_identifier(&self, id: &str) -> Vec<PathBuf> {
            assert!(!id.is_empty(), "nobody has an empty identifier");
            self.registered
                .iter()
                .chain(&self.others)
                .filter(|(known, _)| known.eq_ignore_ascii_case(id))
                .map(|(_, path)| PathBuf::from(path))
                .collect()
        }
    }

    /// What macOS might know: browsers, one of them unknown to the list of
    /// names, and the one inside SAP GUI.
    fn macos() -> Fake {
        Fake {
            registered: vec![
                ("org.example.surf", "/Applications/Surf.app"),
                ("com.apple.Safari", "/Applications/Safari.app"),
                ("com.google.Chrome", "/Applications/Google Chrome.app"),
                (
                    "org.chromium.Chromium",
                    "/Applications/SAPGUI.app/Contents/Resources/bin/Chromium.app",
                ),
            ],
            others: vec![
                ("com.sap.platin", "/Applications/SAPGUI.app"),
                ("com.apple.SafariNotes", "/Applications/Notes.app"),
            ],
            declares: Vec::new(),
        }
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
            assert!(shows_web_pages(&known, &macos()), "{known:?}");
        }
    }

    #[test]
    fn a_browser_that_does_not_say_so_counts_by_its_identifier() {
        for id in [
            "org.torproject.torbrowser",
            "org.torproject.torbrowseralpha",
            "net.mullvad.mullvadbrowser",
            "com.apple.CaptiveNetworkAssistant",
        ] {
            let renamed = app("Renamed", id, "/Volumes/Download/Renamed.app");
            assert!(shows_web_pages(&renamed, &macos()), "{id}");
        }
    }

    #[test]
    fn a_browser_macos_does_not_list_counts_by_its_own_word() {
        let path = "/Volumes/Download/Wave.app";
        let unlisted = app("Wave", "org.example.wave", path);
        assert!(!shows_web_pages(&unlisted, &macos()));
        let declares = vec![path];
        assert!(shows_web_pages(
            &unlisted,
            &Fake {
                declares,
                ..macos()
            }
        ));
    }

    #[test]
    fn an_app_registered_for_web_pages_counts_whatever_its_name() {
        // By path, without an identifier.
        let by_path = app("Surf", "", "/Applications/Surf.app");
        assert!(shows_web_pages(&by_path, &macos()));
        // By identifier, from another place (a second copy, or one that macOS
        // runs from a protected folder after the download).
        let by_id = app("Surf", "org.example.Surf", "/private/var/x/Wave.app");
        assert!(shows_web_pages(&by_id, &macos()));
    }

    #[test]
    fn a_web_app_from_the_dock_counts_as_its_browser() {
        for id in [
            "com.google.Chrome.app.fmpnliohjhemenmnlpbfagaolkdacoja",
            "com.apple.Safari.WebApp.0F0E0D0C-0000-4000-8000-000000000000",
        ] {
            let web_app = app("Claude", id, "/Users/a/Applications/Claude.app");
            assert!(shows_web_pages(&web_app, &macos()), "{id}");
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
            assert!(!shows_web_pages(&ordinary, &macos()), "{ordinary:?}");
        }
    }

    #[test]
    fn without_an_answer_from_macos_every_app_counts() {
        let app = app(
            "TextEdit",
            "com.apple.TextEdit",
            "/Applications/TextEdit.app",
        );
        assert!(shows_web_pages(&app, &Fake::default()));
    }

    #[cfg(target_os = "macos")]
    mod system {
        use super::*;

        fn safari() -> PathBuf {
            let safari = MacOs.with_identifier("com.apple.safari");
            safari.first().expect("Safari is on every Mac").clone()
        }

        #[test]
        fn macos_lists_safari() {
            let registered = MacOs.for_web_pages();
            assert!(registered.contains(&safari()), "{registered:?}");
            assert!(MacOs.with_identifier("org.example.nobody").is_empty());
        }

        #[test]
        fn the_own_word_of_an_app_is_read_from_its_bundle() {
            assert!(MacOs.declares_web_pages(&safari()));
            let finder = Path::new("/System/Library/CoreServices/Finder.app");
            assert!(!MacOs.declares_web_pages(finder));
            assert!(!MacOs.declares_web_pages(Path::new("")));
        }
    }
}
