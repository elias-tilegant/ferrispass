//! Which sign-in in the keychain belongs to which vault.
//!
//! A sign-in lies under the id of its Microsoft account. FerrisPass 0.9.6 and
//! earlier know only an entry under the address, and a private and a work
//! account can have the same one. A vault that has an id never writes that
//! entry. It only reads it:
//!
//! - Settings that 0.9.6 has written have no id. [`note_account`] asks
//!   Microsoft whose sign-in lies under the address and notes the id, once the
//!   file has answered it.
//! - Settings with an id use the entry under it. If that is gone or has run
//!   out, the one under the address can be newer: somebody has signed in again
//!   with 0.9.6. It counts if Microsoft names the same account for it.
//!
//! What 0.9.6 has left under the address goes on being good for it: Microsoft
//! does not revoke a refresh token when it gives out a new one.
//!
//! An entry goes as soon as no settings lead to it any more.
//!
//! Nothing here keeps the lock over the sync state while it asks Microsoft. So
//! whoever has asked compares afterwards, with the lock, whether the entry is
//! still the one it asked about.

use std::path::{Path, PathBuf};
use std::time::Duration;

use zeroize::Zeroizing;

use super::auth::{self, AccessToken, AuthError};
use super::config::{self, AccountId, ConfigError, SyncConfig, SyncProvider};
use super::graph::{self, GraphError};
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
    let Ok(Some(opener)) = what_opens_the_file(config, &token) else {
        return token;
    };
    // Without an answer the settings stay as they were, and the next time asks
    // again. The token is the one to go on with all the same.
    if let Ok(user) = graph::me(&opener.token)
        && let Some(id) = &user.id
    {
        let _ = note(config, id, &opener, &token.refresh_token);
    }
    config.tenant = opener.tenant;
    opener.token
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

/// How many sign-ins [`refresh`] tries: the one it finds, and up to two that
/// take its place while Microsoft is asked.
const TRIES: usize = 3;

/// A new access token with the sign-in from the keychain. On `InvalidGrant`
/// somebody has to sign in again.
pub(super) fn refresh(config: &SyncConfig) -> Result<AccessToken, ServiceError> {
    let name = its_entry(config).ok_or_else(no_sign_in)?;
    let mut refused = None;
    let mut why = no_sign_in();
    for _ in 0..TRIES {
        // After a refusal once more: somebody can have signed in again
        // meanwhile, for this vault or for another one of the account.
        let Some(own) = held(|| Ok(read(name)?))? else {
            (refused, why) = (None, no_sign_in());
            break;
        };
        if refused.as_ref() == Some(&own) {
            break;
        }
        why = match auth::refresh(&own, config.tenant.as_deref()) {
            Ok(token) => {
                keep(name, &own, &token.refresh_token)?;
                return Ok(token);
            }
            Err(why @ AuthError::InvalidGrant(_)) => why,
            Err(why) => return Err(why.into()),
        };
        refused = Some(own);
    }
    let token = refresh_by_address(config, refused.as_ref())?.ok_or(why)?;
    if let Some(refused) = &refused {
        // Only over the one that was refused last, and not over one that nobody
        // has tried yet. If macOS does not take it, the next time comes here
        // again.
        let _ = keep(name, refused, &token.refresh_token);
    }
    Ok(token)
}

/// The same with the entry under the address, once `own` is of no use any more:
/// somebody can have signed in again with 0.9.6. Only for the same account.
///
/// Any trouble with that entry is not the trouble of this vault, which still
/// needs a new sign-in. Except for one that passes: then the answer is not known
/// yet.
fn refresh_by_address(
    config: &SyncConfig,
    own: Option<&Secret>,
) -> Result<Option<AccessToken>, ServiceError> {
    let (Some(id), Some(address)) = (&config.account_id, by_address(config)) else {
        return Ok(None);
    };
    let ask = || -> Result<_, ServiceError> {
        let there = held(|| Ok(read(address)?))?;
        let Some(there) = there.filter(|there| Some(there) != own) else {
            return Ok(None);
        };
        let token = auth::refresh(&there, config.tenant.as_deref())?;
        let is_the_same = graph::me(&token)?.id.as_ref() == Some(id);
        Ok(is_the_same.then_some(token))
    };
    match ask() {
        Err(error) if !error.is_network() && !error.is_busy() => Ok(None),
        answer => answer,
    }
}

