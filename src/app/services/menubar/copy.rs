//! The copy on the clipboard as the menu bar item shows it.

use std::time::Instant;

use super::compose::LEVELS;
use crate::app::services::clipboard::{ClipboardService, Countdown};
use crate::app::services::one_time_code;

/// The copy FerrisPass made, by its time alone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum OurCopy {
    /// Nothing of ours is on the clipboard.
    #[default]
    None,
    /// A copy the settings say to keep.
    Kept,
    Running(Countdown),
}

impl OurCopy {
    /// What the service holds now. This asks the clipboard for its change
    /// count and never for what is on it.
    pub(super) fn of(service: &ClipboardService) -> Self {
        match service.countdown() {
            _ if !service.copy_is_current() => Self::None,
            Some(countdown) => Self::Running(countdown),
            None => Self::Kept,
        }
    }

    /// How full the shell is at `now`.
    pub(super) fn level(self, now: Instant) -> u8 {
        match self {
            Self::None => 0,
            Self::Kept => LEVELS,
            Self::Running(countdown) => countdown.steps_left(now, LEVELS),
        }
    }

    /// The seconds left at `now`, rounded up. `None` for a copy without an
    /// end and for one whose time is over.
    pub(super) fn seconds(self, now: Instant) -> Option<usize> {
        let Self::Running(countdown) = self else {
            return None;
        };
        let left = countdown.left(now);
        (!left.is_zero())
            .then(|| usize::try_from(one_time_code::countdown_seconds(left)).unwrap_or(usize::MAX))
    }
}
