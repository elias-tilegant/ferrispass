#[cfg(test)]
pub(crate) mod damaged_files;
mod document;
mod history;
pub mod limits;
pub mod merge;
pub mod password_gen;
pub(crate) mod repository;
mod save_trouble;

pub(crate) use document::{
    ChangedFile, DecodedDatabase, KeyNumber, NewKey, Unmergeable, is_wrong_key, key_from_sources,
    open_with_one_of,
};
pub use document::{
    Deleted, EditDone, EditMerge, EditOutcome, EntryDraft, EntryField, EntryPast, EntryTimes,
    EntryVersion, FAVORITE_TAG, FieldQuestion, FieldValue, FieldWrite, HeldEntry, KnownStrength,
    MutationError, OpenedEntry, OtpDisplay, PasswordStamp, PasswordState, PasswordToEstimate,
    PublishedBytes, SaveAbortHandle, SaveError, SavePayload, SaveReceipt, StrengthReport,
    VaultDocument, is_reference, merge_edit,
};
#[cfg(test)]
pub(crate) use history::archive;
pub use repository::KeePassRepository;
pub use save_trouble::{Remedy, SaveTrouble};
