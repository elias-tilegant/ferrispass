//! Syncing seen across every unlocked vault at once, for the menu bar item.
//!
//! What leaves this file is a count, a time and what a sync still needs from
//! the user. A vault's path or name never does.

use super::*;

/// How the unlocked vaults that sync are doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SyncOverview {
    /// Whether any of them syncs at all.
    pub syncs: bool,
    /// The time by which every one of them had been synced, so with several
    /// the oldest of their last times. `None` as long as one of them has not
    /// been synced since the app started.
    pub synced: Option<DateTime<Local>>,
    /// What keeps one of them from being in step with its cloud copy. The
    /// worst of it, if there are several.
    pub trouble: Option<SyncTrouble>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SyncTrouble {
    /// The last sync did not work. The next one may.
    Failed,
    /// None will work before the user has decided something.
    Waits,
}

/// What a sync of every vault cannot do without the main window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncNeeds {
    Nothing,
    /// The vault in view has a conflict to decide, or only vaults that are
    /// not in view are left and each of them waits for the user.
    Window,
    /// What the vault in view waits for is in the sync settings: a sign-in
    /// that has expired, or a cloud copy that now takes longer to unlock.
    Settings,
}

impl AppState {
    /// How many vaults are unlocked, the active one and the parked ones. It
    /// is 0 exactly when [`Self::has_any_unlocked`] says no.
    pub fn unlocked_count(&self) -> usize {
        self.unlocked().count()
    }

    pub fn sync_overview(&self) -> SyncOverview {
        let vaults: Vec<_> = self.unlocked().filter(UnlockedVault::syncs).collect();
        SyncOverview {
            syncs: !vaults.is_empty(),
            synced: vaults
                .iter()
                .map(|vault| self.last_synced.get(vault.path).copied())
                .collect::<Option<Vec<_>>>()
                .and_then(|times| times.into_iter().min()),
            trouble: vaults
                .iter()
                .filter_map(|vault| match self.waits_for(vault) {
                    Some(_) => Some(SyncTrouble::Waits),
                    None => matches!(
                        vault.status,
                        SyncStatus::Failed(_) | SyncStatus::Question { .. }
                    )
                    .then_some(SyncTrouble::Failed),
                })
                .max(),
        }
    }

    /// Syncs every unlocked vault that can. A vault that is syncing already
    /// or waits for the user is left alone, and the return value says what is
    /// still up to them.
    ///
    /// A conflict that only comes up now is put off, as in a check in the
    /// background: nobody may be looking at the main window, and its conflict
    /// screen would hold up the background syncs of every vault.
    pub fn sync_every_vault_now(&mut self, cx: &mut Context<Self>) -> SyncNeeds {
        let mut needs = SyncNeeds::Nothing;
        let mut waiting = false;
        let mut ready = Vec::new();
        for vault in self.unlocked().filter(UnlockedVault::syncs) {
            match self.waits_for(&vault) {
                Some(wait) if vault.active => {
                    needs = match wait {
                        Wait::SignIn | Wait::Cost => SyncNeeds::Settings,
                        Wait::Conflict | Wait::PutOff => SyncNeeds::Window,
                    };
                    // Only another sync brings up the screen that decides it,
                    // and the window it is in comes forward.
                    if wait == Wait::PutOff {
                        ready.push((vault.path.to_path_buf(), true));
                    }
                }
                Some(_) => waiting = true,
                None => match SyncActivity::of(vault.status) {
                    // The other password may be the right one by now.
                    SyncActivity::Resting | SyncActivity::Failed | SyncActivity::Waiting => {
                        ready.push((vault.path.to_path_buf(), false));
                    }
                    SyncActivity::Busy | SyncActivity::Inactive => {}
                },
            }
        }
        if waiting && ready.is_empty() && needs == SyncNeeds::Nothing {
            needs = SyncNeeds::Window;
        }
        for (path, may_ask) in ready {
            if let Some(session) = self.sync_session_for(&path) {
                self.sync_now_for_path_inner(&path, session, may_ask, None, cx);
            }
        }
        needs
    }

