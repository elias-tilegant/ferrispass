//! Joining a vault that somebody shares, as steps without a window: the link,
//! the sign-in at Microsoft, "Is this the right one?", and the stops where
//! only somebody else can help.
//!
//! - [`Join`] asks nobody. What it wants to know it hands out as [`Ask`], and
//!   the answers come back through the functions it names.
//!   There is one question at a time. An answer to an older one is for the
//!   caller to drop, see [`Join::question`].
//! - It holds no token and no password. The code of the sign-in is worth
//!   something for a quarter of an hour, so it does not show in `Debug`, and
//!   it is dropped with its page.
//! - Nothing is on this Mac before [`Join::take`]: a link can come from
//!   anybody, and the person looks at the facts first.

use std::fmt;
use std::time::SystemTime;

use crate::sync::graph::DriveItemHit;
use crate::sync::link::FileLink;
use crate::sync::shared_vault::{Account, Stop, place_of};
use crate::ui::vm::join::in_the_list;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// Paste the link.
    Link,
    /// What is about to happen at Microsoft.
    SignIn,
    /// The code to type in the browser.
    Code,
    /// Somebody is signed in, and Microsoft looks for the vault. Also the
    /// page to try that again.
    Looking,
    /// "Is this the right one?"
    Found,
    /// The list, for somebody without a link.
    Which,
    /// The list is empty.
    Nothing,
    /// Microsoft did not let somebody in. [`Join::refusal`] has more.
    Blocked,
    /// The account may not open the file, or not search.
    NoAccess,
}

/// Who refused what. The page says no more than that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The person saw it in the browser. Microsoft tells FerrisPass nothing.
    InTheBrowser,
    /// Microsoft says that an administrator has to do something. So there is
    /// an organization, whether its name is known or not.
    ForTheAdministrator,
    /// The account may not search.
    ToSearch,
    /// The account may not open the file.
    ToOpen,
}

/// What the caller has to find out.
#[derive(Debug, PartialEq, Eq)]
pub enum Ask {
    /// A code for the sign-in, at the organization of the link if it has one.
    /// The answer is [`Join::code_came`], and once somebody has typed it in
    /// the browser, [`Join::signed_in`].
    Code { tenant: Option<String> },
    /// What is behind the link. The answer is [`Join::found`].
    Look(FileLink),
    /// What the account can open. The answer is [`Join::listed`].
    List,
    /// The file itself. The page stays until it is here.
    Fetch(Box<DriveItemHit>),
}

/// The code of a sign-in.
#[derive(Clone, PartialEq, Eq)]
pub struct Code {
    pub code: String,
    /// The page of Microsoft to type it into.
    pub address: String,
    pub valid_until: SystemTime,
}

impl Code {
    /// False while Microsoft is asked for a new one.
    pub fn is_there(&self) -> bool {
        !self.code.is_empty()
    }
}

impl fmt::Debug for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Code")
            .field("address", &self.address)
            .finish_non_exhaustive()
    }
}

#[derive(Default)]
pub struct Join {
    page: Option<Page>,
    typed: String,
    link: Option<FileLink>,
    /// The person pressed Return on something that is no link, or pasted it.
    link_is_odd: bool,
    without_link: bool,

    /// Without its letters while a new one is on its way.
    code: Option<Code>,
    /// Who is signed in, and at which organization.
    account: Option<(Account, Option<String>)>,
    /// That was before this began, so nobody has chosen the account for a link.
    signed_in_before: bool,
    file: Option<DriveItemHit>,
    list: Vec<DriveItemHit>,
    search: String,
    chosen: usize,

    /// Counts the questions. The answers to all but the last are late.
    question: u64,
    /// What "Use this one" was about when something else came first, and the
    /// count from then.
    held_up: Option<(DriveItemHit, u64)>,
    is_waiting: bool,
    trouble: Option<Stop>,
    /// What went wrong the last time, while the same is tried once more.
    trouble_before: Option<Stop>,
    refusal: Option<Refusal>,
}

impl Join {
    pub fn new() -> Self {
        Self::default()
    }

    /// With an account that is signed in already. It is tried for any link: only
    /// Microsoft knows whether it gets there.
    pub fn with_account(account: Account) -> Self {
        Self {
            account: Some((account, None)),
            signed_in_before: true,
            ..Self::default()
        }
    }

