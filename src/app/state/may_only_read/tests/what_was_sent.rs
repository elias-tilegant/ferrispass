//! The settings say which file was sent last. Whatever happens to the vault, as
//! long as that is the file on this Mac, the cloud has everything that is in it.

use std::os::unix::fs::PermissionsExt;

use zeroize::Zeroizing;

use super::story::Dice;
use super::*;
use crate::keepass::SaveTrouble;

/// Nothing can be saved, or it can again. The file can still be written.
fn fill_disk(mac: &Mac, is_full: bool) {
    let mode = fs::Permissions::from_mode(if is_full { 0o500 } else { 0o700 });
    fs::set_permissions(mac.vault.parent().unwrap(), mode).unwrap();
}

pub(super) fn settings(mac: &Mac) -> SyncConfig {
    config::load(&mac.vault).unwrap().unwrap()
}

/// The first upload of this vault is refused, and nothing in it is only here.
fn is_refused_once(all: &All, cx: &mut TestAppContext) {
    let reader = &all.reader;
    let mut old = settings(reader);
    old.uploaded_local_revision = None;
    config::save(&old).unwrap();
    reader.lock(cx);
    reader.unlock(cx);
    reader.interval(cx);
    assert!(reader.is_up_to_date(cx));
    assert_eq!(all.onedrive.done(), [Done::Refused, Done::Fetched]);
}

/// The disk is full when a change of others comes in. The vault has it, the file
/// does not. So it is fetched again until the file has it too: after a lock this
/// Mac knows nothing of it.
#[gpui::test]
fn what_is_not_in_the_file_was_not_fetched(cx: &mut TestAppContext) {
    at_home!("what_is_not_in_the_file_was_not_fetched");
    for has_its_own in [false, true] {
        let all = All::new(2, cx);
        let (reader, onedrive) = (&all.reader, &all.onedrive);
        is_refused_once(&all, cx);
        if has_its_own {
            reader.add("Mine", cx);
        }
        let before = settings(reader);
        all.others_add("Theirs");
        fill_disk(reader, true);
        for round in 0..2 {
            reader.interval(cx);
            assert!(reader.has("Theirs", cx), "{has_its_own}, {round}");
            assert!(!reader.is_up_to_date(cx), "{has_its_own}, {round}");
            let now = settings(reader);
            assert_eq!(now.last_etag, before.last_etag, "{has_its_own}, {round}");
        }

        // The app ends here, and the next one has the file and the settings.
        let next = Mac {
            state: cx.new(|_| AppState::default()),
            vault: reader.vault.clone(),
            hurries: Cell::new(false),
        };
        next.unlock(cx);
        assert!(!next.has("Theirs", cx), "{has_its_own}");
        fill_disk(reader, false);
        next.interval(cx);
        assert!(next.has("Theirs", cx), "{has_its_own}");
        onedrive.may_write.set(true);
        next.add("Mine too", cx);
        next.interval(cx);
        assert!(next.is_up_to_date(cx), "{has_its_own}");
        assert!(all.there(titles).contains("Theirs"), "{has_its_own}");
        end(reader);
    }
}

