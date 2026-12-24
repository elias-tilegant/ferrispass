//! Selection, search, copying values, and the model the vault browser
//! renders.
//!
//! Most of the time the app picks the selected row itself: the first row on
//! opening a vault, on a new group or library view and on every new or
//! changed search, and after edits and sync merges the row it had or else
//! the first. Only `select_entry` records a row the user picked by hand, and
//! `selection_is_explicit` tells the two apart.

use std::rc::Weak;

use super::*;
use crate::app::kinds::{KEY_CVV, KEY_NUMBER, KEY_PIN, KEY_SSID};
use crate::app::registry::CommandId;

/// An entry the user picked by hand, and the list they picked it in.
#[derive(Debug)]
pub(super) struct ExplicitChoice {
    entry_id: String,
    /// The `visible_entries` list the choice was made in. Every place that
    /// rebuilds the list puts a new `Rc` there, so a rebuilt list never
    /// matches. Holding a `Weak` keeps the old allocation, so its address
    /// cannot be reused by a later list while the choice is held.
    list: Weak<Vec<VaultEntry>>,
}

impl AppState {
    pub fn select_group(&mut self, group_id: impl Into<String>, cx: &mut Context<Self>) {
        let group_id = group_id.into();

        let VaultStatus::Open {
            document,
            selection,
            selected_entry_id,
            search_query,
            visible_entries,
            selected_strength,
            last_used,
            ..
        } = &mut self.vault
        else {
            return;
        };

        let snapshot = document.snapshot();
        if snapshot.find_group(&group_id).is_none() {
            return;
        }

        *selection = LibrarySelection::Group(group_id);
        search_query.clear();
        let entries = entries_for_selection(snapshot, selection, "", last_used);
        *selected_entry_id = entries.first().map(|entry| entry.id.clone());
        *selected_strength = selected_entry_id
            .as_deref()
            .and_then(|id| document.strength_for_entry(id));
        *visible_entries = Rc::new(entries);
        self.explicit_selection = None;
        cx.notify();
    }

    pub fn select_library(&mut self, sel: LibrarySelection, cx: &mut Context<Self>) {
        let VaultStatus::Open {
            document,
            selection,
            selected_entry_id,
            search_query,
            visible_entries,
            selected_strength,
            last_used,
            ..
        } = &mut self.vault
        else {
            return;
        };
        if *selection == sel {
            return;
        }
        *selection = sel;
        search_query.clear();
        let entries = entries_for_selection(document.snapshot(), selection, "", last_used);
        *selected_entry_id = entries.first().map(|entry| entry.id.clone());
        *selected_strength = selected_entry_id
            .as_deref()
            .and_then(|id| document.strength_for_entry(id));
        *visible_entries = Rc::new(entries);
        self.explicit_selection = None;
        cx.notify();
    }

    /// Select an entry the user picked by hand: a click on its row, and later
    /// the arrow keys and Command-1 to 9. The choice counts as explicit until
    /// the list it was made in is rebuilt or the active vault changes.
    pub fn select_entry(&mut self, entry_id: impl Into<String>, cx: &mut Context<Self>) {
        let entry_id = entry_id.into();

        let VaultStatus::Open {
            document,
            selected_entry_id,
            visible_entries,
            selected_strength,
            ..
        } = &mut self.vault
        else {
            return;
        };

        if document.snapshot().find_entry(&entry_id).is_some() {
            *selected_strength = document.strength_for_entry(&entry_id);
            self.explicit_selection = Some(ExplicitChoice {
                entry_id: entry_id.clone(),
                list: Rc::downgrade(visible_entries),
            });
            *selected_entry_id = Some(entry_id.clone());
            self.ask_to_show(entry_id);
            cx.notify();
        }
    }

    /// Notes that the main window should show `entry_id`: "Show in
    /// FerrisPass", a new entry, a copy of one.
    pub(super) fn ask_to_show(&mut self, entry_id: String) {
        self.show_request = Some(entry_id);
    }

