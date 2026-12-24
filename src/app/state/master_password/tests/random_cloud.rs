//! The vault, its copy in a cloud and another device that writes to it, in
//! any order and with saves and uploads on their way in between.
//!
//! Every entry has a name of its own, so at the end it is plain what got
//! lost and what came in that must not.

use std::collections::BTreeSet;

use super::cloud::{bind_to, with_entry, with_username};
use super::random::Dice;
use super::*;
use crate::sync::config::local_revision;
use crate::sync::test_cloud::TestCloud;

struct Run {
    app: Bench,
    file: File,
    cloud: TestCloud,
    /// Every password that was asked for, in that order. Those of changes that
    /// failed never open anything.
    asked: Vec<String>,
    /// The entries the vault must have in the end.
    wanted: BTreeSet<String>,
    /// The entries of copies with a password that is over.
    unwanted: BTreeSet<String>,
    entries: usize,
    /// The cloud copies there were, by the place of their password.
    copies: Vec<(usize, Vec<u8>)>,
    /// What the cloud had before somebody put back an older copy.
    before_the_old_copy: Option<Vec<u8>>,
    /// The password of the last unlock. Those before it are forgotten.
    unlocked_with: usize,
    online: bool,
    broken: bool,
}

impl Run {
    fn new(cx: &mut TestAppContext) -> Self {
        let app = bench(cx);
        let file = app.open("personal.kdbx", cx);
        let cloud = bind_to(&app, &file, cx);
        let copies = vec![(0, cloud.copy())];
        Self {
            app,
            file,
            cloud,
            asked: vec![OLD.to_string()],
            wanted: BTreeSet::from(["Bank".to_string()]),
            unwanted: BTreeSet::new(),
            entries: 0,
            copies,
            before_the_old_copy: None,
            unlocked_with: 0,
            online: true,
            broken: false,
        }
    }

    fn read<T>(&self, cx: &TestAppContext, read: impl FnOnce(&AppState) -> T) -> T {
        self.app.state.read_with(cx, |state, _| read(state))
    }

    fn state<T>(
        &self,
        cx: &mut TestAppContext,
        change: impl FnOnce(&mut AppState, &mut Context<AppState>) -> T,
    ) -> T {
        self.app.state.update(cx, change)
    }

    fn is_unlocked(&self, cx: &TestAppContext) -> bool {
        self.read(cx, |state| state.is_unlocked_path(&self.file.path))
    }

    /// The place of the password that opens `bytes`.
    fn password_of(&self, bytes: &[u8]) -> usize {
        let opens = |password: &String| {
            let key = DatabaseKey::new().with_password(password);
            Database::parse(bytes, key).is_ok()
        };
        self.asked.iter().position(opens).expect("one of them fits")
    }

    /// The vault has the password at this place.
    fn has_password(&self, place: usize, cx: &TestAppContext) -> bool {
        self.app.session_has(&self.file, &self.asked[place], cx)
    }

    /// Looks at the copy after everything that may have changed it.
    fn look(&mut self, cx: &TestAppContext) {
        let copy = self.cloud.copy();
        if self.copies.last().is_none_or(|(_, last)| *last != copy) {
            let password = self.password_of(&copy);
            if self.before_the_old_copy.is_none() {
                let newest = self.copies.last().expect("the first one").0;
                assert!(password >= newest, "the copy went back to an old password");
            }
            self.copies.push((password, copy));
        }
        // As long as the copy has an old password, the vault can open it. That
        // ends with a lock. While the file gets a new password, the copy can
        // have it a moment earlier than the vault.
        let (password, copy) = self.copies.last().expect("the first one");
        let changes = self.app.result(&self.file, cx) == Some(PasswordChange::Running);
        let is_known = self.before_the_old_copy.is_none() && *password >= self.unlocked_with;
        if is_known && !changes {
            let keys = self.read(cx, |state| {
                let session = state.vault_session_id_for(&self.file.path)?;
                let document = state.document_for_session(&self.file.path, session)?;
                Some(document.keys_of_the_cloud_copy())
            });
            if let Some(keys) = keys {
                let opens = crate::keepass::open_with_one_of(copy, keys);
                assert!(opens.is_ok(), "the vault gave up a key too early");
            }
        }
        // And from the moment the vault knows that the copy is its own file, no
        // key from before that file is left.
        let known = self.read(cx, |state| {
            let session = state.vault_session_id_for(&self.file.path)?;
            let document = state.document_for_session(&self.file.path, session)?;
            let sent = state
                .sync_binding()?
                .config
                .uploaded_local_revision
                .clone()?;
            Some((sent, document.former_key_count()))
        });
        let (password, copy) = self.copies.last().expect("the first one");
        if let Some((sent, former)) = known
            && !changes
            && sent == local_revision(copy)
            && self.has_password(*password, cx)
        {
            assert_eq!(former, 0, "the vault kept a key too long");
        }
    }