/// An older copy comes while a folder is being saved. What is only here then was
/// sent once, and the file here does not say so any more.
#[gpui::test]
fn more_than_there_is_never_all_that_is_there(cx: &mut TestAppContext) {
    at_home!("more_than_there_is_never_all_that_is_there");
    let all = All::new(2, cx);
    let (reader, onedrive) = (&all.reader, &all.onedrive);
    let old = onedrive.file.borrow().clone();
    is_refused_once(&all, cx);
    // The same vault is saved once more after it. A folder was opened before, when
    // everything in it was there.
    all.others_add("Newer");
    reader.interval(cx);
    reader.toggle("Folder 00", cx);
    reader.interval(cx);
    assert!(reader.is_up_to_date(cx));
    onedrive.put(old.clone());
    for _ in 0..2 {
        reader.interval(cx);
        assert!(reader.keeps_something(cx));
        reader.act(cx, AppState::save_async_local_only);
    }
    // Nobody can say what is in the file just now. That does not send anything.
    let mode = |mode| fs::set_permissions(&reader.vault, fs::Permissions::from_mode(mode));
    mode(0o000).unwrap();
    reader.interval(cx);
    assert!(reader.keeps_something(cx));
    mode(0o600).unwrap();
    onedrive.put(reader.database(cx, bytes_of));
    reader.interval(cx);
    assert!(reader.is_up_to_date(cx));

    // The two of them end in another order each time.
    for round in 0..20 {
        all.others_add("Newer");
        reader.interval(cx);
        assert!(reader.is_up_to_date(cx), "round {round}");
        onedrive.put(old.clone());
        let is_full = round % 2 == 1;
        fill_disk(reader, is_full);
        reader.hurries.set(true);
        if round % 4 < 2 {
            reader.interval(cx);
            reader.toggle("Folder 00", cx);
        } else {
            reader.toggle("Folder 00", cx);
            reader.interval(cx);
        }
        reader.hurries.set(false);
        cx.run_until_parked();
        assert!(!reader.is_up_to_date(cx), "round {round}");
        fill_disk(reader, false);
        reader.interval(cx);
        reader.interval(cx);
        assert!(reader.has("Newer", cx), "round {round}");
        assert!(reader.keeps_something(cx), "round {round}");
        // Somebody takes over what is here.
        let mine = reader.database(cx, bytes_of);
        onedrive.put(mine);
        reader.interval(cx);
        assert!(reader.is_up_to_date(cx), "round {round}");
    }
}

/// Somebody types while a merge is made, and what they typed is to be saved first.
/// If that fails, the sync does not wait for ever.
#[gpui::test]
fn a_sync_does_not_wait_for_a_save_that_failed(cx: &mut TestAppContext) {
    at_home!("a_sync_does_not_wait_for_a_save_that_failed");
    let all = All::new(2, cx);
    let (reader, onedrive) = (&all.reader, &all.onedrive);
    onedrive.may_write.set(true);
    all.others_add("Theirs");
    let merged = Database::parse(&onedrive.file.borrow(), key()).unwrap();
    fill_disk(reader, true);
    reader.act(cx, |state, cx| {
        let session = state.sync_session_for(&reader.vault).unwrap();
        let before = state.document_generation_for_session(&reader.vault, session.vault);
        let before = before.unwrap().wrapping_sub(1);
        let (vault, there) = (&reader.vault, onedrive.etag());
        state.commit_merged_for(
            vault,
            session,
            merged,
            there,
            0,
            true,
            vec![],
            before,
            false,
            cx,
        );
    });
    assert_eq!(reader.page(cx).stage, SyncStage::Waiting);
    // Nor for one that owes nobody anything by now. And nothing is fetched to be
    // thrown away.
    reader.act(cx, |state, _| state.owed_pushes.clear());
    onedrive.done();
    reader.interval(cx);
    assert_eq!(onedrive.done(), [], "nobody can read the file either");
    fill_disk(reader, false);
    reader.act(cx, |state, _| state.sync_status = SyncStatus::Waiting);
    reader.interval(cx);
    assert_eq!(onedrive.done(), [Done::Looked, Done::Fetched]);
    assert!(reader.has("Theirs", cx) && reader.is_up_to_date(cx));

    // One that is on its way says itself how it ends. But not one from before the
    // vault was locked: that is over for this session.
    let session = |state: &AppState| state.sync_session_for(&reader.vault).unwrap();
    let before = reader.state.read_with(cx, |state, _| session(state));
    reader.lock(cx);
    reader.unlock(cx);
    let now = reader.state.read_with(cx, |state, _| session(state));
    for (owner, pending, goes_on) in [
        (now, None, true),
        (before, Some(now), true),
        (before, None, false),
        (before, Some(before), false),
    ] {
        reader.act(cx, |state, cx| {
            let (vault, trouble) = (&reader.vault, SaveTrouble::Other);
            let mut on_its_way = QueuedSync::new(owner);
            on_its_way.pending = pending.map(|session| QueuedSyncRequest {
                session,
                interactive: false,
                bytes: None,
            });
            state.syncs_in_flight.insert(vault.clone(), on_its_way);
            state.sync_status = SyncStatus::Syncing;
            state.save_failed(vault, now.vault, trouble, true, String::new(), cx);
            let is_running = matches!(state.sync_status, SyncStatus::Syncing);
            assert_eq!(is_running, goes_on, "{owner:?} {pending:?}");
            state.syncs_in_flight.remove(vault);
        });
    }
}

