//! What the pages of the first start say, where that depends on something.
//! The titles and the sentences that never change are under `start` in the
//! catalogue, for the window to take directly.
//!
//! - An action that does nothing right now has a reason, for its help text.
//! - A place is named the way Finder shows it: "Documents" is "Dokumente" in
//!   German, although the disk knows only one name.
//! - No sentence promises what is not so: the login item, the shortcut and
//!   Touch ID are named only where this Mac has them.
//! - A name of a file or a folder can say anything. It goes through
//!   [`display_untrusted`] and stands in quotation marks within a sentence.

use std::path::Path;

use gpui::SharedString;

use crate::app::services::first_start::Shortcut;
use crate::app::start::flow::{Contents, FileTrouble, FirstStart, Judged, Step, Vault};
use crate::app::start::recall::Mark;
use crate::app::start::{Folders, Place, Start};
use crate::app::unlock::failure::UnlockFailure;
use crate::keepass::create::CreateError;
use crate::keepass::master_password::{TooEasy, WORDS};
use crate::ui::vm::panel::{display_untrusted, vault_name};
use crate::{tp, tr};

/// Which of the four dots is lit. `None` on a page without them.
pub fn dot(step: Step) -> Option<usize> {
    match step {
        Step::Place => Some(1),
        Step::Words | Step::Own => Some(2),
        Step::Confirm => Some(3),
        Step::Sheet => Some(4),
        _ => None,
    }
}

/// What the dots say to VoiceOver.
pub fn dot_spoken(n: usize) -> SharedString {
    tr!("start.step", n = n)
}

/// A folder as Finder names it. Only the ones macOS translates and people
/// really use are looked up.
fn folder_name(start: Start, depth: usize, name: &str) -> SharedString {
    match (start, depth, name) {
        (Start::Home, 0, "Documents") => tr!("start.folder.documents"),
        (Start::Home, 0, "Desktop") => tr!("start.folder.desktop"),
        _ => display_untrusted(name),
    }
}

/// The name of the vault, or of the file if nothing of the other can be shown.
pub fn name_of_the_vault(file: &Path) -> SharedString {
    Some(vault_name(file))
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| name_of_the_file(file))
}

fn name_of_the_file(file: &Path) -> SharedString {
    display_untrusted(&file.file_name().unwrap_or_default().to_string_lossy())
}

/// The folder `file` is in, for the middle of a sentence: "in the folder
/// “Documents”".
fn where_it_is(file: &Path, folders: &Folders) -> SharedString {
    let (start, names) = folders.way_to(file);
    let Some(name) = names.last() else {
        return match start {
            Start::Home => tr!("start.where.home"),
            Start::ICloudDrive => tr!("start.where.icloud"),
            Start::Computer => tr!("start.where.top"),
        };
    };
    let folder = folder_name(start, names.len() - 1, name);
    if folder.trim().is_empty() {
        return tr!("start.where.no_name");
    }
    match start {
        Start::ICloudDrive => tr!("start.where.icloud_folder", folder = folder),
        _ if file.parent() == Some(&folders.on_this_mac()) => {
            tr!("start.where.own_folder", folder = folder)
        }
        _ => tr!("start.where.folder", folder = folder),
    }
}

/// The whole way to `file`, for the little sheet: "Benutzerordner,
/// FerrisPass".
pub fn way(file: &Path, folders: &Folders) -> SharedString {
    let (start, names) = folders.way_to(file);
    let first = match start {
        Start::Home => Some(tr!("start.folder.home")),
        Start::ICloudDrive => Some("iCloud Drive".into()),
        Start::Computer => None,
    };
    let names = (names.iter().enumerate()).map(|(depth, name)| folder_name(start, depth, name));
    let names = names.filter(|name| !name.trim().is_empty());
    let all: Vec<SharedString> = first.into_iter().chain(names).collect();
    match all.is_empty() {
        true => "/".into(),
        false => all.join(", ").into(),
    }
}