/// Writes down the refresh token that Microsoft gave out for the one in the
/// entry `name`, which was `was` when that began.
///
/// This can end after somebody has disconnected the vault, which deleted the
/// entry, or has signed in again, which wrote a newer one. Then it writes
/// nothing: the answer has served its purpose, and what is there counts. So it
/// never makes an entry either.
fn keep(name: &str, was: &Secret, new: &str) -> Result<(), ServiceError> {
    if **was == new {
        return Ok(());
    }
    held(|| {
        if read(name)?.as_ref() == Some(was) {
            tokens::store_unlocked(name, new)?;
        }
        Ok(())
    })
}

/// The organization somebody signs in at for this vault: the one in its settings,
/// or else the one that the address of the file names. `None` for a private
/// OneDrive.
///
/// The second one is a guess for settings that 0.9.6 has written, which drops
/// the organization together with the id of the account. If Microsoft does not
/// know it, the code is for any account, see [`auth::request_device_code`].
/// Settings with an id say what is so, also that there is no organization.
pub fn where_to_sign_in(config: &SyncConfig) -> Option<String> {
    let of_the_file = || FileLink::from_pasted(&config.remote_url)?.tenant();
    let is_from_0_9_6 = config.account_id.is_none();
    let guess = || is_from_0_9_6.then(of_the_file).flatten();
    config.tenant.clone().or_else(guess)
}

/// What gets to the file of a vault.
pub(super) struct Opener {
    pub token: AccessToken,
    pub tenant: Option<String>,
}

/// `token`, if the file of `config` answers it.
///
/// Somebody who was invited to an organization has to sign in there. 0.9.6 does
/// not know that and drops the organization from the settings. The address of
/// the file still names it.
pub(super) fn what_opens_the_file(
    config: &SyncConfig,
    token: &AccessToken,
) -> Result<Option<Opener>, ServiceError> {
    if answers(config, token)? {
        return Ok(Some(Opener {
            token: token.clone(),
            tenant: config.tenant.clone(),
        }));
    }
    let Some(tenant) = where_to_sign_in(config).filter(|_| config.tenant.is_none()) else {
        return Ok(None);
    };
    let token = match auth::refresh(&token.refresh_token, Some(&tenant)) {
        Ok(token) => token,
        Err(error @ AuthError::Network { .. }) => return Err(error.into()),
        // The account has no place there, or nobody knows the name.
        Err(_) => return Ok(None),
    };
    let opens = answers(config, &token)?;
    Ok(opens.then_some(Opener {
        token,
        tenant: Some(tenant),
    }))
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

/// Notes in the settings that the vault syncs with the account `id`, and puts
/// the sign-in that opened the file under it, also over an older one. The
/// settings on disk count: they can have changed since they were read.
///
/// `asked` is what lay under the address then. If something else is there by
/// now, somebody has signed in again with 0.9.6, and nobody has asked yet who.
fn note(
    config: &mut SyncConfig,
    id: &AccountId,
    opener: &Opener,
    asked: &str,
) -> Result<(), ServiceError> {
    let Some(address) = by_address(config).map(str::to_owned) else {
        return Ok(());
    };
    held(|| {
        let now = config::load_unlocked(&config.local_path)?;
        let Some(mut now) = now.filter(|now| config::same_relationship(now, config)) else {
            return Ok(());
        };
        if now.account_id.is_none() {
            if read(&address)?.is_none_or(|there| *there != asked) {
                return Ok(());
            }
            now.account_id = Some(id.clone());
            now.tenant.clone_from(&opener.tenant);
            let before = Before::of([id.as_str()])?;
            tokens::store_unlocked(id.as_str(), &opener.token.refresh_token)?;
            config::write_unlocked(&now).inspect_err(|_| before.comes_back())?;
        }
        if now.account_id.as_ref() == Some(id) {
            config.account_id = now.account_id;
        }
        Ok(())
    })
}

/// What lay in some entries, for when a later step fails.
struct Before<'a>(Vec<(&'a str, Option<Secret>)>);