    fn ticks(&mut self, count: usize, cx: &mut TestAppContext) {
        for _ in 0..count {
            if !cx.executor().tick() {
                break;
            }
            self.look(cx);
        }
    }

    fn settle(&mut self, cx: &mut TestAppContext) {
        self.ticks(usize::MAX, cx);
        cx.run_until_parked();
        self.look(cx);
    }

    fn mend(&mut self) {
        if std::mem::take(&mut self.broken) {
            self.file.mend();
        }
    }

    fn titles(&self) -> BTreeSet<String> {
        let bytes = fs::read(&self.file.path).expect("the file");
        let password = &self.asked[self.password_of(&bytes)];
        let document = self.file.opened_with(password).expect("it opens");
        let entries = document.snapshot().root.entries.iter();
        entries.map(|entry| entry.title.clone()).collect()
    }

    fn next_title(&mut self, whose: &str) -> String {
        self.entries += 1;
        format!("{whose} {}", self.entries)
    }

    fn unlock(&mut self, cx: &mut TestAppContext) {
        self.mend();
        let bytes = fs::read(&self.file.path).expect("the file");
        self.unlocked_with = self.password_of(&bytes);
        let password = self.asked[self.unlocked_with].clone();
        self.app.unlock(&self.file, &password, cx);
    }

    /// Discards what waits behind the lock. What is in the file by then stays,
    /// and what came from the cloud is still there.
    fn discard(&mut self, cx: &mut TestAppContext) {
        let discarded = self.state(cx, |state, _| {
            state.deferred_lock_since =
                std::time::Instant::now().checked_sub(DEFERRED_LOCK_STUCK_AFTER);
            state.discard_deferred_saves_and_lock_now()
        });
        if discarded {
            self.settle(cx);
            self.mend();
            let there = self.titles();
            self.wanted
                .retain(|title| title.starts_with("theirs") || there.contains(title));
        }
    }

    /// The vault goes off the list while it opens, and is connected again.
    fn remove_while_it_opens(&mut self, cx: &mut TestAppContext) {
        self.settle(cx);
        self.mend();
        let path = self.file.path.clone();
        let bytes = fs::read(&path).expect("the file");
        let password = self.asked[self.password_of(&bytes)].clone();
        let document = self.file.opened_with(&password).expect("it opens");
        self.state(cx, |state, cx| {
            state.request_password(path.clone(), cx);
            state.begin_open(path.clone(), cx);
            state.remove_vault(&path, cx).expect("nothing is unsaved");
            assert!(!state.finish_open_attempt(path.clone(), Ok(document), cx));
        });
        self.settle(cx);
        assert!(!self.is_unlocked(cx));
        let stored = self.read(cx, |state| state.stored_for(&path));
        assert!(!stored.sync && !stored.touch_id);
        assert_eq!(self.app.keychain.entry_count(), 0);
        self.unlock(cx);
        self.state(cx, |state, _| {
            let mut config = icloud_config(&path);
            // It knows nothing yet of what the two have in common.
            config.uploaded_local_revision = None;
            crate::sync::config::save(&config).expect("it is written");
            state.sync = Some(SyncBinding {
                config,
                access_token: AccessToken::provider_placeholder(),
            });
            state.sync_status = SyncStatus::Idle;
        });
    }