/// Somebody opens a folder right after the unlock, while the sign-in is still on its
/// way. The file is saved before it is there, or after it.
#[gpui::test]
fn a_folder_opened_before_the_sign_in_sends_nothing(cx: &mut TestAppContext) {
    at_home!("a_folder_opened_before_the_sign_in_sends_nothing");
    for is_saved_first in [true, false] {
        let all = All::new(2, cx);
        let (reader, onedrive) = (&all.reader, &all.onedrive);
        onedrive.may_write.set(true);
        reader.lock(cx);
        reader.act(cx, |state, _| state.open_file_for_test(&reader.vault));
        reader.hurries.set(!is_saved_first);
        reader.toggle("Folder 00", cx);
        reader.act(cx, AppState::retry_sync_restore);
        reader.hurries.set(false);
        cx.run_until_parked();
        reader.interval(cx);
        assert_eq!(onedrive.done(), [Done::Looked], "{is_saved_first}");
        assert!(reader.is_up_to_date(cx), "{is_saved_first}");
        // It is on the disk as well, for the next unlock.
        reader.lock(cx);
        reader.unlock(cx);
        reader.interval(cx);
        assert_eq!(onedrive.done(), [Done::Looked], "{is_saved_first}");
        end(reader);
    }
}

/// A save can be done before the vault hears of it. Until then nobody says what is in
/// the file, and so nobody notes it as sent.
#[gpui::test]
fn nobody_knows_the_file_while_a_save_runs(cx: &mut TestAppContext) {
    at_home!("nobody_knows_the_file_while_a_save_runs");
    let all = All::new(2, cx);
    let reader = &all.reader;
    let is_known = |state: &AppState| {
        let vault = state.active_vault_session_id.unwrap();
        let file = state.revision_of_the_file(&reader.vault, vault);
        assert_eq!(file, state.revision_of_the_vault(&reader.vault, vault));
        file.is_some()
    };
    reader.act(cx, |state, _| {
        assert!(is_known(state));
        let running = QueuedSave::new(state.active_vault_session_id.unwrap());
        state.saves_in_flight.insert(reader.vault.clone(), running);
        assert!(!is_known(state));
        state.saves_in_flight.remove(&reader.vault);
        assert!(is_known(state));
    });
    fill_disk(reader, true);
    reader.add("Mine", cx);
    assert!(!reader.state.read_with(cx, |state, _| is_known(state)));
    fill_disk(reader, false);
    end(reader);
}

/// The file cannot be read when the interval looks. That says neither that all of it
/// was sent, nor that something is only here.
#[gpui::test]
fn a_file_nobody_can_read_says_nothing(cx: &mut TestAppContext) {
    at_home!("a_file_nobody_can_read_says_nothing");
    for may_write in [true, false] {
        let all = All::new(2, cx);
        let (reader, onedrive) = (&all.reader, &all.onedrive);
        onedrive.go_offline(true);
        reader.add("Mine", cx);
        onedrive.go_offline(false);
        onedrive.may_write.set(may_write);
        reader.lock(cx);
        reader.unlock(cx);
        let mode = |mode| fs::set_permissions(&reader.vault, fs::Permissions::from_mode(mode));
        mode(0o000).unwrap();
        for _ in 0..2 {
            reader.interval(cx);
            assert_eq!(reader.page(cx).stage, SyncStage::Ready, "{may_write}");
        }
        mode(0o600).unwrap();
        reader.interval(cx);
        assert_eq!(reader.is_up_to_date(cx), may_write);
        assert_eq!(reader.keeps_something(cx), !may_write);
        end(reader);
    }
}