impl<'a> Before<'a> {
    fn of(names: impl IntoIterator<Item = &'a str>) -> Result<Self, TokenError> {
        let entries = names.into_iter().map(|name| Ok((name, read(name)?)));
        entries.collect::<Result<_, _>>().map(Self)
    }

    fn comes_back(self) {
        for (name, sign_in) in self.0 {
            let _ = match sign_in {
                Some(sign_in) => tokens::store_unlocked(name, &sign_in),
                None => tokens::delete_unlocked(name),
            };
        }
    }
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
) -> Result<(), TokenError> {
    let Some(name) = its_entry(new) else {
        return Ok(());
    };
    let left: Vec<_> = others.iter().chain([new]).collect();
    let goes = old.map_or_else(Vec::new, |old| nobody_needs(old, &left));
    // Only what changes here. macOS can ask for each entry that is read, and
    // what comes back is written.
    let before = Before::of(goes.iter().copied().chain([name]))?;
    tokens::store_unlocked(name, sign_in)
        .and_then(|()| goes.into_iter().try_for_each(tokens::delete_unlocked))
        .inspect_err(|_| before.comes_back())
}

/// Whether `it` still needs the entry under the id of the vault that goes.
fn needs_its_id(it: &SyncConfig, gone: &SyncConfig) -> bool {
    by_id(gone).is_some_and(|id| by_id(it) == Some(id))
}

/// Whether `it` still needs the one under its address. A vault with the id of
/// another account does not: what lies there can be the sign-in that has to go,
/// and that vault has an entry of its own.
fn needs_its_address(it: &SyncConfig, gone: &SyncConfig) -> bool {
    by_address(gone).is_some_and(|address| by_address(it) == Some(address))
        && (by_id(it).is_none() || by_id(it) == by_id(gone))
}

/// The entries that only the settings `gone` lead to, if `left` are those that
/// stay.
///
/// The one of the account comes last: if macOS refuses to delete that, the
/// vault goes on syncing with it. The one under the address is gone then, and
/// only 0.9.6 would miss it.
pub(super) fn nobody_needs<'a>(gone: &'a SyncConfig, left: &[&SyncConfig]) -> Vec<&'a str> {
    let address = by_address(gone);
    let address = address.filter(|_| !left.iter().any(|it| needs_its_address(it, gone)));
    let id = by_id(gone).filter(|_| !left.iter().any(|it| needs_its_id(it, gone)));
    address.into_iter().chain(id).collect()
}

/// Deletes them. The caller has the lock.
pub(super) fn let_go(gone: &SyncConfig, left: &[&SyncConfig]) -> Result<(), TokenError> {
    nobody_needs(gone, left)
        .into_iter()
        .try_for_each(tokens::delete_unlocked)
}

/// The other vaults that [`let_go`] would leave a sign-in for, if the one at
/// `local_path` were disconnected now. `None` if it has no sign-in.
pub fn still_needed_by(local_path: &Path) -> Result<Option<Vec<PathBuf>>, ConfigError> {
    let gone = config::load(local_path)?.filter(|gone| its_entry(gone).is_some());
    let Some(gone) = gone else {
        return Ok(None);
    };
    let mut others = config::others_than(local_path)?;
    others.retain(|it| needs_its_id(it, &gone) || needs_its_address(it, &gone));
    Ok(Some(others.into_iter().map(|it| it.local_path).collect()))
}

#[cfg(test)]
mod tests;
