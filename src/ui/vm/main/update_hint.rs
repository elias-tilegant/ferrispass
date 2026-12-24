//! The line about a new version of FerrisPass, at the foot of the sidebar.
//!
//! It is there only while there is something to do or something runs that
//! somebody has started: a version to install, its download, the restart. A
//! check that runs, and one that failed, are the business of the settings.

use gpui::SharedString;

use crate::tr;
use crate::update::UpdateStatus;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateHint {
    /// There is a version to install.
    Install(SharedString),
    /// It is being downloaded, which takes no hand.
    Loads(SharedString),
    /// It is in place and runs after a restart.
    Restart(SharedString),
}

impl UpdateHint {
    pub fn of(status: &UpdateStatus) -> Option<Self> {
        let version = |info: &crate::update::UpdateInfo| info.version.clone().into();
        match status {
            UpdateStatus::Available(info) => Some(Self::Install(version(info))),
            UpdateStatus::Downloading { info, .. } => Some(Self::Loads(version(info))),
            UpdateStatus::ReadyToRestart(info) => Some(Self::Restart(version(info))),
            _ => None,
        }
    }

    pub fn words(&self) -> SharedString {
        match self {
            Self::Install(version) => tr!("main.update.install", version = version),
            Self::Loads(version) => tr!("main.update.loads", version = version),
            Self::Restart(version) => tr!("main.update.restart", version = version),
        }
    }

    /// What a press brings with it that the words do not say.
    pub fn explains(&self) -> Option<SharedString> {
        match self {
            Self::Restart(_) => Some(tr!("main.update.locks")),
            Self::Install(_) | Self::Loads(_) => None,
        }
    }
}
