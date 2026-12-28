//! What the lock screen of the main window shows for the vault it guards.
//!
//! The screen has one sentence, one button and a quiet second way, and this
//! module decides which. [`Facts`] is what the app and the screen know,
//! [`Facts::stage`] what follows from it. Nothing here draws or starts
//! anything, so the rules can be read in the tests:
//!
//! - The one copper button is the way that works right now: Touch ID, the
//!   Mac password when Touch ID cannot be reached and the setting allows it,
//!   and otherwise the master password. Its label says which, and never
//!   "Touch ID" when macOS will ask for a password.
//! - Without either of the first two, the password field is there at once.
//!   With one of them it waits behind the second way, until it is asked for,
//!   holds focus or text, or something typed into it went wrong.
//! - Below the field stands one quiet button: the other way in, or, on a
//!   vault without one, the one that asks for a key file. That one is there as
//!   well once somebody has said something about a key file. A key file that goes
//!   with the password is named there, with the way to another one and the way
//!   without it ([`KeyFile`]). Its path is never typed.
//! - When no password and no finger can open the vault, because its file is
//!   gone or FerrisPass does not read it, there is neither a field nor a way
//!   in, only the button that chooses another vault. A vault that waits in
//!   memory with its changes is not one of them: it opens from there. When
//!   its file is not to be found, the screen says both ([`Ask::note`]).
//! - A vault that takes long to unlock is asked about first. Every button
//!   that unlocks it then says that it allows it as well. The question comes
//!   up by itself, so a key pressed before anyone could read it is no answer
//!   ([`CostOnScreen`]).
//! - What went wrong is one sentence of the catalogue, chosen here from the
//!   typed failure. No text of macOS or of a library reaches the screen.
//! - Ferris answers the same failure with a picture, see [`Figure`]. He is not
//!   there while changes of the vault are only in memory, nor beside the word
//!   that something typed into an entry is lost.

use std::path::{Component, Path};
use std::time::{Duration, Instant};

use gpui::SharedString;

use crate::app::unlock::failure::UnlockFailure;
use crate::biometric::BiometricError;
use crate::i18n::{self, fmt};
use crate::keepass::limits::{Argon2Variant, KdfCost, LimitExceeded};
use crate::ui::ds::components::Snag;
use crate::ui::vm::panel::{display_untrusted, vault_name};
use crate::ui::vm::readable::looks_like;
use crate::{tp, tr};

/// From this wrong password on, the screen says that nobody can look the
/// master password up.
pub const WRONG_PASSWORDS_BEFORE_HINT: u32 = 3;

/// How long a cost question stands on the screen before a key answers it.
pub const COST_READ_AFTER: Duration = Duration::from_secs(1);

/// A way to unlock the vault.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    TouchId,
    /// The password of the macOS account, in the dialog macOS shows when
    /// Touch ID cannot be reached.
    MacPassword,
    MasterPassword,
}

/// Touch ID on this Mac.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sensor {
    Ready,
    /// The Mac has it, and it cannot be reached: the lid is closed.
    OutOfReach,
    Missing,
}

/// What is under way on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    /// Nothing: the screen waits for the person.
    Idle,
    /// macOS shows its dialog.
    Confirm,
    /// The vault's file is being decrypted.
    Opening,
}

/// Everything the screen depends on.
#[derive(Clone, Debug)]
pub struct Facts {
    pub progress: Progress,
    /// The vault's file is not where it was.
    pub file_missing: bool,
    /// Whether the vault's master password is stored for Touch ID.
    pub enrolled: bool,
    /// The vault was made on this Mac, and its password was not typed often
    /// enough yet to be known by heart.
    pub password_is_new: bool,
    pub sensor: Sensor,
    /// Whether the settings let macOS ask for the Mac password instead.
    pub mac_password_allowed: bool,
    pub cost: Option<KdfCost>,
    pub failure: Option<UnlockFailure>,
    pub touch_id_failure: Option<BiometricError>,
    /// What became of something else that was done here, such as a file that
    /// is no vault. It comes before what the last try said, and is no part of
    /// that: nothing typed is wrong.
    pub answer: Option<SharedString>,
    /// Touch ID gave a password that no longer fits since the screen came
    /// up. Asking for it again gives the same one.
    pub saved_password_outdated: bool,
    /// The name of the vault, as the screen shows it.
    pub vault: SharedString,
    /// How many wrong passwords were typed since the screen came up.
    pub wrong_passwords: u32,
    /// The password field was asked for, has focus or holds text.
    pub password_wanted: bool,
    /// A key file goes with the password: somebody chose it, Touch ID uses
    /// it, or it lies next to the vault.
    pub key_file_known: bool,
    /// Somebody said on this visit which one it is, or that there is none.
    pub key_file_said: bool,
    pub password_focused: bool,
    pub caps_lock: bool,
    /// macOS did not shield the password field from other programs.
    pub shield_refused: bool,
    /// The vault waits in memory with changes that are in no file.
    pub holds_changes: bool,
    /// An entry of it waits, sealed, with what somebody typed before the lock.
    pub draft_waits: bool,
    /// Somebody has been told that one is lost, or that quitting loses it.
    pub loses_a_draft: bool,
}

/// What Ferris does above the title, here and on the locked panel. The sentences
/// say all of it without him, and where he may stand is in
/// `ui::ds::components::ferris`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Figure {
    /// Also below what is a question or has nothing to do with him.
    Asleep,
    /// The typed password does not fit.
    SaysNo,
    /// The file is what does not open.
    Beside(Snag),
    /// Nowhere, and his place is empty: something can still be lost here.
    Away,
}

impl Figure {
    /// Before anybody has tried to open anything. `can_be_lost`: something
    /// waits in memory with changes that are in no file, or somebody reads that
    /// something is lost.
    pub fn at_rest(can_be_lost: bool, file_missing: bool) -> Self {
        match (can_be_lost, file_missing) {
            (true, _) => Self::Away,
            (false, true) => Self::Beside(Snag::Nothing),
            (false, false) => Self::Asleep,
        }
    }
}

/// What the screen shows below the vault's name.
#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    /// macOS asks for this, and the screen offers nothing.
    Confirm(Way),
    Opening,
    /// Nothing the person types or touches opens this vault. All there is to
    /// do is choose another.
    Unusable {
        why: SharedString,
        /// What went wrong with something else on the screen.
        error: Option<SharedString>,
    },
    Ask(Ask),
}

/// The screen while it waits.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    /// The way of the one copper button.
    pub way: Way,
    /// The other way, as a quiet button.
    pub second: Option<Way>,
    /// Shown next to the password field only.
    pub password: Option<PasswordField>,
    pub cost: Option<CostQuestion>,
    /// Why the button offers the Mac password or the master password on a
    /// Mac that has Touch ID and a vault that uses it. It explains and asks
    /// for nothing, so it gives way to an error and to a cost question.
    pub sensor_out_of_reach: bool,
    /// What went wrong, next to the button or the field.
    pub error: Option<SharedString>,
    /// Something to know before the next try, although no try went wrong:
    /// that the changes were saved meanwhile, that they are still here and the
    /// file is not, or that an entry waits. Only one of them, in this order. It
    /// stands where the error would, and gives way to one.
    pub note: Option<SharedString>,
}

/// The password field and what stands below it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PasswordField {
    /// The error is about the password: the field's edge shows it too.
    pub wrong: bool,
    /// The error is about the key file: it stands below the name of that, and
    /// this field shows nothing of it.
    pub key_file_wrong: bool,
    pub caps_lock: bool,
    /// Other programs could read what is typed here.
    pub others_can_read: bool,
    /// Several wrong passwords in a row, and the last answer is about one.
    pub written_down: bool,
    /// The same, for the sentence of [`PasswordField::maybe_damaged`].
    maybe_damaged: Option<WithKeyFile>,
    pub key_file: KeyFile,
    /// The switch that stores the password for Touch ID.
    pub offers_touch_id: bool,
}

