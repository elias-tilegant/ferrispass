//! The first copy of a vault in a cloud, as steps without a window: where it
//! goes, a sign-in if Microsoft keeps it, the copy itself and the first sync.
//!
//! - [`FirstCopy`] asks nobody. What has to be done it hands out as [`Ask`], and
//!   the answers come back through the functions named there. One to an older
//!   question is for the caller to drop, see [`FirstCopy::question`].
//! - Nothing is made before [`FirstCopy::create`], and never in the place of
//!   another file. A name that is taken there leads to [`Page::Taken`].
//! - The check appears after the first sync and not before it.
//! - It never holds the token. The code is dropped with its page.

use std::path::{Path, PathBuf};

use crate::app::start::FileName;
use crate::app::start::join::{Code, Refusal};
use crate::app::start::make::why_not_there;
use crate::keepass::create::CreateError;
use crate::sync::auth::AuthError;
use crate::sync::graph::new_file::{NotMade, is_name_allowed};
use crate::sync::service::{NotCopied, ServiceError};
use crate::sync::shared_vault::Stop;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cloud {
    ICloudDrive,
    OneDrive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// "Where should the copy be kept?"
    Where,
    /// iCloud Drive is switched off on this Mac.
    ICloudOff,
    /// Microsoft is asked whether an account that is known here still works.
    Known,
    /// What is about to happen at Microsoft.
    SignIn,
    /// Microsoft is asked for a code.
    Wait,
    /// The code is there. Nobody has gone to the browser with it yet.
    Code,
    /// Somebody types it in the browser.
    Browser,
    /// Nobody used it in time.
    Expired,
    /// Microsoft let nobody in. [`FirstCopy::refusal`] has more.
    Blocked,
    /// What will be made, [`FirstCopy::name`]. Nothing is there yet.
    Plan,
    /// The copy is being made.
    Making,
    /// The copy is there, the vault is tied to it, and both are compared for the
    /// first time.
    Syncing,
    /// The copy is there, and the first sync has worked.
    Done,
    /// The copy is there and the vault is tied to it, but the first sync has not
    /// worked. The next one tries it again.
    Late,
    /// The copy is there and the vault is tied to it, but macOS has not stored
    /// the sign-in. It needs a new one.
    NotSignedIn,

    // On these the vault is as it was, and no copy is there.
    /// Another file has the name, and stays as it is.
    Taken,
    NoRoom,
    /// OneDrive has something else that is called like the folder of
    /// FerrisPass: a file, or a shortcut to a folder of somebody else.
    FolderTaken,
    /// The account may not make a file there, or has no OneDrive.
    NoAccess,
    Offline,
    Failed,

    /// The vault is as it was, but a copy can be there that it does not lead to,
    /// see [`FirstCopy::left_at`].
    MayBeThere,
}

/// What the caller has to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Whether an account is known whose sign-in still works. The answer is
    /// [`FirstCopy::signed_in`] or [`FirstCopy::nobody_is_known`].
    Known,
    /// A code. The answer is [`FirstCopy::code_came`], and once somebody has
    /// typed it in the browser, [`FirstCopy::signed_in`].
    Code,
    /// The copy, with [`FirstCopy::name`], and in iCloud Drive in
    /// [`FirstCopy::folder`]. The answer is [`FirstCopy::made`] or
    /// [`FirstCopy::not_made`]. The first sync comes right after it, and that
    /// one's answer is [`FirstCopy::synced`].
    Make,
    /// The first sync once more, after one that has not worked.
    Sync,
}

pub struct FirstCopy {
    page: Page,
    vault: PathBuf,
    cloud: Cloud,
    /// In iCloud Drive. Not there before somebody has chosen that.
    folder: Option<PathBuf>,
    name: String,
    /// The one without a number.
    first: String,
    /// The next name that is free, on [`Page::Taken`].
    second: Option<String>,
    /// The number behind [`Self::name`], 1 without one.
    number: u32,
    /// Somebody chose a folder that is not in iCloud Drive.
    is_outside: bool,
    /// The address of the one who is signed in at Microsoft.
    account: Option<String>,
    code: Option<Code>,
    refusal: Option<Refusal>,
    left_at: Option<String>,
    /// Another Mac has changed the copy, so it stays. On [`Page::Syncing`].
    is_in_use: bool,
    /// Counts the questions. The answers to all but the last are late.
    question: u64,
}