/// A save has written the file, and the vault hears of it in a moment. A look at the
/// cloud that ends just then sends nothing and says nothing.
#[gpui::test]
fn a_look_says_nothing_while_a_save_runs(cx: &mut TestAppContext) {
    at_home!("a_look_says_nothing_while_a_save_runs");
    for may_write in [true, false] {
        let all = All::new(2, cx);
        let (reader, onedrive) = (&all.reader, &all.onedrive);
        onedrive.may_write.set(may_write);
        if !may_write {
            is_refused_once(&all, cx);
        }
        reader.interval(cx);
        assert!(reader.is_up_to_date(cx), "{may_write}");
        onedrive.done();
        let sent = fs::read(&reader.vault).unwrap();
        let saved = reader.database(cx, bytes_of);
        reader.act(cx, |state, _| {
            let running = QueuedSave::new(state.active_vault_session_id.unwrap());
            state.saves_in_flight.insert(reader.vault.clone(), running);
        });
        fs::write(&reader.vault, saved).unwrap();
        reader.interval(cx);
        assert_eq!(onedrive.done(), [Done::Looked], "{may_write}");
        assert_eq!(reader.page(cx).stage, SyncStage::UpToDate, "{may_write}");

        // What was started ends all the same, and what no longer holds is not said.
        let there = onedrive.etag();
        for before in [SyncStatus::Syncing, SyncStatus::Failed(String::new())] {
            reader.act(cx, |state, cx| {
                let session = state.sync_session_for(&reader.vault).unwrap();
                state.sync_status = before;
                let same = Some(crate::sync::config::local_revision(&sent));
                state.has_all_that_is_there(&reader.vault, session, there.clone(), same, cx);
            });
            assert_eq!(reader.page(cx).stage, SyncStage::Ready, "{may_write}");
        }
        fs::write(&reader.vault, &sent).unwrap();
        reader.act(cx, |state, _| {
            state.saves_in_flight.remove(&reader.vault);
        });
        reader.interval(cx);
        assert!(reader.is_up_to_date(cx), "{may_write}");
        end(reader);
    }
}

/// Two people change one entry, and the later change wins. The other one is an
/// earlier version of the entry then, and only this Mac has it.
#[gpui::test]
fn a_version_that_lost_goes_up_as_well(cx: &mut TestAppContext) {
    at_home!("a_version_that_lost_goes_up_as_well");
    let versions = |db: &Database| {
        let entry = db.entry(entry_called(db, "Entry 01")).unwrap();
        let earlier = entry.history.iter().flat_map(|all| all.get_entries());
        let names = earlier.map(|it| it.get(fields::USERNAME).unwrap_or_default().to_owned());
        names.collect::<BTreeSet<_>>()
    };
    for may_write in [true, false] {
        let all = All::new(2, cx);
        let another = all.another(OTHER, cx);
        let (reader, onedrive) = (&all.reader, &all.onedrive);
        onedrive.may_write.set(may_write);
        onedrive.go_offline(true);
        reader.edit("Entry 01", "mine", cx);
        onedrive.go_offline(false);
        let at = reader.database(cx, |db| {
            let entry = db.entry(entry_called(db, "Entry 01")).unwrap();
            entry.times.last_modification.unwrap()
        });
        all.others(|db| {
            let mut entry = db.entry_mut(entry_called(db, "Entry 01")).unwrap();
            entry.history = Some(vec![(*entry).clone()].into());
            entry.set_unprotected(fields::USERNAME, "theirs");
            entry.times.last_modification = Some(at + TimeDelta::seconds(1));
        });
        another.interval(cx);
        reader.interval(cx);
        assert_eq!(reader.username("Entry 01", cx), "theirs");
        assert!(reader.database(cx, versions).contains("mine"));
        assert_eq!(all.there(versions).contains("mine"), may_write);
        assert_eq!(reader.is_up_to_date(cx), may_write);
        assert_eq!(reader.keeps_something(cx), !may_write);

        // Who has changed nothing sends nothing back for that.
        let version = onedrive.version.get();
        for mac in [&another, reader, &another] {
            mac.interval(cx);
        }
        assert_eq!(onedrive.version.get(), version, "{may_write}");
        assert!(another.is_up_to_date(cx), "{may_write}");
        assert_eq!(another.database(cx, versions), all.there(versions));
        end(reader);
        end(&another);
    }
}

