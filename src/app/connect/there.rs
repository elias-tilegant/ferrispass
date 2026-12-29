//! A file that is in the cloud already, as steps without a window: whether it is
//! the vault that is open here, the password of the file if it has another one, and
//! what becomes of both.
//!
//! - [`There`] asks nobody. What has to be done it hands out as [`Ask`], and the
//!   answers come back through the functions named there. One to an older question
//!   is for the caller to drop, see [`There::question`].
//! - A look changes nothing, neither here nor there. Only [`Page::Same`] offers
//!   more than a look, and says before what that means.
//! - It holds neither a password nor a key.

use std::path::PathBuf;

use super::copy::Cloud;
use crate::app::state::{NoLook, PutTogether, Version};
use crate::sync::auth::AuthError;
use crate::sync::service::{NotCopied, ServiceError};
use crate::sync::shared_vault::Stop;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// FerrisPass looks whether it is this vault.
    Looking,
    /// It is. Both are as they were.
    Same,
    /// What opens the vault does not open the file. Whoever knows its password can
    /// type it, see [`There::check`].
    DoesNotOpen,
    /// It is something else, see [`There::why_not`].
    NotThis,
    /// Nobody could look, or could tie the vault to it, see [`There::stop`].
    Stopped,
    /// The sign-in has run out. The pages for another one are somewhere else.
    SignedOut,
    /// The vault is tied to it, and both are put together. [`There::doing`] says
    /// how far that is.
    Joining,
    /// The two are tied, and somebody has to decide something first.
    Decide,
    Done,
    /// The two are tied, but the first sync has not worked. The next one tries it
    /// again.
    Late,
    /// The two are tied, but macOS has not stored the sign-in.
    NotSignedIn,
}

/// What a look has found, without what has opened it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    Same(Sides),
    DoesNotOpen,
    /// The password that somebody has typed fits, and the key file of the vault does
    /// not. The first look never says that: it does not try the one without the other.
    KeyFileDoesNotFit,
    Not(NotThis),
    Stopped(Stop),
    SignedOut,
}

/// How much is on each side, and since when.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sides {
    pub here: Version,
    pub there: Version,
    /// What opens the file is what somebody has typed for it.
    pub is_typed: bool,
}

/// Why the vault cannot sync with this file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotThis {
    AnotherVault,
    /// It is the one of this vault on this Mac.
    BelongsTo(PathBuf),
    NotReadable,
    TooLarge,
    TakesTooLong,
}

/// What became of the password somebody has typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    /// Nobody has asked yet, or somebody types another one.
    None,
    Runs,
    Wrong,
    KeyFileDoesNotFit,
    /// It opens the file, and that is another vault.
    AnotherVault,
}

/// What the caller has to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// The answer is [`There::found`].
    Look,
    /// Whatever stands in the way is [`There::not_tied`]. Otherwise the first sync
    /// comes right after it. [`There::goes_on`] says how far that is, and its answer
    /// is [`There::synced`], [`There::asks`] or [`There::late`].
    Tie,
    /// The first sync once more, after one that has not worked.
    Sync,
}

pub struct There {
    page: Page,
    cloud: Cloud,
    name: String,
    is_chosen: bool,
    sides: Option<Sides>,
    /// As the last look says, see [`Sides::is_typed`].
    is_typed: bool,
    check: Check,
    why_not: Option<NotThis>,
    stop: Option<Stop>,
    /// What has stopped is the tie. The look before it had worked.
    was_the_tie: bool,
    /// The file has changed since the look, so this is another look.
    is_again: bool,
    doing: PutTogether,
    /// How many entries came from there, and how many questions are open.
    came: usize,
    open: usize,
    /// Counts the questions. The answers to all but the last are late.
    question: u64,
}

impl There {
    /// `name` is the name of the file there. `is_chosen`: somebody has pointed to it.
    /// Otherwise it only has the name that a new copy was going to have.
    pub fn new(cloud: Cloud, name: String, is_chosen: bool) -> Self {
        Self {
            page: Page::Looking,
            cloud,
            name,
            is_chosen,
            sides: None,
            is_typed: false,
            check: Check::None,
            why_not: None,
            stop: None,
            was_the_tie: false,
            is_again: false,
            doing: PutTogether::Compares,
            came: 0,
            open: 0,
            question: 0,
        }
    }