/// The page with the name and the place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacePage {
    pub choices: Vec<Choice>,
    /// Where the file will be. Without a name there is nothing to say, and as
    /// long as something is in the way it would not be true.
    pub sentence: Option<SharedString>,
    pub error: Option<SharedString>,
    pub button: SharedString,
    /// `None` if the button does something, and while the vault is made.
    pub why_not: Option<SharedString>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub what: ChoiceOf,
    pub title: SharedString,
    pub text: SharedString,
    pub chosen: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChoiceOf {
    ThisMac,
    /// Is there only while iCloud Drive is on.
    ICloudDrive,
    /// Opens the dialog for a folder.
    Other,
}

pub fn place_page(start: &FirstStart) -> PlacePage {
    let folders = start.folders();
    let choice = |what, title, text, chosen| Choice {
        what,
        title,
        text,
        chosen,
    };
    let mut choices = vec![choice(
        ChoiceOf::ThisMac,
        tr!("start.place.this_mac.title"),
        tr!("start.place.this_mac.text"),
        start.place() == &Place::ThisMac,
    )];
    if folders.icloud_is_on() {
        choices.push(choice(
            ChoiceOf::ICloudDrive,
            tr!("start.place.icloud.title"),
            tr!("start.place.icloud.text"),
            start.place() == &Place::ICloudDrive,
        ));
    }
    choices.push(choice(
        ChoiceOf::Other,
        tr!("start.place.other.title"),
        tr!("start.place.other.text"),
        matches!(start.place(), Place::Folder(_)),
    ));
    let creates = start.is_confirmed();
    let needs_a_name = start.file_name().is_none() && !start.is_making();
    PlacePage {
        choices,
        sentence: (start.new_file())
            .filter(|_| start.failure().is_none())
            .map(|file| new_file_sentence(&file, folders)),
        error: (start.failure()).map(|failure| failure_sentence(failure, start)),
        button: match (creates, start.is_making()) {
            (_, true) => tr!("start.confirm.creating"),
            (true, false) => tr!("start.confirm.create"),
            (false, false) => tr!("start.go_on"),
        },
        why_not: needs_a_name.then(|| tr!("start.place.needs_name")),
    }
}

fn new_file_sentence(file: &Path, folders: &Folders) -> SharedString {
    let sentence = tr!(
        "start.place.where",
        file = name_of_the_file(file),
        place = where_it_is(file, folders)
    );
    // Also for a folder somebody chose there: it goes the same way.
    match folders.way_to(file).0 {
        Start::ICloudDrive => format!("{sentence} {}", tr!("join.found.copy_kept")).into(),
        _ => sentence,
    }
}

fn failure_sentence(failure: CreateError, start: &FirstStart) -> SharedString {
    match failure {
        CreateError::NameTaken => tr!("start.place.error.name_taken"),
        CreateError::NotAllowed => {
            let file = start.new_file().unwrap_or_default();
            let place = where_it_is(&file, start.folders());
            tr!("start.place.error.not_allowed", place = place)
        }
        CreateError::IsOpen => tr!("start.place.error.is_open"),
        CreateError::FileMissing => tr!("start.place.error.file_missing"),
        CreateError::NoRoom => tr!("start.place.error.no_room"),
        CreateError::FolderMissing => tr!("start.place.error.folder_missing"),
        CreateError::NotReadable | CreateError::Other => tr!("start.place.error.not_created"),
    }
}

