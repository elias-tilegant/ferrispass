//! Pluggable "open this entry in the right native app" layer.
//!
//! The flow is uniform across launchers:
//! 1. UI checks `primary_launcher_for(entry)` to decide whether to
//!    show the Launch button at all.
//! 2. On click, the AppShell hands the launcher an entry + password
//!    via `LaunchContext`.
//! 3. The launcher writes a small file with the connection details
//!    into our managed temp directory, then asks the OS to open it
//!    with the registered handler. The returned `LaunchHandle` owns
//!    the temp file's path and unlinks it on drop.
//! 4. `app::services::launches` keeps the handle until the cleanup
//!    time from `AppSettings` has passed. On Lock or Quit, the handle
//!    is dropped immediately and the whole launch tempdir is purged.
//!
//! v0.3.0 ships with one backend: `SapGuiMacLauncher`. The trait is
//! intentionally platform-neutral so the same `LaunchContext` works
//! for future backends (Windows `sapshcut.exe` / `.sap` shortcut,
//! Linux `sapgui` binary, future RDP / SSH launchers, …).

use crate::domain::VaultEntry;

pub mod sap;
pub mod sweeper;
pub mod tempfile;

pub use tempfile::{TempLaunchFile, launch_dir};

/// Closed set of launch protocols supported by FerrisPass. Keeping routing
/// typed avoids making CLI/API callers depend on backend registry strings and
/// gives future SSH/RDP launchers an explicit, exhaustively matched home.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchTarget {
    Sap,
}

impl LaunchTarget {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Sap => "sap",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Sap => "Open in SAP GUI",
        }
    }
}

/// Backend that knows how to open one entry in one external app.
pub(crate) trait Launcher: Send + Sync {
    /// Cheap detection from the snapshot. Must not touch the password
    /// or do I/O - that's reserved for `launch`.
    fn supports(&self, entry: &VaultEntry) -> bool;
    /// Compose the launch payload, hand it to the OS. Caller is
    /// responsible for keeping the returned handle alive long enough
    /// for the target app to read the temp file (see
    /// `app::services::launches`). On error, no temp file is left behind.
    fn launch(&self, ctx: LaunchContext<'_>) -> Result<LaunchHandle, LaunchError>;
}

/// Everything a launcher needs to compose its payload, borrowed from
/// AppShell-owned state. Lifetime tied to the launch call - the
/// launcher must not stash references past `launch`'s return.
pub struct LaunchContext<'a> {
    pub entry: &'a VaultEntry,
    pub password: Password<'a>,
}

/// What a launch gets of the password. Cleartext - already exposed in the
/// same trust zone as the snapshot.
#[derive(Clone, Copy)]
pub enum Password<'a> {
    /// The entry has none.
    Missing,
    Handed(&'a str),
    /// The program asks for it, and nothing of it goes into the launch.
    AskedThere,
}

impl<'a> From<Option<&'a str>> for Password<'a> {
    fn from(password: Option<&'a str>) -> Self {
        password
            .filter(|password| !password.is_empty())
            .map_or(Self::Missing, Self::Handed)
    }
}

impl<'a> Password<'a> {
    /// For somebody who sits there: a password that `target` cannot be handed
    /// is asked for by the program, and they paste it. The command line has
    /// nobody who could do that, so it hands over the password or refuses.
    pub fn or_by_hand(target: LaunchTarget, password: Option<&'a str>) -> Self {
        match (target, password) {
            (LaunchTarget::Sap, Some(password)) if !sap::fits_launch_file(password) => {
                Self::AskedThere
            }
            (LaunchTarget::Sap, password) => password.into(),
        }
    }
}

/// Handle returned from a successful `launch`. Owning the handle
/// owns the temp file's lifetime: drop = unlink. The app parks these
/// in `app::services::launches`, each for the cleanup TTL.
pub struct LaunchHandle {
    pub temp_file: Option<TempLaunchFile>,
    pub launcher_id: &'static str,
}

impl LaunchHandle {
    /// Whether there is an app that opens the file. Without one `open` fails,
    /// but it says so only in the terminal it was started from.
    pub fn finds_an_app(&self) -> bool {
        #[cfg(target_os = "macos")]
        if let Some(file) = &self.temp_file {
            let file = objc2_foundation::NSURL::from_file_path(file.path());
            return file.is_some_and(|file| {
                let workspace = objc2_app_kit::NSWorkspace::sharedWorkspace();
                workspace.URLForApplicationToOpenURL(&file).is_some()
            });
        }
        true
    }
}

