//! What the first start needs from the state: a vault that was just made
//! comes in unlocked, and the count of typed unlocks behind the offer of
//! Touch ID.

use super::*;
use crate::app::start::places::Places;
use crate::app::time::wall_clock;

/// A secret that is not in the state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Held {
    /// What somebody has typed on the pages for one more vault. A lock closes
    /// them whatever that is.
    Pages,
    /// The master password of a vault that is being made.
    NewPassword,
    /// The token of the sign-in for a shared vault.
    SignIn,
    /// A master password that is typed on the lock screen of the window for it.
    Typed,
    /// The same on the lock screen of the main window. Both can be there, and
    /// each window speaks for its own field.
    TypedInMain,
    /// The key that is being made from that one, beside the main window.
    Unlock,
    /// A master password that is typed for a file in the cloud, to see whether it
    /// is the vault that is open here.
    ForTheFileThere,
}

impl Held {
    /// Whether it is on the screen or in a field there, where it must not stay
    /// when nobody uses the Mac. Somebody who signs in to Microsoft is busy in
    /// the browser, and that takes as long as it takes.
    pub(super) fn is_in_sight(self) -> bool {
        match self {
            Self::NewPassword | Self::Typed | Self::TypedInMain | Self::ForTheFileThere => true,
            Self::Pages | Self::SignIn | Self::Unlock => false,
        }
    }
}

/// How a vault file is opened that somebody has chosen.
pub(super) enum WayInto {
    /// Through this file. For one in iCloud Drive that is its copy on this
    /// Mac: opened directly there, two Macs would write over each other instead
    /// of bringing their changes together.
    Through(PathBuf),
    /// Through a copy that has to come first. `before` is where one was.
    NotHereYet { before: Vec<PathBuf> },
}

impl AppState {
    /// Shows the vault that was just made at `path`, unlocked. False if a
    /// lock still waits for a save, or somebody has opened another vault
    /// meanwhile. Then it is among the vaults to choose from and nothing more.
    pub(crate) fn show_new_vault(
        &mut self,
        path: PathBuf,
        document: VaultDocument,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut shown = matches!(self.vault, VaultStatus::Empty);
        if shown {
            self.begin_open(path.clone(), cx);
            shown = self.finish_open_attempt(path.clone(), Ok(document), cx);
        }
        self.remember_new_vault(path, cx);
        shown
    }

    /// The vault at `path` was just made on this Mac, and it is locked.
    pub(crate) fn remember_new_vault(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.list_behind(path.clone(), cx);
        self.made_here.add(path);
        self.save_made_here(cx);
        cx.notify();
    }

    /// The vault at `path` was removed, and its path goes from that file too.
    pub(super) fn forget_made_here(&mut self, path: &Path, cx: &mut Context<Self>) {
        if self.made_here.forget(path) {
            self.save_made_here(cx);
        }
    }

    /// Somebody typed the master password of `vault`, and it was right.
    pub(super) fn count_typed_unlock(&mut self, vault: &Path, cx: &mut Context<Self>) {
        if self.made_here.typed(vault) {
            self.save_made_here(cx);
        }
    }

    /// Whether the lock screen of `vault` offers Touch ID: at once for a file
    /// somebody brought along, on the fifth typed unlock for one that was
    /// made here.
    pub fn may_offer_touch_id(&self, vault: &Path) -> bool {
        self.made_here.offers_touch_id(vault)
    }

    /// Whether the hint stands next to the first entry of the vault on
    /// screen. It comes once for each vault that was made here.
    pub fn shows_first_entry_hint(&self) -> bool {
        match &self.vault {
            VaultStatus::Open { path, document, .. } => {
                self.made_here.first_entry_hint(path)
                    && Contents::of(document.snapshot()).entries == 1
            }
            _ => false,
        }
    }