/// Whether a key file was part of the last try.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WithKeyFile(bool);

impl PasswordField {
    /// That the file may be damaged, for somebody who is sure of what they
    /// typed.
    pub fn maybe_damaged(&self) -> Option<SharedString> {
        self.maybe_damaged.map(|WithKeyFile(both)| match both {
            true => tr!("lock.maybe_damaged_with_key_file"),
            false => tr!("lock.maybe_damaged"),
        })
    }
}

/// How the key file shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyFile {
    /// Not at all: the one quiet button is another way in, and nobody has said
    /// anything about a key file on this visit. A vault that opened with Touch
    /// ID and no key file needs none. Whoever has said that it goes without one
    /// may have been wrong, and has to find the way back.
    Hidden,
    /// As a quiet button that asks macOS for one.
    Offered,
    /// By its name, with one button for another one and one for none.
    Named,
}

/// A vault that takes longer to unlock than FerrisPass accepts on its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CostQuestion {
    pub sentence: SharedString,
    /// Why it takes so long, and that a change asks again.
    pub exact: SharedString,
    /// The four values that are remembered.
    pub settings: SharedString,
}

/// How long a cost question has been on the screen, for the keys that answer
/// it.
///
/// The question comes up as soon as the vault's file has been read, which can
/// be in the middle of a password. The Return at its end is about the
/// password and not about a question nobody has read, so it allows nothing,
/// and the question stays. A click needs no such rule: the question takes the
/// place of the button, so a click that was meant for the old one misses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CostOnScreen {
    cost: KdfCost,
    since: Instant,
    /// It came up over a password that was being typed, and no key has been
    /// turned away since.
    over_typing: bool,
}

impl CostOnScreen {
    /// What `before` becomes when `cost` is what the screen asks about now.
    /// `typing`: whether something stands in the password field.
    pub fn next(
        before: Option<Self>,
        cost: Option<KdfCost>,
        typing: bool,
        now: Instant,
    ) -> Option<Self> {
        let cost = cost?;
        Some(before.filter(|before| before.cost == cost).unwrap_or(Self {
            cost,
            since: now,
            over_typing: typing,
        }))
    }

    /// The window was in the background, where nobody read the question.
    pub fn back_in_front(&mut self, now: Instant) {
        self.since = now;
    }

    /// Whether a key pressed now answers the question. `in_field`: the caret
    /// is in a field, so that the key may belong to what was typed there. One
    /// that is turned away begins the second anew, which also turns away its
    /// repetitions while it is held.
    pub fn takes_key(&mut self, in_field: bool, now: Instant) -> bool {
        let read = now.saturating_duration_since(self.since) >= COST_READ_AFTER;
        if read && !(in_field && self.over_typing) {
            return true;
        }
        self.since = now;
        self.over_typing = false;
        false
    }
}

impl Facts {
    /// The way that works right now without typing the master password, or
    /// the master password.
    fn way(&self) -> Way {
        match (self.enrolled && !self.saved_password_outdated, self.sensor) {
            (true, Sensor::Ready) => Way::TouchId,
            (true, _) if self.mac_password_allowed => Way::MacPassword,
            _ => Way::MasterPassword,
        }
    }

    pub fn stage(&self) -> Stage {
        let way = self.way();
        match self.progress {
            Progress::Confirm => {
                return Stage::Confirm(match way {
                    // The settings changed under the dialog; it is still
                    // one of macOS.
                    Way::MasterPassword => Way::MacPassword,
                    way => way,
                });
            }
            Progress::Opening => return Stage::Opening,
            Progress::Idle => {}
        }
        let answer = self.answer.clone();
        let answers = answer.is_some();
        if let Some(why) = self.unusable() {
            return Stage::Unusable { why, error: answer };
        }

        let about_password = self.failure.is_some_and(is_about_the_password);
        let about_key_file = self.failure == Some(UnlockFailure::KeyFile);
        // A key file that is only known does not bring up the field: Touch ID
        // uses it without that.
        let password =
            way == Way::MasterPassword || self.password_wanted || about_password || about_key_file;
        // The last thing that was pressed comes first.
        let error = answer.or_else(|| match (&self.failure, &self.touch_id_failure) {
            // Touch ID was asked while something stood in a field, so the
            // field is still there.
            (Some(UnlockFailure::FileMissing), _) if self.file_missing => {
                Some(self.file_missing_sentence())
            }
            // The vault opens from memory, so no file can be damaged.
            (Some(UnlockFailure::WrongPassword { key_file }), _) if self.holds_changes => {
                Some(match key_file {
                    false => tr!("vault_settings.touch_id.wrong"),
                    true => tr!("lock.error.with_key_file"),
                })
            }
            (Some(failure), _) => failure_sentence(*failure),
            (None, Some(failure)) => touch_id_sentence(failure),
            (None, None) => None,
        });
        let several_wrong = match self.failure {
            Some(UnlockFailure::WrongPassword { key_file }) => (!answers
                && self.wrong_passwords >= WRONG_PASSWORDS_BEFORE_HINT)
                .then_some(WithKeyFile(key_file)),
            _ => None,
        };
        let note = match self.failure {
            _ if error.is_some() => None,
            Some(UnlockFailure::SavedMeanwhile) => Some(tr!("lock.saved_meanwhile")),
            _ if self.holds_changes && self.file_missing => Some(tr!("lock.changes_without_file")),
            _ => self.draft_waits.then(|| tr!("lock.draft_waits")),
        };
        let second = match (password, way) {
            (true, Way::MasterPassword) => None,
            (true, way) => Some(way),
            (false, _) => Some(Way::MasterPassword),
        };
        Stage::Ask(Ask {
            way: if password { Way::MasterPassword } else { way },
            second,
            password: password.then(|| PasswordField {
                wrong: about_password && !answers,
                key_file_wrong: about_key_file && !answers,
                caps_lock: self.caps_lock && self.password_focused,
                others_can_read: self.shield_refused && self.password_focused,
                written_down: several_wrong.is_some(),
                // One with changes that are in no file opens from memory.
                maybe_damaged: several_wrong.filter(|_| !self.holds_changes),
                key_file: if self.key_file_known {
                    KeyFile::Named
                } else if second.is_some() && !about_key_file && !self.key_file_said {
                    KeyFile::Hidden
                } else {
                    KeyFile::Offered
                },
                offers_touch_id: !self.enrolled
                    && !self.password_is_new
                    && self.sensor != Sensor::Missing,
            }),
            sensor_out_of_reach: self.enrolled
                && self.sensor == Sensor::OutOfReach
                && error.is_none()
                && note.is_none()
                && self.cost.is_none(),
            cost: self.cost.as_ref().map(cost_question),
            error,
            note,
        })
    }

    /// Whether nothing is wrong but that the file is not in its place. It can
    /// be back at any time, so the screen offers to look again.
    pub fn waits_for_the_file(&self) -> bool {
        let about_the_vault = (self.failure).is_some_and(|failure| failure.is_about_the_vault());
        self.progress == Progress::Idle && !about_the_vault && self.unusable().is_some()
    }

    /// Why this vault cannot be opened, whatever is typed or touched.
    fn unusable(&self) -> Option<SharedString> {
        // It opens from memory, whatever became of its file.
        if self.holds_changes {
            return None;
        }
        if let Some(failure) = self.failure.filter(|failure| failure.is_about_the_vault()) {
            return failure_sentence(failure);
        }
        // Never a field away from under someone who types into it: sending it
        // finds out about the file as well.
        (self.file_missing && !self.password_wanted).then(|| self.file_missing_sentence())
    }

