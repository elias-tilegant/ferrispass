//! Which files hold this vault and nothing from elsewhere.
//!
//! A sync notes when the vault and its copy in the cloud were last the same,
//! and which file that was. The time says who has changed something since only
//! as long as the vault has gone on from that file by changes made here, each
//! with a time of its own. Whatever comes in from another file brings older
//! times along, and the copy in the cloud has never heard of it.

use std::sync::{MutexGuard, PoisonError};

use chrono::NaiveDateTime;

use super::*;
use crate::keepass::merge::Known;

/// The files this vault was opened from or written as, each with the time at
/// which the vault was like that. Begins anew when something else comes in.
///
/// Not under the lock of the storage: a save holds that one for as long as it
/// takes, and whoever compares two copies must not wait, nor get another
/// answer meanwhile.
#[derive(Clone, Debug, Default)]
pub(super) struct OwnFiles(Arc<Mutex<Vec<(DiskRevision, NaiveDateTime)>>>);

impl OwnFiles {
    pub(super) fn opened(revision: &DiskRevision) -> Self {
        let own = Self::default();
        own.add(revision, clock::now());
        own
    }

    pub(super) fn add(&self, revision: &DiskRevision, at: NaiveDateTime) {
        self.files().push((revision.clone(), at));
    }

    pub(super) fn begin_anew(&self) {
        self.files().clear();
    }

    fn files(&self) -> MutexGuard<'_, Vec<(DiskRevision, NaiveDateTime)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// When the copy in the cloud was looked at. Whatever changes there from then
/// on is not in what was fetched, however long that took.
#[derive(Debug, Default)]
pub(super) struct Look {
    began: Option<NaiveDateTime>,
    /// Which copy it was, and when the look at it began.
    found: Option<(String, NaiveDateTime)>,
}

impl VaultDocument {
    /// What is known when the vault is compared with its copy in the cloud.
    /// Both were the same at `time`, when the vault was in `file`, and
    /// `in_question` is what was open by then.
    pub(crate) fn known_since(
        &self,
        file: Option<&str>,
        time: Option<NaiveDateTime>,
        in_question: &[String],
    ) -> Known {
        let goes_on_from_it = file.is_some_and(|file| self.time_of_file(file).is_some());
        Known::read(time.filter(|_| goes_on_from_it), in_question)
    }

    /// When the vault was as it is in this file. Whatever is older was part of
    /// it, and whatever is changed here later has a later time or the same.
    /// `None` if the file is not one of its own, or something from elsewhere
    /// has come in since.
    pub(crate) fn time_of_file(&self, revision: &str) -> Option<NaiveDateTime> {
        let files = self.own_files.files();
        let found = files.iter().rfind(|(file, _)| file.name() == revision);
        found.map(|(_, at)| *at)
    }

    /// The vault has something from another file now. A save that replaces such
    /// a file says so by itself. This is for what is in the vault before that.
    pub(crate) fn has_something_from_elsewhere(&self) {
        self.own_files.begin_anew();
    }

    /// Before anything asks for the copy in the cloud. If something else is
    /// still asking, nobody knows which of the two finds it, and the time of
    /// the first one counts.
    pub(crate) fn looks_at_the_copy(&mut self, is_alone: bool) {
        let began = self.look.began.filter(|_| !is_alone);
        self.look.began = began.or_else(|| Some(clock::now()));
    }

    /// The copy at `there` has come.
    pub(crate) fn has_the_copy(&mut self, there: &str) {
        let began = self.look.began.take();
        self.look.found = began.map(|began| (there.to_owned(), began));
    }

