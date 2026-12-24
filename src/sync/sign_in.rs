//! Which sign-in in the keychain belongs to which vault.
//!
//! A sign-in lies under the id of its Microsoft account. FerrisPass 0.9.6 and
//! earlier know only an entry under the address, and a private and a work
//! account can have the same one. This version still writes that entry too, so
//! 0.9.6 on the same Mac goes on working, and reads it where there is no id
//! yet:
//!
//! - Settings that 0.9.6 has written have no id. [`note_account`] asks
//!   Microsoft whose sign-in lies under the address and notes the id, once the
//!   file has answered it.
//! - Settings with an id use the entry under it. If that is gone or has run
//!   out, the one under the address can be newer: somebody has signed in again
//!   with 0.9.6. It counts if Microsoft names the same account for it.
//! - The entry under the address belongs to one account at a time. A sign-in
//!   for another one leaves it alone.
//!
//! An entry goes as soon as no settings lead to it any more.
//!
//! Nothing here keeps the lock over the sync state while it asks Microsoft. So
//! whoever has asked compares afterwards, with the lock, whether the entry is
//! still the one it asked about.

use std::time::Duration;

use zeroize::Zeroizing;

use super::auth::{self, AccessToken, AuthError};
use super::config::{self, AccountId, ConfigError, SyncConfig, SyncProvider};
use super::graph::{self, GraphError, User};
use super::link::FileLink;
use super::lock;
use super::service::ServiceError;
use super::tokens::{self, TokenError};

type Secret = Zeroizing<String>;

fn read(name: &str) -> Result<Option<Secret>, TokenError> {
    Ok(tokens::load_unlocked(name)?.map(Zeroizing::new))
}

fn held<T>(work: impl FnOnce() -> Result<T, ServiceError>) -> Result<T, ServiceError> {
    lock::held(lock::INTERACTIVE, work)
        .unwrap_or_else(|reason| Err(ConfigError::from(reason).into()))
}

/// The name of the entry under the id of the account.
fn by_id(config: &SyncConfig) -> Option<&str> {
    let id = config.account_id.as_ref().map(AccountId::as_str);
    id.filter(|_| config.provider == SyncProvider::SharePoint)
}

/// The name of the one under the address. An empty name would find any.
fn by_address(config: &SyncConfig) -> Option<&str> {
    let address = Some(config.account_email.as_str()).filter(|address| !address.is_empty());
    address.filter(|_| config.provider == SyncProvider::SharePoint)
}

/// The name of the one that the vault syncs with. iCloud Drive has none.
fn its_entry(config: &SyncConfig) -> Option<&str> {
    by_id(config).or_else(|| by_address(config))
}

fn no_sign_in() -> AuthError {
    AuthError::InvalidGrant(Some("no stored refresh token for this account".into()))
}

/// Finds out which account `token` is for and notes it in the settings, if they
/// don't say so yet. Returns the token to go on with.
///
/// Only the app does this. macOS lets the program that made an entry read it
/// and asks before any other one may, so the command line must not make it.
pub(super) fn note_account(config: &mut SyncConfig, token: AccessToken) -> AccessToken {
    if config.account_id.is_some() {
        return token;
    }
    // Without an answer everything stays as it was, and the next time asks
    // again.
    let Ok(Some(found)) = who_opens_the_file(config, &token) else {
        return token;
    };
    let _ = note(config, &found, &token.refresh_token);
    let is_noted = config.account_id.is_some();
    if is_noted { found.token } else { token }
}

/// `token`, or a new one if it runs out within a minute. That covers clocks that
/// differ and one request to Microsoft.
pub(super) fn ensure_fresh(
    config: &SyncConfig,
    token: AccessToken,
) -> Result<AccessToken, ServiceError> {
    if token.is_near_expiry(Duration::from_secs(60)) {
        refresh(config)
    } else {
        Ok(token)
    }
}

/// A new access token with the sign-in from the keychain. On `InvalidGrant`
/// somebody has to sign in again.
pub(super) fn refresh(config: &SyncConfig) -> Result<AccessToken, ServiceError> {
    let name = its_entry(config).ok_or_else(no_sign_in)?;
    let own = held(|| Ok(read(name)?))?;
    let why = match &own {
        None => no_sign_in(),
        Some(sign_in) => match auth::refresh(sign_in, config.tenant.as_deref()) {
            Ok(token) => {
                keep(config, Some(sign_in), sign_in, &token.refresh_token)?;
                return Ok(token);
            }
            Err(why) => why,
        },
    };
    if matches!(why, AuthError::InvalidGrant(_))
        && let Some(token) = refresh_by_address(config, own.as_ref())?
    {
        return Ok(token);
    }
    Err(why.into())
}