    /// The entry the new main window is to show, once. The window keeps a
    /// selection of its own and follows a request when it comes. Taking it
    /// means that no request is followed twice, and that the first one in
    /// another vault cannot be mistaken for an old one. Nothing is notified:
    /// the request itself was.
    pub fn take_show_request(&mut self) -> Option<String> {
        self.open_vault()?;
        self.show_request.take()
    }

    /// Makes `entry_id` the entry this state's own selection is on, for a
    /// command of the old window that acts on it. The new main window calls
    /// it right before it hands such a command over, and says whether somebody
    /// `picked` the entry there, which counts here as well
    /// ([`Self::selection_is_explicit`]). It is no request to show the entry.
    ///
    /// Returns whether the old selection is on it now; a command must not run
    /// otherwise, since it would take the first row of the list. An entry in
    /// the trash is not handed over: no such command is for it.
    #[must_use]
    pub fn hand_over_entry(
        &mut self,
        entry_id: &str,
        picked: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let selected = self.shown_entry_id() == Some(entry_id);
        let VaultStatus::Open {
            document,
            selection,
            selected_entry_id,
            search_query,
            visible_entries,
            selected_strength,
            last_used,
            ..
        } = &mut self.vault
        else {
            return false;
        };
        let snapshot = document.snapshot();
        let Some(entry) = snapshot.find_entry(entry_id) else {
            return false;
        };
        if entry.in_recycle_bin {
            return false;
        }
        if !selected {
            let place = LibrarySelection::AllItems;
            let entries = entries_for_selection(snapshot, &place, "", last_used);
            if entries.iter().all(|entry| entry.id != entry_id) {
                return false;
            }
            *selected_strength = document.strength_for_entry(entry_id);
            *selected_entry_id = Some(entry_id.to_string());
            *selection = place;
            search_query.clear();
            *visible_entries = Rc::new(entries);
            cx.notify();
        }
        self.explicit_selection = picked.then(|| ExplicitChoice {
            entry_id: entry_id.to_string(),
            list: Rc::downgrade(visible_entries),
        });
        true
    }

    /// Whether the row the list shows as selected is one the user picked by
    /// hand, rather than the first row the app selected for them. Anything
    /// that acts on the selection without asking, like Return on a
    /// production system, can tell the two apart with this.
    ///
    /// True only when all three hold:
    ///
    /// - a vault is open and the list shows a selected row. With nothing
    ///   shown there is nothing to have chosen, even when no choice is
    ///   recorded either;
    /// - that row is the entry the user picked. The row shown is what counts,
    ///   not `selected_entry_id`, which can point at an entry that left the
    ///   list while the first row is shown in its place (`shown_entry_id`);
    /// - the list is the very one the choice was made in. Whatever rebuilds
    ///   the list (a search, a group, an edit, a sync merge) makes the
    ///   selected row the app's pick again, even when it is the same entry.
    pub fn selection_is_explicit(&self) -> bool {
        let VaultStatus::Open {
            visible_entries, ..
        } = &self.vault
        else {
            return false;
        };
        let (Some(shown), Some(choice)) = (self.shown_entry_id(), &self.explicit_selection) else {
            return false;
        };
        choice.entry_id == shown && Weak::ptr_eq(&choice.list, &Rc::downgrade(visible_entries))
    }

    pub fn set_search_query(&mut self, query: impl Into<String>, cx: &mut Context<Self>) {
        let query = query.into();

        let VaultStatus::Open {
            document,
            selection,
            selected_entry_id,
            search_query,
            visible_entries,
            selected_strength,
            last_used,
            ..
        } = &mut self.vault
        else {
            return;
        };

        if *search_query == query {
            return;
        }

        *search_query = query;
        let entries =
            entries_for_selection(document.snapshot(), selection, search_query, last_used);
        // Every new query starts on its best match, even when the entry
        // selected before is still in the list: typing more is asking for
        // something else.
        *selected_entry_id = entries.first().map(|entry| entry.id.clone());
        *selected_strength = selected_entry_id
            .as_deref()
            .and_then(|id| document.strength_for_entry(id));
        *visible_entries = Rc::new(entries);
        self.explicit_selection = None;
        cx.notify();
    }