/// What stands below the field for an own password.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Nothing,
    Good(SharedString),
    Easy {
        said: SharedString,
        why: SharedString,
        what_helps: SharedString,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnPage {
    pub verdict: Verdict,
    /// `None` if the button does something.
    pub why_not: Option<SharedString>,
}

pub fn own_page(start: &FirstStart) -> OwnPage {
    let verdict = match start.judged() {
        Judged::Nothing => Verdict::Nothing,
        Judged::Good => Verdict::Good(tr!("start.own.good")),
        Judged::Easy(why) => Verdict::Easy {
            said: tr!("start.own.easy"),
            why: too_easy(why),
            what_helps: tr!("start.own.add_words"),
        },
    };
    OwnPage {
        why_not: match verdict {
            Verdict::Nothing => Some(tr!("start.confirm.nothing_typed")),
            Verdict::Easy { .. } => Some(tr!("start.own.not_yet")),
            Verdict::Good(_) => None,
        },
        verdict,
    }
}

/// Why a master password is refused. The settings say the same when somebody
/// changes theirs.
pub fn too_easy(why: TooEasy) -> SharedString {
    match why {
        TooEasy::OneWord => tr!("start.own.why.one_word"),
        TooEasy::WordWithYear => tr!("start.own.why.word_with_year"),
        TooEasy::CommonWords => tr!("start.own.why.common_words"),
        TooEasy::OnLists => tr!("start.own.why.on_lists"),
        TooEasy::Date => tr!("start.own.why.date"),
        TooEasy::Rows => tr!("start.own.why.rows"),
        TooEasy::Short => tr!("start.own.why.short"),
    }
}

/// The page where the master password is typed from memory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfirmPage {
    pub instruction: SharedString,
    /// What VoiceOver says for each field, and its mark. Empty for an own
    /// password, which has one field.
    pub fields: Vec<(SharedString, Mark)>,
    /// What was wrong, next to the error sign.
    pub wrong: Option<SharedString>,
    /// Below that, or alone. It says that nothing is there yet, so it goes
    /// while the vault is made.
    pub calm: Option<SharedString>,
    pub button: SharedString,
    /// `None` if the button does something.
    pub why_not: Option<SharedString>,
}

impl ConfirmPage {
    /// What VoiceOver says about a field with `mark`.
    pub fn says(&self, mark: Mark) -> Option<SharedString> {
        match mark {
            Mark::None => None,
            Mark::Right => Some(tr!("start.confirm.right")),
            Mark::Wrong => self.wrong.clone(),
        }
    }
}

pub fn confirm_page(start: &FirstStart) -> ConfirmPage {
    let recall = start.recall();
    let own = start.takes_own();
    let wrong = recall.wrong();
    let (said, why_not) = if own && recall.own_was_wrong() {
        (
            Some(tr!("start.confirm.wrong.own")),
            tr!("start.confirm.not_right.own"),
        )
    } else {
        match *wrong {
            [] => (None, tr!("start.confirm.missing")),
            [n] => (
                Some(tr!("start.confirm.wrong.word", nth = nth(n))),
                tr!("start.confirm.not_right.word", nth = nth(n)),
            ),
            [n, second] => (
                Some(tr!(
                    "start.confirm.wrong.two",
                    nth = nth(n),
                    second = nth(second)
                )),
                tr!("start.confirm.not_right.several"),
            ),
            _ => (
                Some(tr!("start.confirm.wrong.several")),
                tr!("start.confirm.not_right.several"),
            ),
        }
    };
    let slots = if own { 0..0 } else { 0..WORDS };
    ConfirmPage {
        instruction: if own {
            tr!("start.confirm.own")
        } else {
            tr!("start.confirm.words")
        },
        fields: slots
            .map(|n| (tr!("start.confirm.slot", n = n + 1), recall.mark(n)))
            .collect(),
        calm: match start.is_making() {
            true => None,
            false if said.is_some() && !own => Some(tr!("start.confirm.wrong.calm")),
            false => Some(tr!("start.confirm.nothing_yet")),
        },
        wrong: said,
        button: if start.is_making() {
            tr!("start.confirm.creating")
        } else {
            tr!("start.confirm.create")
        },
        why_not: (!start.is_making() && !recall.is_complete()).then(|| match own {
            true if !recall.own_was_wrong() => tr!("start.confirm.nothing_typed"),
            _ => why_not,
        }),
    }
}

fn nth(n: usize) -> SharedString {
    match n {
        0 => tr!("start.confirm.nth.first"),
        1 => tr!("start.confirm.nth.second"),
        2 => tr!("start.confirm.nth.third"),
        3 => tr!("start.confirm.nth.fourth"),
        _ => tr!("start.confirm.nth.fifth"),
    }
}

/// The page with the emergency sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SheetPage {
    pub text: SharedString,
    /// The first line of the little sheet.
    pub slip_vault: SharedString,
    pub slip_file: SharedString,
    pub slip_way: SharedString,
    /// The row with "Show".
    pub to_copy: Option<SharedString>,
    /// In place of that row after a lock and once the password is another:
    /// why it is gone.
    pub cleared: Option<SharedString>,
    /// The sheet is printed or saved, so the main action goes on. Before that
    /// it prints, and going on is called "Later".
    pub goes_on: bool,
    pub error: Option<SharedString>,
}

