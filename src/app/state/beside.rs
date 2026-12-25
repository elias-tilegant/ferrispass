//! One more vault, made or joined in the window for it while the main window
//! is there. Whatever is on screen in the main window stays there, with its
//! overlay and what somebody has typed: the new vault comes in behind it, and
//! the main window goes to it once that window is done.

use gpui::Task;

use super::connect::fetch;
use super::open::FirstLook;
use super::*;
use crate::sync::shared_vault::Stop;

/// A shared vault that is on its way here. Nobody waits for it any more once
/// this is dropped, and then it does not come. Only one that was written at
/// that moment stays, on the list of vaults.
pub(crate) struct Fetching(ConnectOperationGate);

impl Drop for Fetching {
    fn drop(&mut self) {
        self.0.advance();
    }
}

impl AppState {
    /// Takes the vault at `path` in, unlocked, behind the one on screen. The
    /// unlock was `started` then. The main window changes only if it asks for
    /// the password of this vault itself. False if a lock still waits for a
    /// save: the vault stays locked then, and nobody may be told otherwise.
    #[must_use]
    pub(crate) fn unlock_behind(
        &mut self,
        path: PathBuf,
        document: VaultDocument,
        started: SystemTime,
        cx: &mut Context<Self>,
    ) -> bool {
        if matches!(self.vault, VaultStatus::LockedPendingSave) {
            return false;
        }
        // Never a second copy next to the one that is unlocked.
        if self.is_unlocked_path(&path) {
            return true;
        }
        if self.is_unlocking(&path) {
            self.begin_open(path.clone(), cx);
            self.unlock_started_at = Some(started);
            return self.finish_open_attempt(path, Ok(document), cx);
        }
        if !self.has_any_unlocked() {
            self.unlocked_since = Some(started);
        }
        let FirstLook {
            selection,
            selected_entry_id,
            visible_entries,
            selected_strength,
        } = FirstLook::at(&document);
        let session = ParkedSession {
            session_id: VaultSessionId::next(),
            document: Box::new(document),
            selection,
            selected_entry_id,
            search_query: String::new(),
            visible_entries,
            selected_strength,
            last_used: HashMap::new(),
            save_status: SaveStatus::default(),
            sync: None,
            sync_status: SyncStatus::default(),
            sync_history: Vec::new(),
        };
        self.parked.insert(path.clone(), session);
        // Escape on a lock screen goes to the vault somebody was in last, and
        // nobody has been in this one.
        self.parked_order.insert(0, path.clone());
        self.count_typed_unlock(&path, cx);
        self.list_behind(path.clone(), cx);
        self.greet();
        self.try_restore_sync_binding(path, cx);
        cx.notify();
        true
    }

    /// Puts the vault at `path` on the list, behind the one on screen: that is
    /// still the one FerrisPass begins with the next time.
    pub(crate) fn list_behind(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.recents.iter().any(|recent| recent.path == path) {
            return;
        }
        let first = self.recents.first().map(|recent| recent.path.clone());
        recents::push_front_in(&mut self.recents, path, recents::MAX_RECENTS);
        if first.is_some() && first == self.current_vault_path() {
            self.recents.swap(0, 1);
        }
        self.save_recents(cx);
        cx.notify();
    }

    /// Puts the shared vault `hit` on this Mac as `path`, connected to where
    /// it comes from, without a word to the main window. `tenant` is the
    /// organization the token is for.
    ///
    /// The token goes when the file is here. The vault gets its own from the
    /// keychain when it is unlocked, like on any other day.
    pub(crate) fn fetch_beside(
        &mut self,
        hit: DriveItemHit,
        token: AccessToken,
        tenant: Option<String>,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) -> (Fetching, Task<Fetched>) {
        let gate = ConnectOperationGate::default();
        let generation = gate.advance();
        let fetching = Fetching(gate.clone());
        let task_path = path.clone();
        let task = cx.background_spawn(async move {
            let fetched = fetch(&gate, generation, &hit, token, tenant, &task_path).await?;
            Ok::<_, crate::sync::service::ServiceError>(fetched.is_some())
        });
        let fetched = cx.spawn(async move |this, cx| {
            let result = task.await;
            let fetched = this.update(cx, |state, cx| match result {
                Ok(true) => {
                    state.list_behind(path, cx);
                    Fetched::Here
                }
                Ok(false) => Fetched::Dropped,
                Err(error) => {
                    // It stayed as the only way to end the connection.
                    if error.left_a_local_vault() {
                        state.list_behind(path, cx);
                    }
                    Fetched::Failed(Stop::from(&error))
                }
            });
            fetched.unwrap_or(Fetched::Dropped)
        });
        (fetching, fetched)
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Entity, TestAppContext};

    use super::*;
    use crate::domain::VaultGroup;

    const FRONT: &str = "/a/Persönlich.kdbx";
    const NEW: &str = "/a/Haus.kdbx";
    const OTHER: &str = "/a/Alt.kdbx";
    const THEN: SystemTime = SystemTime::UNIX_EPOCH;

    fn document(name: &str) -> VaultDocument {
        let root = VaultGroup {
            name: name.into(),
            ..Default::default()
        };
        VaultDocument::new(
            keepass::Database::new(),
            VaultSnapshot::new(root),
            "pw".into(),
            None,
        )
    }