    pub fn clear_search(&mut self, cx: &mut Context<Self>) {
        let VaultStatus::Open {
            document,
            selection,
            selected_entry_id,
            search_query,
            visible_entries,
            selected_strength,
            last_used,
            ..
        } = &mut self.vault
        else {
            return;
        };

        if search_query.is_empty() {
            return;
        }

        search_query.clear();
        let entries = entries_for_selection(document.snapshot(), selection, "", last_used);
        *selected_entry_id = entries.first().map(|entry| entry.id.clone());
        *selected_strength = selected_entry_id
            .as_deref()
            .and_then(|id| document.strength_for_entry(id));
        *visible_entries = Rc::new(entries);
        self.explicit_selection = None;
        cx.notify();
    }

    /// Stamp the currently-selected entry as "just used" in the
    /// in-memory access log. Called from the AppShell after a
    /// successful password / username copy. No-op when no vault is
    /// open or no entry is selected. Doesn't notify - the
    /// `RecentlyUsed` list is rebuilt on the next selection change,
    /// which matches KeePassXC (the list is a snapshot, not live).
    pub fn mark_selected_used(&mut self) {
        if let Some(id) = self.shown_entry_id().map(str::to_string) {
            self.mark_entry_used(&id);
        }
    }

    /// Same as `mark_selected_used` but for an explicit entry id -
    /// used by the auto-type path, where the credential we just typed
    /// is the foreground-matched entry, not necessarily the one the
    /// user has selected in the sidebar. An entry in the trash is not used:
    /// it would come back into the list of those with the time of a copy that
    /// was made of it there.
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

    pub fn copy_selected_value(&self, kind: CopyValueKind) -> Option<Zeroizing<String>> {
        let model = self.vault_browser()?;
        let entry = model.selected_entry?;

        match kind {
            CopyValueKind::Username => non_empty_copy(entry.username).map(Zeroizing::new),
            CopyValueKind::Url => non_empty_copy(entry.url).map(Zeroizing::new),
            CopyValueKind::Password => {
                let VaultStatus::Open { document, .. } = &self.vault else {
                    return None;
                };

                document.password_for_entry(&entry.id)
            }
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

    pub fn vault_browser(&self) -> Option<VaultBrowserModel> {
        let VaultStatus::Open {
            document,
            selection,
            selected_entry_id,
            search_query,
            visible_entries,
            selected_strength,
            ..
        } = &self.vault
        else {
            return None;
        };

        let snapshot = document.snapshot_rc();
        let showing_search_results = !search_query.trim().is_empty();

        // Same rule as `shown_entry_id`, which the TOTP and recently-used
        // paths read; this one needs the whole entry rather than the id.
        let selected_entry = selected_entry_id
            .as_deref()
            .and_then(|id| visible_entries.iter().find(|entry| entry.id == id))
            .cloned()
            .or_else(|| visible_entries.first().cloned());

        let selection_label = selection_label_for(selection, &snapshot);

        Some(VaultBrowserModel {
            snapshot,
            selection: selection.clone(),
            selection_label,
            selected_entry_id: selected_entry.as_ref().map(|entry| entry.id.clone()),
            entries: Rc::clone(visible_entries),
            selected_entry,
            selected_strength: *selected_strength,
            search_query: search_query.clone(),
            showing_search_results,
        })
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
    pub fn ranked_for_panel(&self, query: &str, limit: usize) -> Vec<(VaultEntry, usize)> {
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
            .map(|(ranked, twins)| (ranked.entry.clone(), twins))
            .collect()
    }

    /// The password of the entry with this id in the open vault, for the
    /// quick access panel, which acts on its own selection rather than the
    /// main window's (`copy_selected_value`). `None` while no vault is open,
    /// for an unknown id and for an entry without a password.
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
