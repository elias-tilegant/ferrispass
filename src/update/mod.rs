//! Cross-platform auto-update via [`cargo-packager-updater`].
//!
//! Two responsibilities:
//! 1. **Check**: verify the complete release manifest before displaying it.
//! 2. **Install**: require the confirmed version, bind the installer candidate
//!    to that signed manifest, then verify and install the signed bundle.
//!
//! Both steps are blocking I/O - call from `cx.background_spawn(...)`, never
//! from the main thread.
//!
//! ## Why cargo-packager-updater (not Sparkle)
//!
//! Sparkle is the gold standard on macOS but macOS-only. FerrisPass aims at
//! Linux and Windows in later releases, so we need a cross-platform updater
//! from day one. `cargo-packager-updater` (by the Tauri team) handles all
//! three platforms with a single Rust API and the same minisign-signed
//! manifest format.
//!
//! ## Manifest URL
//!
//! Hosted on GitHub Releases as `update.json` plus its detached
//! `update.json.minisig`. GitHub's `/releases/latest/download/<asset>` redirect
//! always points at the most recent release, so the URLs stay stable.
//!
//! ## Public key
//!
//! Embedded at compile time from `bundle/minisign-pub.txt` via `include_str!`.
//! That file is committed to the repo; the matching private key lives only
//! on the maintainer's machine + GitHub Secret. Rotating the keypair would
//! invalidate every existing install's update path, so don't.

mod client;
mod info;
mod last_look;
#[cfg(target_os = "macos")]
mod macos_installer;
mod notes;
mod status;

pub use info::{Trouble, UpdateError, UpdateInfo};
pub use last_look::{LastLook, load as load_last_look};
pub use notes::{PendingWhatsNew, load_for_version as load_whats_new_for_version};
pub(crate) use notes::{app_support_dir, write_json};
pub use notes::{
    mark_auto_shown as mark_whats_new_auto_shown, save_pending as save_pending_whats_new,
};
pub use status::UpdateStatus;

/// URL of the JSON manifest the updater fetches. The `/latest/download/...`
/// path on GitHub Releases is a server-side redirect to the most recent
/// release's assets - stable across versions, no separate hosting needed.
pub(crate) const UPDATE_ENDPOINT: &str =
    "https://github.com/elias-tilegant/ferrispass/releases/latest/download/update.json";

/// Detached minisign signature over the exact `update.json` bytes. Signing the
/// whole manifest binds version, bundle URL and bundle signature together.
pub(crate) const UPDATE_SIGNATURE_ENDPOINT: &str =
    "https://github.com/elias-tilegant/ferrispass/releases/latest/download/update.json.minisig";

/// Minisign Ed25519 public key, embedded at compile time. Used to verify both
/// the release manifest and every downloaded update bundle before applying it.
///
/// The placeholder shipped in fresh checkouts is a zeroed key - it can verify
/// nothing. Run `scripts/setup-minisign.sh` once to generate a real keypair.
pub(crate) const MINISIGN_PUBLIC_KEY: &str = include_str!("../../bundle/minisign-pub.txt");

/// Asks for a newer release and writes down that FerrisPass did. Blocking:
/// call from `cx.background_spawn`.
pub fn look() -> Result<(Option<UpdateInfo>, LastLook), UpdateError> {
    #[cfg(not(test))]
    let found = client::check()?;
    #[cfg(test)]
    let found = fake::check()?;
    let look = LastLook::now(found.as_ref(), crate::app::APP_VERSION);
    // Without the file the next start knows less, and nothing else is wrong.
    let _ = last_look::save(&look);
    Ok((found, look))
}

/// Installs the release the user said yes to and no other. Blocking: call from
/// `cx.background_spawn`. `on_progress` gets the bytes so far and in all.
pub fn install<F>(expected: &UpdateInfo, on_progress: F) -> Result<UpdateInfo, UpdateError>
where
    F: Fn(usize, Option<u64>) + Send + 'static,
{
    #[cfg(not(test))]
    return client::install(expected, on_progress);
    #[cfg(test)]
    fake::install(expected, on_progress)
}

/// GitHub and the disk in a test: no test asks the one or changes the other.
/// Each thread has its own answers, and GPUI's test executor runs background
/// work on the thread of the test.
#[cfg(test)]
pub(crate) mod fake {
    use std::cell::RefCell;
    use std::collections::VecDeque;

    use super::{UpdateError, UpdateInfo};

    type Look = Result<Option<UpdateInfo>, UpdateError>;

    thread_local! {
        static LOOKS: RefCell<VecDeque<Look>> = const { RefCell::new(VecDeque::new()) };
        static INSTALLS: RefCell<VecDeque<Result<(), UpdateError>>> =
            const { RefCell::new(VecDeque::new()) };
        static INSTALLED: RefCell<Vec<UpdateInfo>> = const { RefCell::new(Vec::new()) };
    }

    pub(crate) fn reset() {
        LOOKS.take();
        INSTALLS.take();
        INSTALLED.take();
    }

    pub(crate) fn info(version: &str) -> UpdateInfo {
        UpdateInfo {
            version: version.into(),
            notes: String::new(),
            pub_date: None,
            candidate_id: Some(format!("candidate {version}")),
            news: Vec::new(),
        }
    }

    pub(crate) fn next_look(answer: Look) {
        LOOKS.with_borrow_mut(|looks| looks.push_back(answer));
    }

    pub(crate) fn next_install(answer: Result<(), UpdateError>) {
        INSTALLS.with_borrow_mut(|installs| installs.push_back(answer));
    }

    /// Everything somebody tried to install.
    pub(crate) fn installed() -> Vec<UpdateInfo> {
        INSTALLED.with_borrow(Clone::clone)
    }

    pub(super) fn check() -> Look {
        LOOKS
            .with_borrow_mut(VecDeque::pop_front)
            .unwrap_or_else(|| Err(UpdateError::Network("a test has none".into())))
    }

    pub(super) fn install(
        expected: &UpdateInfo,
        on_progress: impl Fn(usize, Option<u64>),
    ) -> Result<UpdateInfo, UpdateError> {
        INSTALLED.with_borrow_mut(|installed| installed.push(expected.clone()));
        on_progress(1, Some(2));
        INSTALLS
            .with_borrow_mut(VecDeque::pop_front)
            .unwrap_or_else(|| Err(UpdateError::Network("a test has none".into())))
            .map(|()| expected.clone())
    }
}
