//! A vault on this Mac is tied to a file that is in the cloud already.
//!
//! Neither file is written for it, and the settings say so: they know no version
//! of the file there, and nothing that this vault has sent. So the first sync
//! compares both, however often FerrisPass ends before that, and nothing goes over
//! the file there unseen.

use super::*;
use crate::sync::lock;

/// `found` are the settings that [`prepare_icloud_connect`] or
/// [`prepare_connect_picked`] has returned for the vault, with the version of the
/// file that somebody has looked at. If it is another one by now, nothing happens:
/// that one can have another password, or be another vault.
///
/// This reads the file or asks Microsoft, so it holds the lock only at the end.
pub fn tie_to_a_file_there(
    found: &SyncConfig,
    token: &AccessToken,
) -> Result<SyncConfig, NotCopied> {
    let vault = &found.local_path;
    let has_none = |now: Option<SyncConfig>| match now {
        Some(_) => Err(already_configured(vault)),
        None => Ok(()),
    };
    has_none(config::load(vault).map_err(ServiceError::from)?)?;
    if let RefreshCheck::RemoteAhead { .. } = refresh_check(found, token)? {
        return Err(NotCopied::IsAnotherNow);
    }
    // Each field by its name. One that says what both had in common the last time must
    // not come along from the look: they have never been compared.
    let SyncConfig {
        schema_version,
        provider,
        account_id,
        account_email,
        site_id,
        drive_id,
        item_id,
        last_etag: _,
        local_path,
        remote_url,
        authenticated_at,
        tenant,
        remote_bookmark,
        uploaded_local_revision: _,
        last_exchange: _,
        only_mine: _,
    } = found.clone();
    let tied = SyncConfig {
        schema_version,
        provider,
        account_id,
        account_email,
        site_id,
        drive_id,
        item_id,
        last_etag: String::new(),
        local_path,
        remote_url,
        authenticated_at,
        tenant,
        remote_bookmark,
        uploaded_local_revision: Some(String::new()),
        last_exchange: LastExchange::default(),
        only_mine: false,
    };
    let written = lock::held(lock::INTERACTIVE, || {
        // Another FerrisPass can have connected it meanwhile.
        let now = config::load_unlocked(vault).map_err(PublishFailure::rolled_back)?;
        has_none(now).map_err(PublishFailure::rolled_back)?;
        write_binding(&tied, None, &token.refresh_token)
    })
    .unwrap_or_else(|reason| Err(PublishFailure::rolled_back(ConfigError::from(reason))));
    match written {
        Ok(()) => Ok(tied),
        Err(failure) if failure.keep_vault => Err(NotCopied::WithoutSignIn {
            why: failure.error,
            made: Box::new(tied),
        }),
        Err(failure) => Err(failure.error.into()),
    }
}

#[cfg(test)]
mod tests;