    pub fn page(&self) -> Page {
        self.page.unwrap_or(Page::Link)
    }

    /// Everything is forgotten. Only the count goes on: an answer to a question
    /// from before is late, however far somebody has come again by then.
    pub fn forget(&mut self) {
        *self = Self {
            question: self.question + 1,
            ..Self::default()
        };
    }

    /// The number of the question that is open. An answer counts only while
    /// this has not changed since it was asked.
    pub fn question(&self) -> u64 {
        self.question
    }

    /// Whether an answer is still to come. On the page with the code this is
    /// the person in the browser.
    pub fn is_waiting(&self) -> bool {
        self.is_waiting
    }

    /// What went wrong and can be tried again on the same page.
    pub fn trouble(&self) -> Option<Stop> {
        self.trouble
    }

    /// The same, or what went wrong before the try that is running now.
    pub fn trouble_so_far(&self) -> Option<Stop> {
        self.trouble.or(self.trouble_before)
    }

    /// Why this is [`Page::Blocked`] or [`Page::NoAccess`].
    pub fn refusal(&self) -> Option<Refusal> {
        self.refusal
    }

    pub fn account(&self) -> Option<&Account> {
        self.account.as_ref().map(|(account, _)| account)
    }

    fn go(&mut self, page: Page) {
        self.page = Some(page);
        self.trouble = None;
        self.trouble_before = None;
        self.refusal = None;
        self.is_waiting = false;
        self.question += 1;
        if page != Page::Code {
            self.code = None;
        }
    }

    fn ask(&mut self, ask: Ask) -> Option<Ask> {
        self.question += 1;
        self.is_waiting = true;
        self.trouble = None;
        Some(ask)
    }

    // The link.

    pub fn typed(&self) -> &str {
        &self.typed
    }

    /// The field with the link has changed.
    pub fn type_link(&mut self, typed: &str) {
        if self.page() != Page::Link || self.typed == typed {
            return;
        }
        // Somebody who types gets to the end first. What is pasted is there
        // all at once.
        let is_pasted = typed.chars().count() > self.typed.chars().count() + 1;
        self.typed = typed.to_owned();
        self.link = FileLink::from_pasted(typed);
        self.link_is_odd = is_pasted && self.link.is_none() && !typed.trim().is_empty();
        self.trouble = None;
        // Whatever is being looked at was the link before.
        self.is_waiting = false;
        self.question += 1;
    }

    pub fn link(&self) -> Option<&FileLink> {
        self.link.as_ref()
    }

    /// The link that leads to the vault. Whoever goes on without one has
    /// nothing to do with the one that may still be in the field.
    pub fn link_in_use(&self) -> Option<&FileLink> {
        self.link().filter(|_| !self.without_link)
    }

    /// The link leads nowhere, and the page says what kind is needed.
    pub fn link_is_odd(&self) -> bool {
        self.link_is_odd
    }

    /// On with the link.
    pub fn link_done(&mut self) -> Option<Ask> {
        if self.page() != Page::Link || self.is_waiting {
            return None;
        }
        if self.link.is_none() || self.link_is_odd {
            self.link_is_odd = !self.typed.trim().is_empty();
            return None;
        }
        self.without_link = false;
        self.sign_in_or_go_on()
    }

    /// "I don't have a link". A link that is being looked at is not waited for.
    pub fn no_link(&mut self) -> Option<Ask> {
        if self.page() != Page::Link {
            return None;
        }
        self.without_link = true;
        self.sign_in_or_go_on()
    }

    fn sign_in_or_go_on(&mut self) -> Option<Ask> {
        match &self.account {
            Some((_, at)) if self.signed_in_before || *at == self.tenant() => {
                // With a link its page is the one to try again.
                if self.without_link {
                    self.go(Page::Looking);
                }
                self.look()
            }
            _ => {
                self.go(Page::SignIn);
                None
            }
        }
    }

    pub fn is_without_link(&self) -> bool {
        self.without_link
    }

    fn tenant(&self) -> Option<String> {
        self.link_in_use()?.tenant()
    }

    // The sign-in.