    /// What only the user can do before `vault` syncs again. The status alone
    /// does not tell: a question that came up in the background is a sync
    /// that failed, and a sync that failed can be tried again.
    fn waits_for(&self, vault: &UnlockedVault) -> Option<Wait> {
        match vault.status {
            SyncStatus::Reconnect { .. } => Some(Wait::SignIn),
            SyncStatus::Conflict(_) => Some(Wait::Conflict),
            SyncStatus::Waiting => Some(Wait::PutOff),
            // The cost comes first. Until it is allowed, nobody can look at
            // what the cloud copy has.
            SyncStatus::Question {
                about: SyncQuestion::Cost { .. },
                ..
            } => Some(Wait::Cost),
            SyncStatus::Failed(_) if self.deferred_conflicts.contains_key(vault.path) => {
                Some(Wait::PutOff)
            }
            _ => None,
        }
    }

    fn unlocked(&self) -> impl Iterator<Item = UnlockedVault<'_>> {
        let active = match &self.vault {
            VaultStatus::Open { path, .. } => Some(UnlockedVault {
                path,
                active: true,
                bound: self.sync.is_some(),
                connecting: self.connect_flow.is_some(),
                status: &self.sync_status,
            }),
            _ => None,
        };
        let shown = active.as_ref().map(|vault| vault.path);
        let parked = self
            .parked
            .iter()
            .filter(move |(path, _)| Some(path.as_path()) != shown)
            .map(|(path, session)| UnlockedVault {
                path,
                active: false,
                bound: session.sync.is_some(),
                connecting: false,
                status: &session.sync_status,
            });
        active.into_iter().chain(parked)
    }
}

/// Why a vault cannot sync without the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wait {
    SignIn,
    /// The cloud copy takes longer to unlock than was ever allowed.
    Cost,
    /// The conflict screen is open.
    Conflict,
    /// A conflict that came up while nobody could be asked, or a merge that
    /// waits until the vault can be saved.
    PutOff,
}

struct UnlockedVault<'a> {
    path: &'a Path,
    active: bool,
    bound: bool,
    /// The user is setting up a sync for it right now.
    connecting: bool,
    status: &'a SyncStatus,
}

impl UnlockedVault<'_> {
    /// A vault whose sign-in is being restored, failed or has expired still
    /// syncs, though it has no live binding. One that is only being connected
    /// does not yet, also when that failed.
    fn syncs(&self) -> bool {
        self.bound
            || match self.status {
                SyncStatus::Disconnected | SyncStatus::Idle | SyncStatus::Connecting => false,
                SyncStatus::Failed(_) => !self.connecting,
                _ => true,
            }
    }
}

#[cfg(test)]
impl AppState {
    /// Gives the unlocked vault at `path` a sync binding and `status`, the
    /// way a finished sync does. The binding leads nowhere.
    pub(crate) fn sync_for_test(
        &mut self,
        path: &Path,
        status: SyncStatus,
        cx: &mut Context<Self>,
    ) {
        use crate::sync::auth::AccessToken;
        let mut config = SyncConfig::new_icloud(
            path.to_path_buf(),
            path.to_path_buf(),
            String::new(),
            String::new(),
        );
        config.account_email = "SENTINEL-ACCOUNT-7Qx@example.invalid".into();
        config.remote_url = "https://example.invalid/SENTINEL-REMOTE-7Qx.kdbx".into();
        let binding = SyncBinding {
            config,
            access_token: AccessToken {
                access_token: String::new(),
                refresh_token: String::new(),
                expires_at: SystemTime::now() + Duration::from_secs(3600),
            },
        };
        let session = self.sync_session_for(path).expect("an unlocked vault");
        assert!(self.rebind_sync_for_session(path, session, binding));
        self.apply_sync_status(path, status, cx);
    }

    /// Leaves the synced vault at `path` as a check in the background does
    /// that met a conflict.
    pub(crate) fn put_off_conflict_for_test(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.deferred_conflicts
            .insert(path.to_path_buf(), "remote-revision".into());
        self.apply_sync_status(path, SyncStatus::Failed("Remote conflict".into()), cx);
    }

