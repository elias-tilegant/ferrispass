//! What somebody has to know although nobody asked for it: a copy that could
//! not be deleted, a vault that is still in the list, what a lock took away.
//!
//! It waits here until somebody closes it, also through a lock and while there
//! is no window, or until its reason is gone. It is shown on the lock screen as
//! well, so it says nothing out of a vault: names of vaults and of folders, and
//! no more.
//!
//! The answer to something that somebody has just done in a window is not here.
//! That window gives it where it was done.

use std::path::{Path, PathBuf};

use gpui::{Context, SharedString};

use super::AppState;
use crate::app::start::Folders;
use crate::tr;

/// What a notice is about. That says what can be done about it, and when it
/// has nothing to say any more.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum About {
    #[default]
    Nothing,
    /// A file that somebody may want to look at, such as a copy that stays.
    /// Without the file there is nothing to say.
    File(PathBuf),
    /// A vault that somebody has removed and that is still in the list.
    StillListed {
        vault: PathBuf,
        file: Option<InTheWay>,
    },
    /// A vault that somebody has disconnected and that is still connected.
    StillConnected {
        vault: PathBuf,
        file: Option<InTheWay>,
    },
    /// A vault that waits behind what somebody is in the middle of.
    Waits(PathBuf),
    /// A lock that waits for a save.
    Lock,
    /// What somebody has typed into an entry is lost.
    LostDraft,
    /// The settings of the app, which are not in their file.
    Settings,
}

/// A file that stood in the way of something and that somebody can look at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InTheWay {
    pub file: PathBuf,
    /// What the notice says once the file is gone. What it is about is as
    /// before.
    pub without: SharedString,
}

impl About {
    /// Whether two notices are about one matter. Then the later one is right.
    fn is_the_same_matter(&self, other: &Self) -> bool {
        match (self, other) {
            // Two of them can be lost for two reasons.
            (Self::Nothing | Self::LostDraft, _) => false,
            (Self::StillListed { vault, .. }, Self::StillListed { vault: other, .. })
            | (Self::StillConnected { vault, .. }, Self::StillConnected { vault: other, .. }) => {
                vault == other
            }
            (one, other) => one == other,
        }
    }
}

/// One of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    /// Tells it from the others for as long as FerrisPass runs, and from what it
    /// said before: with other words it is another one to read.
    pub number: u64,
    pub text: SharedString,
    pub about: About,
}

/// Those that nobody has closed yet, the oldest first.
#[derive(Debug, Default)]
pub(super) struct Notices {
    waiting: Vec<Notice>,
    last: u64,
}

impl Notices {
    /// `is_answer`: to a press on the notice itself. The same words are said
    /// once more then.
    fn leave(&mut self, text: SharedString, about: About, is_answer: bool) {
        // It can be like one in its words and like another in its matter. The
        // older one stays where it is, and the other goes.
        let mut stays = None;
        self.waiting.retain(|it| {
            let is_new = it.text != text && !it.about.is_the_same_matter(&about);
            is_new || *stays.get_or_insert(it.number) == it.number
        });
        if let Some(it) = (self.waiting.iter_mut()).find(|it| Some(it.number) == stays) {
            if is_answer || (&it.text, &it.about) != (&text, &about) {
                self.last += 1;
                it.number = self.last;
            }
            (it.text, it.about) = (text, about);
            return;
        }
        self.last += 1;
        self.waiting.push(Notice {
            number: self.last,
            text,
            about,
        });
    }

    /// Takes away those whose reason is gone. Says whether there were any.
    fn drop_where(&mut self, is_gone: impl Fn(&About) -> bool) -> bool {
        let before = self.waiting.len();
        self.waiting.retain(|notice| !is_gone(&notice.about));
        self.waiting.len() < before
    }
}

impl AppState {
    /// The notice to show, and how many wait with it.
    pub fn notice(&self) -> Option<(&Notice, usize)> {
        let waiting = &self.notices.waiting;
        waiting.first().map(|notice| (notice, waiting.len()))
    }

    /// Whether one of them is about `about`.
    pub(super) fn has_a_notice_about(&self, about: &About) -> bool {
        self.notices.waiting.iter().any(|it| it.about == *about)
    }

