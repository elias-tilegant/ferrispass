//! The line about a new version of FerrisPass, at the foot of the sidebar.
//!
//! It is there only while there is something to do or something runs that
//! somebody has started: a version to install, its download, the restart, and
//! an install that failed. A check that runs, and one that got no answer, are
//! the business of the settings. So is the reason why an install failed.

use gpui::SharedString;

use crate::news::shown_text;
use crate::tr;
use crate::update::{UpdateInfo, UpdateStatus};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateHint {
    /// There is a version to install.
    Install(SharedString),
    /// The same, and its signed manifest says that it closes a security hole.
    Secure(SharedString),
    /// It is being downloaded, which takes no hand.
    Loads(SharedString),
    /// It is in place and runs after a restart.
    Restart(SharedString),
    /// It could not be installed. The settings say why and what helps.
    Failed(SharedString),
}

impl UpdateHint {
    pub fn of(status: &UpdateStatus) -> Option<Self> {
        let version = |info: &UpdateInfo| shown_text(&info.version).into();
        match status {
            UpdateStatus::Available(info) if info.closes_a_hole() => {
                Some(Self::Secure(version(info)))
            }
            UpdateStatus::Available(info) => Some(Self::Install(version(info))),
            UpdateStatus::Downloading { info, .. } => Some(Self::Loads(version(info))),
            UpdateStatus::ReadyToRestart(info) => Some(Self::Restart(version(info))),
            UpdateStatus::InstallFailed { info, .. } => Some(Self::Failed(version(info))),
            UpdateStatus::Idle | UpdateStatus::Checking | UpdateStatus::LookFailed { .. } => None,
        }
    }

    pub fn words(&self) -> SharedString {
        match self {
            Self::Install(version) => tr!("main.update.install", version = version),
            Self::Secure(_) => tr!("main.update.secure"),
            Self::Loads(version) => tr!("main.update.loads", version = version),
            Self::Restart(version) => tr!("main.update.restart", version = version),
            Self::Failed(_) => tr!("main.update.failed"),
        }
    }

    /// What a press brings with it that the words do not say.
    pub fn explains(&self) -> Option<SharedString> {
        match self {
            Self::Restart(_) => Some(tr!("main.update.locks")),
            Self::Secure(version) => Some(tr!("main.update.install", version = version)),
            Self::Failed(version) => Some(tr!("app_settings.updates.failed", version = version)),
            Self::Install(_) | Self::Loads(_) => None,
        }
    }
}
