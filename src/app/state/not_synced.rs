//! Why a sync did not work, with the error itself where the reason has no name
//! of its own. It is part of the status, so a lock takes it away as well.

use super::*;
use crate::keepass::SaveError;
use crate::sync::quote;
use crate::sync::service::ServiceError;

/// Why a sync did not work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotSynced {
    pub why: SyncFailure,
    /// The error in its own words, which are English. Only for
    /// [`SyncFailure::Other`]: the settings of the vault quote them then.
    exactly: Option<String>,
    /// So many tries in a row could not use the sign-in since somebody asked for
    /// one. Only if the reason passes by itself, see
    /// [`ServiceError::passes_by_itself`]: `services::restore_retry` goes on then.
    pub(super) restores: Option<u32>,
}

impl NotSynced {
    pub fn exactly(&self) -> Option<&str> {
        self.exactly.as_deref()
    }
}

impl From<SyncFailure> for NotSynced {
    fn from(why: SyncFailure) -> Self {
        Self {
            why,
            exactly: None,
            restores: None,
        }
    }
}

impl From<&ServiceError> for NotSynced {
    fn from(error: &ServiceError) -> Self {
        let why = SyncFailure::of(error);
        Self {
            why,
            exactly: (why == SyncFailure::Other).then(|| error.to_quote()),
            restores: None,
        }
    }
}

/// The file on this Mac cannot be read for a sync. Its path can lead into a
/// folder of somebody else, and the error can be quoted, so it goes without.
pub(super) fn unread_here(error: &SaveError) -> ServiceError {
    let paths = match error {
        SaveError::TargetChanged { expected, actual } => vec![expected, actual],
        SaveError::InvalidTarget(path)
        | SaveError::ExternalModification(path)
        | SaveError::UnboundTargetExists(path)
        | SaveError::HardlinkedTarget(path)
        | SaveError::OpenLock { path, .. }
        | SaveError::Lock { path, .. } => vec![path],
        // Every other one is named, so that a new one is looked at as well.
        SaveError::Aborted
        | SaveError::CreateTemp(_)
        | SaveError::WriteTemp(_)
        | SaveError::CopyMetadata(_)
        | SaveError::Rename(_)
        | SaveError::PublishNew(_)
        | SaveError::ResolveTarget(_)
        | SaveError::OpenTargetLock(_)
        | SaveError::TargetLock(_)
        | SaveError::ReadRevision(_)
        | SaveError::TooLarge
        | SaveError::TooMuch
        | SaveError::StorageState
        | SaveError::StorageUnbound
        | SaveError::StalePayload
        | SaveError::Encode(_)
        | SaveError::DoesNotOpen
        | SaveError::UnwritableFormat => Vec::new(),
    };
    let paths = paths.into_iter().map(|path| quote::path(path)).collect();
    ServiceError::LocalVault(quote::without(error.to_string(), paths))
}

#[cfg(test)]
mod tests;