    /// The same for a cloud copy that now takes longer to unlock.
    pub(crate) fn ask_about_cost_for_test(&mut self, path: &Path, cx: &mut Context<Self>) {
        let there = KdfCost {
            variant: crate::keepass::limits::Argon2Variant::Argon2id,
            memory: 256 * 1024 * 1024,
            iterations: 160,
            parallelism: 4,
        };
        let question = SyncStatus::Question {
            about: SyncQuestion::Cost {
                here: None,
                there,
                put_off: false,
            },
            revision: "remote-revision".into(),
        };
        self.apply_sync_status(path, question, cx);
    }

    pub(crate) fn park_for_test(&mut self) {
        self.park_active();
    }

    pub(crate) fn remember_for_test(&mut self, path: PathBuf) {
        self.recents.push(RecentEntry {
            path,
            last_opened_at: Local::now(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    fn path(name: &str) -> PathBuf {
        format!("/nonexistent/ferrispass-sync-all-tests/{name}.kdbx").into()
    }

    fn open(state: &mut AppState, name: &str) {
        let db = Database::new();
        let snapshot = crate::keepass::repository::snapshot_from_database(&db);
        let document = VaultDocument::new(db, snapshot, "pw".into(), None);
        state.open_for_test(path(name), document);
    }

    fn synced(minutes_ago: i64) -> (SyncStatus, DateTime<Local>) {
        let at = Local::now() - chrono::Duration::minutes(minutes_ago);
        (SyncStatus::Synced { at, auto_merged: 0 }, at)
    }

    #[gpui::test]
    fn every_unlocked_vault_counts_once(cx: &mut TestAppContext) {
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, cx| {
            assert_eq!(state.unlocked_count(), 0);
            open(state, "one");
            assert_eq!(state.unlocked_count(), 1);
            state.park_active();
            assert_eq!(state.unlocked_count(), 1);
            assert!(state.has_any_unlocked());
            open(state, "two");
            assert_eq!(state.unlocked_count(), 2);
            let _ = state.lock_vault(cx);
            assert_eq!(state.unlocked_count(), 0);
            assert!(!state.has_any_unlocked());
        });
    }

    #[gpui::test]
    fn the_overview_gives_the_time_that_holds_for_every_vault(cx: &mut TestAppContext) {
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, cx| {
            open(state, "one");
            assert_eq!(state.sync_overview(), SyncOverview::default());

            // Bound, but not synced yet: no time to give.
            state.sync_for_test(&path("one"), SyncStatus::Idle, cx);
            let overview = state.sync_overview();
            assert!(overview.syncs && overview.synced.is_none());

            let (status, older) = synced(9);
            state.sync_for_test(&path("one"), status, cx);
            assert_eq!(state.sync_overview().synced, Some(older));

            // A vault that does not sync has no say.
            state.park_active();
            open(state, "two");
            assert_eq!(state.sync_overview().synced, Some(older));

            // One that does and has not been synced yet takes the time away,
            // and the older of two times counts.
            state.sync_for_test(&path("two"), SyncStatus::Idle, cx);
            assert_eq!(state.sync_overview().synced, None);
            let (status, _) = synced(2);
            state.sync_for_test(&path("two"), status, cx);
            assert_eq!(state.sync_overview().synced, Some(older));
        });
    }

    #[gpui::test]
    fn a_failed_sync_is_told_and_leaves_the_last_time(cx: &mut TestAppContext) {
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, cx| {
            open(state, "one");
            let (status, at) = synced(3);
            state.sync_for_test(&path("one"), status, cx);
            for (status, trouble) in [
                (SyncStatus::Syncing, None),
                (
                    SyncStatus::Failed("no network".into()),
                    Some(SyncTrouble::Failed),
                ),
                (
                    SyncStatus::Reconnect { detail: None },
                    Some(SyncTrouble::Waits),
                ),
            ] {
                state.apply_sync_status(&path("one"), status, cx);
                let expected = SyncOverview {
                    syncs: true,
                    synced: Some(at),
                    trouble,
                };
                assert_eq!(state.sync_overview(), expected);
            }
            // A question that came up in the background waits as well.
            state.put_off_conflict_for_test(&path("one"), cx);
            assert_eq!(state.sync_overview().trouble, Some(SyncTrouble::Waits));

            // Next to a vault that waits, one that failed is not the news.
            state.park_active();
            open(state, "two");
            state.sync_for_test(&path("two"), SyncStatus::Failed("no network".into()), cx);
            assert_eq!(state.sync_overview().trouble, Some(SyncTrouble::Waits));
        });
    }

    /// A vault that is connected again starts without the time of its old
    /// connection.
    #[gpui::test]
    fn the_last_time_goes_with_the_connection(cx: &mut TestAppContext) {
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, cx| {
            open(state, "one");
            state.sync_for_test(&path("one"), synced(3).0, cx);
            // The sync config was found to be gone.
            state.apply_sync_status(&path("one"), SyncStatus::Disconnected, cx);
            state.sync = None;
            state.sync_for_test(&path("one"), SyncStatus::Idle, cx);
            assert_eq!(state.sync_overview().synced, None);

            state.sync_for_test(&path("one"), synced(3).0, cx);
            state.end_sync_relationship(Some(&path("one")));
            state.sync_status = SyncStatus::Disconnected;
            assert_eq!(state.sync_overview(), SyncOverview::default());

            // A first connection that failed is not a vault that syncs. A
            // sign-in that could not be restored is one.
            state.sync_status = SyncStatus::Failed("no network".into());
            assert!(state.sync_overview().syncs);
            state.connect_flow = Some(ConnectFlow::Failed("no network".into()));
            assert!(!state.sync_overview().syncs);
            state.connect_flow = None;
            // Connected again, the vault starts without a time.
            state.sync_for_test(&path("one"), SyncStatus::Idle, cx);
            assert_eq!(state.sync_overview().synced, None);
        });
    }