    /// The hint was read.
    pub fn drop_first_entry_hint(&mut self, cx: &mut Context<Self>) {
        let Some(vault) = self.current_vault_path() else {
            return;
        };
        if self.made_here.drop_first_entry_hint(&vault) {
            self.save_made_here(cx);
            cx.notify();
        }
    }

    fn save_made_here(&self, cx: &mut Context<Self>) {
        let made_here = self.made_here.clone();
        cx.background_spawn(async move {
            let _ = made_here.save();
        })
        .detach();
    }

    /// The places that belong to a vault, for a new one that needs its own. A
    /// vault also holds its place while it is being opened, and while a lock
    /// waits for its save.
    pub(crate) fn places(&self) -> Places {
        Places::beside(&self.open_files())
    }

    /// What [`Places::beside`] has to know, for whoever asks in the background.
    pub(crate) fn open_files(&self) -> Vec<PathBuf> {
        let mut open = self.unlocked_paths();
        if let VaultStatus::Opening { path, .. } = &self.vault {
            open.push(path.clone());
        }
        open.extend((self.deferred_lock_sessions.values()).map(|held| held.path.clone()));
        open
    }

    /// The file that is opened for `file`, or none if a copy has to come from
    /// iCloud Drive before anybody can be asked for its password.
    pub(crate) fn opens_through(&self, file: &Path) -> Option<PathBuf> {
        match self.way_into(file) {
            WayInto::Through(vault) => Some(vault),
            WayInto::NotHereYet { .. } => None,
        }
    }

    pub(super) fn way_into(&self, file: &Path) -> WayInto {
        let known = self.recents.iter().any(|recent| recent.path == file);
        if known || !crate::sync::icloud::is_icloud_item(file) {
            return WayInto::Through(file.to_path_buf());
        }
        let before = crate::sync::config::copies_of_icloud_file(file);
        match self.places().copy_among(&before) {
            Some(copy) => WayInto::Through(copy),
            None => WayInto::NotHereYet { before },
        }
    }

    /// Opens a vault file that somebody has chosen, dropped on the window or
    /// opened in the Finder, and says which file the lock screen is for.
    ///
    /// One in iCloud Drive is opened through a copy on this Mac, in the folder
    /// `copies`. A file that is on the list of recent vaults keeps the way it
    /// was opened before.
    pub(crate) fn open_vault_file(
        &mut self,
        file: PathBuf,
        copies: &Path,
        cx: &mut Context<Self>,
    ) -> PathBuf {
        self.stop_waiting_for_a_vault();
        let before = match self.way_into(&file) {
            WayInto::Through(vault) => {
                self.request_password(vault.clone(), cx);
                return vault;
            }
            WayInto::NotHereYet { before } => before,
        };
        if matches!(self.vault, VaultStatus::LockedPendingSave) {
            // Nobody could be asked for its password.
            return file;
        }
        // The download fails without it, and says so.
        let _ = std::fs::create_dir_all(copies);
        let copy = self.places().place_to_fetch(&before, copies, &file);
        self.drop_file_conflict();
        self.overlay = Overlay::Connect;
        self.connect_icloud_existing(file, copy.clone(), cx);
        copy
    }

    /// Nobody waits any more for the vault that is on its way here, or for the
    /// sign-in to one. It would take the place of what is on screen by then. A
    /// vault that is being published goes on: that belongs to the open one.
    fn stop_waiting_for_a_vault(&mut self) {
        let publishes = matches!(
            self.connect_flow,
            Some(ConnectFlow::ICloudTransferring {
                publishes: Some(_),
                ..
            })
        );
        if self.connect_flow.is_some() && !publishes {
            self.give_up_connection();
        }
    }

    /// Somebody went back from the lock screen of a file they had chosen. What
    /// was unlocked before is on screen again.
    pub(crate) fn leave_lock_screen(&mut self, cx: &mut Context<Self>) {
        if matches!(self.overlay, Overlay::Connect) {
            self.close_overlay(cx);
        }
        self.stop_waiting_for_a_vault();
        if matches!(
            self.vault,
            VaultStatus::AwaitingPassword { .. } | VaultStatus::Opening { .. }
        ) && !self.rehydrate_most_recent_park(cx)
        {
            self.rotate_auto_type_context();
            self.vault = VaultStatus::Empty;
            self.pending_biometric_enrollment = false;
            self.clear_biometric_attempt();
            cx.notify();
        }
    }