/// The same with the entry under the address, once `own` is of no use any more:
/// somebody can have signed in again with 0.9.6. Only for the same account.
fn refresh_by_address(
    config: &SyncConfig,
    own: Option<&Secret>,
) -> Result<Option<AccessToken>, ServiceError> {
    let (Some(id), Some(address)) = (&config.account_id, by_address(config)) else {
        return Ok(None);
    };
    let there = held(|| Ok(read(address)?))?;
    let Some(there) = there.filter(|there| Some(there) != own) else {
        return Ok(None);
    };
    let token = match auth::refresh(&there, config.tenant.as_deref()) {
        Err(AuthError::InvalidGrant(_)) => return Ok(None),
        answer => answer?,
    };
    if graph::me(&token)?.id.as_ref() != Some(id) {
        return Ok(None);
    }
    keep(config, own, &there, &token.refresh_token)?;
    Ok(Some(token))
}

/// Writes down the refresh token that Microsoft gave out for `used`. `was` is
/// what lay in the entry of the account when that began.
///
/// This can end after somebody has disconnected the vault, which deleted the
/// entry, or has signed in again, which wrote a newer one. Then it writes
/// nothing: the answer has served its purpose, and what is there counts.
fn keep(
    config: &SyncConfig,
    was: Option<&Secret>,
    used: &Secret,
    new: &str,
) -> Result<(), ServiceError> {
    if was == Some(used) && **used == new {
        return Ok(());
    }
    let Some(name) = its_entry(config) else {
        return Ok(());
    };
    held(|| {
        if read(name)?.as_ref() != was {
            return Ok(());
        }
        // No entry can also mean that the vault was disconnected.
        if was.is_none() && config::load_unlocked(&config.local_path)?.is_none() {
            return Ok(());
        }
        tokens::store_unlocked(name, new)?;
        // The other entry goes along as long as it was the same sign-in. It is
        // for 0.9.6, and what it has goes on being good.
        if let Some(address) = by_address(config).filter(|address| *address != name)
            && read(address).is_ok_and(|now| now.as_ref() == Some(used))
        {
            let _ = tokens::store_unlocked(address, new);
        }
        Ok(())
    })
}

/// A sign-in that opens the file of a vault.
pub(super) struct SignedIn {
    pub user: User,
    pub tenant: Option<String>,
    pub token: AccessToken,
}

/// Whose sign-in `token` is, if the file of `config` answers it.
///
/// Somebody who was invited to an organization has to sign in there. 0.9.6 does
/// not know that and drops the organization from the settings. The address of
/// the file still names it.
pub(super) fn who_opens_the_file(
    config: &SyncConfig,
    token: &AccessToken,
) -> Result<Option<SignedIn>, ServiceError> {
    let signed_in = |token: AccessToken, tenant| -> Result<_, ServiceError> {
        let user = graph::me(&token)?;
        Ok(Some(SignedIn {
            user,
            tenant,
            token,
        }))
    };
    if answers(config, token)? {
        return signed_in(token.clone(), config.tenant.clone());
    }
    let link = FileLink::from_pasted(&config.remote_url);
    let organization = link.and_then(|link| link.tenant());
    let Some(tenant) = organization.filter(|_| config.tenant.is_none()) else {
        return Ok(None);
    };
    let token = match auth::refresh(&token.refresh_token, Some(&tenant)) {
        Ok(token) => token,
        Err(error @ AuthError::Network { .. }) => return Err(error.into()),
        // The account has no place there, or nobody knows the name.
        Err(_) => return Ok(None),
    };
    if answers(config, &token)? {
        signed_in(token, Some(tenant))
    } else {
        Ok(None)
    }
}

