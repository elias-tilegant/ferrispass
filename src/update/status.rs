//! UI-facing state machine for the update flow. `AppState` holds one of
//! these; the welcome banner and the Settings → Updates row both read it.
//!
//! Lives at the AppState layer (not inside an `Overlay` variant) because
//! the same status drives multiple surfaces in parallel - banner + settings
//! row + future menu-bar indicator - and they all need to stay in sync
//! across `cx.notify()`.

use std::path::Path;

use super::info::{Trouble, UpdateInfo};

#[derive(Debug, Clone, Default, PartialEq)]
pub enum UpdateStatus {
    /// Nothing is going on: no check has run since the start, or the last one
    /// found nothing newer. `LastLook` knows which.
    #[default]
    Idle,
    /// A background check is in flight. UI shows a subtle spinner in the
    /// Settings → Updates row, no global indicator (don't bother the user
    /// with passive activity).
    Checking,
    /// Server confirmed a newer release exists. UI surfaces the banner +
    /// "Install" button. User-action gates the actual download.
    Available(UpdateInfo),
    /// Download in progress after the user clicked Install. `progress` is
    /// 0.0..=1.0 if the underlying API reports it; otherwise stays at 0.0.
    Downloading { info: UpdateInfo, progress: f32 },
    /// New version is in place on disk; the running process needs to
    /// restart for it to take effect. UI prompts "Restart now".
    ReadyToRestart(UpdateInfo),
    /// The last look got no answer it could use. `reason` is the English
    /// text of the error.
    LookFailed { trouble: Trouble, reason: String },
    /// `info` could not be installed. This version goes on running.
    InstallFailed {
        info: UpdateInfo,
        trouble: Trouble,
        reason: String,
        /// The release changed after somebody said yes to it, so trying again
        /// starts with a look.
        release_changed: bool,
    },
}

impl UpdateStatus {
    /// Whether nobody knows which version is on the disk. It stays like this
    /// until FerrisPass starts again: another look or another try would take
    /// away the one place that says where the copy of the app is.
    pub fn is_unresolved(&self) -> bool {
        self.kept().is_some()
    }

    /// Where that copy was put.
    pub fn kept(&self) -> Option<&Path> {
        match self {
            Self::InstallFailed {
                trouble: Trouble::Unresolved { kept },
                ..
            } => Some(kept),
            _ => None,
        }
    }

    /// Convenience for "should the welcome banner be shown right now".
    pub fn has_visible_update(&self) -> bool {
        matches!(
            self,
            UpdateStatus::Available(_)
                | UpdateStatus::Downloading { .. }
                | UpdateStatus::ReadyToRestart(_)
        )
    }
}
