//! The accounts somebody has to sign in with again, for the list over the foot
//! of the sidebar.

use std::path::PathBuf;

use gpui::SharedString;

use crate::app::AppState;
use crate::app::read::{KnownVault, VaultStanding};
use crate::sync::config::{self, SyncConfig};
use crate::ui::vm::panel::display_untrusted;

/// One account. A new sign-in counts for all of its vaults.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedOut {
    pub account: SharedString,
    /// The names of its vaults that are signed out.
    pub vaults: SharedString,
    /// The one to sign in for: the vault that is shown, if it is one of them.
    pub vault: PathBuf,
    /// FerrisPass knows for sure whose vaults these are.
    pub is_sure: bool,
}

/// Reads the settings of these vaults, so not for every frame.
pub fn signed_out(state: &AppState) -> Vec<SignedOut> {
    let vaults = state.known_vaults();
    let mut signed_out: Vec<KnownVault> = vaults.into_iter().filter(|it| it.signed_out).collect();
    signed_out.sort_by_key(|vault| vault.standing != VaultStanding::Shown);
    let mut accounts: Vec<(SyncConfig, Vec<PathBuf>)> = Vec::new();
    for KnownVault { path, .. } in signed_out {
        // Signing in helps nobody whose settings cannot be read. The page of the
        // vault in the settings says so.
        let Some(settings) = config::load_unlocked(&path).ok().flatten() else {
            continue;
        };
        match accounts.iter_mut().find(|(one, _)| is_one(one, &settings)) {
            Some((_, vaults)) => vaults.push(path),
            None => accounts.push((settings, vec![path])),
        }
    }
    let shown = |(settings, vaults): (SyncConfig, Vec<PathBuf>)| {
        let names = vaults.iter().map(|vault| state.name_in_the_list(vault));
        SignedOut {
            account: display_untrusted(&settings.account_email),
            vaults: names.collect::<Vec<_>>().join(", ").into(),
            vault: vaults[0].clone(),
            is_sure: settings.account_id.is_some(),
        }
    };
    accounts.into_iter().map(shown).collect()
}

/// Two accounts can have the same address. As long as nobody has noted which
/// one it is, somebody signs in for each vault.
fn is_one(one: &SyncConfig, other: &SyncConfig) -> bool {
    one.account_id.is_some() && one.account_id == other.account_id
}