    /// When both were the same, if the vault has taken in all of the copy at
    /// `there` and has nothing the copy lacks. `file` is what it was saved as.
    pub(crate) fn time_of_copy(&self, there: &str, file: &str) -> Option<NaiveDateTime> {
        let (_, looked) = self.look.found.as_ref().filter(|(it, _)| it == there)?;
        Some(self.time_of_file(file)?.min(*looked))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keepass::KeePassRepository;

    const PASSWORD: &str = "pw";

    fn name(path: &Path) -> String {
        DiskRevision::from_path(path).expect("the file").name()
    }

    fn write(path: &Path, database: &Database) -> String {
        let mut bytes = Vec::new();
        let key = DatabaseKey::new().with_password(PASSWORD);
        database.save(&mut bytes, key).expect("the bytes");
        fs::write(path, &bytes).expect("the file");
        name(path)
    }

    fn database() -> Database {
        let mut config = keepass::config::DatabaseConfig::default();
        config.kdf_config = keepass::config::KdfConfig::Aes { rounds: 1 };
        Database::with_config(config)
    }

    /// The vault goes on from the file it was opened from, save by save. A
    /// file of another program is none of them, and with a merge of it nothing
    /// from before counts any more.
    #[test]
    fn a_vault_knows_its_own_files_until_something_else_comes_in() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("vault.kdbx");
        let opened = write(&path, &database());
        let before = clock::now();
        let vault = KeePassRepository::open_with_password(&path, PASSWORD).expect("it opens");
        let at = vault.time_of_file(&opened).expect("its own file");
        assert!(at >= before);

        vault.save_payload().save_to(&path).expect("it is saved");
        let saved = name(&path);
        assert!(vault.time_of_file(&opened).is_some());
        assert!(vault.time_of_file(&saved).is_some());
        assert_eq!(vault.time_of_file("sha256:00"), None);

        let theirs = write(&path, &database());
        let abort = SaveAbortHandle::default();
        let file = vault.changed_file_reader(&path, &abort)().expect("it can be read");
        assert_eq!(vault.time_of_file(&theirs), None);
        let merged = vault.database().clone();
        let payload = vault.save_payload_over(merged, &file);
        assert!(vault.time_of_file(&saved).is_some(), "nothing is in yet");
        payload.save_to(&path).expect("it is saved");
        assert_eq!(vault.time_of_file(&opened), None);
        assert_eq!(vault.time_of_file(&saved), None);
        assert!(vault.time_of_file(&name(&path)).is_some());
        vault.has_something_from_elsewhere();
        assert_eq!(vault.time_of_file(&name(&path)), None);
    }

    /// What was noted at the last sync says nothing about a vault that did not
    /// go on from there. What is open stays open all the same.
    #[test]
    fn a_time_is_about_one_file() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("vault.kdbx");
        let file = write(&path, &database());
        let vault = KeePassRepository::open_with_password(&path, PASSWORD).expect("it opens");
        let time = Some(clock::now());
        let open = [format!("entry:c:{}", uuid::Uuid::new_v4())];
        let known = |file| vault.known_since(file, time, &open);
        assert_eq!(known(Some(&file)).together, time);
        assert_eq!(known(Some("sha256:00")).together, None);
        assert_eq!(known(None).together, None);
        assert_eq!(known(None).open.len(), 1);
    }

    /// The time of a save is that of what it saves, not of its end: whatever
    /// is changed while it runs is not in the file.
    #[test]
    fn a_file_has_the_time_of_what_is_in_it() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("vault.kdbx");
        write(&path, &database());
        let vault = KeePassRepository::open_with_password(&path, PASSWORD).expect("it opens");
        let clock = clock::stopped::Clock::stop();
        let payload = vault.save_payload();
        let begun = clock::now();
        clock.goes_on(300);
        payload.save_to(&path).expect("it is saved");
        assert_eq!(vault.time_of_file(&name(&path)), Some(begun));
    }

    /// Nobody can say when two copies were the same if another copy was
    /// fetched than the one that has come in. It counts from before it was
    /// fetched, however long that took.
    #[test]
    fn a_copy_counts_from_when_it_was_fetched() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("vault.kdbx");
        write(&path, &database());
        let mut vault = KeePassRepository::open_with_password(&path, PASSWORD).expect("it opens");
        let clock = clock::stopped::Clock::stop();
        let looked = clock::now();
        vault.looks_at_the_copy(true);
        clock.goes_on(300);
        vault.looks_at_the_copy(false);
        vault.has_the_copy("7");
        clock.goes_on(300);
        vault.save_payload().save_to(&path).expect("it is saved");
        let file = name(&path);
        assert_eq!(vault.time_of_copy("7", &file), Some(looked));
        assert_eq!(vault.time_of_copy("8", &file), None);
        assert_eq!(vault.time_of_copy("7", "sha256:00"), None);
        // Nobody has said when this look began.
        vault.has_the_copy("9");
        assert_eq!(vault.time_of_copy("9", &file), None);
        // One that found nothing is over.
        vault.looks_at_the_copy(true);
        clock.goes_on(300);
        vault.looks_at_the_copy(true);
        vault.has_the_copy("10");
        vault.save_payload().save_to(&path).expect("it is saved");
        let at = vault.time_of_copy("10", &name(&path));
        assert_eq!(at, Some(clock::now()));
    }
}