    fn step(&mut self, dice: &mut Dice, cx: &mut TestAppContext) {
        let unlocked = self.is_unlocked(cx);
        let path = self.file.path.clone();
        match dice.roll(16) {
            0 | 1 if unlocked => {
                let title = self.next_title("ours");
                self.state(cx, |state, cx| {
                    let document = state.document_for_test();
                    let root = document.snapshot().root.id.clone();
                    let draft = EntryDraft {
                        title: title.clone(),
                        ..Default::default()
                    };
                    document.create_entry(&root, &draft).expect("it is added");
                    state.save_async(cx);
                });
                self.wanted.insert(title);
            }
            2 if unlocked => {
                let username = format!("ours {}", dice.roll(1_000));
                self.app.start_edit(&self.file, &username, cx);
            }
            3 | 4 if unlocked => {
                // With a sync beside it that reads the file while it is
                // written. Nothing else may be on its way, or the sync waits.
                let beside_a_sync = dice.roll(2) == 0;
                if beside_a_sync {
                    self.settle(cx);
                }
                let current = self.asked.iter();
                let mut current =
                    current.filter(|password| self.app.session_has(&self.file, password, cx));
                let current = current.next().expect("one of them is its password").clone();
                let new = format!("password {}", self.asked.len());
                match self.app.start(&self.file, &current, &new, cx) {
                    Ok(()) => self.asked.push(new),
                    Err(refused) => assert_eq!(refused, PasswordRefused::Running),
                }
                if beside_a_sync {
                    self.state(cx, |state, cx| state.sync_now_for_path(&path, cx));
                }
            }
            // Another device, which has the password of the copy.
            5..=7 if self.before_the_old_copy.is_none() => {
                let copy = self.cloud.copy();
                let password = self.asked[self.password_of(&copy)].clone();
                let copy = if dice.roll(3) == 0 {
                    {
                        // In the same second as ours, which is what makes a
                        // conflict of it.
                        let at = keepass::db::Times::now();
                        with_username(&copy, &password, &self.file.entry, "theirs", at)
                    }
                } else {
                    let title = self.next_title("theirs");
                    let copy = with_entry(&copy, &password, &title);
                    self.wanted.insert(title);
                    copy
                };
                self.cloud.put(copy);
            }
            // Somebody who knows a password that is over.
            8 if self.before_the_old_copy.is_none() => {
                let newest = self.copies.last().expect("the first one").0;
                let older = self.copies.iter().rfind(|(password, _)| *password < newest);
                if let Some((password, copy)) = older {
                    let (password, copy) = (self.asked[*password].clone(), copy.clone());
                    let title = self.next_title("not wanted");
                    let copy = with_entry(&copy, &password, &title);
                    self.unwanted.insert(title);
                    self.before_the_old_copy = Some(self.cloud.copy());
                    self.cloud.put(copy);
                }
            }
            9 => {
                self.online = !self.online;
                self.cloud.go_online(self.online);
            }
            10 if unlocked => self.state(cx, |state, cx| state.sync_now_for_path(&path, cx)),
            11 => self.state(cx, |state, cx| state.auto_sync_all(cx)),
            12 => {
                let _ = self.app.lock(cx);
                self.ticks(dice.roll(4) as usize, cx);
                if dice.roll(2) == 0 {
                    self.discard(cx);
                }
            }
            13 if self.read(cx, |state| matches!(state.vault, VaultStatus::Empty)) => {
                if dice.roll(4) == 0 {
                    self.remove_while_it_opens(cx);
                } else {
                    self.unlock(cx);
                }
            }
            14 if self.broken => self.mend(),
            14 if dice.roll(3) == 0 => {
                self.broken = true;
                self.file.break_it();
            }
            15 => self.answer(
                if dice.roll(4) == 0 {
                    Side::Local
                } else {
                    Side::Remote
                },
                cx,
            ),
            _ => self.ticks(dice.roll(8) as usize, cx),
        }
        self.look(cx);
    }

    /// The same side for everything, if there is something to answer.
    fn answer(&mut self, side: Side, cx: &mut TestAppContext) {
        self.state(cx, |state, cx| {
            if matches!(state.sync_status, SyncStatus::Conflict(_)) {
                state.set_all_conflict_picks(side, cx);
                state.apply_conflict_resolution(cx);
            }
        });
    }