    /// The picture for what [`Facts::stage`] says, by the same order: what makes
    /// the vault unusable, then an answer to something else, then the last try.
    pub fn figure(&self) -> Figure {
        use UnlockFailure as Failure;
        let waits = self.progress == Progress::Idle;
        let about_the_vault = (self.failure).filter(|failure| failure.is_about_the_vault());
        // An entry that waits is no reason: it comes back with the vault, and
        // nobody has to do anything about it.
        let can_be_lost =
            self.holds_changes || self.loses_a_draft || self.failure == Some(Failure::OnlyTheFile);
        let at_rest = Figure::at_rest(can_be_lost, self.waits_for_the_file());
        if !waits || at_rest != Figure::Asleep {
            return at_rest;
        }
        let last_try = self.failure.filter(|_| self.answer.is_none());
        let Some(failure) = about_the_vault.or(last_try) else {
            return at_rest;
        };
        match failure {
            Failure::WrongPassword { .. } => Figure::SaysNo,
            Failure::FileMissing if self.file_missing => Figure::Beside(Snag::Nothing),
            Failure::NotAllowed | Failure::KeyFile => Figure::Beside(Snag::NoAccess),
            Failure::Incomplete
            | Failure::Damaged
            | Failure::Format
            | Failure::NotAVault
            | Failure::Unreadable
            | Failure::Limit(_) => Figure::Beside(Snag::Shut),
            Failure::NothingEntered
            | Failure::SavedPassword
            | Failure::SavedMeanwhile
            | Failure::CostQuestion
            | Failure::FileMissing => Figure::Asleep,
            Failure::OnlyTheFile => Figure::Away,
        }
    }

    fn file_missing_sentence(&self) -> SharedString {
        tr!("lock.error.file_missing", vault = &self.vault)
    }
}

/// Whether `failure` is about the password, rather than about the key file or
/// the vault's file. One that may be about either of the first two counts:
/// both have to be typed again.
fn is_about_the_password(failure: UnlockFailure) -> bool {
    matches!(
        failure,
        UnlockFailure::NothingEntered
            | UnlockFailure::WrongPassword { .. }
            | UnlockFailure::SavedPassword
            | UnlockFailure::OnlyTheFile
    )
}

/// What went wrong, or `None` when the screen already asks about it.
fn failure_sentence(failure: UnlockFailure) -> Option<SharedString> {
    Some(match failure {
        UnlockFailure::NothingEntered => tr!("lock.error.nothing_entered"),
        UnlockFailure::WrongPassword { key_file: false } => tr!("msg.wrong_master_password"),
        UnlockFailure::WrongPassword { key_file: true } => tr!("lock.error.with_key_file"),
        UnlockFailure::SavedPassword => tr!("lock.error.saved_password"),
        UnlockFailure::OnlyTheFile => tr!("lock.error.only_the_file"),
        UnlockFailure::KeyFile => tr!("lock.error.key_file"),
        UnlockFailure::NotAllowed => tr!("lock.error.not_allowed"),
        UnlockFailure::Incomplete => tr!("msg.file_incomplete"),
        UnlockFailure::Damaged => tr!("lock.error.damaged"),
        UnlockFailure::Format => tr!("lock.error.format"),
        UnlockFailure::NotAVault => tr!("lock.error.not_a_vault"),
        UnlockFailure::Unreadable => tr!("lock.error.unreadable"),
        UnlockFailure::Limit(limit) => match limit {
            LimitExceeded::Memory => tr!("lock.error.memory", limit = "1 GB"),
            LimitExceeded::FileSize => tr!("lock.error.too_large", limit = "250 MB"),
            LimitExceeded::Work
            | LimitExceeded::Iterations
            | LimitExceeded::Lanes
            | LimitExceeded::AesRounds => tr!("lock.error.too_long"),
            LimitExceeded::Contents => tr!("lock.error.too_much"),
            LimitExceeded::Depth => tr!("lock.error.too_deep"),
        },
        // The question is on the screen. A file that was missing is back, or
        // the screen would have said so before it came to this. Changes that
        // were saved are no error, and [`Ask::note`] says so.
        UnlockFailure::CostQuestion
        | UnlockFailure::FileMissing
        | UnlockFailure::SavedMeanwhile => return None,
    })
}

/// Cancelling is an answer and an interruption none; neither is an error.
fn touch_id_sentence(failure: &BiometricError) -> Option<SharedString> {
    Some(match failure {
        BiometricError::UserCancelled | BiometricError::Interrupted => return None,
        BiometricError::AuthFailed => tr!("lock.error.not_recognized"),
        BiometricError::Invalidated | BiometricError::NotFound => {
            tr!("lock.error.touch_id_gone")
        }
        // The text of the error is for the log.
        BiometricError::Unsupported | BiometricError::Backend(_) => {
            tr!("lock.error.touch_id_failed")
        }
    })
}

fn cost_question(cost: &KdfCost) -> CostQuestion {
    CostQuestion {
        // Past a minute the exact figure is noise.
        sentence: match cost.estimated_seconds() {
            seconds @ ..60 => tp!("lock.cost.seconds", seconds as usize),
            _ => tr!("lock.cost.long"),
        },
        exact: tr!("lock.cost.exact"),
        settings: cost_settings(cost),
    }
}

/// The settings a cost comes from, in the words of the trade.
pub fn cost_settings(cost: &KdfCost) -> SharedString {
    let variant = match cost.variant {
        Argon2Variant::Argon2d => "Argon2d",
        Argon2Variant::Argon2id => "Argon2id",
    };
    tr!(
        "lock.tech.settings",
        variant = variant,
        memory = memory(cost.memory, i18n::current_language()),
        iterations = tp!("lock.tech.iterations", cost.iterations as usize),
        threads = tp!("lock.tech.threads", cost.parallelism as usize),
    )
}

/// Exact, because exactly this is allowed: whole MiB when it is one, as
/// every setting KeePassXC offers is, else KiB or bytes.
fn memory(bytes: u64, language: i18n::Language) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = 1024 * KIB;
    let (count, unit) = if bytes.is_multiple_of(MIB) {
        (bytes / MIB, "MiB")
    } else if bytes.is_multiple_of(KIB) {
        (bytes / KIB, "KiB")
    } else {
        (bytes, "B")
    };
    format!("{} {unit}", fmt::integer(count, language))
}

/// What the screen says over the name of the vault. FerrisPass itself is only
/// locked while no other vault is unlocked.
pub fn title(another_is_unlocked: bool) -> SharedString {
    if another_is_unlocked {
        tr!("lock.title_of_one")
    } else {
        tr!("lock.title")
    }
}

/// The name of the vault at `path` as the screen shows it. When one of the
/// `known` vaults in another folder has the same name, the folder stands next
/// to it: whoever types a password has to see which vault it is for. Large
/// and small letters make no difference, neither to most disks nor to
/// somebody who reads in a hurry.
pub fn shown_name<'a>(path: &Path, known: impl IntoIterator<Item = &'a Path>) -> SharedString {
    let name = vault_name(path);
    let folders = |path: &Path| -> Vec<String> {
        let folders = path.parent().into_iter().flat_map(Path::components);
        folders
            .filter(|folder| matches!(folder, Component::Normal(_)))
            .map(|folder| folder.as_os_str().to_string_lossy().into_owned())
            .collect()
    };
    let alike = |one: &str, other: &str| looks_like(one) == looks_like(other);
    let own = folders(path);
    // As many folders as it takes to tell it from every other one.
    let needed = known
        .into_iter()
        .filter(|other| *other != path && alike(&vault_name(other), &name))
        .map(|other| {
            let theirs = folders(other);
            let pairs = own.iter().rev().zip(theirs.iter().rev());
            pairs.take_while(|(own, theirs)| alike(own, theirs)).count() + 1
        })
        .max();
    let Some(needed) = needed.filter(|_| !own.is_empty()) else {
        return name;
    };
    let folder = own[own.len().saturating_sub(needed)..].join("/");
    tr!(
        "lock.vault_in_folder",
        vault = name,
        folder = display_untrusted(&folder)
    )
}

