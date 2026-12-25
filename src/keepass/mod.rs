pub mod create;
#[cfg(test)]
pub(crate) mod damaged_files;
mod document;
mod history;
#[cfg(test)]
pub(crate) use history::append as append_version;
pub mod limits;
pub mod master_password;
pub mod merge;
pub mod password_gen;
pub mod password_rule;
pub(crate) mod repository;
mod save_trouble;

#[cfg(test)]
pub(crate) use document::StoppedClock;
pub use document::{
    BroughtBack, Costs, Deleted, Difference, EditDone, EditMerge, EditOutcome, Editing, EntryDraft,
    EntryField, EntryFile, EntryPast, EntryTimes, EntryVersion, EntryVersions, FAVORITE_TAG,
    FieldQuestion, FieldValue, FieldWrite, FileNames, FileTrouble, GivenUp, Guess, HeldEntry,
    HistorySeen, KnownStrength, MutationError, OneTimeKey, OpenedEntry, OtpDisplay, PasswordStamp,
    PasswordState, PasswordToEstimate, PublishedBytes, SaveAbortHandle, SaveError, SavePayload,
    SaveReceipt, StrengthReport, VaultDocument, VersionPart, WholeVersion, check_one_time_key,
    is_reference, is_star, merge_edit, one_time_code_at, period_of_one_time_code,
};
pub(crate) use document::{
    ChangedFile, DecodedDatabase, KeyNumber, NewKey, Unmergeable, history_cap, is_wrong_key,
    key_from_sources, open_with_one_of, publish_new_no_clobber,
};
#[cfg(test)]
pub(crate) use history::archive;
pub use repository::KeePassRepository;
pub use save_trouble::{Remedy, SaveTrouble};