    /// The file could not be fetched from iCloud Drive.
    pub(crate) fn fetching_failed(&self) -> bool {
        matches!(self.connect_flow, Some(ConnectFlow::Failed(_)))
    }

    /// What is in the vault at `path`, if it is unlocked and on screen.
    pub(crate) fn contents_of(&self, path: &Path) -> Option<Contents> {
        match &self.vault {
            VaultStatus::Open {
                path: open,
                document,
                ..
            } if open == path => Some(Contents {
                read_only: !document.can_be_written(),
                ..Contents::of(document.snapshot())
            }),
            _ => None,
        }
    }

    /// Something outside the state holds a secret that a lock has to wipe, or
    /// no longer does.
    pub(crate) fn set_held(&mut self, what: Held, held: bool, cx: &mut Context<Self>) {
        if self.is_held(what) != held {
            if held {
                self.held_elsewhere.push((what, wall_clock()));
                if what == Held::Unlock {
                    self.unlock_started_at = Some(wall_clock());
                }
            } else {
                self.held_elsewhere.retain(|(other, _)| *other != what);
            }
            cx.notify();
        }
    }

    /// Somebody has changed it, so it was not left behind. Nothing else is
    /// different, and nobody has to hear of it.
    pub(crate) fn held_changed(&mut self, what: Held) {
        for (held, touched) in &mut self.held_elsewhere {
            if *held == what {
                *touched = wall_clock();
            }
        }
    }

    pub(crate) fn is_held(&self, what: Held) -> bool {
        self.held_elsewhere.iter().any(|(held, _)| *held == what)
    }

    /// The vault on the lock screen is still on its way.
    #[cfg(test)]
    pub(crate) fn fetch_for_test(&mut self, cx: &mut Context<Self>) {
        self.leave_lock_screen(cx);
        self.connect_flow = Some(ConnectFlow::Downloading);
        cx.notify();
    }

    /// A file from iCloud Drive or a shared vault is on its way to this Mac.
    pub(crate) fn is_fetching(&self) -> bool {
        matches!(
            self.connect_flow,
            Some(
                ConnectFlow::Downloading
                    | ConnectFlow::ICloudTransferring {
                        publishes: None,
                        ..
                    }
            )
        )
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;
    use crate::domain::VaultSnapshot;
    use crate::keepass::create::CreateError;

    fn document() -> VaultDocument {
        let snapshot = VaultSnapshot::new(crate::domain::VaultGroup::default());
        VaultDocument::new(keepass::Database::new(), snapshot, "pw".into(), None)
    }

    #[gpui::test]
    fn a_new_vault_does_not_push_another_one_from_the_screen(cx: &mut TestAppContext) {
        let [new, other] = ["/a/Neu.kdbx", "/a/Anderer.kdbx"].map(PathBuf::from);
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, cx| {
            state.request_password(other.clone(), cx);
            assert!(!state.show_new_vault(new.clone(), document(), cx));
            assert_eq!(state.pending_unlock_path(), Some(other));
            assert_eq!(state.recents()[0].path, new);
            assert!(!state.is_unlocked_path(&new));
        });
    }

