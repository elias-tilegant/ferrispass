//! The state of an update, for the page about a version that is not installed.
//!
//! The page is about one release. It stays while FerrisPass looks once more,
//! also when that look fails, and it has nothing to show once GitHub has
//! withdrawn the release.

use crate::update::{Trouble, UpdateInfo, UpdateStatus};

/// Which version the page is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum About {
    /// The one that runs.
    Running,
    /// One that is not installed, as it was when somebody asked for the page.
    Update(Box<UpdateInfo>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Offer {
    /// It is there, and nothing has happened yet.
    There,
    /// FerrisPass asks GitHub once more.
    Asks,
    /// That did not work, so nobody knows whether it is still there.
    NotSure(Trouble),
    /// The percent, once GitHub has said how much it is and something came.
    Loads(Option<u8>),
    /// It runs after a restart.
    Ready,
    /// It could not be installed.
    Failed(Trouble),
}

/// What somebody can do about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Install,
    Restart,
    Again,
    /// Shows the copy of the app that was kept, in Finder.
    ShowCopy,
}

impl Offer {
    /// Which release the page is about now, and what is with it. `shown` is
    /// the one it was about until now. `None` when there is none any more.
    pub fn of<'a>(
        status: &'a UpdateStatus,
        shown: &'a UpdateInfo,
    ) -> Option<(&'a UpdateInfo, Self)> {
        Some(match status {
            UpdateStatus::Idle => return None,
            UpdateStatus::Checking => (shown, Self::Asks),
            UpdateStatus::LookFailed { trouble, .. } => (shown, Self::NotSure(trouble.clone())),
            UpdateStatus::Available(info) => (info, Self::There),
            UpdateStatus::Downloading { info, progress } => (info, Self::Loads(percent(*progress))),
            UpdateStatus::ReadyToRestart(info) => (info, Self::Ready),
            UpdateStatus::InstallFailed { info, trouble, .. } => {
                (info, Self::Failed(trouble.clone()))
            }
        })
    }

    pub fn act(&self) -> Option<Act> {
        match self {
            Self::There => Some(Act::Install),
            Self::Ready => Some(Act::Restart),
            // Another try could take away the copy of the app.
            Self::Failed(Trouble::Unresolved { .. }) => Some(Act::ShowCopy),
            Self::NotSure(_) | Self::Failed(_) => Some(Act::Again),
            Self::Asks | Self::Loads(_) => None,
        }
    }
}

/// Whole percent, and none before the first bytes. `progress` stays at zero
/// when GitHub does not say how much it is.
pub fn percent(progress: f32) -> Option<u8> {
    let percent = (progress * 100.).clamp(0., 100.);
    // Not for a number that is none, either.
    (progress > 0. && percent.is_finite()).then_some(percent as u8)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn info(version: &str) -> UpdateInfo {
        crate::update::fake::info(version)
    }

    #[test]
    fn the_page_stays_with_its_release_while_nobody_says_otherwise() {
        let (shown, newer) = (info("1.0.2"), info("1.0.3"));
        let failed = |trouble| UpdateStatus::InstallFailed {
            info: shown.clone(),
            trouble,
            reason: String::new(),
            release_changed: false,
        };
        let look_failed = UpdateStatus::LookFailed {
            trouble: Trouble::NotReached,
            reason: String::new(),
        };
        let loads = UpdateStatus::Downloading {
            info: shown.clone(),
            progress: 0.429,
        };
        let kept = Trouble::Unresolved {
            kept: PathBuf::from("/Applications/old"),
        };
        let unresolved = failed(kept.clone());
        let failed = failed(Trouble::NotReplaced);
        let there = UpdateStatus::Available(newer.clone());
        let ready = UpdateStatus::ReadyToRestart(shown.clone());
        for (status, release, offer, act) in [
            (&there, &newer, Offer::There, Some(Act::Install)),
            (&UpdateStatus::Checking, &shown, Offer::Asks, None),
            (
                &look_failed,
                &shown,
                Offer::NotSure(Trouble::NotReached),
                Some(Act::Again),
            ),
            (&loads, &shown, Offer::Loads(Some(42)), None),
            (&ready, &shown, Offer::Ready, Some(Act::Restart)),
            (
                &failed,
                &shown,
                Offer::Failed(Trouble::NotReplaced),
                Some(Act::Again),
            ),
            (
                &unresolved,
                &shown,
                Offer::Failed(kept),
                Some(Act::ShowCopy),
            ),
        ] {
            assert_eq!(Offer::of(status, &shown), Some((release, offer.clone())));
            assert_eq!(offer.act(), act, "{offer:?}");
        }
        assert_eq!(Offer::of(&UpdateStatus::Idle, &shown), None);
    }

    #[test]
    fn the_percent_never_runs_ahead_and_is_a_number() {
        for (progress, shown) in [
            (0., None),
            (-1., None),
            (f32::NAN, None),
            (0.001, Some(0)),
            (0.999, Some(99)),
            (1., Some(100)),
            (7., Some(100)),
            (f32::INFINITY, Some(100)),
        ] {
            assert_eq!(percent(progress), shown, "{progress}");
        }
    }
}