    /// Somebody has read it.
    pub fn close_notice(&mut self, number: u64, cx: &mut Context<Self>) {
        self.notices.waiting.retain(|it| it.number != number);
        cx.notify();
    }

    /// Leaves a notice. The same sentence twice is one, and so are two about
    /// one matter.
    pub(crate) fn leave_notice(&mut self, text: impl Into<SharedString>, about: About) {
        self.notices.leave(text.into(), about, false);
    }

    /// What came of a press on a notice. It is read out also if it is what the
    /// notice has said all the time.
    pub(crate) fn answer_in_the_notice(&mut self, text: impl Into<SharedString>, about: About) {
        self.notices.leave(text.into(), about, true);
    }

    /// The same for one that nobody can do anything about.
    pub(crate) fn leave_pending_notice(&mut self, text: impl Into<SharedString>) {
        self.leave_notice(text, About::Nothing);
    }

    /// The next thing there is to say, once.
    #[cfg(test)]
    pub(crate) fn take_pending_notice(&mut self) -> Option<String> {
        let waiting = &mut self.notices.waiting;
        (!waiting.is_empty()).then(|| waiting.remove(0).text.to_string())
    }

    /// Nothing is to be said any more about a removal of `vault`, or about its
    /// waiting: it is gone, somebody removes it again, or it is unlocked.
    pub(super) fn vault_is_settled(&mut self, vault: &Path) {
        self.notices.drop_where(|about| match about {
            About::StillListed { vault: of, .. } | About::Waits(of) => of == vault,
            _ => false,
        });
    }

    /// The sync of `vault` is being ended once more, and what comes of it is
    /// said anew.
    pub(super) fn sync_ends_again(&mut self, vault: &Path) {
        self.notices.drop_where(
            |about| matches!(about, About::StillConnected { vault: of, .. } if of == vault),
        );
    }

    /// `vault` is on the screen, so nobody has to be told where it is.
    pub(super) fn vault_is_shown(&mut self, vault: &Path) {
        self.notices
            .drop_where(|about| matches!(about, About::Waits(of) if of == vault));
    }

    /// The lock that waited for a save has come to its end.
    pub(super) fn lock_has_ended(&mut self) {
        self.notices.drop_where(|about| *about == About::Lock);
    }

    /// Somebody has changed another setting. If the file still cannot be
    /// written, that is said anew.
    pub(crate) fn settings_are_written_again(&mut self, cx: &mut Context<Self>) {
        if self.notices.drop_where(|about| *about == About::Settings) {
            cx.notify();
        }
    }

    /// Looks whether the files that notices are about are still there. Somebody
    /// may have just deleted one in Finder. A disk that is not there right now
    /// says nothing about its files. A file that stood in the way of something
    /// and does no more leaves that to be done again. Whether a file was gone.
    pub(crate) fn look_after_notices(&mut self, cx: &mut Context<Self>) -> bool {
        let is_gone = |file: &Path| !file.exists() && file.parent().is_some_and(Path::is_dir);
        let mut went = self
            .notices
            .drop_where(|about| matches!(about, About::File(file) if is_gone(file)));
        let Notices { waiting, last } = &mut self.notices;
        for notice in waiting {
            let (About::StillListed { file, .. } | About::StillConnected { file, .. }) =
                &mut notice.about
            else {
                continue;
            };
            if let Some(gone) = file.take_if(|it| is_gone(&it.file)) {
                *last += 1;
                (notice.number, notice.text) = (*last, gone.without);
                went = true;
            }
        }
        if went {
            cx.notify();
        }
        went
    }
}

/// Where a copy is, in words that somebody finds it by. `place` is its path or
/// its address, and neither belongs in a sentence.
pub(crate) fn where_it_is(place: &str) -> SharedString {
    let file = Path::new(place);
    match file.is_absolute() {
        true => crate::ui::vm::start::where_it_is(file, &Folders::here()),
        false => tr!("notice.in_onedrive"),
    }
}

/// A copy at `place` as what a notice is about. One in OneDrive is no file on
/// this Mac.
pub(crate) fn about_the_copy(place: &str) -> About {
    let file = Path::new(place);
    match file.is_absolute() {
        true => About::File(file.to_path_buf()),
        false => About::Nothing,
    }
}

#[cfg(test)]
mod tests;
