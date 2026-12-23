//! Touch ID on the page Locking and copying: one switch per vault, and the
//! Mac password in place of the finger.
//!
//! - Turning it on asks for the master password once, in place. The switch is
//!   on only after the password was checked and stored
//!   (`AppState::turn_on_touch_id`).
//! - Turning it off deletes the password from the keychain
//!   (`AppState::forget_biometric`). If that fails, the switch stays on.
//! - A locked vault cannot check a password, so there it can only be turned
//!   off.
//! - The limit of Touch ID is said whether it is on or off.

use std::path::PathBuf;

use gpui::{App, Entity, SharedString};

use super::{name_of, say, set};
use crate::app::services::settings::SettingsStore;
use crate::app::{AppState, TouchIdRefused};
use crate::tr;

/// Everything the rows depend on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    /// This Mac has a sensor, also one that is out of reach right now because
    /// the lid is closed.
    pub sensor: bool,
    /// The vaults in the list, in its order.
    pub vaults: Vec<VaultFacts>,
    /// The Mac password opens them as well.
    pub mac_password: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultFacts {
    pub path: PathBuf,
    pub name: SharedString,
    pub on: bool,
    pub open: bool,
}

/// The group Touch ID. `None` of it on a Mac without a sensor, unless there
/// is something to turn off.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TouchId {
    pub switches: Vec<Switch>,
    /// Once below all of them.
    pub about: SharedString,
    pub limit: SharedString,
    /// Only while Touch ID is on for some vault. Before that there is nothing
    /// it could stand in for.
    pub mac_password: Option<MacPassword>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Switch {
    pub path: PathBuf,
    pub name: SharedString,
    /// For VoiceOver.
    pub label: SharedString,
    pub on: bool,
    /// Why it cannot be turned on now. The switch is not enabled then.
    pub not_now: Option<SharedString>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MacPassword {
    pub name: SharedString,
    pub about: SharedString,
    pub on: bool,
}

impl Facts {
    pub fn read(state: &Entity<AppState>, cx: &mut App) -> Self {
        let mac_password = SettingsStore::handle(cx)
            .read(cx)
            .get()
            .biometric_allow_passcode_fallback;
        let state = state.read(cx);
        let store = state.biometric_store();
        Self {
            sensor: store.is_available() || store.is_supported(),
            vaults: state
                .recents()
                .iter()
                .map(|recent| VaultFacts {
                    path: recent.path.clone(),
                    name: name_of(&recent.path, state),
                    on: state.uses_touch_id(&recent.path),
                    open: state.is_unlocked_path(&recent.path),
                })
                .collect(),
            mac_password,
        }
    }

    pub fn group(&self) -> Option<TouchId> {
        let any_on = self.vaults.iter().any(|vault| vault.on);
        // Without a sensor nobody is offered it. What is on can go off.
        let shown = |vault: &&VaultFacts| self.sensor || vault.on;
        let switches: Vec<Switch> = self
            .vaults
            .iter()
            .filter(shown)
            .map(|vault| Switch {
                path: vault.path.clone(),
                name: vault.name.clone(),
                label: tr!("vault_settings.touch_id.switch", vault = vault.name),
                on: vault.on,
                not_now: (!vault.on && !vault.open)
                    .then(|| tr!("vault_settings.touch_id.unlock_first")),
            })
            .collect();
        (!switches.is_empty()).then(|| TouchId {
            switches,
            about: if any_on {
                tr!("vault_settings.touch_id.turned_on")
            } else {
                tr!("vault_settings.touch_id.off")
            },
            limit: tr!("vault_settings.touch_id.limit"),
            mac_password: any_on.then(|| MacPassword {
                name: tr!("vault_settings.touch_id.mac_password.name"),
                about: tr!("vault_settings.touch_id.mac_password.about"),
                on: self.mac_password,
            }),
        })
    }
}

/// What stands above the password field that turns it on for `vault`.
pub fn ask(vault: &SharedString) -> SharedString {
    tr!("vault_settings.touch_id.ask", vault = vault)
}

/// The button next to that field.
pub fn turn_on() -> SharedString {
    tr!("vault_settings.touch_id.turn_on")
}

/// Why it is not on after the button was pressed.
pub fn refused(why: TouchIdRefused) -> SharedString {
    match why {
        TouchIdRefused::WrongPassword => tr!("vault_settings.touch_id.wrong"),
        TouchIdRefused::PasswordChanging => tr!("vault_settings.touch_id.changing"),
        TouchIdRefused::NotStored => tr!("vault_settings.touch_id.not_stored"),
        TouchIdRefused::Locked => say([
            tr!("vault_settings.new_password.locked"),
            tr!("vault_settings.touch_id.unlock_first"),
        ]),
    }
}

/// `AppState::forget_biometric` said no: the switch is still on.
pub fn not_turned_off() -> SharedString {
    tr!("vault_settings.touch_id.not_deleted")
}

pub fn set_mac_password(on: bool, cx: &mut App) {
    set(
        |settings| settings.biometric_allow_passcode_fallback = on,
        cx,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault(name: &str, on: bool, open: bool) -> VaultFacts {
        VaultFacts {
            path: name.into(),
            name: name.to_owned().into(),
            on,
            open,
        }
    }

    fn group(sensor: bool, vaults: Vec<VaultFacts>) -> Option<TouchId> {
        let facts = Facts {
            sensor,
            vaults,
            mac_password: true,
        };
        facts.group()
    }

    /// Only an unlocked vault can check the password that turns it on.
    #[test]
    fn a_locked_vault_can_only_be_turned_off() {
        let vaults = vec![
            vault("off, open", false, true),
            vault("off, locked", false, false),
            vault("on, open", true, true),
            vault("on, locked", true, false),
        ];
        let shown = group(true, vaults).expect("it is shown");
        let blocked: Vec<bool> = shown
            .switches
            .iter()
            .map(|switch| switch.not_now.is_some())
            .collect();
        assert_eq!(blocked, [false, true, false, false]);
    }

    #[test]
    fn the_mac_password_stands_in_for_nothing_while_no_vault_uses_a_finger() {
        let off = group(true, vec![vault("one", false, true)]).expect("it is shown");
        assert_eq!(off.mac_password, None);
        assert!(off.about.contains("puts the master password"));
        let on = vec![vault("one", false, true), vault("two", true, false)];
        let on = group(true, on).expect("it is shown");
        assert!(on.mac_password.is_some_and(|row| row.on));
        assert!(on.about.contains("it is deleted there"));
        assert_eq!(on.limit, off.limit, "it is said either way");
    }

    #[test]
    fn without_a_sensor_there_is_only_something_to_turn_off() {
        assert_eq!(group(false, vec![vault("one", false, true)]), None);
        assert_eq!(group(true, Vec::new()), None);
        let vaults = vec![vault("one", false, true), vault("two", true, true)];
        let shown = group(false, vaults).expect("one is on");
        assert_eq!(shown.switches.len(), 1);
        assert!(shown.switches[0].on);
    }
}