    /// Everything works again, and somebody answers what is asked. Then the
    /// two have the same, with the last password that got into the file, and
    /// nothing but that.
    fn check(&mut self, cx: &mut TestAppContext) {
        // A save on its way can still fail on the broken file. After that
        // somebody asks for the next try.
        self.settle(cx);
        self.online = true;
        self.cloud.go_online(true);
        self.mend();
        self.state(cx, |state, cx| state.retry_unpersisted_vault_saves(cx));
        self.settle(cx);
        assert!(self.app.is_settled(cx), "something still waits");
        if !self.is_unlocked(cx) {
            self.unlock(cx);
            self.settle(cx);
        }
        let path = self.file.path.clone();
        for round in 0.. {
            assert!(round < 8, "the sync does not come to an end");
            self.state(cx, |state, cx| state.sync_now_for_path(&path, cx));
            self.settle(cx);
            let question = self.read(cx, |state| state.sync_question(&path));
            if question == Some(SyncQuestion::OtherPassword) {
                self.answer_the_password(cx);
            } else if question.is_none() {
                self.answer(Side::Remote, cx);
                self.settle(cx);
                if self.read(cx, |state| {
                    matches!(state.sync_status, SyncStatus::Synced { .. })
                }) {
                    break;
                }
            }
        }
        assert!(self.before_the_old_copy.is_none());

        let file = fs::read(&path).expect("the file");
        let copy = self.cloud.copy();
        let password = self.password_of(&file);
        assert_eq!(self.password_of(&copy), password);
        let titles = self.titles();
        assert_eq!(titles, self.wanted);
        assert!(titles.is_disjoint(&self.unwanted));
        let key = || DatabaseKey::new().with_password(&self.asked[password]);
        let ours = Database::parse(&file, key()).expect("it opens");
        let theirs = Database::parse(&copy, key()).expect("it opens");
        let report = crate::keepass::merge::diff(&ours, &theirs);
        // Not the versions in the history: where a later change of the other
        // device wins, ours stays in the file and goes out with the next
        // upload.
        assert!(report.local_only.is_empty() && report.remote_only.is_empty());
        assert!(report.auto_resolved.is_empty() && report.conflicts.is_empty());
        assert!(!report.structural_writeback_required);
        let former = self.read(cx, |state| {
            let session = state.vault_session_id_for(&path).expect("unlocked");
            let document = state.document_for_session(&path, session);
            document.expect("unlocked").former_key_count()
        });
        assert_eq!(former, 0, "an old password still opens the copy");
        if let Some(kept) = self.app.in_the_keychain(&self.file, cx) {
            assert_eq!(kept, self.asked[password]);
        } else {
            self.app.use_touch_id(&self.file, &self.asked[password], cx);
        }
        assert!(self.app.is_settled(cx));
    }

    /// The copy has a password the vault does not know: somebody has put back
    /// an old one, or the vault was locked before the copy had the new one.
    fn answer_the_password(&mut self, cx: &mut TestAppContext) {
        if let Some(copy) = self.before_the_old_copy.take() {
            self.cloud.put(copy);
        } else {
            let copy = self.cloud.copy();
            let password = self.password_of(&copy);
            assert!(password < self.unlocked_with, "the vault knew it");
            // The other device changes it as well.
            let key = |password: &str| DatabaseKey::new().with_password(password);
            let vault = Database::parse(&copy, key(&self.asked[password])).expect("it opens");
            let mut copy = Vec::new();
            let new = key(&self.asked[self.unlocked_with]);
            vault.save(&mut copy, new).expect("its bytes");
            self.cloud.put(copy);
        }
        // What is there now is no step back.
        let copy = self.cloud.copy();
        self.copies.push((self.password_of(&copy), copy));
        self.look(cx);
    }
}

fn icloud_config(path: &Path) -> SyncConfig {
    SyncConfig::new_icloud(
        path.into(),
        "/nowhere/personal.kdbx".into(),
        "not a bookmark".into(),
        local_revision(b"nothing yet"),
    )
}

#[gpui::test]
fn the_vault_and_its_copy_find_each_other_and_only_with_the_new_password(cx: &mut TestAppContext) {
    for seed in 0..16 {
        // Shown when a run fails.
        println!("seed {seed}");
        let mut run = Run::new(cx);
        let mut dice = Dice::new(seed);
        for _ in 0..4 {
            for _ in 0..25 {
                run.step(&mut dice, cx);
            }
            run.check(cx);
        }
    }
}