    /// The main window with a vault on screen.
    fn in_front(cx: &mut TestAppContext) -> Entity<AppState> {
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, cx| {
            state.begin_open(FRONT.into(), cx);
            assert!(state.finish_open_attempt(FRONT.into(), Ok(document("a")), cx));
        });
        state
    }

    fn listed(state: &AppState) -> Vec<&str> {
        let paths = state.recents().iter().map(|recent| recent.path.to_str());
        paths.map(Option::unwrap).collect()
    }

    #[gpui::test]
    fn a_new_vault_comes_in_behind_the_one_on_screen(cx: &mut TestAppContext) {
        let state = in_front(cx);
        state.update(cx, |state, cx| {
            state.open_overlay(Overlay::AddEntry, cx);
            state.set_search_query("bank", cx);
            let session = state.active_vault_session_id;
            assert!(state.unlock_behind(NEW.into(), document("b"), THEN, cx));

            assert_eq!(state.vault_on_screen(), (Some(FRONT.into()), true));
            assert_eq!(state.active_vault_session_id, session);
            assert_eq!(state.overlay(), &Overlay::AddEntry);
            let VaultStatus::Open { search_query, .. } = state.vault_status() else {
                panic!("it is open");
            };
            assert_eq!(search_query, "bank");
            assert!(state.is_unlocked_path(Path::new(NEW)));
            assert_eq!(listed(state), [FRONT, NEW], "it still begins with that one");

            // Escape on a lock screen leads to where somebody was.
            state.request_password(OTHER.into(), cx);
            assert!(state.rehydrate_most_recent_park(cx));
            assert_eq!(state.current_vault_path(), Some(FRONT.into()));

            state.request_password(NEW.into(), cx);
            assert_eq!(state.vault_on_screen(), (Some(NEW.into()), true));
            assert!(state.is_unlocked_path(Path::new(FRONT)), "and that stays");
            assert_eq!(listed(state)[..2], [NEW, FRONT]);
        });
    }

    #[gpui::test]
    fn there_is_never_a_second_copy_of_a_vault(cx: &mut TestAppContext) {
        let state = in_front(cx);
        state.update(cx, |state, cx| {
            let session = state.active_vault_session_id;
            assert!(state.unlock_behind(FRONT.into(), document("again"), THEN, cx));
            assert!(state.parked.is_empty());
            assert_eq!(state.active_vault_session_id, session);

            // The main window asks for the same vault, and its key is made.
            state.request_password(NEW.into(), cx);
            state.begin_open(NEW.into(), cx);
            let attempt = state.open_attempt();
            assert!(state.unlock_behind(NEW.into(), document("b"), THEN, cx));
            assert_eq!(state.vault_on_screen(), (Some(NEW.into()), true));
            assert!(!state.parked.contains_key(Path::new(NEW)));
            assert!(!state.open_attempt_is_current(Path::new(NEW), attempt));
        });
    }

    #[gpui::test]
    fn nothing_comes_in_while_a_lock_waits_for_a_save(cx: &mut TestAppContext) {
        let state = in_front(cx);
        state.update(cx, |state, cx| {
            state.vault = VaultStatus::LockedPendingSave;
            assert!(!state.unlock_behind(NEW.into(), document("b"), THEN, cx));
            assert!(state.parked.is_empty());
        });
    }

    /// A Mac that wakes up asks whether whoever unlocked them is back.
    #[gpui::test]
    fn the_first_unlocked_vault_starts_the_clock(cx: &mut TestAppContext) {
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, cx| {
            assert!(state.unlock_behind(NEW.into(), document("b"), THEN, cx));
            assert_eq!(state.unlocked_since, Some(THEN));
            state.unlocked_since = None;
            assert!(state.unlock_behind(OTHER.into(), document("c"), THEN, cx));
            assert!(state.unlocked_since.is_none(), "that one was open before");

            // The main window was asking for the same one.
            let mut state = AppState::default();
            state.begin_open(NEW.into(), cx);
            assert!(state.unlock_behind(NEW.into(), document("b"), THEN, cx));
            assert_eq!(state.unlocked_since, Some(THEN), "and not since just now");
        });
    }

    #[gpui::test]
    fn an_unlock_beside_the_main_window_is_one(cx: &mut TestAppContext) {
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, cx| {
            assert!(!state.is_opening() && !state.has_anything_to_lock());
            state.set_held(Held::Unlock, true, cx);
            assert!(state.is_opening() && state.has_anything_to_lock());
            assert!(state.unlock_started_within(Duration::from_secs(60)));
            state.set_held(Held::Unlock, false, cx);
            assert!(!state.is_opening());
        });
    }

    #[gpui::test]
    fn a_vault_that_is_listed_keeps_its_place(cx: &mut TestAppContext) {
        let state = in_front(cx);
        state.update(cx, |state, cx| {
            state.list_behind(NEW.into(), cx);
            state.list_behind(OTHER.into(), cx);
            assert_eq!(listed(state), [FRONT, OTHER, NEW]);
            state.list_behind(NEW.into(), cx);
            assert_eq!(listed(state), [FRONT, OTHER, NEW]);
            // With nothing on screen the newest one is where to go on.
            state.vault = VaultStatus::Empty;
            state.list_behind("/a/Neuer.kdbx".into(), cx);
            assert_eq!(listed(state)[0], "/a/Neuer.kdbx");
        });
    }
}