    /// "Sign in with the browser", and "Get a new code". The second one does
    /// not wait for what Microsoft says about the old code, which counts for
    /// nothing from here on.
    pub fn sign_in(&mut self) -> Option<Ask> {
        let can_ask = match self.page() {
            Page::SignIn => !self.is_waiting,
            Page::Code => self.code.as_ref().is_some_and(Code::is_there),
            _ => false,
        };
        if !can_ask {
            return None;
        }
        self.account = None;
        self.signed_in_before = false;
        if let Some(code) = &mut self.code {
            code.code.clear();
        }
        let tenant = self.tenant();
        self.ask(Ask::Code { tenant })
    }

    pub fn code_came(&mut self, code: Code) {
        self.page = Some(Page::Code);
        self.code = Some(code);
    }

    pub fn code(&self) -> Option<&Code> {
        self.code.as_ref()
    }

    /// The person was in the browser, and Microsoft let them in.
    pub fn signed_in(&mut self, account: Account) -> Option<Ask> {
        self.account = Some((account, self.tenant()));
        // It was that of another account.
        self.list.clear();
        self.go(Page::Looking);
        self.look()
    }

    fn look(&mut self) -> Option<Ask> {
        let ask = (self.link_in_use().cloned()).map_or(Ask::List, Ask::Look);
        self.ask(ask)
    }

    /// "Get help with signing in". Microsoft tells FerrisPass nothing about that.
    pub fn browser_says_no(&mut self) {
        if self.page() == Page::Code {
            self.go(Page::Blocked);
            self.refusal = Some(Refusal::InTheBrowser);
        }
    }

    /// "Sign in again", and "Use a different account".
    pub fn sign_in_anew(&mut self) {
        if matches!(
            self.page(),
            Page::Blocked
                | Page::NoAccess
                | Page::Nothing
                | Page::Which
                | Page::Found
                | Page::Looking
        ) {
            self.account = None;
            self.go(Page::SignIn);
        }
    }

    /// The sign-in has run out by the time somebody needs the file.
    pub fn signed_out(&mut self) {
        self.account = None;
        self.go(Page::SignIn);
    }

    // The vault.

    pub fn found(&mut self, file: DriveItemHit) {
        self.go(Page::Found);
        self.file = Some(file);
    }

    /// The file on the page "Is this the right one?".
    pub fn file(&self) -> Option<&DriveItemHit> {
        self.file.as_ref().filter(|_| self.page() == Page::Found)
    }

    pub fn listed(&mut self, list: Vec<DriveItemHit>) {
        self.go(if list.is_empty() {
            Page::Nothing
        } else {
            Page::Which
        });
        self.list = list;
        self.search.clear();
        self.chosen = 0;
    }

    pub fn search(&self) -> &str {
        &self.search
    }

    /// The field above the list has changed. The first one that fits is
    /// chosen.
    pub fn type_search(&mut self, search: &str) {
        if self.search != search && !self.is_waiting {
            self.search = search.to_owned();
            self.chosen = 0;
        }
    }

    /// The vaults that fit what is typed: by everything a line of the list
    /// says, and by the names of the folders as they are in SharePoint.
    pub fn choices(&self) -> Vec<&DriveItemHit> {
        let words: Vec<String> = (self.search.to_lowercase().split_whitespace())
            .map(str::to_owned)
            .collect();
        let fits = |file: &&DriveItemHit| {
            let line = (self.account()).map(|account| in_the_list(file, account));
            let place = place_of(file).names.join(" ");
            let all = format!("{} {place} {}", file.name, line.unwrap_or_default());
            let all = all.to_lowercase();
            words.iter().all(|word| all.contains(word))
        };
        self.list.iter().filter(fits).collect()
    }

    pub fn chosen(&self) -> usize {
        self.chosen
    }

    pub fn choose(&mut self, n: usize) {
        if n < self.choices().len() && !self.is_waiting {
            self.chosen = n;
        }
    }

    /// The vault "Use this one" is about.
    fn meant(&self) -> Option<&DriveItemHit> {
        match self.page() {
            _ if self.is_waiting => None,
            Page::Found => self.file.as_ref(),
            Page::Which => self.choices().get(self.chosen).copied(),
            _ => None,
        }
    }

    /// "Use this one".
    pub fn take(&mut self) -> Option<Ask> {
        let file = self.meant()?.clone();
        self.ask(Ask::Fetch(Box::new(file)))
    }