    #[gpui::test]
    fn observers_hear_about_a_parked_vault_too(cx: &mut TestAppContext) {
        let state = cx.new(|_| AppState::default());
        let heard = std::rc::Rc::new(std::cell::Cell::new(0));
        let count = heard.clone();
        cx.update(|cx| {
            cx.observe(&state, move |_, _| count.set(count.get() + 1))
                .detach();
        });
        state.update(cx, |state, cx| {
            open(state, "one");
            state.sync_for_test(&path("one"), SyncStatus::Idle, cx);
            state.park_active();
        });
        cx.run_until_parked();
        heard.set(0);
        for status in [
            synced(0).0,
            SyncStatus::Failed("no network".into()),
            SyncStatus::Reconnect { detail: None },
        ] {
            heard.set(0);
            state.update(cx, |state, cx| {
                state.apply_sync_status(&path("one"), status, cx);
            });
            cx.run_until_parked();
            assert_eq!(heard.get(), 1);
        }
    }

    #[gpui::test]
    fn sync_now_reaches_every_vault_and_says_what_it_needs(cx: &mut TestAppContext) {
        let state = cx.new(|_| AppState::default());
        let statuses = |state: &AppState| {
            state
                .unlocked()
                .map(|vault| (vault.active, matches!(vault.status, SyncStatus::Syncing)))
                .collect::<Vec<_>>()
        };
        state.update(cx, |state, cx| {
            assert_eq!(state.sync_every_vault_now(cx), SyncNeeds::Nothing);
            open(state, "one");
            assert_eq!(state.sync_every_vault_now(cx), SyncNeeds::Nothing);
            assert_eq!(statuses(state), [(true, false)], "a vault without sync");

            state.sync_for_test(&path("one"), SyncStatus::Idle, cx);
            state.park_active();
            open(state, "two");
            state.sync_for_test(&path("two"), synced(3).0, cx);
            assert_eq!(state.sync_every_vault_now(cx), SyncNeeds::Nothing);
            assert_eq!(statuses(state), [(true, true), (false, true)]);
            // A second time while both run starts nothing new.
            assert_eq!(state.sync_every_vault_now(cx), SyncNeeds::Nothing);
        });
        // There is no file to read, so both end without reaching a network.
        cx.run_until_parked();
        state.update(cx, |state, cx| {
            assert!(
                state
                    .unlocked()
                    .all(|vault| matches!(vault.status, SyncStatus::Failed(_)))
            );
            let expired = || SyncStatus::Reconnect { detail: None };
            state.apply_sync_status(&path("one"), expired(), cx);
            // The vault in view can sync, so the parked one can wait.
            assert_eq!(state.sync_every_vault_now(cx), SyncNeeds::Nothing);
            state.apply_sync_status(&path("two"), SyncStatus::Disconnected, cx);
            state.sync = None;
            assert_eq!(state.sync_every_vault_now(cx), SyncNeeds::Window);
            state.apply_sync_status(&path("two"), expired(), cx);
            assert_eq!(state.sync_every_vault_now(cx), SyncNeeds::Settings);
        });
    }