/// A program that keeps no earlier versions changes an entry. The one from before
/// is on this Mac then, and it was there: nobody has done anything here.
#[gpui::test]
fn a_version_others_have_dropped_is_nothing_new(cx: &mut TestAppContext) {
    at_home!("a_version_others_have_dropped_is_nothing_new");
    let all = All::new(2, cx);
    let (reader, onedrive) = (&all.reader, &all.onedrive);
    onedrive.may_write.set(true);
    reader.toggle("Folder 00", cx);
    all.others(|db| {
        let mut entry = db.entry_mut(entry_called(db, "Entry 01")).unwrap();
        entry.set_unprotected(fields::USERNAME, "theirs");
        entry.times.last_modification = Some(keepass::db::Times::now());
    });
    reader.interval(cx);
    assert_eq!(reader.username("Entry 01", cx), "theirs");
    assert_eq!(onedrive.done(), [Done::Looked, Done::Fetched]);
    assert!(reader.is_up_to_date(cx));
}

/// One Mac, its file and the one in the cloud, and everything that can come
/// between the three, in any order.
struct Story {
    all: All,
    dice: Dice,
    /// Every password the vault has had.
    passwords: Vec<String>,
    is_full: bool,
    /// Whether the page "Differences" asks, as it does in the new window.
    has_a_page: bool,
    steps: Vec<String>,
}

/// The vault in `bytes`, and which of its passwords it has.
fn opened(bytes: &[u8], passwords: &[String]) -> (Database, usize) {
    let mut all = passwords.iter().enumerate().rev();
    all.find_map(|(number, password)| {
        let key = DatabaseKey::new().with_password(password);
        Some((Database::parse(bytes, key).ok()?, number))
    })
    .expect("one of them opens it")
}

impl Story {
    fn new(seed: usize, has_a_page: bool, cx: &mut TestAppContext) -> Self {
        let all = All::new(3, cx);
        all.onedrive.may_write.set(true);
        if has_a_page {
            all.reader.act(cx, |state, _| state.ask_in_the_window());
        }
        Self {
            all,
            dice: Dice(seed as u64),
            passwords: vec!["pw".into()],
            is_full: false,
            has_a_page,
            steps: vec![format!("seed {seed}, a page: {has_a_page}")],
        }
    }

    fn change_a_file(&self, bytes: &[u8], change: impl FnOnce(&mut Database)) -> Vec<u8> {
        let (mut db, password) = opened(bytes, &self.passwords);
        change(&mut db);
        let key = DatabaseKey::new().with_password(&self.passwords[password]);
        let mut bytes = Vec::new();
        db.save(&mut bytes, key).expect("its bytes");
        bytes
    }