    /// The copy on this Mac would be saved over by the vault that is open.
    #[cfg(target_os = "macos")]
    #[gpui::test]
    fn a_file_from_icloud_drive_keeps_away_from_an_open_vault(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        crate::sync::icloud::fake_drive::add(folder.path());
        let file = folder.path().join("Haus.kdbx");
        std::fs::write(&file, "a vault").unwrap();
        let copies = tempfile::tempdir().unwrap();
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, cx| {
            // Its own file is gone.
            state.open_for_test(copies.path().join("haus.kdbx"), document());
            let copy = state.open_vault_file(file, copies.path(), cx);
            assert_eq!(copy, copies.path().join("Haus 2.kdbx"));
        });
    }

    /// Something is still written to its file, or will be in a moment.
    #[gpui::test]
    fn a_vault_holds_its_place_before_and_after_it_is_open(cx: &mut TestAppContext) {
        let vault = PathBuf::from("/nonexistent/a/Haus.kdbx");
        let state = cx.new(|_| AppState::default());
        let is_free = |cx: &mut TestAppContext| {
            state.read_with(cx, |state, _| state.places().is_free(&vault))
        };
        assert_eq!(is_free(cx), Ok(()));
        state.update(cx, |state, cx| state.begin_open(vault.clone(), cx));
        assert_eq!(is_free(cx), Err(CreateError::IsOpen), "its key is made");

        state.update(cx, |state, cx| {
            assert!(state.finish_open_attempt(vault.clone(), Ok(document()), cx));
            state.save_async(cx);
        });
        cx.run_until_parked();
        state.update(cx, |state, cx| {
            assert!(!state.lock_vault(cx), "it waits for the save");
            assert!(state.unlocked_paths().is_empty());
        });
        assert_eq!(is_free(cx), Err(CreateError::IsOpen));
    }

    /// Its copy is in use, only the file of it is not there at the moment.
    #[cfg(target_os = "macos")]
    #[gpui::test]
    fn a_vault_in_use_is_not_fetched_again(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        crate::sync::icloud::fake_drive::add(folder.path());
        let file = folder.path().join("Haus.kdbx");
        std::fs::write(&file, "a vault").unwrap();
        // Nothing can be saved in a folder that is not there.
        let copies = folder.path().join("weg");
        let copy = copies.join("Haus.kdbx");
        let [bookmark, revision] = Default::default();
        crate::sync::config::save(&SyncConfig::new_icloud(
            copy.clone(),
            file.clone(),
            bookmark,
            revision,
        ))
        .unwrap();
        let state = cx.new(|_| AppState::default());
        let is_known = |cx: &mut TestAppContext| {
            state.update(cx, |state, cx| {
                state.open_vault_file(file.clone(), &copies, cx) == copy
                    && state.connect_flow.is_none()
            })
        };
        state.update(cx, |state, cx| state.begin_open(copy.clone(), cx));
        assert!(is_known(cx), "its key is made");

        state.update(cx, |state, cx| {
            state.begin_open(copy.clone(), cx);
            assert!(state.finish_open_attempt(copy.clone(), Ok(document()), cx));
        });
        assert!(is_known(cx), "it is open");

        state.update(cx, |state, cx| {
            state.request_password(copy.clone(), cx);
            state.save_async(cx);
        });
        cx.run_until_parked();
        state.update(cx, |state, cx| assert!(!state.lock_vault(cx)));
        assert!(is_known(cx), "a lock waits for its save");

        // No other one can be asked for until then.
        let other = folder.path().join("Garten.kdbx");
        std::fs::write(&other, "a vault").unwrap();
        state.update(cx, |state, cx| {
            state.open_vault_file(other, &copies, cx);
            assert!(state.connect_flow.is_none());
            assert_eq!(state.overlay, Overlay::None);
        });
    }

    /// Somebody has always opened it there. A copy would be a second vault.
    #[cfg(target_os = "macos")]
    #[gpui::test]
    fn a_file_that_is_on_the_list_is_not_fetched(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        crate::sync::icloud::fake_drive::add(folder.path());
        let file = folder.path().join("Haus.kdbx");
        std::fs::write(&file, "a vault").unwrap();
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, _| {
            assert_eq!(state.opens_through(&file), None);
            state.remember_for_test(&file);
            assert_eq!(state.opens_through(&file), Some(file));
        });
    }

    /// The copy was deleted, and the file in iCloud Drive has another name by
    /// now. The place of the copy belongs to this vault and to no other.
    #[cfg(target_os = "macos")]
    #[gpui::test]
    fn a_copy_that_is_gone_comes_back_to_its_place(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        crate::sync::icloud::fake_drive::add(folder.path());
        // The way a bookmark names it.
        let drive = folder.path().canonicalize().unwrap();
        let [file, renamed] = ["Haus.kdbx", "Umbau.kdbx"].map(|name| drive.join(name));
        let copies = tempfile::tempdir().unwrap();
        let copy = copies.path().join("Haus.kdbx");
        let state = cx.new(|_| AppState::default());
        let fetched = |file: &Path, cx: &mut TestAppContext| {
            let copy = state.update(cx, |state, cx| {
                state.open_vault_file(file.to_path_buf(), copies.path(), cx)
            });
            cx.run_until_parked();
            state.update(cx, |state, cx| state.leave_lock_screen(cx));
            (copy, crate::sync::config::on_record())
        };
        let about = |record: &SyncConfig| record.local_path.starts_with(copies.path());

        std::fs::write(&file, "a vault").unwrap();
        let (place, records) = fetched(&file, cx);
        assert_eq!(place, copy);
        let before = records.into_iter().find(about).unwrap();
        std::fs::remove_file(&copy).unwrap();
        std::fs::rename(&file, &renamed).unwrap();
        std::fs::write(&renamed, "what it is by now").unwrap();

        let (place, records) = fetched(&renamed, cx);
        assert_eq!(place, copy);
        assert_eq!(std::fs::read(&copy).unwrap(), b"what it is by now");
        let now: Vec<_> = records.into_iter().filter(about).collect();
        assert_eq!(now.len(), 1);
        assert!(now[0].remote_url.ends_with("/Umbau.kdbx"));
        assert_ne!(now[0].last_etag, before.last_etag);
        assert_ne!(
            now[0].uploaded_local_revision,
            before.uploaded_local_revision
        );
        assert_ne!(now[0].remote_bookmark, before.remote_bookmark);
    }

    /// The download goes on for the vault that is open.
    #[gpui::test]
    fn only_a_vault_on_its_way_here_is_not_waited_for(cx: &mut TestAppContext) {
        let state = cx.new(|_| AppState::default());
        state.update(cx, |state, cx| {
            for publishes in [None, Some(CopyNumber::next())] {
                state.connect_flow = Some(ConnectFlow::ICloudTransferring {
                    message: String::new(),
                    publishes,
                });
                state.open_vault_file("/a/Alt.kdbx".into(), Path::new("/a"), cx);
                assert_eq!(state.connect_flow.is_some(), publishes.is_some());
            }
        });
    }

    #[gpui::test]
    fn only_a_typed_unlock_counts_for_the_offer_of_touch_id(cx: &mut TestAppContext) {
        let vault = PathBuf::from("/a/Persönlich.kdbx");
        let state = cx.new(|_| AppState::default());
        let unlock = |by_finger: bool, cx: &mut TestAppContext| {
            state.update(cx, |state, cx| {
                state.vault = VaultStatus::Empty;
                state.begin_open(vault.clone(), cx);
                if by_finger {
                    state.biometric_attempt = BiometricAttempt::InFlight {
                        path: vault.clone(),
                        generation: 1,
                    };
                }
                assert!(state.finish_open_attempt(vault.clone(), Ok(document()), cx));
                state.may_offer_touch_id(&vault)
            })
        };
        state.update(cx, |state, cx| {
            assert!(state.show_new_vault(vault.clone(), document(), cx));
            assert!(!state.may_offer_touch_id(&vault), "making it is no unlock");
        });
        for _ in 0..6 {
            assert!(!unlock(true, cx));
        }
        let typed: Vec<bool> = (0..4).map(|_| unlock(false, cx)).collect();
        assert_eq!(typed, [false, false, false, true]);
    }
}