pub fn sheet_page(start: &FirstStart) -> Option<SheetPage> {
    let file = start.vault()?.file();
    let folders = start.folders();
    let in_icloud = folders.way_to(file).0 == Start::ICloudDrive;
    Some(SheetPage {
        text: if in_icloud {
            tr!("start.sheet.text_icloud")
        } else {
            tr!("start.sheet.text")
        },
        slip_vault: tr!("start.sheet.slip.vault", vault = name_of_the_vault(file)),
        slip_file: name_of_the_file(file),
        slip_way: way(file, folders),
        to_copy: start.has_secret_to_copy().then(|| match start.takes_own() {
            true => tr!("start.sheet.own"),
            false => tr!("start.sheet.words"),
        }),
        cleared: (!start.has_secret_to_copy()).then(|| match start.has_another_password() {
            true => tr!("start.sheet.changed"),
            false => tr!("start.sheet.cleared"),
        }),
        goes_on: start.has_sheet(),
        error: start.pdf_failed().then(|| tr!("start.sheet.pdf_failed")),
    })
}

/// The page for choosing a file, below the area to drop it on.
pub fn file_trouble(start: &FirstStart) -> Option<SharedString> {
    Some(match start.file_trouble()? {
        FileTrouble::NotKeePass(file) => match display_untrusted(file) {
            name if name.trim().is_empty() => tr!("lock.error.not_a_vault"),
            name => tr!("start.existing.not_keepass", file = name),
        },
        FileTrouble::NotFetched { from_icloud: true } => tr!("start.existing.not_fetched"),
        FileTrouble::NotFetched { from_icloud: false } => tr!("start.existing.not_reached"),
    })
}

/// Where the chosen file is, on its lock screen. `through_a_copy` is true for
/// one that is opened through a copy on this Mac.
pub fn stays_there(file: &Path, folders: &Folders, through_a_copy: bool) -> SharedString {
    if through_a_copy {
        tr!("start.existing.in_icloud")
    } else {
        tr!(
            "start.existing.in_folder",
            place = where_it_is(file, folders)
        )
    }
}

/// Below the sentence of the lock screen, once a password did not match. The
/// file does not say whether it needs a key, and a warning before that would
/// frighten everybody else. With a key file that is the first thing to look
/// at.
pub fn may_be_a_yubikey(failure: &UnlockFailure) -> Option<SharedString> {
    matches!(failure, UnlockFailure::WrongPassword { key_file: false })
        .then(|| tr!("start.existing.yubikey"))
}

/// The page that says it is done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadyPage {
    pub title: SharedString,
    pub text: SharedString,
    /// What of the text is what somebody looks for: the name of a new vault,
    /// and how much there is in another one.
    pub strong: SharedString,
    pub second: Option<SharedString>,
    /// Below them, if a lock has come before this page.
    pub locked: Option<SharedString>,
}

/// `touch_id_later` says whether Touch ID will be offered, and `is_locked`
/// whether a lock has come before this page.
pub fn ready_page(start: &FirstStart, touch_id_later: bool, is_locked: bool) -> Option<ReadyPage> {
    let locked = is_locked.then(|| tr!("start.ready.locked"));
    Some(match start.vault()? {
        Vault::New { file } => {
            let folders = start.folders();
            let vault = name_of_the_vault(file);
            ReadyPage {
                title: tr!("start.ready.made"),
                text: match (folders.way_to(file).0, start.place()) {
                    (Start::ICloudDrive, _) => tr!("start.ready.vault.icloud", vault = vault),
                    (_, Place::Folder(_)) => tr!(
                        "start.ready.vault.folder",
                        vault = vault,
                        place = where_it_is(file, folders)
                    ),
                    _ => tr!("start.ready.vault.mac", vault = vault),
                },
                strong: vault,
                second: (touch_id_later && !is_locked).then(|| tr!("start.ready.touch_id_later")),
                locked,
            }
        }
        Vault::Existing {
            contents, shared, ..
        } => ReadyPage {
            title: tr!("start.ready.here"),
            strong: tp!("start.ready.entries", contents.entries),
            text: match shared {
                true => tr!("start.ready.shared", what = what_is_shared(*contents)),
                false => tr!("start.ready.unchanged", what = what_is_in_it(*contents)),
            },
            second: Some(match (contents.read_only, shared) {
                (true, true) => tr!("start.ready.shared_read_only"),
                (true, false) => tr!("start.ready.read_only"),
                (false, true) => tr!("start.ready.all_see_it"),
                (false, false) => tr!("start.ready.not_at_once"),
            }),
            locked,
        },
    })
}