    pub fn page(&self) -> Page {
        self.page
    }

    /// The number of the question that is open. An answer counts only while this has
    /// not changed since it was asked.
    pub fn question(&self) -> u64 {
        self.question
    }

    pub fn cloud(&self) -> Cloud {
        self.cloud
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn is_chosen(&self) -> bool {
        self.is_chosen
    }

    /// On [`Page::Same`].
    pub fn sides(&self) -> Option<Sides> {
        self.sides
    }

    /// Whether it opens only with what somebody has typed. Then the password from
    /// here holds there too once both are the same.
    pub fn is_typed(&self) -> bool {
        self.is_typed
    }

    /// On [`Page::DoesNotOpen`].
    pub fn check(&self) -> Check {
        self.check
    }

    /// On [`Page::NotThis`].
    pub fn why_not(&self) -> Option<&NotThis> {
        self.why_not.as_ref()
    }

    /// On [`Page::Stopped`].
    pub fn stop(&self) -> Option<Stop> {
        self.stop
    }

    /// Whether it is the tie that did not work, and not the look.
    pub fn was_the_tie(&self) -> bool {
        self.was_the_tie
    }

    /// Whether the file has changed since somebody has seen this page last. Not any
    /// more once they have typed its password.
    pub fn is_again(&self) -> bool {
        self.is_again
    }

    /// On [`Page::Joining`].
    pub fn doing(&self) -> PutTogether {
        self.doing
    }

    /// How many entries of the vault are from there, on [`Page::Done`].
    pub fn came(&self) -> usize {
        self.came
    }

    /// How many questions are open, on [`Page::Decide`].
    pub fn open(&self) -> usize {
        self.open
    }

    /// Whether "Cancel" stands on the page and closing the window means the same.
    /// Not once something is written: that goes on without the window.
    pub fn can_cancel(&self) -> bool {
        match self.page {
            Page::Joining => self.doing == PutTogether::Compares,
            page => !page.is_tied(),
        }
    }

    fn go(&mut self, page: Page) {
        self.page = page;
        self.question += 1;
        self.sides = None;
        self.check = Check::None;
        self.why_not = None;
        self.stop = None;
        self.was_the_tie = false;
        self.doing = PutTogether::Compares;
        self.came = 0;
        self.open = 0;
    }

    fn ask(&mut self, page: Page, ask: Ask) -> Option<Ask> {
        self.go(page);
        Some(ask)
    }

    // The look.

    /// The first look, and "Try again".
    pub fn look(&mut self) -> Option<Ask> {
        let is_first = self.page == Page::Looking && self.question == 0;
        if !is_first && self.page != Page::Stopped {
            return None;
        }
        self.is_again = false;
        self.ask(Page::Looking, Ask::Look)
    }

    /// "Check", with what somebody has typed. Each one takes as long as an unlock,
    /// so there is one at a time. The answer is [`There::found`].
    pub fn try_it(&mut self) -> bool {
        if self.page != Page::DoesNotOpen || self.check == Check::Runs {
            return false;
        }
        self.question += 1;
        self.check = Check::Runs;
        self.is_again = false;
        true
    }

    /// Somebody types another one, or does not wait for the answer any more.
    pub fn no_check(&mut self) {
        if self.page == Page::DoesNotOpen {
            self.question += u64::from(self.check == Check::Runs);
            self.check = Check::None;
        }
    }

    pub fn found(&mut self, found: Found) {
        let is_typed = self.check == Check::Runs;
        if self.page != Page::Looking && !is_typed {
            return;
        }
        let check = match &found {
            Found::DoesNotOpen => Check::Wrong,
            Found::KeyFileDoesNotFit => Check::KeyFileDoesNotFit,
            Found::Not(NotThis::AnotherVault) => Check::AnotherVault,
            _ => Check::None,
        };
        if is_typed && check != Check::None {
            // The page stays, with what was typed.
            self.question += 1;
            self.check = check;
            return;
        }
        match found {
            Found::Same(sides) => {
                self.go(Page::Same);
                self.sides = Some(sides);
                self.is_typed = sides.is_typed;
            }
            Found::DoesNotOpen | Found::KeyFileDoesNotFit => self.go(Page::DoesNotOpen),
            Found::Not(why) => {
                self.go(Page::NotThis);
                self.why_not = Some(why);
            }
            Found::Stopped(stop) => {
                self.go(Page::Stopped);
                self.stop = Some(stop);
            }
            Found::SignedOut => self.go(Page::SignedOut),
        }
    }

    // Both together.

    /// "Sync with this copy".
    pub fn tie(&mut self) -> Option<Ask> {
        (self.page == Page::Same)
            .then(|| self.ask(Page::Joining, Ask::Tie))
            .flatten()
    }

    /// The vault is not tied to it.
    pub fn not_tied(&mut self, why: &NotCopied) -> Option<Ask> {
        if self.page != Page::Joining {
            return None;
        }
        match why {
            NotCopied::IsAnotherNow => {
                self.is_again = true;
                return self.ask(Page::Looking, Ask::Look);
            }
            NotCopied::WithoutSignIn { .. } => self.go(Page::NotSignedIn),
            NotCopied::Before(ServiceError::Auth(AuthError::InvalidGrant(_))) => {
                self.go(Page::SignedOut);
            }
            why => {
                let stop = match why {
                    NotCopied::Before(error) => error.into(),
                    _ => Stop::Other,
                };
                self.go(Page::Stopped);
                self.stop = Some(stop);
                self.was_the_tie = true;
            }
        }
        None
    }

    /// Somebody has disconnected the vault somewhere else, or nothing has begun.
    /// Whatever was seen before may not be true now.
    pub fn given_up(&mut self) -> Option<Ask> {
        if !matches!(self.page, Page::Joining | Page::Decide | Page::Late) {
            return None;
        }
        self.is_again = false;
        self.ask(Page::Looking, Ask::Look)
    }

    /// The vault is tied to it, and the first sync is that far. Also once somebody
    /// has decided everything.
    pub fn goes_on(&mut self, doing: PutTogether) {
        if self.page == Page::Decide {
            self.go(Page::Joining);
        }
        if self.page == Page::Joining {
            self.doing = doing;
        }
    }

    /// Both are the same now. `came` is how many entries are from there.
    pub fn synced(&mut self, came: usize) {
        if matches!(self.page, Page::Joining | Page::Decide | Page::Late) {
            self.go(Page::Done);
            self.came = came;
        }
    }

    /// Somebody has to answer `open` questions before.
    pub fn asks(&mut self, open: usize) {
        match self.page {
            Page::Decide => self.open = open,
            Page::Joining | Page::Late => {
                self.go(Page::Decide);
                self.open = open;
            }
            _ => {}
        }
    }

    pub fn late(&mut self) {
        if matches!(self.page, Page::Joining | Page::Decide) {
            self.go(Page::Late);
        }
    }

    /// "Try again", on [`Page::Late`]. [`Self::goes_on`] says right away how far the
    /// sync before has come.
    pub fn sync_again(&mut self) -> Option<Ask> {
        if self.page != Page::Late {
            return None;
        }
        self.ask(Page::Joining, Ask::Sync)
    }

    /// The window closes or there is a lock. Every answer is late from now on.
    pub fn forget(&mut self) {
        self.is_typed = false;
        self.go(Page::Looking);
    }
}

impl Page {
    /// The settings of the vault lead to the file.
    pub fn is_tied(self) -> bool {
        matches!(
            self,
            Self::Joining | Self::Decide | Self::Done | Self::Late | Self::NotSignedIn
        )
    }
}

impl From<NoLook> for Found {
    fn from(why: NoLook) -> Self {
        match why {
            NoLook::NotReadable => Self::Not(NotThis::NotReadable),
            NoLook::TooLarge => Self::Not(NotThis::TooLarge),
            NoLook::TakesTooLong => Self::Not(NotThis::TakesTooLong),
            NoLook::SignedOut => Self::SignedOut,
            NoLook::Stopped(stop) => Self::Stopped(stop),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