#[derive(Debug, thiserror::Error)]
pub enum LaunchError {
    /// Entry is missing a field the backend requires (e.g. no
    /// `SAP_CONN` for SAP). The caller says which.
    #[error("missing required field: {0}")]
    MissingField(&'static str),

    /// Entry has no password set, but the backend needs one.
    #[error("entry has no password")]
    NoPassword,

    /// The requested protocol has no backend on this operating system.
    #[error("{0} launch is unsupported on this platform")]
    UnsupportedTarget(&'static str),

    /// A field carries a character the connection file cannot represent.
    /// The body is a flat `key=value&key=value` string that SAP GUI does not
    /// URL-decode, so a `&` or `=` inside a value rewrites the connection
    /// rather than travelling inside it. Naming the field is safe; its value
    /// is not, and is never included.
    #[error(
        "the {field} field contains a character this connection file cannot carry (& = or a line break)"
    )]
    UnsupportedCharacter { field: &'static str },

    /// A text of the entry that the launch depends on is longer than what the
    /// app reads of it to say what the entry is (`domain::looked_at`).
    /// Nobody could say what this signs in to, so it does not.
    #[error("the {field} field is too long to sign in with")]
    TooLong { field: &'static str },

    /// I/O during temp-file write or process spawn. Display value is
    /// safe (no body) - only the kind + path; never log the file
    /// contents themselves.
    #[error("launch i/o failed: {0}")]
    Io(#[from] std::io::Error),
}

/// Launch an entry through an explicitly selected protocol. Both GUI and CLI
/// ultimately use the same backend implementation; only target selection and
/// handle lifetime differ between those frontends.
pub fn launch(target: LaunchTarget, ctx: LaunchContext<'_>) -> Result<LaunchHandle, LaunchError> {
    match target {
        LaunchTarget::Sap => {
            #[cfg(target_os = "macos")]
            {
                sap::SAP_GUI_MAC.launch(ctx)
            }
            #[cfg(not(target_os = "macos"))]
            {
                let _ = ctx;
                Err(LaunchError::UnsupportedTarget("SAP"))
            }
        }
    }
}

/// Infer the typed protocol from entry metadata. This is deliberately based
/// on backend validation rather than titles or other fuzzy user content.
pub fn target_for_entry(entry: &VaultEntry) -> Option<LaunchTarget> {
    #[cfg(target_os = "macos")]
    if sap::SAP_GUI_MAC.supports(entry) {
        return Some(LaunchTarget::Sap);
    }
    let _ = entry;
    None
}

/// Primary typed target for UI auto-detection. Kept as a named helper because
/// a future multi-target entry may add an "open with…" chooser while retaining
/// one deterministic default.
pub fn primary_launcher_for(entry: &VaultEntry) -> Option<LaunchTarget> {
    target_for_entry(entry)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{domain::CustomField, launch::sap};

    #[test]
    fn target_ids_are_stable_cli_routing_values() {
        assert_eq!(LaunchTarget::Sap.id(), "sap");
        assert_eq!(LaunchTarget::Sap.label(), "Open in SAP GUI");
    }

    /// Every Mac opens a text file, and none a kind that nobody has heard of.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_file_without_an_app_is_noticed() {
        let dir = ::tempfile::tempdir().expect("a folder");
        for (kind, opens) in [("txt", true), ("ferrispass-of-no-app", false)] {
            let file = TempLaunchFile::create_in(dir.path(), kind, b"-").expect("a file");
            let handle = LaunchHandle {
                temp_file: Some(file),
                launcher_id: "test",
            };
            assert_eq!(handle.finds_an_app(), opens, "{kind}");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn sap_target_is_inferred_only_from_complete_metadata() {
        let mut entry = VaultEntry::default();
        assert_eq!(target_for_entry(&entry), None);
        entry.custom_fields.push(CustomField {
            key: sap::KEY_HOST.into(),
            value: "sap.example.com".into(),
            protected: false,
        });
        assert_eq!(target_for_entry(&entry), None);
        entry.custom_fields.push(CustomField {
            key: sap::KEY_INSTANCE.into(),
            value: "00".into(),
            protected: false,
        });
        assert_eq!(target_for_entry(&entry), Some(LaunchTarget::Sap));
    }
}
