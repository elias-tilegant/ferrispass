//! What the pages of the first start say, where that depends on something.
//! The titles and the sentences that never change are under `start` in the
//! catalogue, for the window to take directly.
//!
//! - An action that does nothing right now has a reason, for its help text.
//! - A place is named the way Finder shows it: "Documents" is "Dokumente" in
//!   German, although the disk knows only one name.
//! - No sentence promises what is not so: the login item, the shortcut and
//!   Touch ID are named only where this Mac has them.

use std::path::Path;

use gpui::SharedString;

use crate::app::services::first_start::Shortcut;
use crate::app::start::flow::{Contents, FileTrouble, FirstStart, Judged, Step, Vault};
use crate::app::start::recall::Mark;
use crate::app::start::{Folders, Place, Start};
use crate::app::unlock::failure::UnlockFailure;
use crate::keepass::create::CreateError;
use crate::keepass::master_password::{TooEasy, WORDS};
use crate::ui::vm::panel::display_untrusted;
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
        _ => name.to_owned().into(),
    }
}

/// The folder `file` is in, by its own name.
fn folder_of(file: &Path, folders: &Folders) -> SharedString {
    let (start, names) = folders.way_to(file);
    match (names.last(), start) {
        (Some(name), _) => folder_name(start, names.len() - 1, name),
        (None, Start::Home) => tr!("start.folder.home"),
        (None, Start::ICloudDrive) => "iCloud Drive".into(),
        (None, Start::Computer) => "/".into(),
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
    let all: Vec<SharedString> = first.into_iter().chain(names).collect();
    all.join(", ").into()
}

/// The page with the name and the place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacePage {
    pub choices: Vec<Choice>,
    /// Where the file will be. Without a name there is nothing to say.
    pub sentence: Option<SharedString>,
    pub error: Option<SharedString>,
    pub button: SharedString,
    pub can_go_on: bool,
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
    PlacePage {
        choices,
        sentence: start
            .new_file()
            .map(|file| new_file_sentence(&file, start.place(), folders)),
        error: start.failure().map(failure_sentence),
        button: match (creates, start.is_making()) {
            (_, true) => tr!("start.confirm.creating"),
            (true, false) => tr!("start.confirm.create"),
            (false, false) => tr!("start.go_on"),
        },
        can_go_on: start.file_name().is_some() && !start.is_making(),
    }
}

fn new_file_sentence(file: &Path, place: &Place, folders: &Folders) -> SharedString {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let folder = folder_of(file, folders);
    match folders.way_to(file) {
        _ if place == &Place::ThisMac => tr!("start.place.where.home", file = name),
        // Also for a folder somebody chose there: it goes the same way.
        (Start::ICloudDrive, names) if !names.is_empty() => {
            tr!("start.place.where.icloud", file = name, folder = folder)
        }
        _ => tr!("start.place.where.folder", file = name, folder = folder),
    }
}

fn failure_sentence(failure: CreateError) -> SharedString {
    match failure {
        CreateError::NameTaken => tr!("start.place.error.name_taken"),
        CreateError::NotAllowed => tr!("start.place.error.not_allowed"),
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
        why_not: (!matches!(verdict, Verdict::Good(_))).then(|| tr!("start.own.not_yet")),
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
    /// Below that, or alone.
    pub calm: SharedString,
    pub button: SharedString,
    /// `None` if the button does something.
    pub why_not: Option<SharedString>,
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
        calm: if said.is_some() && !own {
            tr!("start.confirm.wrong.calm")
        } else {
            tr!("start.confirm.nothing_yet")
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
    /// The row with "Show". It is gone after a lock.
    pub to_copy: Option<SharedString>,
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
        slip_vault: tr!("start.sheet.slip.vault", vault = vault_name(file)),
        slip_file: display_untrusted(&file.file_name().unwrap_or_default().to_string_lossy()),
        slip_way: way(file, folders),
        to_copy: start.has_secret_to_copy().then(|| match start.takes_own() {
            true => tr!("start.sheet.own"),
            false => tr!("start.sheet.words"),
        }),
        goes_on: start.has_sheet(),
        error: start.pdf_failed().then(|| tr!("start.sheet.pdf_failed")),
    })
}

fn vault_name(file: &Path) -> String {
    crate::ui::vm::panel::vault_name(file).to_string()
}

/// The page for choosing a file, below the area to drop it on.
pub fn file_trouble(start: &FirstStart) -> Option<SharedString> {
    Some(match start.file_trouble()? {
        FileTrouble::NotKeePass(file) => {
            tr!("start.existing.not_keepass", file = display_untrusted(file))
        }
        FileTrouble::NotFetched => tr!("start.existing.not_fetched"),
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
            folder = folder_of(file, folders)
        )
    }
}

/// Below the sentence of the lock screen, once a password did not match. The
/// file does not say whether it needs a key, and a warning before that would
/// frighten everybody else.
pub fn may_be_a_yubikey(failure: &UnlockFailure) -> Option<SharedString> {
    matches!(failure, UnlockFailure::WrongPassword { .. }).then(|| tr!("start.existing.yubikey"))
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
}

/// `has_sensor` says whether the Mac has Touch ID, and `is_locked` whether a
/// lock has come before this page. Then the page says so.
pub fn ready_page(start: &FirstStart, has_sensor: bool, is_locked: bool) -> Option<ReadyPage> {
    let page = match start.vault()? {
        Vault::New { file } => {
            let folders = start.folders();
            let vault = vault_name(file);
            ReadyPage {
                title: tr!("start.ready.made"),
                text: match (folders.way_to(file).0, start.place()) {
                    (Start::ICloudDrive, _) => tr!("start.ready.vault.icloud", vault = vault),
                    (_, Place::Folder(_)) => tr!(
                        "start.ready.vault.folder",
                        vault = vault,
                        folder = folder_of(file, folders)
                    ),
                    _ => tr!("start.ready.vault.mac", vault = vault),
                },
                strong: vault.into(),
                second: has_sensor.then(|| tr!("start.ready.touch_id_later")),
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
                (true, _) => tr!("start.ready.read_only"),
                (false, true) => tr!("start.ready.all_see_it"),
                (false, false) => tr!("start.ready.not_at_once"),
            }),
        },
    };
    Some(ReadyPage {
        second: match is_locked {
            true => Some(tr!("start.ready.locked")),
            false => page.second,
        },
        ..page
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
}

pub fn reach_page(shortcut: &Shortcut) -> ReachPage {
    match shortcut {
        Shortcut::NotSetUp => ReachPage {
            said: tr!("start.reach.not_set_up"),
            works_everywhere: None,
        },
        Shortcut::Ready { worked: true, .. } => ReachPage {
            said: tr!("start.reach.worked"),
            works_everywhere: Some(tr!("start.reach.works_everywhere")),
        },
        Shortcut::Ready { held, key, .. } => ReachPage {
            said: tr!("start.reach.try_it", held = in_a_row(held), key = key),
            works_everywhere: None,
        },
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

/// The one hint next to the first entry of a new vault.
pub fn first_entry_hint(shortcut: &Shortcut) -> SharedString {
    match shortcut {
        Shortcut::Ready { signs, .. } => tr!("start.first_entry.saved", keys = signs),
        Shortcut::NotSetUp => tr!("start.first_entry.saved_without_shortcut"),
    }
}

#[cfg(test)]
mod tests;
