//! What ends by itself: a shown secret, and the way back from the trash.
//!
//! Both are kept as the moment they end, and every function takes the time
//! it is, so the tests need no waiting and the view owns the one timer:
//! `MainWindowVm::next_end` says when to look again.

use std::time::{Duration, Instant};

use super::EntryKey;
use super::detail::FieldId;

/// How long the button with the eye shows a secret.
pub const SHOWN_BY_BUTTON: Duration = Duration::from_secs(60);

/// How long ⌘Y shows the password: a look, not a state.
pub const SHOWN_BY_KEY: Duration = Duration::from_secs(6);

/// How long ⌘Z takes entries back out of the trash, from the last one that
/// went there or came back.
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
    pub until: Instant,
}

/// The entries that went to the trash in a row. ⌘Z brings them back one after
/// another, the last one first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Undo {
    pub keys: Vec<EntryKey>,
    pub until: Instant,
}
