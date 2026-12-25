//! Signing in again for a vault that syncs with Microsoft, as steps without a
//! window: a code, somebody in the browser, and what came of it.
//!
//! - It needs nothing from the vault itself, only the settings of its sync. So
//!   the vault can be behind another one, and a lock ends nothing here.
//! - [`Again`] asks nobody. Where a function says yes, the caller asks for a new
//!   code. The answers come back through the other functions, and one to an
//!   older question is for the caller to drop, see [`Again::question`].
//! - It takes only the account the vault has synced with before.
//! - It never holds the token. The code is dropped with its page.

use std::path::{Path, PathBuf};

use crate::app::start::join::{Code, Refusal};
use crate::sync::config::{SyncConfig, SyncProvider};
use crate::sync::service::ServiceError;
use crate::sync::shared_vault::Stop;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// Microsoft is asked for a code.
    Wait,
    /// The code is there. Nobody has gone to the browser with it yet.
    Code,
    /// Somebody types it in the browser.
    Browser,
    /// Nobody used it in time.
    Expired,
    /// Microsoft cannot be reached.
    Offline,
    /// Somebody signed in with another account, see [`Again::other`].
    Other,
    /// Microsoft let nobody in. [`Again::refusal`] has more.
    Blocked,
    /// The account may not open the file.
    NoAccess,
    /// The vault does not sync with Microsoft any more, or with something else
    /// than it did when this began.
    NotSynced,
    /// Anything else went wrong.
    Failed,
    /// The sign-in is stored. On every other page nothing is.
    Done,
}

pub struct Again {
    page: Page,
    vault: PathBuf,
    /// How it syncs. Not there before somebody has looked.
    settings: Option<SyncConfig>,
    others: Vec<PathBuf>,
    code: Option<Code>,
    other: Option<String>,
    refusal: Option<Refusal>,
    /// Counts the questions. The answers to all but the last are late.
    question: u64,
}

impl Again {
    pub fn new(vault: PathBuf) -> Self {
        Self {
            page: Page::Wait,
            vault,
            settings: None,
            others: Vec::new(),
            code: None,
            other: None,
            refusal: None,
            question: 0,
        }
    }

    pub fn page(&self) -> Page {
        self.page
    }

    /// The number of the question that is open. An answer counts only while
    /// this has not changed since it was asked.
    pub fn question(&self) -> u64 {
        self.question
    }

    /// The one it was started for.
    pub fn vault(&self) -> &Path {
        &self.vault
    }

    /// How the vault syncs: with whose account, and with which file.
    pub fn settings(&self) -> Option<&SyncConfig> {
        self.settings.as_ref()
    }

    /// The other vaults that the sign-in is good for, as far as anybody knows.
    pub fn others(&self) -> &[PathBuf] {
        &self.others
    }

    pub fn code(&self) -> Option<&Code> {
        self.code.as_ref()
    }

    /// The address of the account that was not the right one.
    pub fn other(&self) -> Option<&str> {
        self.other.as_deref()
    }

    /// Why this is [`Page::Blocked`].
    pub fn refusal(&self) -> Option<Refusal> {
        self.refusal
    }

    fn go(&mut self, page: Page) {
        self.page = page;
        self.question += 1;
        self.code = None;
        self.other = None;
        self.refusal = None;
    }

    /// "Get a new code", "Try again" and "Sign in again".
    #[must_use = "yes means that the caller asks for a new code"]
    pub fn once_more(&mut self) -> bool {
        let can_ask = matches!(
            self.page,
            Page::Expired
                | Page::Offline
                | Page::Other
                | Page::Blocked
                | Page::NoAccess
                | Page::NotSynced
                | Page::Failed
        );
        if can_ask {
            self.go(Page::Wait);
        }
        can_ask
    }

    /// The settings of the vault as they are now, and where the others with the
    /// same account are. Yes if there is something to sign in for.
    pub fn found(&mut self, settings: Option<SyncConfig>, others: Vec<PathBuf>) -> bool {
        self.settings = settings.filter(|it| it.provider == SyncProvider::SharePoint);
        self.others = others;
        if self.settings.is_none() {
            self.go(Page::NotSynced);
        }
        self.settings.is_some()
    }

    pub fn code_came(&mut self, code: Code) {
        if self.page == Page::Wait {
            self.page = Page::Code;
            self.code = Some(code);
        }
    }

    /// The one click: the caller copies the code and opens the browser. Also
    /// for "Open the page again".
    pub fn to_the_browser(&mut self) -> Option<&Code> {
        if self.page == Page::Code {
            self.page = Page::Browser;
        }
        self.code()
    }

    /// "Get help with signing in". Microsoft tells FerrisPass nothing about that.
    pub fn browser_says_no(&mut self) {
        if self.page == Page::Browser {
            self.go(Page::Blocked);
            self.refusal = Some(Refusal::InTheBrowser);
        }
    }

    /// The question that was open has no answer, or no good one.
    #[must_use = "yes means that the caller asks for a new code"]
    pub fn failed(&mut self, stop: Stop) -> bool {
        match stop {
            // Somebody chose "Cancel" there, and the code is used up.
            Stop::Declined => {
                self.go(Page::Wait);
                return true;
            }
            Stop::CodeExpired => self.go(Page::Expired),
            Stop::Offline => self.go(Page::Offline),
            Stop::NoAccess => self.go(Page::NoAccess),
            Stop::Blocked => {
                self.go(Page::Blocked);
                self.refusal = Some(Refusal::ForTheAdministrator);
            }
            Stop::NoVault | Stop::Busy | Stop::Other => self.go(Page::Failed),
        }
        false
    }

    /// Somebody was in the browser, and the sign-in is stored.
    pub fn stored(&mut self) {
        self.go(Page::Done);
    }

    /// The same, but it was not stored, or nobody could look what to sign in for.
    #[must_use = "yes means that the caller asks for a new code"]
    pub fn not_stored(&mut self, why: &ServiceError) -> bool {
        match why {
            ServiceError::AccountMismatch { got, .. }
            | ServiceError::AccountOfTheSameAddress(got) => {
                self.go(Page::Other);
                self.other = Some(got.clone());
            }
            ServiceError::FileRefused(_) => self.go(Page::NoAccess),
            ServiceError::SettingsChanged => self.go(Page::NotSynced),
            why => return self.failed(why.into()),
        }
        false
    }
}

#[cfg(test)]
pub(crate) mod tests;
