//! Touch ID on the page Locking and copying: one switch per vault, and the
//! Mac password in place of the finger.
//!
//! - Turning it on asks for the master password once, in place. The switch is
//!   on only after the password was checked and stored
//!   (`AppState::turn_on_touch_id`).
//! - Turning it off deletes the password from the keychain
//!   (`AppState::forget_biometric`). If that fails, the switch stays on.
//! - A locked vault cannot check a password, so there it can only be turned
//!   off. The same holds for a vault that has none.
//! - A password in the keychain that no longer fits is said at its switch for
//!   as long as it is there.
//! - Fingers are spoken of on a Mac with a sensor alone. There the limit of
//!   Touch ID is said whether it is on or off.

use std::path::PathBuf;

use gpui::{App, Entity, SharedString};

use super::{change, say};
use crate::app::services::settings::SettingsStore;
use crate::app::{AppState, TouchIdRefused};
use crate::tr;
use crate::ui::vm::main::sort_by_name;

/// Everything the rows depend on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    /// This Mac has a sensor, also one that is out of reach right now because
    /// the lid is closed.
    pub sensor: bool,
    /// The vaults in the list, by name.
    pub vaults: Vec<VaultFacts>,
    /// The Mac password opens them as well.
    pub mac_password: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultFacts {
    pub path: PathBuf,
    pub name: SharedString,
    /// Others get to it as well, for certain.
    pub shared: bool,
    pub on: bool,
    /// The password Touch ID has for it is from before the last change.
    pub outdated: bool,
    pub open: bool,
    /// A locked one keeps to itself whether it has one, and counts as if.
    pub has_password: bool,
}

/// The group Touch ID. `None` of it on a Mac without a sensor, unless there
/// is something to turn off.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TouchId {
    pub switches: Vec<Switch>,
    /// Once below all of them.
    pub about: SharedString,
    pub limit: Option<SharedString>,
    /// Only while Touch ID is on for some vault and can open it. Before that
    /// there is nothing it could stand in for.
    pub mac_password: Option<MacPassword>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Switch {
    pub path: PathBuf,
    pub name: SharedString,
    pub shared: bool,
    /// For VoiceOver.
    pub label: SharedString,
    pub on: bool,
    /// Whether the switch is enabled. If not, `note` says why.
    pub enabled: bool,
    pub note: Option<SharedString>,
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
        let recents = state.recents().iter();
        let mut vaults: Vec<VaultFacts> = recents
            .map(|recent| VaultFacts {
                path: recent.path.clone(),
                name: state.name_in_the_list(&recent.path),
                shared: state.others_get_to_it(&recent.path),
                on: state.uses_touch_id(&recent.path),
                outdated: state.touch_id_is_outdated(&recent.path),
                open: state.is_unlocked_path(&recent.path),
                has_password: state.has_password(&recent.path).unwrap_or(true),
            })
            .collect();
        sort_by_name(&mut vaults, |vault| &vault.path);
        Self {
            sensor: has_sensor(state),
            vaults,
            mac_password,
        }
    }

    pub fn group(&self) -> Option<TouchId> {
        // Without a sensor nobody is offered it. What is on can go off.
        let shown = |vault: &&VaultFacts| self.sensor || vault.on;
        let switches: Vec<Switch> = self
            .vaults
            .iter()
            .filter(shown)
            .map(|vault| switch(vault, self.sensor))
            .collect();
        let on = switches.iter().filter(|switch| switch.on).count();
        // Where the old password is still stored, the lock screen offers
        // neither. Without a sensor nobody can store the new one.
        let opens = |vault: &VaultFacts| vault.on && (self.sensor || !vault.outdated);
        let opens_any = self.vaults.iter().any(opens);
        (!switches.is_empty()).then(|| TouchId {
            switches,
            about: match on {
                0 => tr!("vault_settings.touch_id.off"),
                1 => tr!("vault_settings.touch_id.turned_on"),
                _ => tr!("vault_settings.touch_id.several_on"),
            },
            limit: self.sensor.then(|| tr!("vault_settings.touch_id.limit")),
            mac_password: opens_any.then(|| MacPassword {
                name: tr!("vault_settings.touch_id.mac_password.name"),
                about: if self.sensor {
                    tr!("vault_settings.touch_id.mac_password.about")
                } else {
                    tr!("vault_settings.touch_id.mac_password.without_a_sensor")
                },
                on: self.mac_password,
            }),
        })
    }
}

/// This Mac has a sensor, also one that is out of reach right now.
pub(super) fn has_sensor(state: &AppState) -> bool {
    let store = state.biometric_store();
    store.is_available() || store.is_supported()
}

/// The password in the keychain is from before the last change. Only a sensor
/// makes it possible to turn it on again.
pub(super) fn outdated(sensor: bool) -> SharedString {
    if sensor {
        tr!("vault_settings.touch_id.outdated")
    } else {
        tr!("vault_settings.touch_id.outdated_for_good")
    }
}

