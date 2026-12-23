//! Whether signing in to SAP GUI is something the open vaults are for.

use super::*;

impl AppState {
    /// Whether an open vault, shown or not, has an entry that FerrisPass can
    /// sign in to SAP GUI with. The setting for the launch file is there only
    /// then: nobody else has to hear of SAP. An entry in the Recycle Bin does
    /// not count.
    ///
    /// This looks at every entry until it finds one. It is meant for a page
    /// that opens and for a vault that opens or locks, not for every frame.
    pub fn has_sap_sign_in(&self) -> bool {
        let shown = match &self.vault {
            VaultStatus::Open { document, .. } => Some(document),
            _ => None,
        };
        let others = self.parked.values().map(|session| &session.document);
        shown.into_iter().chain(others).any(|document| {
            let entries = document.snapshot().live_entries();
            entries
                .into_iter()
                .any(|entry| crate::launch::primary_launcher_for(entry).is_some())
        })
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use std::path::PathBuf;

    use ::keepass::db::{Database, fields};

    use super::*;
    use crate::keepass::repository::snapshot_from_database;

    /// A vault with one entry, which has what SAP GUI needs or does not.
    fn vault(sap: bool) -> VaultDocument {
        let mut db = Database::new();
        {
            let mut root = db.root_mut();
            let mut entry = root.add_entry();
            entry.set_unprotected(fields::TITLE, "Payroll");
            for (name, value) in [
                ("SAP_SID", "PRD"),
                ("SAP_HOST", "sap.example.org"),
                ("SAP_INSTANCE", "00"),
                ("SAP_CLIENT", "100"),
            ] {
                if sap {
                    entry.set_unprotected(name, value);
                }
            }
        }
        let snapshot = snapshot_from_database(&db);
        VaultDocument::new(db, snapshot, "pw".into(), None)
    }

    fn at(name: &str) -> PathBuf {
        format!("/nonexistent/ferrispass-launch-file/{name}.kdbx").into()
    }

    #[test]
    fn only_an_open_vault_with_such_an_entry_counts() {
        let mut state = AppState::default();
        assert!(!state.has_sap_sign_in());
        state.open_for_test(at("home"), vault(false));
        assert!(!state.has_sap_sign_in());
        state.park_active();
        state.open_for_test(at("work"), vault(true));
        assert!(state.has_sap_sign_in());
        // Behind the one that is shown, and open.
        state.park_active();
        state.open_for_test(at("club"), vault(false));
        assert!(state.has_sap_sign_in());
        state.lock_vault_now();
        assert!(!state.has_sap_sign_in());
    }
}
