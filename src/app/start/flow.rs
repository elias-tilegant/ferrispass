//! The way through the first start, page by page, without a window.
//!
//! The rules:
//!
//! 1. Nothing is on the disk before the master password was typed once from
//!    memory. [`FirstStart::check`] is the way to the one [`Create`], and
//!    after a failure the page of the place, for the same password.
//! 2. All secrets are in [`Secrets`], and going wipes all of them: back to
//!    the welcome, over to a file that is there already, a lock, or leaving
//!    the page with the emergency sheet. The words of a vault that exists can
//!    be seen on that page and never again.
//! 3. While the vault is being made, nothing else happens. Its key takes
//!    about a second.
//! 4. The name and the place stay when somebody goes back, and so do the
//!    words as long as they are on the way to the vault.
//! 5. There is always a way on.
//! 6. One more vault has the same pages without the welcome and without the
//!    last two. The main window is before the first one and after the last
//!    one, and a lock leads there too. A file from outside is for the main
//!    window.

use std::path::{Path, PathBuf};

use zeroize::Zeroizing;

use super::place::{FileName, Folders, Place, Start};
use super::purpose::{Purpose, Way};
use super::recall::Recall;
use crate::app::kinds::{EntryKind, classify};
use crate::domain::{VaultGroup, VaultSnapshot};
use crate::keepass::create::CreateError;
use crate::keepass::master_password::{RolledWords, TooEasy, judge_master_password};
use crate::keepass::password_rule::WordLanguage;

/// The page that is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    Welcome,
    /// Name and place of a new vault.
    Place,
    /// Five rolled words.
    Words,
    /// A master password somebody makes up.
    Own,
    /// The master password is typed once, as a try.
    Confirm,
    /// The emergency sheet.
    Sheet,
    /// Choosing a file that is there already.
    Open,
    /// How to get at a file that is on another Mac or in a cloud.
    Elsewhere,
    /// Joining a shared vault. [`super::join::Join`] has its pages.
    Join,
    /// The lock screen, for the file that was chosen.
    Unlock,
    /// The vault is there and unlocked.
    Ready,
    /// The shortcut, the menu bar and the login item.
    Reach,
    /// The main window takes over.
    Over,
}

/// What it takes to make the vault. For [`super::make::make`], whose answer
/// goes into [`FirstStart::made`].
pub struct Create {
    pub path: PathBuf,
    /// The path is in iCloud Drive.
    pub in_icloud: bool,
    /// The name of the vault.
    pub name: String,
    pub password: Zeroizing<String>,
}

impl std::fmt::Debug for Create {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Create").finish_non_exhaustive()
    }
}

/// What the page says about an own password while it is typed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Judged {
    #[default]
    Nothing,
    Easy(TooEasy),
    Good,
}

/// What can be copied down from the page with the emergency sheet.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ToCopy<'a> {
    Words(&'a RolledWords),
    Own(&'a str),
}

/// Why a file that is there already cannot be opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileTrouble {
    /// With the name of the file.
    NotKeePass(String),
    /// It was not there, or did not get here.
    NotFetched { from_icloud: bool },
}

/// What is known about a file once it is unlocked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Contents {
    pub entries: usize,
    pub folders: usize,
    pub sap_systems: usize,
    pub remote: usize,
    /// An older format, which FerrisPass reads and does not write.
    pub read_only: bool,
}

impl Contents {
    /// Without what lies in the trash. The outermost folder is the vault
    /// itself.
    pub fn of(snapshot: &VaultSnapshot) -> Self {
        fn add(group: &VaultGroup, contents: &mut Contents) {
            contents.entries += group.entries.len();
            for entry in &group.entries {
                match classify(entry, None) {
                    EntryKind::Sap(_) => contents.sap_systems += 1,
                    EntryKind::Remote(_) => contents.remote += 1,
                    _ => {}
                }
            }
            for folder in group.groups.iter().filter(|it| !it.in_recycle_bin) {
                contents.folders += 1;
                add(folder, contents);
            }
        }
        let mut contents = Self {
            entries: 0,
            folders: 0,
            sap_systems: 0,
            remote: 0,
            read_only: false,
        };
        add(&snapshot.root, &mut contents);
        contents
    }
}

/// The vault at the end of the way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Vault {
    New {
        file: PathBuf,
    },
    Existing {
        file: PathBuf,
        contents: Contents,
        /// Other people use it too.
        shared: bool,
    },
}