    fn step(&mut self, cx: &mut TestAppContext) {
        let number = self.steps.len();
        let what = self.dice.roll(if self.has_a_page { 20 } else { 18 });
        let hurries = self.dice.roll(3) == 0;
        self.steps.push(format!("{what}, waits: {}", !hurries));
        let onedrive = self.all.onedrive.clone();
        self.all.reader.hurries.set(hurries);
        let reader = &self.all.reader;
        let add = |db: &mut Database| {
            let mut top = db.root_mut();
            let title = format!("Added {number}");
            top.add_entry().set_unprotected(fields::TITLE, title);
        };
        match what {
            0..5 => {
                let folder = format!("Folder {:02}", self.dice.roll(3));
                reader.toggle(&folder, cx);
            }
            5 => reader.add(&format!("Mine {number}"), cx),
            6 => {
                self.is_full = !self.is_full;
                fill_disk(reader, self.is_full);
            }
            7 => {
                let new = format!("password {number}");
                reader.act(cx, |state, cx| {
                    let session = state.vault_session_id_for(&reader.vault).unwrap();
                    let document = state.document_for_session(&reader.vault, session);
                    let document = document.unwrap();
                    let mut all = self.passwords.iter();
                    let is_it = |password: &&String| document.is_opened_by(password);
                    let current = all.find(is_it).expect("one of them").clone();
                    let new = Zeroizing::new(new.clone());
                    let good = |_: &str, _: &[&str]| Ok::<_, ()>(());
                    // Refused while another change of it is running.
                    let _ =
                        state.change_master_password(&reader.vault, &current, new, &[], good, cx);
                });
                self.passwords.push(new);
            }
            // Another program, here and there.
            8 => {
                let file = fs::read(&reader.vault).unwrap();
                fs::write(&reader.vault, self.change_a_file(&file, add)).unwrap();
            }
            9 => {
                let file = onedrive.file.borrow().clone();
                onedrive.put(self.change_a_file(&file, add));
            }
            // An older copy, which knows nothing of the newest entry.
            10 => {
                let file = onedrive.file.borrow().clone();
                onedrive.put(self.change_a_file(&file, |db| {
                    let newest = db.root().entries().last().map(|entry| entry.id());
                    if let Some(newest) = newest {
                        db.entry_mut(newest).unwrap().remove();
                    }
                }));
            }
            // Another connection, which begins with the file as it is.
            11 => {
                let file = fs::read(&reader.vault).unwrap();
                onedrive.put(file.clone());
                reader.act(cx, |state, _| {
                    let Some(mut binding) = state.sync.take() else {
                        return;
                    };
                    state.unbind(&reader.vault);
                    binding.config.last_etag = onedrive.etag();
                    binding.config.uploaded_local_revision = Some(local_revision(&file));
                    binding.config.last_exchange = Default::default();
                    config::save(&binding.config).unwrap();
                    state.sync = Some(binding);
                    state.sync_status = SyncStatus::Idle;
                });
            }
            12 => onedrive.go_offline(!onedrive.is_offline.get()),
            13 => onedrive.may_write.set(!onedrive.may_write.get()),
            14 => reader.sync_now(cx),
            15 => reader.act(cx, AppState::save_async_local_only),
            // Another unlock, and a folder before the sign-in is there. The test
            // can only unlock with the first password.
            16 => {
                cx.run_until_parked();
                let is_saved = |state: &AppState| state.unpersisted_vault_sessions.is_empty();
                let is_saved = reader.state.read_with(cx, |state, _| is_saved(state));
                if is_saved && self.passwords.len() == 1 {
                    reader.lock(cx);
                    reader.unlock(cx);
                    reader.toggle("Folder 00", cx);
                }
            }
            17 => reader.interval(cx),
            _ => self.both_change(number, cx),
        }
        self.all.reader.hurries.set(false);
        if !hurries {
            self.check(cx);
        }
    }

    /// The same entry here and there, within one second.
    fn both_change(&self, number: usize, cx: &mut TestAppContext) {
        let (reader, onedrive) = (&self.all.reader, &self.all.onedrive);
        let title = "Entry 01";
        let has_it = |db: &Database| {
            let mut all = db.iter_all_entries();
            all.any(|it| it.get(fields::TITLE) == Some(title))
        };
        // An older copy can have been without it.
        let is_there = has_it(&opened(&onedrive.file.borrow(), &self.passwords).0);
        if !is_there || !reader.database(cx, has_it) {
            return;
        }
        let is_offline = onedrive.is_offline.replace(true);
        reader.edit(title, &format!("mine {number}"), cx);
        onedrive.go_offline(is_offline);
        let at = reader.database(cx, |db| {
            let entry = db.entry(entry_called(db, title)).unwrap();
            entry.times.last_modification
        });
        let there = onedrive.file.borrow().clone();
        onedrive.put(self.change_a_file(&there, |db| {
            let mut entry = db.entry_mut(entry_called(db, title)).unwrap();
            entry.set_unprotected(fields::USERNAME, format!("theirs {number}"));
            entry.times.last_modification = at;
        }));
    }

