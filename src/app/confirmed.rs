//! Which production systems somebody has said yes to.
//!
//! The main window and quick access both ask before the first sign-in to a
//! production system. The yes belongs to the system, not to the entry it was
//! given on and not to the window that asked: two entries that sign in to the
//! same system ask once, and an entry that leads somewhere else by now asks
//! again. It counts until the vault locks.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use sha2::{Digest as _, Sha256};

use super::kinds::EntryKind;
use super::read::VaultSession;
use crate::domain::VaultEntry;
use crate::launch::sap::Logon;

/// What a sign-in goes to: the server, the instance, the system, the client
/// and the user, as SAP GUI gets them.
///
/// Some of them can be fields the vault protects, so this keeps a digest and
/// none of the values. There is no `Debug`: it belongs in no log.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct SignInTarget([u8; 32]);

impl SignInTarget {
    /// `kind` is what the whole entry is, protected fields included. `None`
    /// when SAP GUI could not sign in with the entry.
    pub fn of(entry: &VaultEntry, kind: &EntryKind) -> Option<Self> {
        let EntryKind::Sap(system) = kind else {
            return None;
        };
        let logon = Logon::of(entry)?;
        let sid = system.sid.as_ref().map(|sid| sid.as_str());
        let mut digest = Sha256::new();
        for part in [
            // Neither a server nor a user becomes another one by its case.
            logon.host.to_lowercase().as_str(),
            &logon.port,
            sid.unwrap_or_default(),
            &logon.client,
            &logon.user.trim().to_uppercase(),
        ] {
            // The length keeps the end of one apart from the start of the next.
            digest.update((part.len() as u64).to_le_bytes());
            digest.update(part.as_bytes());
        }
        Some(Self(digest.finalize().into()))
    }

    /// Some system, for a test that needs no entry.
    #[cfg(test)]
    pub(crate) fn for_test(system: u8) -> Self {
        Self([system; 32])
    }
}

/// The systems somebody said yes to, each with the vault it was said in for
/// as long as that one is unlocked. Every clone is the same list: `AppState`
/// has it, and the models of both windows read it and add to it.
#[derive(Clone, Default)]
pub struct Confirmed(Rc<RefCell<HashSet<(VaultSession, SignInTarget)>>>);

impl Confirmed {
    pub fn contains(&self, vault: VaultSession, target: SignInTarget) -> bool {
        self.0.borrow().contains(&(vault, target))
    }

    /// The other window hears of it with the next change of `AppState`,
    /// which every sign-in is.
    pub fn add(&self, vault: VaultSession, target: SignInTarget) {
        self.0.borrow_mut().insert((vault, target));
    }

    /// One vault goes, and what was said in it. The others stay unlocked.
    pub(crate) fn forget_vault(&self, vault: VaultSession) {
        self.0.borrow_mut().retain(|(said_in, _)| *said_in != vault);
    }

    /// Every vault locks.
    pub(crate) fn forget(&self) {
        self.0.borrow_mut().clear();
    }
}

impl std::fmt::Debug for Confirmed {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "Confirmed({})", self.0.borrow().len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::kinds;
    use crate::domain::CustomField;

    fn target(username: &str, fields: &[(&str, &str)]) -> Option<SignInTarget> {
        let entry = VaultEntry {
            title: "NHP 100".into(),
            username: username.into(),
            custom_fields: fields
                .iter()
                .map(|(key, value)| CustomField {
                    key: (*key).into(),
                    value: (*value).into(),
                    protected: false,
                })
                .collect(),
            ..Default::default()
        };
        SignInTarget::of(&entry, &kinds::classify(&entry, None))
    }

    const HOST: (&str, &str) = ("SAP_HOST", "nhp.example");
    const INSTANCE: (&str, &str) = ("SAP_INSTANCE", "00");

    #[test]
    fn each_part_of_a_sign_in_makes_another_target() {
        let same = target("NORA", &[HOST, INSTANCE]).expect("a sign-in");
        for (what, other) in [
            (
                "host",
                target("NORA", &[("SAP_HOST", "x.example"), INSTANCE]),
            ),
            ("instance", target("NORA", &[HOST, ("SAP_INSTANCE", "01")])),
            (
                "system",
                target("NORA", &[HOST, INSTANCE, ("SAP_SID", "NHX")]),
            ),
            (
                "client",
                target("NORA", &[HOST, INSTANCE, ("SAP_CLIENT", "200")]),
            ),
            ("user", target("OTTO", &[HOST, INSTANCE])),
            (
                "own user",
                target("NORA", &[HOST, INSTANCE, ("SAP_USER", "OTTO")]),
            ),
        ] {
            assert!(other.is_some_and(|other| other != same), "{what}");
        }
    }

    #[test]
    fn the_same_sign_in_written_differently_is_one_target() {
        let same = target("NORA", &[HOST, INSTANCE, ("SAP_CLIENT", "001")]);
        assert!(same.is_some());
        for (what, other) in [
            (
                "host",
                target(
                    "NORA",
                    &[
                        ("SAP_HOST", " NHP.Example "),
                        INSTANCE,
                        ("SAP_CLIENT", "001"),
                    ],
                ),
            ),
            (
                "instance",
                target(
                    "NORA",
                    &[HOST, ("SAP_INSTANCE", "3200"), ("SAP_CLIENT", "001")],
                ),
            ),
            (
                "client",
                target("NORA", &[HOST, INSTANCE, ("SAP_CLIENT", "1")]),
            ),
            (
                "user",
                target("nora", &[HOST, INSTANCE, ("SAP_CLIENT", "001")]),
            ),
            (
                "own user",
                target(
                    "OTTO",
                    &[HOST, INSTANCE, ("SAP_CLIENT", "001"), ("SAP_USER", "NORA")],
                ),
            ),
        ] {
            assert!(other == same, "{what}");
        }
    }

    #[test]
    fn an_entry_sap_gui_cannot_sign_in_with_has_no_target() {
        assert!(target("NORA", &[HOST]).is_none());
        assert!(target("NORA", &[INSTANCE]).is_none());
        assert!(target("NORA", &[]).is_none());
    }
}
