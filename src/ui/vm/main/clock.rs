//! What ends by itself: a shown secret, and the way back from the trash or to
//! the folder an entry was in.
//!
//! Both are kept as the moment they end, and every function takes the time
//! it is, so the tests need no waiting and the view owns the one timer:
//! `MainWindowVm::next_end` says when to look again.

use std::time::{Duration, Instant};

use gpui::SharedString;

use super::detail::FieldId;
use super::{EntryKey, Place};

/// How long the button with the eye shows a secret.
pub const SHOWN_BY_BUTTON: Duration = Duration::from_secs(60);

/// How long ⌘Y shows the password: a look, not a state.
pub const SHOWN_BY_KEY: Duration = Duration::from_secs(6);

/// How long ⌘Z takes something back, from the last one that went or came
/// back.
pub const UNDO: Duration = Duration::from_secs(8);

/// What asked for a secret.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevealBy {
    Button,
    Key,
}

impl RevealBy {
    pub fn time(self) -> Duration {
        match self {
            Self::Button => SHOWN_BY_BUTTON,
            Self::Key => SHOWN_BY_KEY,
        }
    }
}

/// A secret on the screen: which one and until when. The value itself is
/// read by the view for each frame it draws and is never kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reveal {
    pub key: EntryKey,
    pub field: FieldId,
    /// The number of the earlier version it is from, or `None` for the entry
    /// as it is.
    pub version: Option<usize>,
    pub until: Instant,
}

/// Something somebody did here that ⌘Z takes back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// This entry or folder went to the trash. When the window showed the
    /// folder, or one in it, that is the place again once it is back.
    Trashed { key: EntryKey, place: Option<Place> },
    /// This entry went from the folder `from`, by its id, to `to`.
    Moved {
        key: EntryKey,
        from: SharedString,
        to: SharedString,
    },
}

impl Step {
    pub fn key(&self) -> &EntryKey {
        match self {
            Self::Trashed { key, .. } | Self::Moved { key, .. } => key,
        }
    }
}

/// What somebody did in a row. ⌘Z takes it back one after another, the last
/// one first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Undo {
    pub steps: Vec<Step>,
    pub until: Instant,
}