fn answers(config: &SyncConfig, token: &AccessToken) -> Result<bool, ServiceError> {
    match graph::get_item_metadata(&config.drive_id, &config.item_id, token) {
        Ok(_) => Ok(true),
        // An account from somewhere else can also hear that the file is not
        // there, or that no drive has such a name.
        Err(GraphError::Status {
            status: 400 | 403 | 404,
            ..
        }) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

/// Notes in the settings which account the vault syncs with, and puts the
/// sign-in under its id. The settings on disk count: they can have changed
/// since they were read.
fn note(config: &mut SyncConfig, found: &SignedIn, sign_in: &str) -> Result<(), ServiceError> {
    let Some(id) = &found.user.id else {
        return Ok(());
    };
    held(|| {
        let now = config::load_unlocked(&config.local_path)?;
        let Some(mut now) = now.filter(|now| config::same_relationship(now, config)) else {
            return Ok(());
        };
        if now.account_id.is_none() {
            let is_new = read(id.as_str())?.is_none();
            if is_new {
                tokens::store_unlocked(id.as_str(), sign_in)?;
            }
            now.account_id = Some(id.clone());
            now.tenant.clone_from(&found.tenant);
            if let Err(error) = config::save_unlocked(&now) {
                if is_new {
                    let _ = tokens::delete_unlocked(id.as_str());
                }
                return Err(error.into());
            }
        }
        if now.account_id.as_ref() == Some(id) {
            config.account_id = now.account_id;
            config.tenant = now.tenant;
        }
        Ok(())
    })
}

/// What lies under the address of a new sign-in and may go for it: no other
/// vault needs it, it has run out, or it is for the same account. Kept as the
/// text that was asked about. Another FerrisPass can write there before the new
/// sign-in does.
#[derive(Default)]
pub struct Spare(Option<Secret>);

impl Spare {
    /// Can ask Microsoft, so not with the lock.
    pub(super) fn ask(config: &SyncConfig) -> Self {
        let (Some(id), Some(address)) = (&config.account_id, by_address(config)) else {
            return Self::default();
        };
        let found = held(|| {
            let others = config::others_than(&config.local_path)?;
            Ok((read(id.as_str())?, read(address)?, others))
        });
        let Ok((own, Some(there), others)) = found else {
            return Self::default();
        };
        let is_needed = others.iter().any(|it| by_address(it) == Some(address));
        let may_go = !is_needed
            || own.as_ref() == Some(&there)
            || is_of_no_use(&there, id, config.tenant.as_deref());
        Self(may_go.then_some(there))
    }
}

/// Whether nobody but the account `id` loses anything with this sign-in. 0.9.6
/// asks without an organization, so that is where it has to have run out.
/// Without a clear answer it can be somebody's.
fn is_of_no_use(there: &Secret, id: &AccountId, tenant: Option<&str>) -> bool {
    let token = match auth::refresh(there, None) {
        Err(AuthError::InvalidGrant(_)) => return true,
        Err(_) => return false,
        Ok(token) => token,
    };
    let token = match tenant {
        None => token,
        Some(_) => match auth::refresh(there, tenant) {
            Ok(token) => token,
            Err(_) => return false,
        },
    };
    graph::me(&token).is_ok_and(|user| user.id.as_ref() == Some(id))
}

/// Puts a new sign-in into the keychain. `new` are the settings that it belongs
/// to and `old` those it takes the place of. `others` are those of the other
/// vaults. If this fails, the keychain is as it was.
///
/// The caller has the lock and writes the settings in the same hold.
pub(super) fn put(
    new: &SyncConfig,
    old: Option<&SyncConfig>,
    others: &[SyncConfig],
    sign_in: &str,
    spare: &Spare,
) -> Result<(), TokenError> {
    let Some(name) = its_entry(new) else {
        return Ok(());
    };
    let of_old = old.map(|old| [by_address(old), by_id(old)]);
    let touched = of_old.into_iter().flatten().flatten().chain([name]);
    let before = touched
        .map(|name| Ok((name, read(name)?)))
        .collect::<Result<Vec<_>, TokenError>>()?;
    let left: Vec<_> = others.iter().chain([new]).collect();
    let done = tokens::store_unlocked(name, sign_in)
        .and_then(|()| old.map_or(Ok(()), |old| let_go(old, &left)));
    if let Err(error) = done {
        for (name, sign_in) in before {
            let _ = match sign_in {
                Some(sign_in) => tokens::store_unlocked(name, &sign_in),
                None => tokens::delete_unlocked(name),
            };
        }
        return Err(error);
    }
    // For 0.9.6. This version does without, so a keychain that refuses it
    // changes nothing.
    if let Some(address) = by_address(new).filter(|address| *address != name)
        && read(address).is_ok_and(|there| there.is_none() || there == spare.0)
    {
        let _ = tokens::store_unlocked(address, sign_in);
    }
    Ok(())
}

/// Deletes what only the settings `gone` led to. `left` are those that stay.
///
/// The caller has the lock. The entry of the account comes last: if macOS
/// refuses that, the vault goes on syncing with it.
pub(super) fn let_go(gone: &SyncConfig, left: &[&SyncConfig]) -> Result<(), TokenError> {
    let id = by_id(gone);
    if let Some(address) = by_address(gone) {
        let mut needs = (left.iter()).filter(|it| by_address(it) == Some(address));
        if needs.clone().next().is_none() {
            tokens::delete_unlocked(address)?;
        } else if id.is_some()
            && needs
                .clone()
                .all(|it| by_id(it).is_some_and(|its| Some(its) != id))
        {
            // Those vaults have entries of their own, for other accounts with
            // the same address. What lies here can be the sign-in that has to
            // go. 0.9.6 gets one of theirs instead.
            let theirs = needs.find_map(|it| read(by_id(it)?).transpose());
            match theirs.transpose()? {
                Some(sign_in) => tokens::store_unlocked(address, &sign_in)?,
                None => tokens::delete_unlocked(address)?,
            }
        }
    }
    match id {
        Some(id) if left.iter().all(|it| by_id(it) != Some(id)) => tokens::delete_unlocked(id),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests;