impl Way {
    /// The label of the button for this way. With a cost question on the
    /// screen the button is also the answer to it, and says so.
    pub fn button(self, allows_cost: bool) -> SharedString {
        match (self, allows_cost) {
            (Self::TouchId, false) => tr!("quick.locked.unlock_touch_id"),
            (Self::TouchId, true) => tr!("lock.cost.allow_touch_id"),
            (Self::MacPassword, false) => tr!("quick.locked.unlock_mac_password"),
            (Self::MacPassword, true) => tr!("lock.cost.allow_mac_password"),
            (Self::MasterPassword, false) => tr!("lock.unlock"),
            (Self::MasterPassword, true) => tr!("lock.cost.allow"),
        }
    }

    /// The label of the quiet button that offers this way next to another.
    pub fn second(self, allows_cost: bool) -> SharedString {
        match self {
            // It only brings up the field, so it allows nothing yet.
            Self::MasterPassword => tr!("lock.use_password"),
            way => way.button(allows_cost),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A vault with Touch ID set up, on a Mac whose sensor is in reach.
    pub(crate) fn facts() -> Facts {
        Facts {
            progress: Progress::Idle,
            file_missing: false,
            enrolled: true,
            password_is_new: false,
            sensor: Sensor::Ready,
            mac_password_allowed: true,
            cost: None,
            failure: None,
            touch_id_failure: None,
            answer: None,
            saved_password_outdated: false,
            vault: "Team".into(),
            wrong_passwords: 0,
            password_wanted: false,
            key_file_known: false,
            key_file_said: false,
            password_focused: false,
            caps_lock: false,
            shield_refused: false,
            holds_changes: false,
            draft_waits: false,
            loses_a_draft: false,
        }
    }

    pub(crate) fn ask(facts: &Facts) -> Ask {
        match facts.stage() {
            Stage::Ask(ask) => ask,
            stage => panic!("the screen waits, but shows {stage:?}"),
        }
    }

    fn field(facts: &Facts) -> PasswordField {
        ask(facts).password.expect("the password field")
    }

    const COST: KdfCost = KdfCost {
        variant: Argon2Variant::Argon2id,
        memory: 1024 * 1024 * 1024,
        iterations: 40,
        parallelism: 4,
    };

    #[test]
    fn a_key_answers_the_cost_question_once_it_has_stood_for_a_second() {
        let start = Instant::now();
        let after = |ms| start + Duration::from_millis(ms);
        let asked = || CostOnScreen::next(None, Some(COST), false, start).expect("a question");
        for in_field in [false, true] {
            assert!(!asked().takes_key(in_field, start));
            assert!(!asked().takes_key(in_field, after(999)));
            assert!(asked().takes_key(in_field, after(1_000)));
        }
        // One that came too early does not count towards the next, and
        // neither do its repetitions while the key is held.
        let mut held = asked();
        for ms in (900..5_000).step_by(90) {
            assert!(!held.takes_key(true, after(ms)), "held for {ms} ms");
        }
        assert!(held.takes_key(true, after(6_000)));
    }

    /// Someone types for as long as they like and does not look up.
    #[test]
    fn the_return_after_a_password_is_no_answer_to_a_question_that_came_up_meanwhile() {
        let start = Instant::now();
        let after = |ms| start + Duration::from_millis(ms);
        let asked = CostOnScreen::next(None, Some(COST), true, start).expect("a question");
        let mut typing = asked;
        assert!(!typing.takes_key(true, after(20_000)));
        assert!(!typing.takes_key(true, after(20_999)));
        assert!(typing.takes_key(true, after(22_000)), "the next one is");
        // Whoever went on to a button has seen what it says.
        let mut on_a_button = asked;
        assert!(on_a_button.takes_key(false, after(1_000)));
    }

    #[test]
    fn the_second_begins_with_the_question() {
        let start = Instant::now();
        let after = |ms| start + Duration::from_millis(ms);
        let first = CostOnScreen::next(None, Some(COST), false, start);
        let same = CostOnScreen::next(first, Some(COST), true, after(700));
        assert_eq!(same, first, "it is the same question");
        let other = KdfCost {
            iterations: 41,
            ..COST
        };
        let mut next = CostOnScreen::next(first, Some(other), false, after(700)).expect("another");
        assert!(!next.takes_key(false, after(1_100)), "another question");
        assert_eq!(CostOnScreen::next(first, None, false, after(700)), None);
        // Nobody read it while another window was in front.
        let mut behind = first.expect("a question");
        behind.back_in_front(after(9_000));
        assert!(!behind.takes_key(false, after(9_500)));
    }

    #[test]
    fn the_one_button_is_the_way_that_works_right_now() {
        // (enrolled, sensor, Mac password allowed) and the way in.
        for (enrolled, sensor, allowed, way) in [
            (true, Sensor::Ready, true, Way::TouchId),
            (true, Sensor::Ready, false, Way::TouchId),
            (true, Sensor::OutOfReach, true, Way::MacPassword),
            (true, Sensor::Missing, true, Way::MacPassword),
            (true, Sensor::OutOfReach, false, Way::MasterPassword),
            (true, Sensor::Missing, false, Way::MasterPassword),
            (false, Sensor::Ready, true, Way::MasterPassword),
            (false, Sensor::OutOfReach, true, Way::MasterPassword),
            (false, Sensor::Missing, false, Way::MasterPassword),
        ] {
            let ask = ask(&Facts {
                enrolled,
                sensor,
                mac_password_allowed: allowed,
                ..facts()
            });
            let case = format!("enrolled {enrolled}, {sensor:?}, allowed {allowed}");
            assert_eq!(ask.way, way, "{case}");
            if way == Way::MasterPassword {
                assert!(ask.password.is_some(), "the field at once: {case}");
                assert_eq!(ask.second, None, "{case}");
            } else {
                assert_eq!(ask.password, None, "one button, no field: {case}");
                assert_eq!(ask.second, Some(Way::MasterPassword), "{case}");
            }
        }
    }

    #[test]
    fn only_the_way_that_uses_touch_id_says_touch_id() {
        let touch_id = |label: SharedString| label.contains("Touch ID");
        for allows_cost in [false, true] {
            assert!(touch_id(Way::TouchId.button(allows_cost)));
            assert!(touch_id(Way::TouchId.second(allows_cost)));
            for way in [Way::MacPassword, Way::MasterPassword] {
                assert!(!touch_id(way.button(allows_cost)), "{way:?}");
                assert!(!touch_id(way.second(allows_cost)), "{way:?}");
            }
        }
    }

    #[test]
    fn the_password_field_takes_the_place_of_the_button_when_it_is_wanted() {
        for wanted in [
            Facts {
                password_wanted: true,
                ..facts()
            },
            Facts {
                failure: Some(UnlockFailure::SavedPassword),
                ..facts()
            },
        ] {
            let ask = ask(&wanted);
            assert_eq!(ask.way, Way::MasterPassword);
            assert!(ask.password.is_some());
            assert_eq!(ask.second, Some(Way::TouchId), "Touch ID stays in reach");
        }
        // The vault's file has a problem, and typing does not mend it.
        let unreadable = ask(&Facts {
            failure: Some(UnlockFailure::Unreadable),
            ..facts()
        });
        assert_eq!(unreadable.password, None);
        assert_eq!(unreadable.error, Some(tr!("lock.error.unreadable")));
    }

    #[test]
    fn a_known_key_file_is_named_next_to_the_password() {
        let known = Facts {
            key_file_known: true,
            ..facts()
        };
        assert_eq!(ask(&known).password, None, "Touch ID uses it by itself");
        let typed = Facts {
            password_wanted: true,
            ..known
        };
        for facts in [
            typed.clone(),
            Facts {
                failure: Some(UnlockFailure::KeyFile),
                ..typed
            },
        ] {
            assert_eq!(field(&facts).key_file, KeyFile::Named);
            assert_eq!(ask(&facts).second, Some(Way::TouchId), "both ways on");
        }
        // The one that failed is not known any more, and another one is the
        // way out.
        let unreadable = Facts {
            failure: Some(UnlockFailure::KeyFile),
            ..facts()
        };
        assert_eq!(field(&unreadable).key_file, KeyFile::Offered);
        assert_eq!(ask(&unreadable).second, Some(Way::TouchId));
    }

    /// One quiet button below the field while no key file is known: the other
    /// way in where there is one, the way with a key file where there is none.
    #[test]
    fn one_quiet_way_stands_below_the_field() {
        let typing = Facts {
            password_wanted: true,
            ..facts()
        };
        for (facts, second, key_file) in [
            (typing.clone(), Some(Way::TouchId), KeyFile::Hidden),
            (
                Facts {
                    sensor: Sensor::OutOfReach,
                    ..typing.clone()
                },
                Some(Way::MacPassword),
                KeyFile::Hidden,
            ),
            (
                Facts {
                    enrolled: false,
                    ..typing.clone()
                },
                None,
                KeyFile::Offered,
            ),
            (
                Facts {
                    sensor: Sensor::Missing,
                    mac_password_allowed: false,
                    ..typing
                },
                None,
                KeyFile::Offered,
            ),
        ] {
            assert_eq!(ask(&facts).second, second);
            assert_eq!(field(&facts).key_file, key_file);
        }
    }

    /// Whoever has said that it goes without a key file can choose one after
    /// all, beside the other way in and whatever went wrong since.
    #[test]
    fn the_way_to_a_key_file_stays_for_whoever_has_said_without() {
        for failure in [None, Some(UnlockFailure::WrongPassword { key_file: false })] {
            let facts = Facts {
                password_wanted: true,
                key_file_said: true,
                failure,
                ..facts()
            };
            assert_eq!(ask(&facts).second, Some(Way::TouchId));
            assert_eq!(field(&facts).key_file, KeyFile::Offered, "{failure:?}");
        }
    }

    /// Touch ID would give the same password again, so the master password
    /// is the way until the screen goes, whatever goes wrong next.
    #[test]
    fn a_saved_password_that_no_longer_fits_is_no_way_in() {
        for failure in [
            UnlockFailure::SavedPassword,
            UnlockFailure::WrongPassword { key_file: false },
            UnlockFailure::Unreadable,
        ] {
            for sensor in [Sensor::Ready, Sensor::OutOfReach] {
                let ask = ask(&Facts {
                    failure: Some(failure),
                    saved_password_outdated: true,
                    sensor,
                    ..facts()
                });
                assert_eq!(ask.way, Way::MasterPassword);
                assert_eq!(ask.second, None);
                let field = ask.password.expect("the field");
                assert_eq!(field.key_file, KeyFile::Offered);
                assert!(!field.offers_touch_id, "it can be forgotten first");
            }
        }
    }

    /// FerrisPass does not open such a file with any password, so the screen
    /// asks for none.
    #[test]
    fn a_vault_that_no_password_opens_leaves_one_thing_to_do() {
        for failure in [
            UnlockFailure::Format,
            UnlockFailure::NotAVault,
            UnlockFailure::Limit(LimitExceeded::Memory),
            UnlockFailure::Limit(LimitExceeded::FileSize),
            UnlockFailure::Limit(LimitExceeded::Work),
            UnlockFailure::Limit(LimitExceeded::Contents),
            UnlockFailure::Limit(LimitExceeded::Depth),
        ] {
            for enrolled in [true, false] {
                let unusable = Facts {
                    failure: Some(failure),
                    enrolled,
                    password_wanted: true,
                    key_file_known: true,
                    ..facts()
                };
                let why = failure_sentence(failure).expect("a sentence");
                assert_eq!(
                    unusable.stage(),
                    Stage::Unusable {
                        why: why.clone(),
                        error: None
                    },
                );
                let kept = Facts {
                    answer: Some(tr!("lock.error.touch_id_kept")),
                    ..unusable
                };
                let error = Some(tr!("lock.error.touch_id_kept"));
                assert_eq!(kept.stage(), Stage::Unusable { why, error });
            }
        }
        // The next attempt at these may go better.
        for failure in [
            UnlockFailure::Incomplete,
            UnlockFailure::Damaged,
            UnlockFailure::NotAllowed,
            UnlockFailure::Unreadable,
        ] {
            let again = ask(&Facts {
                failure: Some(failure),
                password_wanted: true,
                ..facts()
            });
            assert!(again.password.is_some(), "{failure:?}");
        }
    }

    #[test]
    fn a_dialog_of_macos_and_an_opening_vault_offer_nothing() {
        let confirm = |facts: Facts| {
            Facts {
                progress: Progress::Confirm,
                // None of this may bring a field or a button back.
                file_missing: true,
                password_wanted: true,
                cost: Some(COST),
                failure: Some(UnlockFailure::Unreadable),
                ..facts
            }
            .stage()
        };
        assert_eq!(confirm(facts()), Stage::Confirm(Way::TouchId));
        assert_eq!(
            confirm(Facts {
                sensor: Sensor::OutOfReach,
                ..facts()
            }),
            Stage::Confirm(Way::MacPassword)
        );
        assert_eq!(
            confirm(Facts {
                sensor: Sensor::OutOfReach,
                mac_password_allowed: false,
                ..facts()
            }),
            Stage::Confirm(Way::MacPassword),
            "the setting changed under the dialog"
        );
        assert_eq!(
            Facts {
                progress: Progress::Opening,
                file_missing: true,
                ..facts()
            }
            .stage(),
            Stage::Opening
        );
    }

    #[test]
    fn a_missing_file_leaves_one_thing_to_do() {
        for enrolled in [true, false] {
            let gone = Facts {
                file_missing: true,
                enrolled,
                ..facts()
            };
            let why = tr!("lock.error.file_missing", vault = "Team");
            let stage = Stage::Unusable {
                why: why.clone(),
                error: None,
            };
            assert_eq!(gone.stage(), stage);
            // Not away from under someone who types.
            let typing = Facts {
                password_wanted: true,
                ..gone
            };
            assert!(ask(&typing).password.is_some());
            // Touch ID was asked instead, and found no file.
            let asked = Facts {
                failure: Some(UnlockFailure::FileMissing),
                ..typing
            };
            assert_eq!(ask(&asked).error, Some(why));
            assert!(!field(&asked).wrong, "nothing typed is wrong");
        }
    }

    #[test]
    fn a_wrong_password_marks_the_field_and_the_third_adds_a_hint() {
        for typed in 1..=5 {
            let wrong = Facts {
                failure: Some(UnlockFailure::WrongPassword { key_file: false }),
                wrong_passwords: typed,
                ..facts()
            };
            assert_eq!(ask(&wrong).error, Some(tr!("msg.wrong_master_password")));
            assert!(field(&wrong).wrong);
            assert_eq!(
                field(&wrong).written_down,
                typed >= 3,
                "wrong {typed} times"
            );
            // A typing mistake does not frighten anybody, and a file that is
            // damaged is still spoken of.
            for key_file in [false, true] {
                let wrong = Facts {
                    failure: Some(UnlockFailure::WrongPassword { key_file }),
                    ..wrong.clone()
                };
                for language in i18n::Language::ALL {
                    i18n::shown_in::with(language, || {
                        let damaged = match language {
                            i18n::Language::English => "damaged",
                            i18n::Language::German => "beschädigt",
                        };
                        let says = ask(&wrong).error.expect("a sentence");
                        assert!(!says.contains(damaged), "{says}");
                        let hint = field(&wrong).maybe_damaged();
                        assert_eq!(hint.is_some(), typed >= 3, "{typed}");
                        assert!(hint.is_none_or(|hint| hint.contains(damaged)));
                    });
                }
                // It opens from memory, and its file has no part in that.
                let from_memory = Facts {
                    holds_changes: true,
                    ..wrong.clone()
                };
                assert_eq!(field(&from_memory).maybe_damaged(), None);
                // Neither hint stands below an answer to something else.
                let something_else = Facts {
                    answer: Some(tr!("lock.error.touch_id_kept")),
                    ..wrong
                };
                let below = field(&something_else);
                assert!(!below.written_down && below.maybe_damaged().is_none());
            }
        }
        // The hint is about the password, not about a file that is damaged.
        let other = Facts {
            failure: Some(UnlockFailure::Incomplete),
            wrong_passwords: 4,
            password_wanted: true,
            ..facts()
        };
        assert!(!field(&other).written_down && field(&other).maybe_damaged().is_none());
        assert!(!field(&other).wrong, "nothing typed is wrong");
        assert_eq!(ask(&other).error, Some(tr!("msg.file_incomplete")));
    }

    /// The sentence stands where the name of the key file is, and the edge of
    /// the password shows nothing.
    #[test]
    fn a_key_file_that_cannot_be_read_is_said_at_its_name() {
        let unreadable = Facts {
            failure: Some(UnlockFailure::KeyFile),
            key_file_known: true,
            ..facts()
        };
        assert_eq!(ask(&unreadable).error, Some(tr!("lock.error.key_file")));
        let shown = field(&unreadable);
        assert_eq!(shown.key_file, KeyFile::Named);
        assert!(shown.key_file_wrong && !shown.wrong);
        // It may be either of the two, and the password was typed last.
        let one_of_them = field(&Facts {
            failure: Some(UnlockFailure::WrongPassword { key_file: true }),
            ..facts()
        });
        assert!(one_of_them.wrong && !one_of_them.key_file_wrong);
        let kept = field(&Facts {
            answer: Some(tr!("lock.error.touch_id_kept")),
            ..unreadable
        });
        assert!(!kept.key_file_wrong, "the sentence is about Touch ID");
    }

    #[test]
    fn a_vault_with_the_name_of_another_shows_its_folder() {
        let work = Path::new("/Users/me/Clients/Work.kdbx");
        let shown = |others: &[&str]| shown_name(work, others.iter().map(Path::new));
        let name = SharedString::from("Work");
        assert_eq!(shown(&[]), name);
        for no_twin in [
            "/Users/me/Clients/Work.kdbx",
            "/Users/me/Private/Home.kdbx",
            "/Users/me/Private/work notes.kdbx",
        ] {
            assert_eq!(shown(&[no_twin]), name, "{no_twin}");
        }
        assert_eq!(shown(&["/Users/me/Work.kdbx"]), "Work in Clients");
        // As many folders as it takes.
        let twins = ["/Volumes/Share/Clients/Work.kdbx", "/Users/me/Work.kdbx"];
        assert_eq!(shown(&twins), "Work in me/Clients");
        let deeper = ["/Backup/Users/me/Clients/Work.kdbx"];
        assert_eq!(shown(&deeper), "Work in Users/me/Clients");
        // A folder's name is text from the disk like the file's.
        let turned = Path::new("/a/gro\u{202E}up/Work.kdbx");
        assert_eq!(shown_name(turned, [work]), "Work in group");
    }

    /// Most disks take "Work" and "work" for one name, and so does an eye in
    /// a hurry. A sign nobody sees makes no difference to any eye.
    #[test]
    fn a_name_that_looks_the_same_is_the_same() {
        let work = Path::new("/Users/me/Clients/Work.kdbx");
        let shown = |other: &str| shown_name(work, [Path::new(other)]);
        assert_eq!(shown("/Users/me/Private/work.kdbx"), "Work in Clients");
        assert_eq!(shown("/Users/you/CLIENTS/WORK.kdbx"), "Work in me/Clients");
        assert_eq!(
            shown("/Users/me/Private/Wo\u{200b}rk.kdbx"),
            "Work in Clients"
        );
        assert_eq!(
            shown("/Users/you/Cli\u{200b}ents/Work.kdbx"),
            "Work in me/Clients"
        );
    }

    #[test]
    fn a_cost_question_changes_every_label_that_allows_it() {
        let asked = Facts {
            cost: Some(COST),
            failure: Some(UnlockFailure::CostQuestion),
            ..facts()
        };
        let shown = ask(&asked);
        assert_eq!(shown.error, None, "a question is no error");
        let cost = shown.cost.expect("the question");
        let seconds = COST.estimated_seconds() as usize;
        assert_eq!(cost.sentence, tp!("lock.cost.seconds", seconds));
        for part in ["Argon2id", "MiB", "40", "4"] {
            assert!(cost.settings.contains(part), "{part} in {}", cost.settings);
        }
        for way in [Way::TouchId, Way::MacPassword, Way::MasterPassword] {
            assert_ne!(way.button(true), way.button(false), "{way:?}");
        }
        // This one brings up the field and allows nothing yet.
        assert_eq!(
            Way::MasterPassword.second(true),
            Way::MasterPassword.second(false)
        );
        let slow = Facts {
            cost: Some(KdfCost {
                iterations: 4000,
                ..COST
            }),
            ..facts()
        };
        assert_eq!(
            ask(&slow).cost.expect("the question").sentence,
            tr!("lock.cost.long")
        );
    }

    #[test]
    fn a_cost_that_is_allowed_is_named_exactly() {
        use i18n::Language;
        assert_eq!(memory(1024 * 1024 * 1024, Language::English), "1,024 MiB");
        assert_eq!(memory(1024 * 1024 * 1024, Language::German), "1.024 MiB");
        assert_eq!(memory(1024 * 1024 + 1024, Language::English), "1,025 KiB");
        assert_eq!(memory(1025, Language::English), "1,025 B");
        let settings = |iterations| {
            let cost = KdfCost { iterations, ..COST };
            cost_question(&cost).settings
        };
        assert!(settings(1).contains("1 iteration,"), "{}", settings(1));
        assert!(settings(4000).contains("4,000 iterations,"));
    }

    #[test]
    fn a_closed_lid_is_named_only_where_touch_id_is_set_up() {
        let out = |enrolled, sensor| {
            ask(&Facts {
                enrolled,
                sensor,
                ..facts()
            })
            .sensor_out_of_reach
        };
        assert!(out(true, Sensor::OutOfReach));
        assert!(!out(true, Sensor::Ready));
        assert!(!out(true, Sensor::Missing));
        assert!(!out(false, Sensor::OutOfReach));
        // What has to be read comes first.
        for busy in [
            Facts {
                cost: Some(COST),
                ..facts()
            },
            Facts {
                failure: Some(UnlockFailure::Unreadable),
                ..facts()
            },
        ] {
            let ask = ask(&Facts {
                sensor: Sensor::OutOfReach,
                ..busy
            });
            assert!(!ask.sensor_out_of_reach);
        }
    }

    /// The changes that waited behind the lock went into the file while the
    /// password was checked. That is good news, so the screen says it calmly.
    #[test]
    fn changes_that_were_saved_meanwhile_are_no_error() {
        let saved = Facts {
            failure: Some(UnlockFailure::SavedMeanwhile),
            sensor: Sensor::OutOfReach,
            ..facts()
        };
        for password_wanted in [false, true] {
            let ask = ask(&Facts {
                password_wanted,
                ..saved.clone()
            });
            assert_eq!(ask.note, Some(tr!("lock.saved_meanwhile")));
            assert_eq!(ask.error, None);
            assert!(!ask.sensor_out_of_reach, "one sentence at a time");
            assert!(!ask.password.is_some_and(|field| field.wrong));
        }
        let kept = ask(&Facts {
            answer: Some(tr!("lock.error.touch_id_kept")),
            ..saved.clone()
        });
        assert_eq!(kept.error, Some(tr!("lock.error.touch_id_kept")));
        assert_eq!(kept.note, None, "it gives way to an error");
        for failure in [None, Some(UnlockFailure::Unreadable)] {
            let other = ask(&Facts {
                failure,
                ..saved.clone()
            });
            assert_eq!(other.note, None);
        }
    }

    #[test]
    fn touch_id_is_offered_where_the_mac_has_it_and_the_vault_does_not_use_it() {
        let offered = |enrolled, sensor| {
            field(&Facts {
                enrolled,
                sensor,
                password_wanted: true,
                ..facts()
            })
            .offers_touch_id
        };
        assert!(offered(false, Sensor::Ready));
        assert!(offered(false, Sensor::OutOfReach));
        assert!(!offered(false, Sensor::Missing));
        assert!(!offered(true, Sensor::Ready));
        let new = Facts {
            enrolled: false,
            password_is_new: true,
            ..facts()
        };
        assert!(!field(&new).offers_touch_id, "first it has to be learned");
    }

    #[test]
    fn caps_lock_and_a_refused_shield_show_while_the_password_has_the_focus() {
        for (is_so, focused, shows) in [
            (true, true, true),
            (true, false, false),
            (false, true, false),
        ] {
            let facts = |caps_lock, shield_refused| Facts {
                caps_lock,
                shield_refused,
                password_focused: focused,
                password_wanted: true,
                ..facts()
            };
            let (caps, shield) = (field(&facts(is_so, false)), field(&facts(false, is_so)));
            assert_eq!((caps.caps_lock, caps.others_can_read), (shows, false));
            assert_eq!((shield.caps_lock, shield.others_can_read), (false, shows));
        }
    }

    #[test]
    fn what_touch_id_answered_is_a_sentence_and_never_a_text_of_macos() {
        const TECHNICAL: &str = "errSecInteractionNotAllowed -25308";
        let said = |failure| {
            ask(&Facts {
                touch_id_failure: Some(failure),
                ..facts()
            })
            .error
        };
        assert_eq!(said(BiometricError::UserCancelled), None);
        assert_eq!(said(BiometricError::Interrupted), None);
        assert_eq!(
            said(BiometricError::AuthFailed),
            Some(tr!("lock.error.not_recognized"))
        );
        for gone in [BiometricError::Invalidated, BiometricError::NotFound] {
            assert_eq!(said(gone), Some(tr!("lock.error.touch_id_gone")));
        }
        assert_eq!(
            said(BiometricError::Backend(TECHNICAL.into())),
            Some(tr!("lock.error.touch_id_failed"))
        );
    }

    #[test]
    fn a_password_that_stays_in_the_keychain_is_said_first() {
        let kept = Facts {
            answer: Some(tr!("lock.error.touch_id_kept")),
            failure: Some(UnlockFailure::WrongPassword { key_file: false }),
            ..facts()
        };
        assert_eq!(ask(&kept).error, Some(tr!("lock.error.touch_id_kept")));
        assert!(!field(&kept).wrong, "nothing typed is wrong");
    }

    #[test]
    fn every_failure_has_a_sentence_of_its_own_or_a_place_on_the_screen() {
        use std::collections::HashSet;
        let limits = [
            LimitExceeded::Memory,
            LimitExceeded::FileSize,
            LimitExceeded::Work,
            LimitExceeded::Contents,
            LimitExceeded::Depth,
        ];
        let failures = [
            UnlockFailure::NothingEntered,
            UnlockFailure::WrongPassword { key_file: false },
            UnlockFailure::WrongPassword { key_file: true },
            UnlockFailure::SavedPassword,
            UnlockFailure::OnlyTheFile,
            UnlockFailure::KeyFile,
            UnlockFailure::NotAllowed,
            UnlockFailure::Incomplete,
            UnlockFailure::Damaged,
            UnlockFailure::Format,
            UnlockFailure::NotAVault,
            UnlockFailure::Unreadable,
        ]
        .into_iter()
        .chain(limits.map(UnlockFailure::Limit));
        let mut sentences = HashSet::new();
        for failure in failures {
            let sentence = failure_sentence(failure).expect("a sentence");
            assert!(!sentence.is_empty());
            assert!(sentences.insert(sentence), "{failure:?} reads like another");
        }
        // These two show as the question and as the screen of its own.
        assert_eq!(failure_sentence(UnlockFailure::CostQuestion), None);
        assert_eq!(failure_sentence(UnlockFailure::FileMissing), None);
    }

    /// The picture goes with the sentence: one for the password, one for a file
    /// that is gone, one for one that may not be read, and one for all that do
    /// not open. A question and a hint leave him asleep.
    #[test]
    fn ferris_answers_what_the_sentence_says() {
        use UnlockFailure as Failure;
        let says = |failure| {
            let facts = Facts {
                failure: Some(failure),
                file_missing: failure == Failure::FileMissing,
                ..facts()
            };
            facts.figure()
        };
        for key_file in [false, true] {
            assert_eq!(says(Failure::WrongPassword { key_file }), Figure::SaysNo);
        }
        for shut in [
            Failure::Incomplete,
            Failure::Damaged,
            Failure::Format,
            Failure::NotAVault,
            Failure::Unreadable,
            Failure::Limit(LimitExceeded::Memory),
        ] {
            assert_eq!(says(shut), Figure::Beside(Snag::Shut), "{shut:?}");
        }
        for not_yours in [Failure::NotAllowed, Failure::KeyFile] {
            assert_eq!(says(not_yours), Figure::Beside(Snag::NoAccess));
        }
        assert_eq!(says(Failure::FileMissing), Figure::Beside(Snag::Nothing));
        for asks in [
            Failure::NothingEntered,
            Failure::SavedPassword,
            Failure::SavedMeanwhile,
            Failure::CostQuestion,
        ] {
            assert_eq!(says(asks), Figure::Asleep, "{asks:?}");
        }

        // Nobody has tried yet, and the file is gone; or it was, and is back.
        let gone = Facts {
            file_missing: true,
            ..facts()
        };
        assert_eq!(gone.figure(), Figure::Beside(Snag::Nothing));
        let is_back = Facts {
            failure: Some(Failure::FileMissing),
            ..facts()
        };
        assert_eq!(is_back.figure(), Figure::Asleep);
        // What somebody does next is another matter, and so is what is said
        // about something else.
        let wrong = || Facts {
            failure: Some(Failure::WrongPassword { key_file: false }),
            ..facts()
        };
        for progress in [Progress::Confirm, Progress::Opening] {
            let tries_again = Facts {
                progress,
                ..wrong()
            };
            assert_eq!(tries_again.figure(), Figure::Asleep);
        }
        // An answer takes the sentence of the last try away, and its picture
        // with it. Only a file that opens for nobody is still spoken of.
        for (failure, figure) in [
            (Failure::WrongPassword { key_file: false }, Figure::Asleep),
            (Failure::NotAllowed, Figure::Asleep),
            (Failure::KeyFile, Figure::Asleep),
            (Failure::Damaged, Figure::Asleep),
            (Failure::Unreadable, Figure::Asleep),
            (Failure::NotAVault, Figure::Beside(Snag::Shut)),
        ] {
            let something_else = Facts {
                failure: Some(failure),
                answer: Some(tr!("lock.error.touch_id_kept")),
                ..facts()
            };
            assert_eq!(something_else.figure(), figure, "{failure:?}");
        }
    }

    /// A file that has gone since the last try is what the screen speaks of, and
    /// nothing of him tells that somebody typed a wrong password before.
    #[test]
    fn a_file_that_is_gone_now_takes_the_picture_of_the_last_try() {
        use UnlockFailure as Failure;
        for failure in [
            Failure::NothingEntered,
            Failure::WrongPassword { key_file: false },
            Failure::WrongPassword { key_file: true },
            Failure::SavedPassword,
            Failure::SavedMeanwhile,
            Failure::CostQuestion,
            Failure::FileMissing,
            Failure::KeyFile,
            Failure::NotAllowed,
            Failure::Damaged,
        ] {
            let gone = Facts {
                failure: Some(failure),
                file_missing: true,
                ..facts()
            };
            let why = tr!("lock.error.file_missing", vault = "Team");
            assert_eq!(
                gone.stage(),
                Stage::Unusable { why, error: None },
                "{failure:?}"
            );
            assert_eq!(gone.figure(), Figure::Beside(Snag::Nothing), "{failure:?}");
        }
        // While somebody types, the page still says what became of the try.
        let typing = Facts {
            failure: Some(Failure::WrongPassword { key_file: false }),
            file_missing: true,
            password_wanted: true,
            ..facts()
        };
        assert_eq!(typing.figure(), Figure::SaysNo);
        let found_none = Facts {
            failure: Some(Failure::FileMissing),
            ..typing
        };
        assert!(ask(&found_none).error.is_some());
        assert_eq!(found_none.figure(), Figure::Beside(Snag::Nothing));
    }

    /// Changes that are in no file can be lost, so he is not there, whatever
    /// else goes wrong or well.
    #[test]
    fn ferris_stays_away_while_changes_are_only_in_memory() {
        use UnlockFailure as Failure;
        for failure in [
            None,
            Some(Failure::WrongPassword { key_file: false }),
            Some(Failure::OnlyTheFile),
            Some(Failure::Damaged),
            Some(Failure::FileMissing),
        ] {
            for progress in [Progress::Idle, Progress::Confirm, Progress::Opening] {
                let holds = Facts {
                    holds_changes: true,
                    file_missing: true,
                    progress,
                    failure,
                    ..facts()
                };
                assert_eq!(holds.figure(), Figure::Away, "{failure:?}, {progress:?}");
            }
        }
        let only_the_file = Facts {
            failure: Some(Failure::OnlyTheFile),
            ..facts()
        };
        assert_eq!(only_the_file.figure(), Figure::Away);
    }

    /// The vault opens from memory, so the field and Touch ID stay, whatever
    /// is wrong with the file. That it is gone is a hint, and an error of the
    /// person comes before it.
    #[test]
    fn a_vault_with_unsaved_changes_opens_without_its_file() {
        for failure in [
            None,
            Some(UnlockFailure::FileMissing),
            Some(UnlockFailure::NotAVault),
            Some(UnlockFailure::Format),
        ] {
            for file_missing in [false, true] {
                let holds = Facts {
                    holds_changes: true,
                    file_missing,
                    failure,
                    ..facts()
                };
                let by_finger = ask(&holds);
                assert_eq!(by_finger.way, Way::TouchId, "{failure:?}");
                let typed = ask(&Facts {
                    enrolled: false,
                    ..holds
                });
                assert!(typed.password.is_some(), "{failure:?}");
            }
        }
        let gone = Facts {
            holds_changes: true,
            file_missing: true,
            sensor: Sensor::OutOfReach,
            ..facts()
        };
        let calm = ask(&gone);
        assert_eq!(calm.note, Some(tr!("lock.changes_without_file")));
        // Only its disk may be away.
        for (language, missing) in [
            (i18n::Language::English, "can’t be found"),
            (i18n::Language::German, "ist nicht zu finden"),
        ] {
            i18n::shown_in::with(language, || {
                let says = tr!("lock.changes_without_file");
                assert!(says.contains(missing), "{says}");
            });
        }
        assert_eq!(calm.error, None);
        assert!(!calm.sensor_out_of_reach, "one sentence at a time");
        // Nobody is told that a file may be damaged which nobody has read.
        for (key_file, says) in [
            (false, tr!("vault_settings.touch_id.wrong")),
            (true, tr!("lock.error.with_key_file")),
        ] {
            let wrong = ask(&Facts {
                failure: Some(UnlockFailure::WrongPassword { key_file }),
                ..gone.clone()
            });
            assert_eq!(wrong.error, Some(says));
            assert_eq!(wrong.note, None);
            assert!(wrong.password.is_some_and(|field| field.wrong));
        }
        let saved = ask(&Facts {
            failure: Some(UnlockFailure::SavedMeanwhile),
            ..gone.clone()
        });
        assert_eq!(saved.note, Some(tr!("lock.saved_meanwhile")));
        let is_there = ask(&Facts {
            file_missing: false,
            ..gone
        });
        assert_eq!(is_there.note, None);
    }

    /// An entry that waits is said as long as there is nothing more pressing to
    /// say, and never beside another sentence about changes.
    #[test]
    fn an_entry_that_waits_is_said_calmly() {
        let waits = Facts {
            draft_waits: true,
            ..facts()
        };
        assert_eq!(ask(&waits).note, Some(tr!("lock.draft_waits")));
        assert_eq!(waits.figure(), Figure::Asleep, "nothing is lost");
        let warned = Facts {
            loses_a_draft: true,
            ..waits.clone()
        };
        assert_eq!(warned.figure(), Figure::Away);
        // Also over a vault that waits itself, which says nothing by itself.
        let both = Facts {
            holds_changes: true,
            ..waits.clone()
        };
        assert_eq!(ask(&both).note, Some(tr!("lock.draft_waits")));
        let without_its_file = Facts {
            file_missing: true,
            ..both.clone()
        };
        assert_eq!(
            ask(&without_its_file).note,
            Some(tr!("lock.changes_without_file"))
        );
        let saved = Facts {
            failure: Some(UnlockFailure::SavedMeanwhile),
            ..both
        };
        assert_eq!(ask(&saved).note, Some(tr!("lock.saved_meanwhile")));
        let wrong = Facts {
            failure: Some(UnlockFailure::WrongPassword { key_file: false }),
            ..waits
        };
        assert_eq!(ask(&wrong).note, None);
        assert_eq!(ask(&facts()).note, None);
    }

    /// The limits stand in the sentences as text; this holds them to the
    /// numbers the reader enforces.
    #[test]
    fn the_limits_named_are_the_limits_enforced() {
        let memory = failure_sentence(UnlockFailure::Limit(LimitExceeded::Memory)).unwrap();
        assert!(memory.contains("1 GB"), "{memory}");
        assert_eq!(
            crate::keepass::limits::MAX_ARGON2_MEMORY,
            1024 * 1024 * 1024
        );
        let size = failure_sentence(UnlockFailure::Limit(LimitExceeded::FileSize)).unwrap();
        assert!(size.contains("250 MB"), "{size}");
        assert_eq!(crate::keepass::limits::MAX_KDBX_BYTES, 250_000_000);
    }
}