impl FirstCopy {
    pub fn new(vault: PathBuf) -> Self {
        Self {
            page: Page::Where,
            name: name_there(&vault),
            first: name_there(&vault),
            vault,
            cloud: Cloud::ICloudDrive,
            folder: None,
            second: None,
            number: 1,
            is_outside: false,
            account: None,
            code: None,
            refusal: None,
            left_at: None,
            is_in_use: false,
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

    pub fn vault(&self) -> &Path {
        &self.vault
    }

    /// Where the copy goes. Counts from the page after [`Page::Where`] on.
    pub fn cloud(&self) -> Cloud {
        self.cloud
    }

    /// The name of the file there.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The one that was wanted, if [`Self::name`] is that of a second copy.
    pub fn first_name(&self) -> &str {
        &self.first
    }

    /// The folder in iCloud Drive.
    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }

    /// The name of a second copy, on [`Page::Taken`].
    pub fn second(&self) -> Option<&str> {
        self.second.as_deref()
    }

    /// Whether [`Page::Plan`] is about a second copy beside another file.
    pub fn is_second(&self) -> bool {
        self.number > 1
    }

    /// Whether the folder somebody has just chosen is not in iCloud Drive. The
    /// one before it still counts.
    pub fn is_outside(&self) -> bool {
        self.is_outside
    }

    pub fn account(&self) -> Option<&str> {
        self.account.as_deref()
    }

    pub fn code(&self) -> Option<&Code> {
        self.code.as_ref()
    }

    /// Why this is [`Page::Blocked`].
    pub fn refusal(&self) -> Option<Refusal> {
        self.refusal
    }

    /// Where a copy may have been left, on [`Page::MayBeThere`]. Without it
    /// nobody knows more than its name.
    pub fn left_at(&self) -> Option<&str> {
        self.left_at.as_deref()
    }

    /// Whether "Cancel" stands on the page and closing the window means the
    /// same. A copy in iCloud Drive is taken away again then, but not once another
    /// Mac has changed it. One that is on its way to OneDrive gets there without
    /// the window.
    pub fn can_cancel(&self) -> bool {
        let is_under_way = matches!(self.page, Page::Making | Page::Syncing);
        !is_under_way || self.cloud == Cloud::ICloudDrive && !self.is_in_use
    }

    fn go(&mut self, page: Page) {
        self.page = page;
        self.question += 1;
        self.code = None;
        self.refusal = None;
        self.is_outside = false;
        self.second = None;
        self.left_at = None;
        self.is_in_use = false;
    }

    fn ask(&mut self, page: Page, ask: Ask) -> Option<Ask> {
        self.go(page);
        Some(ask)
    }

    // Where it goes.

    /// iCloud Drive, or it can have been switched on by now. `folder` is the one
    /// of FerrisPass there. None while it is off.
    pub fn icloud(&mut self, folder: Option<PathBuf>) {
        match (self.page, folder) {
            (Page::Where | Page::ICloudOff, Some(folder)) => {
                self.cloud = Cloud::ICloudDrive;
                self.plan(folder, name_there(&self.vault));
            }
            (Page::Where, None) => {
                self.cloud = Cloud::ICloudDrive;
                self.go(Page::ICloudOff);
            }
            _ => {}
        }
    }

    fn call_it(&mut self, name: String) {
        self.first.clone_from(&name);
        self.name = name;
        self.number = 1;
    }

    fn plan(&mut self, folder: PathBuf, name: String) {
        self.go(Page::Plan);
        self.folder = Some(folder);
        self.call_it(name);
    }

    /// "Another folder …", and what somebody chose there. Nothing is made yet.
    pub fn elsewhere(&mut self, file: &Path, is_in_icloud: bool) {
        if self.cloud != Cloud::ICloudDrive || !matches!(self.page, Page::Plan | Page::Taken) {
            return;
        }
        match file.parent().filter(|_| is_in_icloud) {
            Some(folder) => self.plan(folder.to_path_buf(), name_there(file)),
            None => self.is_outside = true,
        }
    }

    pub fn one_drive(&mut self) -> Option<Ask> {
        if self.page != Page::Where {
            return None;
        }
        self.cloud = Cloud::OneDrive;
        self.call_it(name_there(&self.vault));
        match self.account {
            // Somebody went back and comes again.
            Some(_) => {
                self.go(Page::Plan);
                None
            }
            None => self.ask(Page::Known, Ask::Known),
        }
    }

    // The sign-in.

    pub fn nobody_is_known(&mut self) {
        self.go(Page::SignIn);
    }

    /// The one that is known is not the right one.
    pub fn another_account(&mut self) {
        if self.cloud == Cloud::OneDrive && matches!(self.page, Page::Plan | Page::NoAccess) {
            self.account = None;
            self.go(Page::SignIn);
        }
    }

    /// "Sign in with the browser", and "Get a new code".
    pub fn sign_in(&mut self) -> Option<Ask> {
        let can_ask = matches!(self.page, Page::SignIn | Page::Expired | Page::Blocked);
        can_ask.then(|| self.ask(Page::Wait, Ask::Code)).flatten()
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

    /// "The browser says no". Microsoft tells FerrisPass nothing about that.
    pub fn browser_says_no(&mut self) {
        if self.page == Page::Browser {
            self.go(Page::Blocked);
            self.refusal = Some(Refusal::InTheBrowser);
        }
    }

    pub fn signed_in(&mut self, address: String) {
        self.go(Page::Plan);
        self.account = Some(address);
    }

    /// Nobody is signed in, for this reason.
    pub fn not_signed_in(&mut self, stop: Stop) -> Option<Ask> {
        match stop {
            // Somebody chose "Cancel" there, and the code is used up.
            Stop::Declined => return self.ask(Page::Wait, Ask::Code),
            Stop::CodeExpired => self.go(Page::Expired),
            Stop::Offline => self.go(Page::Offline),
            Stop::Blocked => {
                self.go(Page::Blocked);
                self.refusal = Some(Refusal::ForTheAdministrator);
            }
            _ => self.go(Page::Failed),
        }
        None
    }

    // The copy.

    /// "Create the copy".
    pub fn create(&mut self) -> Option<Ask> {
        (self.page == Page::Plan)
            .then(|| self.ask(Page::Making, Ask::Make))
            .flatten()
    }

    /// "Try again", wherever it stands.
    pub fn once_more(&mut self) -> Option<Ask> {
        let is_there = matches!(self.page, Page::Late);
        let can_try = matches!(
            self.page,
            Page::NoRoom
                | Page::FolderTaken
                | Page::NoAccess
                | Page::Offline
                | Page::Failed
                | Page::MayBeThere
        );
        if is_there {
            self.ask(Page::Syncing, Ask::Sync)
        } else if !can_try {
            None
        } else if self.cloud == Cloud::OneDrive && self.account.is_none() {
            self.ask(Page::Wait, Ask::Code)
        } else {
            self.ask(Page::Making, Ask::Make)
        }
    }

    /// The copy is there, and the vault is tied to it.
    pub fn made(&mut self) {
        if self.page == Page::Making {
            self.go(Page::Syncing);
        }
    }

    /// `free` is a name that is free, if this one is not and the caller can look.
    /// Without it the next number counts, and OneDrive says whether that is free.
    pub fn not_made(&mut self, why: &NotCopied, free: Option<String>) {
        self.go(page_for(why));
        if self.page == Page::SignIn {
            self.account = None;
        }
        if self.page == Page::Taken {
            let first = self.first.trim_end_matches(".kdbx");
            let next = || format!("{first} {}.kdbx", self.number + 1);
            self.second = Some(free.unwrap_or_else(next));
        }
        if let NotCopied::CopyStays { place, .. } = why {
            self.left_at = Some(place.clone());
        }
    }

    /// "Create a second copy". The page after it says what that means.
    pub fn take_second(&mut self) {
        if self.page == Page::Taken
            && let Some(second) = self.second.take()
        {
            self.go(Page::Plan);
            self.name = second;
            self.number += 1;
        }
    }

    /// Another Mac has changed the copy before the first sync has worked.
    pub fn in_use(&mut self) {
        self.is_in_use = true;
    }

    pub fn synced(&mut self, has_worked: bool) {
        self.go(if has_worked { Page::Done } else { Page::Late });
    }

    // Ways out.

    /// One page back. False where that leads out of here, or nowhere.
    pub fn back(&mut self) -> bool {
        let is_signed_in = self.cloud == Cloud::ICloudDrive || self.account.is_some();
        let page = match self.page {
            Page::Where
            | Page::Making
            | Page::Syncing
            | Page::Done
            | Page::Late
            | Page::NotSignedIn => return false,
            Page::ICloudOff | Page::Known | Page::SignIn | Page::Plan => Page::Where,
            Page::Wait | Page::Code | Page::Browser | Page::Expired | Page::Blocked => Page::SignIn,
            _ if is_signed_in => Page::Plan,
            _ => Page::SignIn,
        };
        self.go(page);
        true
    }

    /// It could not even begin: the vault is locked, or has a sync by now.
    pub fn not_begun(&mut self) {
        self.go(Page::Failed);
    }

    /// Something else has ended it, and the vault has no copy.
    pub fn given_up(&mut self) {
        self.go(Page::Plan);
    }

    /// The window closes, by itself or with a lock, and the token is gone. Every
    /// answer is late from now on.
    pub fn forget(&mut self) {
        self.account = None;
        self.go(Page::Where);
    }
}

/// What to say about `why`.
fn page_for(why: &NotCopied) -> Page {
    let stopped = |stop| match stop {
        Stop::Offline => Page::Offline,
        Stop::NoAccess | Stop::NoVault | Stop::Blocked => Page::NoAccess,
        _ => Page::Failed,
    };
    match why {
        NotCopied::CopyStays { .. } | NotCopied::NotMade(NotMade::NobodyKnows) => Page::MayBeThere,
        NotCopied::WithoutSignIn { .. } => Page::NotSignedIn,
        NotCopied::NotMade(NotMade::NameIsTaken) => Page::Taken,
        NotCopied::NotMade(NotMade::NoRoom) => Page::NoRoom,
        NotCopied::NotMade(NotMade::FolderIsTaken) => Page::FolderTaken,
        NotCopied::NotMade(NotMade::Nothing(error)) => stopped(error.into()),
        NotCopied::NotMade(NotMade::NameNotAllowed | NotMade::NoContent)
        // Nobody has looked at a file that is still to be made.
        | NotCopied::IsAnotherNow => Page::Failed,
        // The sign-in has run out since then.
        NotCopied::Before(ServiceError::Auth(AuthError::InvalidGrant(_))) => Page::SignIn,
        NotCopied::Before(error) => match why_not_there(error) {
            CreateError::NameTaken => Page::Taken,
            CreateError::NoRoom => Page::NoRoom,
            _ => stopped(error.into()),
        },
    }
}

/// The name of the copy: the one of the vault file, without what a disk, iCloud
/// Drive, Windows or OneDrive does not take. Nobody types it.
fn name_there(file: &Path) -> String {
    let name = file.file_stem().unwrap_or_default().to_string_lossy();
    let name = FileName::from_typed(&name).map(|name| name.file());
    name.filter(|name| is_name_allowed(name))
        .unwrap_or_else(|| "FerrisPass.kdbx".into())
}

#[cfg(test)]
pub(crate) mod tests;
