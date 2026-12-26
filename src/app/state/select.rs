//! What a window needs of one entry: the way to show it, that it was used,
//! and the values that are copied from it. Which entry is selected and what
//! is searched for is known by each window itself (`ui::vm`).

use super::*;
use crate::app::kinds::{KEY_CVV, KEY_NUMBER, KEY_PIN, KEY_SSID};
use crate::app::registry::CommandId;

impl AppState {
    /// Asks the main window to show an entry of the vault on screen: "Show in
    /// FerrisPass" in quick access. False if there is nothing to show, because
    /// the vault was locked meanwhile or the entry has gone for good. Then
    /// nothing in the window moves. An entry in the trash is shown there.
    pub fn show_entry(&mut self, entry_id: &str, cx: &mut Context<Self>) -> bool {
        let is_there = self
            .open_vault()
            .is_some_and(|vault| vault.snapshot().find_entry(entry_id).is_some());
        if is_there {
            self.ask_to_show(entry_id.to_string());
            cx.notify();
        }
        is_there
    }

    /// Notes that the main window should show `entry_id`: one that somebody
    /// asked for, a new entry, a copy of one.
    pub(super) fn ask_to_show(&mut self, entry_id: String) {
        self.show_request = Some(entry_id);
    }

    /// The entry the main window is to show, once. The window keeps a
    /// selection of its own and follows a request when it comes. Taking it
    /// means that no request is followed twice, and that the first one in
    /// another vault cannot be mistaken for an old one. Nothing is notified:
    /// the request itself was.
    pub fn take_show_request(&mut self) -> Option<String> {
        self.open_vault()?;
        self.show_request.take()
    }

    /// Notes in the in-memory access log that the entry was used just now: a
    /// value of it was copied, typed or opened. Nobody is notified. The list
    /// of those used last is built anew when it is opened the next time, so
    /// that no row moves away under the mouse. An entry in the trash is not
    /// used: it would come back into the list of those with the time of a copy
    /// that was made of it there.
    pub fn mark_entry_used(&mut self, entry_id: &str) {
        let VaultStatus::Open {
            document,
            last_used,
            ..
        } = &mut self.vault
        else {
            return;
        };
        let entry = document.snapshot().find_entry(entry_id);
        if entry.is_some_and(|entry| !entry.in_recycle_bin) {
            last_used.insert(entry_id.to_string(), Local::now());
        }
    }

    /// Read a single custom-field value off any entry by id. Drives
    /// the detail-panel "Additional fields" copy buttons and the
    /// launcher path's per-key lookups. Returns `None` when no vault
    /// is open, the entry doesn't exist, or the field is unset.
    pub fn custom_field_value(&self, entry_id: &str, key: &str) -> Option<Zeroizing<String>> {
        let VaultStatus::Open { document, .. } = &self.vault else {
            return None;
        };
        document.custom_field_value(entry_id, key)
    }

    /// What `command` copies of the entry with this id. `None` if the entry
    /// has no such value, and for a command that copies none. A one-time code
    /// has a clock of its own, see [`Self::totp_for_entry`].
    pub fn value_copied_by(&self, command: CommandId, entry_id: &str) -> Option<Zeroizing<String>> {
        let VaultStatus::Open { document, .. } = &self.vault else {
            return None;
        };
        let entry = || document.snapshot().find_entry(entry_id);
        let field = |key: &str| document.custom_field_value(entry_id, key);
        let value = match command {
            CommandId::ENTRY_COPY_PASSWORD => return document.password_for_entry(entry_id),
            CommandId::ENTRY_COPY_USERNAME => Zeroizing::new(entry()?.username.clone()),
            CommandId::ENTRY_COPY_URL => Zeroizing::new(entry()?.url.clone()),
            CommandId::ENTRY_COPY_NETWORK => field(KEY_SSID)?,
            CommandId::ENTRY_COPY_NUMBER => field(KEY_NUMBER)?,
            CommandId::ENTRY_COPY_PIN => field(KEY_PIN)?,
            CommandId::ENTRY_COPY_SECURITY_CODE => field(KEY_CVV)?,
            _ => return None,
        };
        (!value.trim().is_empty()).then_some(value)
    }

    /// The quick access panel's list for `query` in the open vault, at most
    /// `limit` entries: what the search lists for a query with words, the
    /// favorites, the recently used entries and the rest for an empty one
    /// (`search::panel::rank_for_panel`). Each comes with how many of the
    /// listed entries stand for the same system as it, itself included
    /// (`search::panel::twins`). Empty while no vault is open.
    ///
    /// The panel keeps a selection of its own. This reads the open vault and
    /// leaves the main window's search and selection alone.
    pub fn ranked_for_panel(&self, query: &str, limit: usize) -> Vec<(&VaultEntry, usize)> {
        let VaultStatus::Open {
            document,
            last_used,
            ..
        } = &self.vault
        else {
            return Vec::new();
        };
        let mut listed =
            crate::app::search::panel::rank_for_panel(document.snapshot(), query, last_used);
        listed.truncate(limit);
        let twins = crate::app::search::panel::twins(&listed);
        listed
            .into_iter()
            .zip(twins)
            .map(|(ranked, twins)| (ranked.entry, twins))
            .collect()
    }

    /// The password of the entry with this id in the open vault, for the
    /// window that acts on it. `None` while no vault is open, for an unknown id
    /// and for an entry without a password.
    pub fn password_for_entry(&self, entry_id: &str) -> Option<Zeroizing<String>> {
        let VaultStatus::Open { document, .. } = &self.vault else {
            return None;
        };
        document.password_for_entry(entry_id)
    }

    /// The one-time code at `now` (`services::one_time_code::now`) of the
    /// entry with this id in the open vault. `None` while no vault is open
    /// and for an entry without one.
    pub fn totp_for_entry(&self, entry_id: &str, now: std::time::Duration) -> Option<OtpDisplay> {
        let VaultStatus::Open { document, .. } = &self.vault else {
            return None;
        };
        document.totp_for_entry_at(entry_id, now)
    }
}