    /// Something else comes before `file`. The page is as it was before
    /// [`Self::take`].
    pub fn is_held_up(&mut self, file: DriveItemHit) {
        self.fetch_is_over();
        self.held_up = Some((file, self.question));
    }

    /// Takes what was held up, once that is out of the way. Nothing happens if
    /// somebody has chosen another one since, has taken it by hand or has left
    /// the page, even if they are back by now.
    pub fn take_held_up(&mut self) -> Option<Ask> {
        let (file, question) = self.held_up.take()?;
        if self.question != question || self.meant() != Some(&file) {
            return None;
        }
        self.take()
    }

    /// The file is on this Mac, or nobody fetches it any more. The page stays:
    /// whoever goes back from the lock screen is here again.
    pub fn fetch_is_over(&mut self) {
        self.is_waiting = false;
        self.question += 1;
    }

    /// "Search again" and "Try again".
    pub fn try_again(&mut self) -> Option<Ask> {
        let can_look = match self.page() {
            Page::Looking | Page::Nothing | Page::NoAccess => true,
            // One of the list is gone, so the others may be as well.
            Page::Which => self.trouble == Some(Stop::NoVault),
            _ => false,
        };
        if self.is_waiting || !can_look {
            return None;
        }
        let before = self.trouble;
        self.go(Page::Looking);
        self.trouble_before = before;
        self.look()
    }

    /// "Paste link" and "Use another link".
    pub fn other_link(&mut self) {
        if matches!(
            self.page(),
            Page::Found | Page::Which | Page::Nothing | Page::NoAccess
        ) {
            self.typed.clear();
            self.link = None;
            self.link_is_odd = false;
            self.go(Page::Link);
        }
    }

    /// The question that was open has no answer.
    pub fn failed(&mut self, stop: Stop) {
        self.is_waiting = false;
        let stop = match (stop, self.page()) {
            // Before somebody is signed in, nobody has asked for a file.
            (Stop::NoAccess | Stop::NoVault, _) if self.account.is_none() => Stop::Other,
            // Only a vault of the list can be gone, not the search for it.
            (Stop::NoVault, page) if self.without_link && page != Page::Which => Stop::Other,
            (Stop::CodeExpired, page) if !matches!(page, Page::SignIn | Page::Code) => Stop::Other,
            (stop, _) => stop,
        };
        match stop {
            Stop::Blocked => {
                self.go(Page::Blocked);
                self.refusal = Some(Refusal::ForTheAdministrator);
            }
            Stop::NoAccess => {
                let searched = self.without_link && self.page() == Page::Looking;
                self.go(Page::NoAccess);
                self.refusal = Some(match searched {
                    true => Refusal::ToSearch,
                    false => Refusal::ToOpen,
                });
            }
            Stop::NoVault if !self.without_link => {
                self.go(Page::Link);
                self.link_is_odd = true;
            }
            Stop::Declined => self.go(Page::SignIn),
            // The page stays, and what it offers can be pressed again.
            Stop::CodeExpired | Stop::NoVault | Stop::Offline | Stop::Busy | Stop::Other => {
                self.question += 1;
                // The code was for this sign-in. The page only stays with an
                // old code that a new one can take the place of.
                let is_old =
                    stop == Stop::CodeExpired && self.code.as_ref().is_some_and(Code::is_there);
                if self.page() == Page::Code && !is_old {
                    self.go(Page::SignIn);
                }
                self.trouble = Some(stop);
            }
        }
    }

    /// One page back. False on the first one: then it leads out of here.
    pub fn back(&mut self) -> bool {
        match self.page() {
            Page::Link => {
                // Whoever looks is not waited for.
                self.go(Page::Link);
                return false;
            }
            Page::Code | Page::Blocked => self.go(Page::SignIn),
            Page::SignIn
            | Page::Looking
            | Page::Found
            | Page::Which
            | Page::Nothing
            | Page::NoAccess => self.go(Page::Link),
        }
        true
    }

    /// The same for somebody who began with the list and not with a link.
    pub fn back_to_the_list(&mut self) -> bool {
        match self.page() {
            Page::Link if self.account.is_some() && !self.list.is_empty() => {
                self.without_link = true;
                self.go(Page::Which);
                true
            }
            Page::SignIn | Page::Looking | Page::Which | Page::Nothing | Page::NoAccess
                if self.without_link =>
            {
                false
            }
            _ => self.back(),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