    fn status_of<'a>(state: &'a AppState, name: &str) -> &'a SyncStatus {
        let path = path(name);
        state
            .unlocked()
            .find(|vault| vault.path == path)
            .expect("an unlocked vault")
            .status
    }

    /// A check in the background never opens the conflict screen. It leaves
    /// the sync as failed, and that must not pass for one to simply repeat.
    #[gpui::test]
    fn a_conflict_that_was_put_off_brings_the_window_and_its_screen(cx: &mut TestAppContext) {
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, cx| {
            open(state, "one");
            state.sync_for_test(&path("one"), SyncStatus::Idle, cx);
            state.put_off_conflict_for_test(&path("one"), cx);
            assert_eq!(state.sync_every_vault_now(cx), SyncNeeds::Window);
            // The screen needs what the cloud has now, so a sync runs too.
            assert!(matches!(status_of(state, "one"), SyncStatus::Syncing));
        });
    }

    /// The conflict screen may only open in a window that comes forward. In a
    /// hidden one it would hold up every other sync, seen by nobody.
    #[gpui::test]
    fn only_a_question_that_waited_may_open_its_screen(cx: &mut TestAppContext) {
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, cx| {
            open(state, "may-ask");
            // Without a binding the sync waits for one, where it can be seen.
            state.sync_status = SyncStatus::Failed("no network".into());
            let mut may_ask = |state: &mut AppState| {
                state.sync_every_vault_now(cx);
                let push = state.pushes_awaiting_restore.get(&path("may-ask"));
                push.map(|push| push.interactive)
            };
            crate::sync::config::save(&SyncConfig::new_icloud(
                path("may-ask"),
                path("may-ask"),
                String::new(),
                String::new(),
            ))
            .unwrap();
            assert_eq!(may_ask(state), Some(false));

            state.sync_status = SyncStatus::Failed("Remote conflict".into());
            state
                .deferred_conflicts
                .insert(path("may-ask"), "remote-revision".into());
            assert_eq!(may_ask(state), Some(true));
        });
        cx.run_until_parked();
        crate::sync::config::delete(&path("may-ask")).unwrap();
    }

    #[gpui::test]
    fn a_cost_question_in_view_leads_to_the_settings_and_stays(cx: &mut TestAppContext) {
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, cx| {
            open(state, "one");
            state.sync_for_test(&path("one"), SyncStatus::Idle, cx);
            state.ask_about_cost_for_test(&path("one"), cx);
            // Also when a conflict was put off before the cost went up.
            state
                .deferred_conflicts
                .insert(path("one"), "remote-revision".into());
            for _ in 0..2 {
                assert_eq!(state.sync_every_vault_now(cx), SyncNeeds::Settings);
                assert!(matches!(
                    status_of(state, "one"),
                    SyncStatus::Question { .. }
                ));
                // A new sync would have withdrawn the question.
                assert!(state.remote_kdf_confirmation_for_active().is_some());
            }
        });
    }

    /// A merge that waits until the vault can be saved is no trouble of the
    /// sync: the menu says that it waits, and "Sync now" brings the window up.
    #[gpui::test]
    fn a_sync_that_waits_for_the_vault_is_no_failure(cx: &mut TestAppContext) {
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, cx| {
            open(state, "one");
            state.sync_for_test(&path("one"), SyncStatus::Waiting, cx);
            // With this the timer and the button in the window try again.
            // `Inactive` would send the button to the settings.
            assert!(matches!(state.sync_activity(), SyncActivity::Failed));
            assert_eq!(state.sync_overview().trouble, Some(SyncTrouble::Waits));
            let summary = state.summary();
            assert_eq!(summary.sync_tone, SyncTone::Waiting);
            let word = crate::tr!("save.sync_waiting").to_string();
            assert_eq!(summary.synced_at, Some(word));
            assert_eq!(state.sync_every_vault_now(cx), SyncNeeds::Window);
            assert!(matches!(status_of(state, "one"), SyncStatus::Syncing));
        });
    }

    /// Nobody can answer for a vault that is not in view, so another push
    /// would only meet the same question again.
    #[gpui::test]
    fn a_parked_vault_with_a_question_waits_and_is_not_pushed(cx: &mut TestAppContext) {
        type Ask = fn(&mut AppState, &Path, &mut Context<AppState>);
        let questions: [Ask; 2] = [
            AppState::put_off_conflict_for_test,
            AppState::ask_about_cost_for_test,
        ];
        let waits = |state: &AppState| {
            let status = status_of(state, "one");
            matches!(status, SyncStatus::Failed(_) | SyncStatus::Question { .. })
        };
        for ask in questions {
            let state = cx.new(|_| AppState::default());
            state.update(cx, |state, cx| {
                open(state, "one");
                state.sync_for_test(&path("one"), SyncStatus::Idle, cx);
                state.park_active();
                ask(state, &path("one"), cx);
                open(state, "two");
                assert_eq!(state.sync_every_vault_now(cx), SyncNeeds::Window);
                assert!(waits(state));

                // Where the vault in view can sync, that is what happens.
                state.sync_for_test(&path("two"), SyncStatus::Idle, cx);
                assert_eq!(state.sync_every_vault_now(cx), SyncNeeds::Nothing);
                assert!(waits(state));
                assert!(matches!(status_of(state, "two"), SyncStatus::Syncing));
            });
        }
    }

    /// Unlocked without a network, then left for another vault: the sign-in
    /// was not restored, and "Sync now" is what tries it again.
    #[gpui::test]
    fn sync_now_restores_the_sign_in_of_a_parked_vault(cx: &mut TestAppContext) {
        let path = path("not-restored");
        let state = cx.new(|_| AppState::default());
        let failed = |state: &AppState| match status_of(state, "not-restored") {
            SyncStatus::Failed(message) => message.clone(),
            status => panic!("{status:?}"),
        };
        // Without a bookmark the restore fails, before it reaches anything.
        let config =
            SyncConfig::new_icloud(path.clone(), path.clone(), String::new(), String::new());
        let config = SyncConfig {
            remote_bookmark: None,
            ..config
        };
        crate::sync::config::save(&config).unwrap();
        state.update(cx, |state, cx| {
            open(state, "not-restored");
            state.sync_status = SyncStatus::Failed("no network".into());
            state.park_active();
            open(state, "two");
            assert!(state.sync_overview().syncs);
            assert_eq!(state.sync_every_vault_now(cx), SyncNeeds::Nothing);
            assert!(matches!(
                status_of(state, "not-restored"),
                SyncStatus::Restoring
            ));
            assert!(matches!(state.sync_status, SyncStatus::Disconnected));
        });
        cx.run_until_parked();
        crate::sync::config::delete(&path).unwrap();
        state.update(cx, |state, _| {
            let message = failed(state);
            assert!(message.contains("bookmark"), "{message}");
            // The sync itself waits for the sign-in.
            let push = state.take_push_awaiting_restore(&path);
            assert!(push.is_some_and(|push| !push.interactive && push.bytes.is_none()));
        });
    }

    /// A first connection that failed leaves a vault that says so and has
    /// nothing to sync with. The first try finds that out, and the menu hears
    /// about it.
    #[gpui::test]
    fn sync_now_finds_out_that_a_parked_vault_never_synced(cx: &mut TestAppContext) {
        let state = cx.new(|_| AppState::default());
        let heard = std::rc::Rc::new(std::cell::Cell::new(0));
        let count = heard.clone();
        cx.update(|cx| {
            cx.observe(&state, move |_, _| count.set(count.get() + 1))
                .detach();
        });
        state.update(cx, |state, cx| {
            open(state, "one");
            state.sync_status = SyncStatus::Failed("no network".into());
            state.park_active();
            assert_eq!(state.sync_every_vault_now(cx), SyncNeeds::Nothing);
            assert_eq!(state.sync_overview(), SyncOverview::default());
            assert!(state.take_push_awaiting_restore(&path("one")).is_none());
        });
        cx.run_until_parked();
        assert_eq!(heard.get(), 1);
    }
}