fn what_is_in_it(contents: Contents) -> SharedString {
    let entries = tp!("start.ready.entries", contents.entries);
    if contents.folders == 0 {
        return entries;
    }
    let folders = tp!("start.ready.folders", contents.folders);
    tr!(
        "start.ready.in_folders",
        entries = entries,
        folders = folders
    )
}

/// "214 entries, including 23 SAP systems and 6 remote access entries". Only a
/// vault that has them speaks of them.
fn what_is_shared(contents: Contents) -> SharedString {
    let entries = tp!("start.ready.entries", contents.entries);
    let sap = tp!("start.ready.sap", contents.sap_systems);
    let remote = tp!("start.ready.remote", contents.remote);
    match (contents.sap_systems, contents.remote) {
        (0, 0) => what_is_in_it(contents),
        (_, 0) => tr!("start.ready.including", entries = entries, kind = sap),
        (0, _) => tr!("start.ready.including", entries = entries, kind = remote),
        _ => tr!(
            "start.ready.including_both",
            entries = entries,
            sap = sap,
            remote = remote
        ),
    }
}

/// The sentence above the large keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReachPage {
    /// What to do, or that it worked, or why there is nothing to try.
    pub said: SharedString,
    /// Below it once it worked.
    pub works_everywhere: Option<SharedString>,
    /// What the chest in the menu bar does, if it is there.
    pub menu_bar: Option<SharedString>,
}

/// `has_icon` says whether the chest is in the menu bar. Both can be switched
/// off in the settings while this page is open.
pub fn reach_page(shortcut: &Shortcut, has_icon: bool) -> ReachPage {
    let (said, works_everywhere, icon) = match shortcut {
        Shortcut::NotSetUp if has_icon => (
            tr!("start.reach.not_set_up"),
            None,
            tr!("start.reach.menu_bar.alone"),
        ),
        Shortcut::NotSetUp | Shortcut::Off => (
            tr!("start.reach.no_shortcut"),
            None,
            tr!("start.reach.menu_bar.alone"),
        ),
        Shortcut::Ready { worked: true, .. } => (
            tr!("start.reach.worked"),
            Some(tr!("start.reach.works_everywhere")),
            tr!("start.reach.menu_bar.text"),
        ),
        Shortcut::Ready { held, key, .. } => (
            tr!("start.reach.try_it", held = in_a_row(held), key = key),
            None,
            tr!("start.reach.menu_bar.text"),
        ),
    };
    ReachPage {
        said,
        works_everywhere,
        menu_bar: has_icon.then_some(icon),
    }
}

/// "Control, Option and Command".
fn in_a_row(keys: &[String]) -> SharedString {
    match keys {
        [] => SharedString::default(),
        [one] => one.clone().into(),
        [first @ .., last] => tr!("start.reach.list", keys = first.join(", "), last = last),
    }
}

/// The one hint next to the first entry of a new vault. `has_icon` as in
/// [`reach_page`]. Without either there is no way from anywhere to speak of.
pub fn first_entry_hint(shortcut: &Shortcut, has_icon: bool) -> Option<SharedString> {
    match shortcut {
        Shortcut::Ready { signs, .. } => Some(tr!("start.first_entry.saved", keys = signs)),
        Shortcut::NotSetUp | Shortcut::Off => {
            has_icon.then(|| tr!("start.first_entry.saved_without_shortcut"))
        }
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) mod whole;