impl Vault {
    pub fn file(&self) -> &Path {
        match self {
            Self::New { file } | Self::Existing { file, .. } => file,
        }
    }
}

/// Whether the last page set up something that outlives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Finished {
    /// `None` if somebody left before the page with the switch. Then nothing
    /// about it changes.
    pub open_at_login: Option<bool>,
}

/// Everything that has to be wiped.
#[derive(Default)]
struct Secrets {
    rolled: Option<RolledWords>,
    /// The words before the last roll.
    before: Option<RolledWords>,
    own: Zeroizing<String>,
    recall: Recall,
}

impl Secrets {
    fn any(&self) -> bool {
        self.rolled.is_some()
            || self.before.is_some()
            || !self.own.is_empty()
            || !self.recall.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Making {
    No,
    /// `locked` says that a lock came in between.
    Under {
        locked: bool,
    },
}

pub struct FirstStart {
    folders: Folders,
    language: WordLanguage,
    /// Names of the person, which programs try first.
    about: Vec<String>,
    purpose: Purpose,
    step: Step,

    name: String,
    place: Place,
    failure: Option<CreateError>,

    secrets: Secrets,
    /// The master password is the own one and not the five words.
    takes_own: bool,
    judged: Judged,
    /// It was typed once, and only the file is missing.
    confirmed: bool,
    making: Making,

    shows_secret: bool,
    has_sheet: bool,
    pdf_failed: bool,
    /// Somebody has given the new vault another master password.
    has_another_password: bool,

    trouble: Option<FileTrouble>,
    chosen: Option<PathBuf>,
    /// The chosen file came out of [`Step::Join`].
    shared: bool,
    /// [`Step::Join`] was reached over [`Step::Elsewhere`] and leads back
    /// there.
    joins_from_elsewhere: bool,
    vault: Option<Vault>,
    open_at_login: bool,
}

impl FirstStart {
    /// `name` is the one a new vault has to begin with, and `about` what
    /// macOS knows as the name of the person.
    pub fn new(folders: Folders, language: WordLanguage, name: String, about: Vec<String>) -> Self {
        Self {
            folders,
            language,
            about,
            purpose: Purpose::First,
            step: Purpose::First.first_page(),
            name,
            place: Place::ThisMac,
            failure: None,
            secrets: Secrets::default(),
            takes_own: false,
            judged: Judged::Nothing,
            confirmed: false,
            making: Making::No,
            shows_secret: false,
            has_sheet: false,
            pdf_failed: false,
            has_another_password: false,
            trouble: None,
            chosen: None,
            shared: false,
            joins_from_elsewhere: false,
            vault: None,
            open_at_login: true,
        }
    }

    /// The same for one more vault, which begins with the page of `way`.
    pub fn another(
        way: Way,
        folders: Folders,
        language: WordLanguage,
        name: String,
        about: Vec<String>,
    ) -> Self {
        let purpose = Purpose::Another(way);
        Self {
            purpose,
            step: purpose.first_page(),
            ..Self::new(folders, language, name, about)
        }
    }

    pub fn step(&self) -> Step {
        self.step
    }

    pub fn purpose(&self) -> Purpose {
        self.purpose
    }

    /// The main window is gone, since no vault is left. What is on these pages
    /// is for the first one now.
    pub(crate) fn becomes_the_first(&mut self) {
        if self.step != Step::Over {
            self.purpose = Purpose::First;
        }
    }

    pub fn folders(&self) -> &Folders {
        &self.folders
    }

    /// Whether the file is being written right now.
    pub fn is_making(&self) -> bool {
        self.making != Making::No
    }

    /// Whether a lock, a quit or the end of the window has something to wipe.
    pub fn holds_a_secret(&self) -> bool {
        self.secrets.any()
    }

    fn is_on(&self, step: Step) -> bool {
        self.step == step && !self.is_making()
    }

    fn wipe(&mut self) {
        self.secrets = Secrets::default();
        self.takes_own = false;
        self.judged = Judged::Nothing;
        self.confirmed = false;
        self.shows_secret = false;
    }

    // The welcome.

    pub fn new_vault(&mut self) {
        if self.is_on(Step::Welcome) {
            self.step = Step::Place;
        }
    }

    pub fn existing_file(&mut self) {
        if self.is_on(Step::Welcome) {
            self.step = Step::Open;
        }
    }

    pub fn join(&mut self) {
        if self.is_on(Step::Welcome) || self.is_on(Step::Elsewhere) {
            self.joins_from_elsewhere = self.step == Step::Elsewhere;
            self.step = Step::Join;
        }
    }

    /// One page back, or false where there is none to go back to.
    pub fn back(&mut self) -> bool {
        if self.is_making() {
            return false;
        }
        self.step = match self.step {
            Step::Welcome | Step::Sheet | Step::Ready | Step::Over => return false,
            Step::Place => {
                self.wipe();
                self.failure = None;
                self.purpose.before_the_first_page()
            }
            Step::Words => Step::Place,
            Step::Own => {
                self.take_words();
                Step::Words
            }
            Step::Confirm => {
                self.secrets.recall = Recall::default();
                self.page_of_the_password()
            }
            Step::Open => {
                self.trouble = None;
                self.purpose.before_the_first_page()
            }
            Step::Elsewhere => Step::Open,
            Step::Join if self.joins_from_elsewhere => Step::Elsewhere,
            Step::Join => self.purpose.before_the_first_page(),
            Step::Unlock => {
                self.chosen = None;
                match self.purpose {
                    _ if self.shared => Step::Join,
                    Purpose::First => Step::Open,
                    Purpose::Another(_) => self.purpose.before_the_first_page(),
                }
            }
            Step::Reach => Step::Ready,
        };
        true
    }

    fn page_of_the_password(&self) -> Step {
        if self.takes_own {
            Step::Own
        } else {
            Step::Words
        }
    }

    // Name and place.

    pub fn typed_name(&self) -> &str {
        &self.name
    }

    pub fn type_name(&mut self, name: &str) {
        if self.is_on(Step::Place) {
            name.clone_into(&mut self.name);
            self.failure = None;
        }
    }

    pub fn place(&self) -> &Place {
        &self.place
    }

    /// Also for the folder that came out of the dialog. iCloud Drive is not
    /// taken while it is off.
    pub fn choose_place(&mut self, place: Place) {
        if self.is_on(Step::Place) && self.folders.folder(&place).is_some() {
            self.place = place;
            self.failure = None;
        }
    }

    /// The name of the vault and of its file, as the disk takes it.
    pub fn file_name(&self) -> Option<FileName> {
        FileName::from_typed(&self.name)
    }

    /// Where the file will be. `None` without a name.
    pub fn new_file(&self) -> Option<PathBuf> {
        Some(
            self.folders
                .folder(&self.place)?
                .join(self.file_name()?.file()),
        )
    }

    /// Why there is no vault yet.
    pub fn failure(&self) -> Option<CreateError> {
        self.failure
    }

    /// The master password was typed once, so that this page leads to the vault
    /// and not to the words.
    pub fn is_confirmed(&self) -> bool {
        self.confirmed
    }

    /// On from the place, if `is_free` lets a vault be made there.
    pub fn place_done(
        &mut self,
        is_free: impl FnOnce(&Path) -> Result<(), CreateError>,
    ) -> Option<Create> {
        if !self.is_on(Step::Place) {
            return None;
        }
        let file = self.new_file()?;
        if let Err(why) = is_free(&file) {
            self.failure = Some(why);
            return None;
        }
        self.failure = None;
        if self.confirmed {
            return self.create();
        }
        if self.secrets.rolled.is_none() {
            self.secrets.rolled = Some(RolledWords::roll(self.language));
        }
        self.step = self.page_of_the_password();
        None
    }

    // The master password.

    /// The five words, on their page.
    pub fn words(&self) -> Option<&RolledWords> {
        (self.step == Step::Words).then_some(self.secrets.rolled.as_ref())?
    }

    pub fn roll(&mut self) {
        if self.is_on(Step::Words) {
            let new = RolledWords::roll(self.language);
            self.secrets.before = self.secrets.rolled.replace(new);
        }
    }

    pub fn has_words_before(&self) -> bool {
        self.secrets.before.is_some()
    }

    /// Back to the words before the last roll. Once more, and the others are
    /// there again: nobody loses what they were about to learn.
    pub fn words_before(&mut self) {
        if self.is_on(Step::Words) && self.secrets.before.is_some() {
            std::mem::swap(&mut self.secrets.rolled, &mut self.secrets.before);
        }
    }

    /// The words are learned.
    pub fn words_done(&mut self) {
        if self.is_on(Step::Words) {
            self.step = Step::Confirm;
        }
    }

    pub fn make_up_own(&mut self) {
        if self.is_on(Step::Words) {
            self.takes_own = true;
            self.step = Step::Own;
        }
    }

    /// Rather five words after all.
    pub fn use_words(&mut self) {
        if self.is_on(Step::Own) {
            self.take_words();
            self.step = Step::Words;
        }
    }

    fn take_words(&mut self) {
        self.takes_own = false;
        self.secrets.own = Zeroizing::default();
        self.judged = Judged::Nothing;
    }

    pub fn own(&self) -> &str {
        match self.step {
            Step::Own => &self.secrets.own,
            _ => "",
        }
    }

    pub fn type_own(&mut self, password: &str) {
        if !self.is_on(Step::Own) {
            return;
        }
        self.secrets.own = Zeroizing::new(password.to_owned());
        self.judged = if password.is_empty() {
            Judged::Nothing
        } else {
            let vault = self.file_name();
            let vault = vault.as_ref().map(FileName::vault);
            let about: Vec<&str> = (self.about.iter().map(String::as_str))
                .chain(vault)
                .collect();
            match judge_master_password(password, &about) {
                Ok(()) => Judged::Good,
                Err(why) => Judged::Easy(why),
            }
        };
    }

    pub fn judged(&self) -> Judged {
        self.judged
    }

    pub fn own_done(&mut self) {
        if self.is_on(Step::Own) && self.judged == Judged::Good {
            self.step = Step::Confirm;
        }
    }

    fn password(&self) -> &str {
        match &self.secrets.rolled {
            Some(words) if !self.takes_own => words.password(),
            _ => &self.secrets.own,
        }
    }

    // Typed once, as a try.

    /// Whether the own password is typed again, in one field, and not the
    /// words in five.
    pub fn takes_own(&self) -> bool {
        self.takes_own
    }

    pub fn recall(&self) -> &Recall {
        &self.secrets.recall
    }

    /// For the keys of the page. `None` when it does not take any.
    pub fn recall_mut(&mut self) -> Option<&mut Recall> {
        self.is_on(Step::Confirm)
            .then_some(&mut self.secrets.recall)
    }

    /// Compares what was typed. With the right password, the vault can be
    /// made.
    pub fn check(&mut self) -> Option<Create> {
        if !self.is_on(Step::Confirm) {
            return None;
        }
        let password = Zeroizing::new(self.password().to_owned());
        let right = if self.takes_own {
            self.secrets.recall.check_own(&password)
        } else {
            self.secrets.recall.check_words(&password)
        };
        if !right {
            return None;
        }
        self.confirmed = true;
        self.create()
    }

    /// "Noch mal ansehen": what was typed so far goes.
    pub fn look_again(&mut self) {
        if self.is_on(Step::Confirm) {
            self.back();
        }
    }

    fn create(&mut self) -> Option<Create> {
        let path = self.new_file()?;
        let create = Create {
            in_icloud: self.folders.way_to(&path).0 == Start::ICloudDrive,
            path,
            name: self.file_name()?.vault().to_owned(),
            password: Zeroizing::new(self.password().to_owned()),
        };
        self.making = Making::Under { locked: false };
        Some(create)
    }

    /// The PDF is at the place somebody chose, or macOS did not write it.
    pub fn pdf_saved(&mut self, saved: bool) {
        self.pdf_failed = !saved;
        if saved {
            self.sheet_is_out();
        }
    }

    pub fn pdf_failed(&self) -> bool {
        self.pdf_failed && self.step == Step::Sheet
    }

    /// The answer to [`Create`]. True if the new vault is to be unlocked, and
    /// false if a lock has come in between.
    pub fn made(&mut self, file: &Path, answer: Result<(), CreateError>) -> bool {
        let Making::Under { locked } = std::mem::replace(&mut self.making, Making::No) else {
            return false;
        };
        self.secrets.recall = Recall::default();
        if self.step == Step::Over {
            // A lock led to the main window, which hears of the vault from
            // whoever made it.
            return false;
        }
        match answer {
            Ok(()) => {
                self.secrets.before = None;
                self.confirmed = false;
                self.vault = Some(Vault::New {
                    file: file.to_path_buf(),
                });
                self.step = Step::Sheet;
                !locked
            }
            Err(why) => {
                self.failure = Some(why);
                self.step = Step::Place;
                false
            }
        }
    }

    // The emergency sheet.

    /// What there is to copy down. `None` after a lock.
    pub fn has_secret_to_copy(&self) -> bool {
        self.step == Step::Sheet && !self.password().is_empty()
    }

    /// The same, once somebody has asked to see it.
    pub fn secret_to_copy(&self) -> Option<ToCopy<'_>> {
        if !self.shows_secret || !self.has_secret_to_copy() {
            return None;
        }
        Some(match &self.secrets.rolled {
            Some(words) if !self.takes_own => ToCopy::Words(words),
            _ => ToCopy::Own(&self.secrets.own),
        })
    }

    pub fn show_secret(&mut self, shows: bool) {
        if self.step == Step::Sheet {
            self.shows_secret = shows;
        }
    }

    /// The master password was changed in the settings, and the one there is to
    /// copy down opens the vault no more.
    pub fn password_changed(&mut self) {
        if self.step == Step::Sheet {
            self.wipe();
            self.has_another_password = true;
        }
    }

    pub fn has_another_password(&self) -> bool {
        self.has_another_password
    }

    /// The sheet was printed, or saved as a PDF. The page stays: now the words
    /// are needed to write them down.
    pub fn sheet_is_out(&mut self) {
        if self.step == Step::Sheet {
            self.has_sheet = true;
            self.pdf_failed = false;
        }
    }

    pub fn has_sheet(&self) -> bool {
        self.has_sheet
    }

    /// On from the sheet, with or without one. This is the end of the words.
    pub fn sheet_done(&mut self) {
        if self.step == Step::Sheet {
            self.wipe();
            self.step = self.purpose.after_the_vault();
        }
    }

    // A file that is there already.

    pub fn not_here(&mut self) {
        if self.is_on(Step::Open) && self.purpose == Purpose::First {
            self.trouble = None;
            self.step = Step::Elsewhere;
        }
    }

    /// Whether files from outside are for these pages. They open in the main
    /// window once there is a vault, and always if that was there first.
    pub fn files_are_for_it(&self) -> bool {
        self.purpose == Purpose::First
            && !matches!(
                self.step,
                Step::Sheet | Step::Ready | Step::Reach | Step::Over
            )
    }

    /// Whether a file can be dropped on the window. In front of the main
    /// window it always can, and opens there.
    pub fn takes_a_file(&self) -> bool {
        match self.purpose {
            Purpose::First => self.files_are_for_it() && !self.is_making(),
            Purpose::Another(_) => self.step != Step::Over,
        }
    }

    /// A file was chosen, dropped or opened. True if it goes to the lock
    /// screen, which begins with everything else forgotten.
    pub fn take_file(&mut self, file: &Path) -> bool {
        if !self.files_are_for_it() || self.is_making() {
            return false;
        }
        if !is_keepass(file) {
            // Where something else is under way, a slip of the hand changes
            // nothing.
            if matches!(self.step, Step::Welcome | Step::Open | Step::Elsewhere) {
                self.is_no_vault(file);
            }
            return false;
        }
        self.wipe();
        self.failure = None;
        self.trouble = None;
        self.chosen = Some(file.to_path_buf());
        self.shared = false;
        self.step = Step::Unlock;
        true
    }

    pub(crate) fn is_no_vault(&mut self, file: &Path) {
        let name = file.file_name().unwrap_or(file.as_os_str());
        self.trouble = Some(FileTrouble::NotKeePass(name.to_string_lossy().into_owned()));
        self.step = Step::Open;
    }

    /// A copy of `file` is on its way from iCloud Drive, beside the main
    /// window.
    pub fn fetches(&mut self, file: &Path) {
        if self.opens_a_file() && self.step != Step::Over {
            self.trouble = None;
            self.chosen = Some(file.to_path_buf());
            self.step = Step::Unlock;
        }
    }

    fn opens_a_file(&self) -> bool {
        self.purpose == Purpose::Another(Way::File)
    }

    /// The file on the lock screen is none that opens, and another one is
    /// chosen in its place.
    pub fn cannot_be_opened(&mut self) {
        if self.step == Step::Unlock && self.purpose == Purpose::First {
            self.chosen = None;
            self.shared = false;
            self.step = Step::Open;
        }
    }

    /// The shared vault is on this Mac, as `copy`.
    pub fn joined(&mut self, copy: &Path) {
        if self.step == Step::Join {
            self.chosen = Some(copy.to_path_buf());
            self.shared = true;
            self.step = Step::Unlock;
        }
    }

    /// Whether the pages of [`Step::Join`] are still needed.
    pub fn is_joining(&self) -> bool {
        self.step == Step::Join || self.step == Step::Unlock && self.shared
    }

    /// Why the last file did not get to the lock screen.
    pub fn file_trouble(&self) -> Option<&FileTrouble> {
        self.trouble.as_ref()
    }

    /// The file on the lock screen is gone, or did not come from iCloud
    /// Drive. For a shared vault [`super::join::Join`] has to say so, and
    /// this is true.
    pub fn not_fetched(&mut self) -> bool {
        if self.step != Step::Unlock {
            return false;
        }
        let chosen = self.chosen.take();
        if self.shared {
            self.step = Step::Join;
            return true;
        }
        let from_icloud =
            chosen.is_some_and(|file| self.folders.way_to(&file).0 == Start::ICloudDrive);
        self.trouble = Some(FileTrouble::NotFetched { from_icloud });
        self.step = Step::Open;
        false
    }

    /// The file on the lock screen.
    pub fn chosen(&self) -> Option<&Path> {
        self.chosen.as_deref()
    }

    /// The chosen file is unlocked.
    pub fn unlocked(&mut self, contents: Contents) {
        if self.step == Step::Unlock
            && let Some(file) = self.chosen.take()
        {
            self.vault = Some(Vault::Existing {
                file,
                contents,
                shared: self.shared,
            });
            self.step = self.purpose.after_the_vault();
        }
    }

    /// The main window goes on with the shared vault: it is on its list
    /// already, or somebody has unlocked it there.
    pub fn goes_on_in_the_main_window(&mut self) {
        if self.purpose.is_another() && (self.is_joining() || self.opens_a_file()) {
            self.chosen = None;
            self.step = Step::Over;
        }
    }

    // The end.

    /// The vault, from the page with the sheet on.
    pub fn vault(&self) -> Option<&Vault> {
        self.vault.as_ref()
    }

    pub fn ready_done(&mut self) {
        if self.step == Step::Ready {
            self.step = Step::Reach;
        }
    }

    pub fn opens_at_login(&self) -> bool {
        self.open_at_login
    }

    pub fn set_opens_at_login(&mut self, on: bool) {
        if self.step == Step::Reach {
            self.open_at_login = on;
        }
    }

    /// To the vault. The switch counts only on the page that shows it.
    pub fn finish(&mut self) -> Option<Finished> {
        let open_at_login = match self.step {
            Step::Ready => None,
            Step::Reach => Some(self.open_at_login),
            _ => return None,
        };
        self.step = Step::Over;
        Some(Finished { open_at_login })
    }

    /// The vault of the last pages was removed in the settings, and there is
    /// nothing more to say about it. The page with the sheet stays until
    /// somebody leaves it: its words are nowhere else, and the file they open
    /// is still there.
    pub fn vault_removed(&mut self) {
        if matches!(self.step, Step::Ready | Step::Reach) {
            self.step = Step::Over;
        }
    }

    /// Everything is locked. The secrets go, and with them the pages that
    /// need them. One more vault is over with that: the lock screen of the
    /// main window comes, and nothing stays open in front of it.
    pub fn lock(&mut self) {
        self.wipe();
        if self.purpose.is_another() {
            self.chosen = None;
            self.step = Step::Over;
        }
        if let Making::Under { locked } = &mut self.making {
            // The file may be there already, so only the answer can tell
            // where this goes on.
            *locked = true;
            return;
        }
        self.step = match self.step {
            Step::Words | Step::Own | Step::Confirm => Step::Place,
            step => step,
        };
    }
}

impl std::fmt::Debug for FirstStart {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("FirstStart")
            .field("step", &self.step)
            .field("making", &self.making)
            .finish_non_exhaustive()
    }
}

/// By its ending: what is inside is for the lock screen to say.
pub fn is_keepass(file: &Path) -> bool {
    file.extension()
        .is_some_and(|ending| ending.eq_ignore_ascii_case("kdbx"))
}

#[cfg(test)]
mod tests;
