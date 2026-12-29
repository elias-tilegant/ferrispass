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
    /// The vault in view has something to decide, or only vaults that are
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
    /// Nothing opens by itself: what is to be decided waits in the main window.
    pub fn sync_every_vault_now(&mut self, cx: &mut Context<Self>) -> SyncNeeds {
        let mut needs = SyncNeeds::Nothing;
        let mut waiting = false;
        let mut another_syncs = false;
        let mut ready = Vec::new();
        for vault in self.unlocked().filter(UnlockedVault::syncs) {
            match self.waits_for(&vault) {
                Some(wait) => {
                    match wait {
                        _ if !vault.active => waiting = true,
                        Wait::SignIn | Wait::Cost => needs = SyncNeeds::Settings,
                        Wait::Answers | Wait::Save => needs = SyncNeeds::Window,
                    }
                    // The save may have gone through by now. Without the answers
                    // a push would only meet the same questions again.
                    if wait == Wait::Save {
                        ready.push(vault.path.to_path_buf());
                    }
                }
                None => match SyncActivity::of(vault.status) {
                    // The other password may be the right one by now.
                    SyncActivity::Resting | SyncActivity::Failed | SyncActivity::Waiting => {
                        another_syncs = true;
                        ready.push(vault.path.to_path_buf());
                    }
                    SyncActivity::Busy | SyncActivity::Inactive => {}
                },
            }
        }
        if waiting && !another_syncs && needs == SyncNeeds::Nothing {
            needs = SyncNeeds::Window;
        }
        for path in ready {
            if let Some(session) = self.sync_session_for(&path) {
                self.sync_now_for_path_inner(&path, session, None, cx);
            }
        }
        needs
    }

    /// What only the user can do before `vault` syncs again.
    fn waits_for(&self, vault: &UnlockedVault) -> Option<Wait> {
        match vault.status {
            SyncStatus::Reconnect => Some(Wait::SignIn),
            status if self.sync_waits_for_answers(vault.path, status) => Some(Wait::Answers),
            SyncStatus::Waiting => Some(Wait::Save),
            // Nothing is sent before the answers are in the file, however the last
            // sync had ended.
            SyncStatus::Idle
            | SyncStatus::Synced { .. }
            | SyncStatus::Failed(_)
            | SyncStatus::Question { .. }
                if self.answers_are_not_saved(vault.path) =>
            {
                Some(Wait::Save)
            }
            // The cost comes first. Until it is allowed, nobody can look at
            // what the cloud copy has.
            SyncStatus::Question {
                about: SyncQuestion::Cost { .. },
                ..
            } => Some(Wait::Cost),
            _ => None,
        }
    }

    /// Whether the sync of the vault at `path`, which stands at `status`, goes
    /// on only once somebody has answered, be it about the cloud copy or about
    /// the file. A save asks about the file, however the last sync had ended, and
    /// nothing is sent before the answer. Beside a question about the cloud copy
    /// one that failed is tried again, and until then it says why it failed.
    pub(super) fn sync_waits_for_answers(&self, path: &Path, status: &SyncStatus) -> bool {
        let about_the_file = || {
            let vault = self.vault_session_id_for(path);
            vault.is_some_and(|vault| self.decides_before_the_cloud(vault))
        };
        let waits = match status {
            SyncStatus::Idle | SyncStatus::Synced { .. } | SyncStatus::Waiting => true,
            SyncStatus::Failed(_) | SyncStatus::Question { .. } => about_the_file(),
            _ => false,
        };
        waits && self.has_to_decide(path)
    }

    fn unlocked(&self) -> impl Iterator<Item = UnlockedVault<'_>> {
        let active = match &self.vault {
            VaultStatus::Open { path, .. } => Some(UnlockedVault {
                path,
                active: true,
                bound: self.sync.is_some(),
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
    /// Something is to be decided in the main window.
    Answers,
    /// The vault could not be saved.
    Save,
}

struct UnlockedVault<'a> {
    path: &'a Path,
    active: bool,
    bound: bool,
    status: &'a SyncStatus,
}

impl UnlockedVault<'_> {
    /// A vault whose sign-in is being restored, failed or has expired still
    /// syncs, though it has no live binding. One that is only being connected
    /// does not yet.
    fn syncs(&self) -> bool {
        self.bound
            || !matches!(
                self.status,
                SyncStatus::Disconnected | SyncStatus::Idle | SyncStatus::Connecting
            )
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
    /// that met a question.
    pub(crate) fn wait_for_answers_for_test(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.apply_sync_status(path, SyncStatus::Waiting, cx);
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::differences::made_up::MadeUp;
    use crate::ui::vm::main::tests::differences::two_passwords;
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
                    SyncStatus::Failed(SyncFailure::Offline.into()),
                    Some(SyncTrouble::Failed),
                ),
                (SyncStatus::Reconnect, Some(SyncTrouble::Waits)),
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
            state.wait_for_answers_for_test(&path("one"), cx);
            assert_eq!(state.sync_overview().trouble, Some(SyncTrouble::Waits));

            // Next to a vault that waits, one that failed is not the news.
            state.park_active();
            open(state, "two");
            state.sync_for_test(
                &path("two"),
                SyncStatus::Failed(SyncFailure::Offline.into()),
                cx,
            );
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
            state.unbind(&path("one"));
            assert_eq!(state.sync_overview(), SyncOverview::default());

            // A sign-in that could not be restored is one of a vault that
            // syncs, also while another vault is being connected.
            state.sync_status = SyncStatus::Failed(SyncFailure::Offline.into());
            assert!(state.sync_overview().syncs);
            state.connect_flow = Some(ConnectFlow::Failed);
            assert!(state.sync_overview().syncs);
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
            SyncStatus::Failed(SyncFailure::Offline.into()),
            SyncStatus::Reconnect,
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
            let expired = || SyncStatus::Reconnect;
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

    #[gpui::test]
    fn a_cost_question_in_view_leads_to_the_settings_and_stays(cx: &mut TestAppContext) {
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, cx| {
            open(state, "one");
            state.sync_for_test(&path("one"), SyncStatus::Idle, cx);
            state.ask_about_cost_for_test(&path("one"), cx);
            for _ in 0..2 {
                assert_eq!(state.sync_every_vault_now(cx), SyncNeeds::Settings);
                assert!(matches!(
                    status_of(state, "one"),
                    SyncStatus::Question { .. }
                ));
                // A new sync would have withdrawn the question.
                assert!(state.sync_question(&path("one")).is_some());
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
            assert_eq!(state.sync_every_vault_now(cx), SyncNeeds::Window);
            assert!(matches!(status_of(state, "one"), SyncStatus::Syncing));
        });
    }

    type Ask = fn(&mut AppState, &Path, &mut Context<AppState>);

    fn asks_about_a_password(state: &mut AppState, path: &Path, cx: &mut Context<AppState>) {
        let session = state.vault_session_id_for(path).expect("an unlocked vault");
        let questions = MadeUp::new(vec![two_passwords()]);
        state.make_up(OpenVaultId(session), questions);
        state.wait_for_answers_for_test(path, cx);
    }

    /// Without the answers a push would only meet the same questions again, and
    /// without a network a vault that waits would be one that failed.
    #[gpui::test]
    fn a_vault_in_view_that_asks_something_is_not_pushed(cx: &mut TestAppContext) {
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, cx| {
            open(state, "one");
            state.sync_for_test(&path("one"), SyncStatus::Idle, cx);
            asks_about_a_password(state, &path("one"), cx);
            assert_eq!(state.sync_overview().trouble, Some(SyncTrouble::Waits));
            assert_eq!(state.sync_every_vault_now(cx), SyncNeeds::Window);
            assert!(matches!(status_of(state, "one"), SyncStatus::Waiting));
            assert!(state.has_to_decide(&path("one")));
        });
    }

    /// A sync that failed is tried again, in view or not. The row says why it
    /// failed, and what helps, and an open question about the cloud copy does not
    /// change that.
    #[gpui::test]
    fn a_failed_sync_is_tried_again_beside_a_question(cx: &mut TestAppContext) {
        for is_in_view in [true, false] {
            let state = cx.new(|_| AppState::default());
            state.update(cx, |state, cx| {
                open(state, "one");
                state.sync_for_test(&path("one"), SyncStatus::Idle, cx);
                asks_about_a_password(state, &path("one"), cx);
                let failed = SyncStatus::Failed(SyncFailure::Offline.into());
                state.apply_sync_status(&path("one"), failed, cx);
                if !is_in_view {
                    state.park_active();
                }
                assert_eq!(state.sync_overview().trouble, Some(SyncTrouble::Failed));
                assert_eq!(state.sync_every_vault_now(cx), SyncNeeds::Nothing);
                assert!(matches!(status_of(state, "one"), SyncStatus::Syncing));
                assert!(state.has_to_decide(&path("one")));
            });
        }
    }

    /// Nobody can answer for a vault that is not in view, so another push
    /// would only meet the same question again.
    #[gpui::test]
    fn a_parked_vault_with_a_question_waits_and_is_not_pushed(cx: &mut TestAppContext) {
        let questions: [Ask; 2] = [asks_about_a_password, AppState::ask_about_cost_for_test];
        let waits = |state: &AppState| !matches!(status_of(state, "one"), SyncStatus::Syncing);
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

    /// The save can have gone through since, also in a vault that is not in view.
    /// The window comes up for it only if no other vault can sync.
    #[gpui::test]
    fn a_parked_vault_that_waits_for_a_save_is_tried_again(cx: &mut TestAppContext) {
        for (another, needs) in [(false, SyncNeeds::Window), (true, SyncNeeds::Nothing)] {
            let state = cx.new(|_| AppState::default());
            state.update(cx, |state, cx| {
                open(state, "one");
                state.sync_for_test(&path("one"), SyncStatus::Waiting, cx);
                state.park_active();
                open(state, "two");
                if another {
                    state.sync_for_test(&path("two"), SyncStatus::Idle, cx);
                }
                assert_eq!(state.sync_every_vault_now(cx), needs);
                assert!(matches!(status_of(state, "one"), SyncStatus::Syncing));
            });
        }
    }

    /// Unlocked without a network, then left for another vault: the sign-in
    /// was not restored, and "Sync now" is what tries it again.
    #[gpui::test]
    fn sync_now_restores_the_sign_in_of_a_parked_vault(cx: &mut TestAppContext) {
        let path = path("not-restored");
        let state = cx.new(|_| AppState::default());
        // Without a bookmark the restore fails, before it reaches anything.
        let config =
            SyncConfig::new_icloud(path.clone(), path.clone(), String::new(), String::new());
        let config = SyncConfig {
            remote_bookmark: None,
            tenant: None,
            ..config
        };
        crate::sync::config::save(&config).unwrap();
        state.update(cx, |state, cx| {
            open(state, "not-restored");
            state.sync_status = SyncStatus::Failed(SyncFailure::Offline.into());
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
            let status = status_of(state, "not-restored");
            let failed = matches!(status, SyncStatus::Failed(it) if it.why == SyncFailure::Other);
            assert!(failed, "{status:?}");
            // The sync itself waits for the sign-in.
            let push = state.take_push_awaiting_restore(&path);
            assert!(push.is_some_and(|push| push.bytes.is_none()));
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
            state.sync_status = SyncStatus::Failed(SyncFailure::Offline.into());
            state.park_active();
            assert_eq!(state.sync_every_vault_now(cx), SyncNeeds::Nothing);
            assert_eq!(state.sync_overview(), SyncOverview::default());
            assert!(state.take_push_awaiting_restore(&path("one")).is_none());
        });
        cx.run_until_parked();
        assert_eq!(heard.get(), 1);
    }
}