fn switch(vault: &VaultFacts, sensor: bool) -> Switch {
    let (enabled, note) = match vault {
        VaultFacts {
            on: true, outdated, ..
        } => (true, outdated.then(|| self::outdated(sensor))),
        VaultFacts { open: false, .. } => {
            (false, Some(tr!("vault_settings.touch_id.unlock_first")))
        }
        VaultFacts {
            has_password: false,
            ..
        } => (false, Some(tr!("vault_settings.touch_id.no_password"))),
        _ => (true, None),
    };
    let spoken = match vault.shared {
        true => tr!("main.place.in_shared_vault", vault = vault.name),
        false => vault.name.clone(),
    };
    Switch {
        path: vault.path.clone(),
        name: vault.name.clone(),
        shared: vault.shared,
        label: tr!("vault_settings.touch_id.switch", vault = spoken),
        on: vault.on,
        enabled,
        note,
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

/// Why that button cannot do anything yet, and what a press says then.
pub fn nothing_typed() -> SharedString {
    tr!("lock.error.nothing_entered")
}

/// Why it is not on after the button was pressed.
pub fn refused(why: TouchIdRefused) -> SharedString {
    match why {
        TouchIdRefused::WrongPassword => tr!("vault_settings.touch_id.wrong"),
        TouchIdRefused::PasswordChanging => tr!("vault_settings.touch_id.changing"),
        TouchIdRefused::NotStored => tr!("vault_settings.touch_id.not_stored"),
        TouchIdRefused::NoPassword => tr!("vault_settings.touch_id.no_password"),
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
    change(cx, |settings| {
        settings.biometric_allow_passcode_fallback = on;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault(name: &str, on: bool, open: bool) -> VaultFacts {
        VaultFacts {
            path: name.into(),
            name: name.to_owned().into(),
            shared: false,
            on,
            outdated: false,
            open,
            has_password: true,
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

    /// Only an unlocked vault can check the password that turns it on, and
    /// only one that has a password. What is on goes off in any case.
    #[test]
    fn a_switch_that_cannot_be_turned_on_says_why() {
        let without = |on| VaultFacts {
            has_password: false,
            ..vault("without a password", on, true)
        };
        let vaults = vec![
            vault("off, open", false, true),
            vault("off, locked", false, false),
            without(false),
            vault("on, open", true, true),
            vault("on, locked", true, false),
            without(true),
        ];
        let shown = group(true, vaults).expect("it is shown");
        let notes: Vec<Option<&str>> = shown
            .switches
            .iter()
            .map(|switch| {
                assert_eq!(switch.enabled, switch.note.is_none(), "{switch:?}");
                switch.note.as_deref()
            })
            .collect();
        assert_eq!(
            notes,
            [
                None,
                Some("Touch ID can only be turned on while the vault is unlocked."),
                Some("This vault unlocks without a master password. Touch ID needs one."),
                None,
                None,
                None,
            ]
        );
    }

    /// Off and on again is the way out, so the switch is enabled.
    #[test]
    fn a_password_that_no_longer_fits_is_said_at_its_switch() {
        for open in [true, false] {
            let outdated = VaultFacts {
                outdated: true,
                ..vault("one", true, open)
            };
            let shown = group(true, vec![outdated, vault("two", true, true)]);
            let [one, two] = &shown.expect("it is shown").switches[..] else {
                panic!("two switches");
            };
            assert!(one.enabled && one.on);
            let note = one.note.as_deref().expect("it says so");
            assert!(note.contains("old master password"), "{note}");
            assert_eq!(two.note, None);
        }
    }

    #[test]
    fn the_mac_password_stands_in_for_nothing_while_no_vault_uses_a_finger() {
        let off = group(true, vec![vault("one", false, true)]).expect("it is shown");
        assert_eq!(off.mac_password, None);
        assert!(off.about.contains("keeps the master password"));
        let on = vec![vault("one", false, true), vault("two", true, false)];
        let on = group(true, on).expect("it is shown");
        assert!(on.mac_password.is_some_and(|row| row.on));
        assert!(
            on.about
                .contains("The master password is in your login keychain")
        );
        assert!(on.limit.is_some());
        assert_eq!(on.limit, off.limit, "it is said either way");
        let both = vec![vault("one", true, true), vault("two", true, false)];
        let both = group(true, both).expect("it is shown");
        assert!(both.about.contains("The master passwords"));
    }

    /// The Mac password still opens the vault there, and nobody has a finger
    /// to do it with.
    #[test]
    fn without_a_sensor_there_is_only_something_to_turn_off() {
        assert_eq!(group(false, vec![vault("one", false, true)]), None);
        assert_eq!(group(true, Vec::new()), None);
        let vaults = vec![vault("one", false, true), vault("two", true, true)];
        let shown = group(false, vaults).expect("one is on");
        assert_eq!(shown.switches.len(), 1);
        assert!(shown.switches[0].on && shown.switches[0].enabled);
        assert_eq!(shown.limit, None);
        let mac_password = shown.mac_password.expect("it can be turned off");
        assert!(!format!("{} {}", shown.about, mac_password.about).contains("finger"));
    }

    /// The lock screen offers nothing for a password that no longer fits, and
    /// there nobody can store the new one.
    #[test]
    fn without_a_sensor_an_old_password_can_only_go() {
        let outdated = |name| VaultFacts {
            outdated: true,
            ..vault(name, true, true)
        };
        let both = || vec![outdated("one"), outdated("two")];
        let shown = group(false, both()).expect("they are on");
        assert_eq!(shown.mac_password, None, "it opens neither");
        let note = shown.switches[0].note.as_deref().expect("it says so");
        assert!(note.ends_with("Turn Touch ID off."), "{note}");
        let shown = group(false, vec![outdated("one"), vault("two", true, true)]);
        assert!(shown.expect("they are on").mac_password.is_some());
        let shown = group(true, both()).expect("they are on");
        assert!(shown.mac_password.is_some(), "off and on again helps");
    }

    #[test]
    fn a_password_that_stays_in_the_keychain_is_said() {
        let said = not_turned_off();
        assert!(said.contains("login keychain") && said.contains("Touch ID stays on"));
    }
}