    /// One answer after the other, until nobody is asked any more.
    fn answer_on_the_page(&mut self, cx: &mut TestAppContext) {
        for _ in 0..20 {
            let next = self.all.reader.state.read_with(cx, |state, _| {
                let vault = OpenVaultId(state.active_vault_session_id?);
                let asked = state.differences(vault)?;
                let mut open = asked.questions().iter();
                let open = open.find(|it| asked.answer(&it.thing).is_none())?;
                Some((vault, open.thing.clone(), asked.stamp()))
            });
            let Some((vault, thing, stamp)) = next else {
                return;
            };
            let side = [Side::Local, Side::Remote][self.dice.roll(2)];
            self.steps.push(format!("  answers {side:?}"));
            self.all.reader.act(cx, |state, cx| {
                state.answer_difference(vault, &thing, side, stamp, cx);
            });
        }
        panic!("asked again and again\n{}", self.steps.join("\n"));
    }

    /// What the settings say of the file there is true, as long as it is the one
    /// they know.
    fn check(&mut self, cx: &mut TestAppContext) {
        cx.run_until_parked();
        // Somebody may take their time.
        if self.has_a_page && self.dice.roll(3) == 0 {
            self.answer_on_the_page(cx);
        }
        let reader = &self.all.reader;
        let asks = |state: &AppState| state.overlay == Overlay::FileConflict;
        if reader.state.read_with(cx, |state, _| asks(state)) {
            self.steps.push("  answers".into());
            reader.act(cx, AppState::apply_file_conflict);
        }
        let file = fs::read(&reader.vault).unwrap();
        // Without a network nobody signs in after an unlock.
        let bound = |state: &AppState| state.sync.as_ref().map(|sync| sync.config.clone());
        let bound = reader.state.read_with(cx, |state, _| bound(state));
        for known in bound.into_iter().chain([settings(reader)]) {
            let sent = known.uploaded_local_revision;
            if sent.as_deref() == Some("") {
                let story = self.steps.join("\n");
                assert_eq!(known.last_exchange.at, None, "never the same\n{story}");
            }
            let is_known = known.last_etag == self.all.onedrive.etag();
            if !is_known || sent != Some(local_revision(&file)) {
                continue;
            }
            let there = self.all.onedrive.file.borrow().clone();
            let (here, its_password) = opened(&file, &self.passwords);
            let (there, password) = opened(&there, &self.passwords);
            let story = self.steps.join("\n");
            assert_eq!(its_password, password, "another password\n{story}");
            assert!(outline(&here) == outline(&there), "not the same\n{story}");
        }
    }

    /// Nothing stands in the way any more, and somebody saves.
    fn come_to_rest(&mut self, cx: &mut TestAppContext) {
        self.steps.push("the end".into());
        self.all.onedrive.go_offline(false);
        self.all.onedrive.may_write.set(true);
        fill_disk(&self.all.reader, false);
        self.check(cx);
        for _ in 0..3 {
            self.check(cx);
            self.all.reader.act(cx, |state, cx| state.save_async(cx));
            self.check(cx);
            self.all.reader.interval(cx);
            self.answer_on_the_page(cx);
        }
        let reader = &self.all.reader;
        let page = reader.page(cx);
        let there = self.all.onedrive.file.borrow().clone();
        let (there, _) = opened(&there, &self.passwords);
        let story = self.steps.join("\n");
        assert!(reader.is_up_to_date(cx), "{page:?}\n{story}");
        let here = reader.database(cx, outline);
        assert!(here == outline(&there), "not the same\n{story}");
    }
}

#[gpui::test]
fn what_the_settings_call_sent_is_there(cx: &mut TestAppContext) {
    at_home!("what_the_settings_call_sent_is_there");
    // In the last one a new password is in the file, and the vault has not heard of it
    // when the sign-in comes back.
    for has_a_page in [false, true] {
        for seed in (0..12).chain([301]) {
            let mut story = Story::new(seed, has_a_page, cx);
            for _ in 0..30 {
                story.step(cx);
            }
            story.come_to_rest(cx);
            end(&story.all.reader);
        }
    }
}
