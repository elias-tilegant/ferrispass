//! The accounts somebody has to sign in with again, for the list over the foot
//! of the sidebar.

use std::path::PathBuf;

use gpui::SharedString;

use crate::app::AppState;
use crate::app::read::{KnownVault, VaultStanding};
use crate::sync::config::{self, SyncConfig};
use crate::tr;
use crate::ui::vm::panel::display_untrusted;

/// One account. A new sign-in counts for all of its vaults.
///
/// Or a vault whose settings cannot be read, so that nobody knows its account.
/// Signing in does not help it. Its page in the settings says what does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedOut {
    /// The address of the account, or the name of the vault.
    pub name: SharedString,
    /// The names of its vaults that are signed out, or what is wrong.
    pub about: SharedString,
    /// The one to sign in for: the vault that is shown, if it is one of them.
    pub vault: PathBuf,
    pub can_sign_in: bool,
    /// FerrisPass knows for sure whose vaults these are.
    pub is_sure: bool,
}

/// Reads the settings of these vaults, so not for every frame.
pub fn signed_out(state: &AppState) -> Vec<SignedOut> {
    let vaults = state.known_vaults();
    let mut signed_out: Vec<KnownVault> = vaults.into_iter().filter(|it| it.signed_out).collect();
    signed_out.sort_by_key(|vault| vault.standing != VaultStanding::Shown);
    let mut accounts: Vec<(Option<SyncConfig>, Vec<PathBuf>)> = Vec::new();
    for KnownVault { path, .. } in signed_out {
        let settings = match config::load_unlocked(&path) {
            Ok(None) => continue,
            read => read.ok().flatten(),
        };
        match accounts.iter_mut().find(|(one, _)| is_one(one, &settings)) {
            Some((_, vaults)) => vaults.push(path),
            None => accounts.push((settings, vec![path])),
        }
    }
    let shown = |(settings, vaults): (Option<SyncConfig>, Vec<PathBuf>)| {
        let names = vaults.iter().map(|vault| state.name_in_the_list(vault));
        let names: SharedString = names.collect::<Vec<_>>().join(", ").into();
        let vault = vaults[0].clone();
        let Some(settings) = settings else {
            return SignedOut {
                name: names,
                about: tr!("main.accounts.unreadable"),
                vault,
                can_sign_in: false,
                is_sure: false,
            };
        };
        SignedOut {
            name: display_untrusted(&settings.account_email),
            about: names,
            vault,
            can_sign_in: true,
            is_sure: settings.account_id.is_some(),
        }
    };
    accounts.into_iter().map(shown).collect()
}

/// Whether there is somebody to sign in for. Without that the rows are vaults, and
/// nothing is to be said about accounts.
pub fn asks_for_an_account(rows: &[SignedOut]) -> bool {
    rows.iter().any(|row| row.can_sign_in)
}

/// What the list is called for VoiceOver.
pub fn name_of_the_list(rows: &[SignedOut]) -> SharedString {
    match asks_for_an_account(rows) {
        true => tr!("main.accounts.which"),
        false => tr!("join.which.title"),
    }
}

/// Two accounts can have the same address. As long as nobody has noted which
/// one it is, somebody signs in for each vault.
fn is_one(one: &Option<SyncConfig>, other: &Option<SyncConfig>) -> bool {
    let id = |settings: &Option<SyncConfig>| settings.as_ref()?.account_id.clone();
    id(one).is_some() && id(one) == id(other)
}
