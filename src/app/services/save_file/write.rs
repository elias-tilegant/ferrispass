//! Writes a file of an entry, or a copy of a vault, to the place somebody
//! chose.
//!
//! It is written beside that place and moved there once all of it is on the
//! disk, so the place holds either what it held before or the whole file. The
//! part beside it is for this user alone, and it is gone after an error and
//! after a stop, whenever that comes.
//!
//! A file of an entry gets the mark macOS puts on downloads, whatever vault it
//! is from: others can have put a program into it, and macOS asks before
//! opening one that has the mark. A copy of a vault is written here and gets
//! none. It never goes to where the vault has its own file, or had it: a file
//! that turns up there counts as another program's.

use std::fs;
use std::io::{self, Read as _};
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
#[cfg(target_os = "macos")]
use std::time::{SystemTime, UNIX_EPOCH};

use crate::keepass::{
    EntryFile, SaveTrouble, VaultCopy, is_the_same_place, publish_new_no_clobber,
};

/// So much is written before looking whether to go on.
const AT_ONCE: usize = 1 << 20;

/// How every KeePass file begins.
const VAULT: [u8; 4] = [0x03, 0xD9, 0xA2, 0x9A];

/// Marks `file` as one that came from elsewhere. The mark is written here and
/// not by macOS, which would also note it in a list of its own. It has the
/// form macOS gives it: that it is like a download, the time in hexadecimal
/// seconds, and which app it was. It names neither the vault nor the entry.
///
/// Some disks keep no marks. The file is saved there all the same, without it.
fn mark(file: &fs::File) {
    #[cfg(target_os = "macos")]
    {
        use xattr::FileExt as _;
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let seconds = now.unwrap_or_default().as_secs();
        let mark = format!("0081;{seconds:08x};FerrisPass;");
        let _ = file.set_xattr("com.apple.quarantine", mark.as_bytes());
    }
    #[cfg(not(target_os = "macos"))]
    let _ = file;
}

/// Why a file was not saved. The place is as it was before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// Another file is there than the one macOS has asked about, or one where
    /// there was none.
    Taken,
    /// It would have replaced a vault.
    IsAVault,
    /// Nobody can say whether the file that is there is a vault.
    CannotLook,
    /// It is where the vault itself has its file, or had it.
    OwnPlace,
    /// macOS did not open the panel, so nobody was asked for a place.
    NoPanel,
    Disk(SaveTrouble),
}

impl From<io::Error> for Trouble {
    fn from(error: io::Error) -> Self {
        if error.kind() == io::ErrorKind::AlreadyExists {
            return Self::Taken;
        }
        Self::Disk(SaveTrouble::of_io(&error))
    }
}

/// What tells a file on a disk from another one, and from itself after another
/// program has written into it. Some disks give the number of a file away
/// again, so the number alone does not do.
#[derive(PartialEq, Eq)]
struct Identity {
    disk: u64,
    number: u64,
    size: u64,
    /// Seconds and nanoseconds.
    written: (i64, i64),
}

fn identity_of(path: &Path) -> Option<Identity> {
    let about = fs::symlink_metadata(path).ok()?;
    Some(Identity {
        disk: about.dev(),
        number: about.ino(),
        size: about.size(),
        written: (about.mtime(), about.mtime_nsec()),
    })
}

/// What a file looks like right after it was written, to find out later whether
/// it is still the one at that place.
///
/// The disk and the number of the file are not in it: a disk that was away in
/// between can have given others to all of its files. It can also have rounded
/// the time, a stick to two seconds. So only a file of the same size from the
/// same moment passes for this one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Written {
    size: u64,
    /// In seconds.
    at: i64,
}

impl Written {
    /// What is at `place` now. This waits for the disk.
    pub(crate) fn now_at(place: &Path) -> Option<Self> {
        let about = fs::symlink_metadata(place).ok()?;
        about.is_file().then(|| Self {
            size: about.size(),
            at: about.mtime(),
        })
    }

    /// Whether this file is still at `place`. This waits for the disk.
    pub(crate) fn is_at(self, place: &Path) -> bool {
        Self::now_at(place)
            .is_some_and(|there| there.size == self.size && there.at.abs_diff(self.at) <= 2)
    }
}

/// The place somebody chose, and the file that was there at that moment. It is
/// the one macOS has asked about, and nothing else is replaced.
pub(super) struct Target {
    path: PathBuf,
    asked_about: Option<Identity>,
}

impl Target {
    /// Right after somebody has chosen `path`. This waits for the disk.
    pub fn chosen(path: PathBuf) -> Self {
        let asked_about = identity_of(&path);
        Self { path, asked_about }
    }

    pub fn into_path(self) -> PathBuf {
        self.path
    }

    /// Looks into the file that is there. The question of macOS is about a
    /// name, and nobody means to throw away all of their passwords with it.
    fn can_be_replaced(&self) -> Result<(), Trouble> {
        // Opening a pipe waits for whoever writes to it, and a link is only a
        // link.
        if !fs::symlink_metadata(&self.path).is_ok_and(|about| about.is_file()) {
            return Ok(());
        }
        let mut start = [0; VAULT.len()];
        let read = |mut file: fs::File| file.read_exact(&mut start);
        match fs::File::open(&self.path).and_then(read) {
            Ok(()) if start == VAULT => Err(Trouble::IsAVault),
            Ok(()) => Ok(()),
            // Too short for a vault, or gone by now.
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::UnexpectedEof | io::ErrorKind::NotFound
                ) =>
            {
                Ok(())
            }
            // It can be a vault that is only in the cloud at the moment, or
            // one that belongs to somebody else.
            Err(_) => Err(Trouble::CannotLook),
        }
    }
}

/// What is written.
pub(super) enum What {
    File(EntryFile),
    /// All of a vault, and the place of its own file.
    Vault {
        copy: Box<VaultCopy>,
        own: PathBuf,
    },
}

impl From<EntryFile> for What {
    fn from(file: EntryFile) -> Self {
        Self::File(file)
    }
}

/// A file on its way out of the vault, for whoever writes it and whoever
/// stops it.
#[derive(Clone)]
pub(super) struct Leaving(Arc<State>);

struct State {
    /// What is written, until somebody takes it.
    what: Mutex<Option<What>>,
    /// The place of the vault that this is a copy of.
    own_place: Option<PathBuf>,
    is_stopped: AtomicBool,
    /// What is on the disk beside the place, as long as it is there.
    part: Mutex<Option<PathBuf>>,
}

fn held<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Leaving {
    pub fn new(what: impl Into<What>) -> Self {
        let what = what.into();
        let own_place = match &what {
            What::File(_) => None,
            What::Vault { own, .. } => Some(own.clone()),
        };
        Self(Arc::new(State {
            what: Mutex::new(Some(what)),
            own_place,
            is_stopped: AtomicBool::new(false),
            part: Mutex::new(None),
        }))
    }

    /// What is written, once. Nothing after a stop.
    pub fn take(&self) -> Option<What> {
        held(&self.0.what).take()
    }

    /// From here on nothing of it is written any more, and what waits to be
    /// written is let go. It waits for no disk. What is on one already goes
    /// with [`Self::clean_up`].
    pub fn stop(&self) {
        self.0.is_stopped.store(true, Ordering::Release);
        drop(self.take());
    }

    /// Whether both are about the same press.
    pub fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub fn is_stopped(&self) -> bool {
        self.0.is_stopped.load(Ordering::Acquire)
    }

    /// Takes away what has been written and not moved to its place. This can
    /// wait for the disk.
    pub fn clean_up(&self) {
        let mut part = held(&self.0.part);
        let Some(path) = part.as_ref() else {
            return;
        };
        match fs::remove_file(path) {
            // Some disks delete no file that is open. Whoever writes it comes
            // here too, and has closed it by then.
            Err(error) if error.kind() != io::ErrorKind::NotFound => {}
            _ => *part = None,
        }
    }

    /// Writes the file to `target`. False if it was stopped before it was
    /// there. Then, and after an error, nothing is.
    pub fn write(&self, target: &Target) -> Result<bool, Trouble> {
        let written = self.write_beside(target);
        self.clean_up();
        // What goes wrong after a stop is nobody's trouble.
        written.or_else(|trouble| {
            if self.is_stopped() {
                Ok(false)
            } else {
                Err(trouble)
            }
        })
    }

    fn write_beside(&self, target: &Target) -> Result<bool, Trouble> {
        let own_place = self.0.own_place.as_deref();
        if own_place.is_some_and(|own| is_the_same_place(&target.path, own)) {
            return Err(Trouble::OwnPlace);
        }
        target.can_be_replaced()?;
        // A folder nobody may write to says so here, before the work.
        let Some(mut out) = self.begin(&target.path)? else {
            return Ok(false);
        };
        // What came out of the vault is let go here, because a disk can take
        // long to keep what it was given.
        let is_all_there = match self.take() {
            Some(What::File(file)) => self.fill(&mut out, file.contents())?,
            Some(What::Vault { copy, .. }) => {
                let bytes = copy.encrypted(|| self.is_stopped());
                match bytes.map_err(|error| Trouble::Disk(error.trouble()))? {
                    Some(bytes) => self.fill(&mut out, &bytes)?,
                    None => false,
                }
            }
            None => false,
        };
        if !is_all_there {
            return Ok(false);
        }
        out.sync_all()?;
        // Some disks move no file that is open.
        drop(out);
        self.move_to(target)
    }

    /// Writes until all of it is there, and says whether it is: a stop ends it
    /// with the next piece.
    fn fill(&self, out: &mut impl io::Write, contents: &[u8]) -> io::Result<bool> {
        for piece in contents.chunks(AT_ONCE) {
            if self.is_stopped() {
                return Ok(false);
            }
            out.write_all(piece)?;
        }
        Ok(!self.is_stopped())
    }

    /// A new file beside `place`, for this user alone. None after a stop.
    ///
    /// A stop comes either before the look at it or after the name is noted,
    /// and then whoever stops takes the file away.
    pub fn begin(&self, place: &Path) -> io::Result<Option<fs::File>> {
        let mut part = held(&self.0.part);
        if self.is_stopped() {
            return Ok(None);
        }
        let folder = place.parent().ok_or(io::ErrorKind::NotFound)?;
        let path = folder.join(format!(".ferrispass-{}.part", uuid::Uuid::new_v4()));
        let mut new = fs::OpenOptions::new();
        let file = new.write(true).create_new(true).mode(0o600).open(&path)?;
        *part = Some(path);
        if self.0.own_place.is_none() {
            mark(&file);
        }
        Ok(Some(file))
    }

    fn move_to(&self, target: &Target) -> Result<bool, Trouble> {
        let mut part = held(&self.0.part);
        let (Some(path), false) = (part.as_ref(), self.is_stopped()) else {
            return Ok(false);
        };
        match &target.asked_about {
            None => publish_new_no_clobber(path, &target.path)?,
            asked_about if identity_of(&target.path) == *asked_about => {
                fs::rename(path, &target.path)?;
            }
            _ => return Err(Trouble::Taken),
        }
        *part = None;
        if self.0.own_place.is_some()
            && let Some(folder) = target.path.parent()
        {
            // Somebody may give up the changes in the vault next, because they
            // are in here. Not every disk can keep a folder at once.
            let _ = fs::File::open(folder).and_then(|folder| folder.sync_all());
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;
    use std::os::unix::fs::PermissionsExt as _;

    use proptest::prelude::*;
    use tempfile::TempDir;
    use zeroize::Zeroizing;

    use super::*;

    fn a_file(contents: Vec<u8>) -> EntryFile {
        EntryFile::new("Vertrag.pdf", Zeroizing::new(contents)).expect("it is small enough")
    }

    fn folder() -> TempDir {
        tempfile::tempdir().expect("a folder")
    }

    fn names_in(folder: &Path) -> Vec<String> {
        let all = fs::read_dir(folder).expect("the folder");
        let mut names: Vec<_> = all
            .map(|one| one.expect("a file").file_name().into_string())
            .map(|name| name.expect("a name that can be read"))
            .collect();
        names.sort();
        names
    }

    fn write(file: &EntryFile, target: &Target) -> Result<bool, Trouble> {
        Leaving::new(file.clone()).write(target)
    }

    fn set_mode(path: &Path, mode: u32) {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("set");
    }

    /// Puts another file where one can be already, as most programs save.
    fn put_another(place: &Path, contents: &str) {
        let beside = place.with_extension("another");
        fs::write(&beside, contents).expect("written");
        fs::rename(beside, place).expect("moved");
    }

    #[test]
    fn the_whole_file_is_there_for_this_user_alone() {
        let folder = folder();
        let place = folder.path().join("Vertrag.pdf");
        for contents in [Vec::new(), vec![7; 3 * AT_ONCE + 5]] {
            // The second time it takes the place of the first.
            let file = a_file(contents);
            assert_eq!(write(&file, &Target::chosen(place.clone())), Ok(true));
            assert!(fs::read(&place).expect("it is there") == file.contents());
            let mode = fs::metadata(&place).expect("it is there").permissions();
            assert_eq!(mode.mode() & 0o777, 0o600);
            assert_eq!(names_in(folder.path()), ["Vertrag.pdf"]);
            set_mode(&place, 0o644);
        }
    }

    /// macOS asks before it opens a program that has the mark. It is there
    /// before the first byte, and it says the app and the time and no more.
    #[cfg(target_os = "macos")]
    #[test]
    fn what_was_saved_has_the_mark_of_a_download() {
        let now = || SystemTime::now().duration_since(UNIX_EPOCH).expect("now");
        let started = now().as_secs();
        let is_marked = |path: &Path| {
            let mark = xattr::get(path, "com.apple.quarantine").expect("it can be read");
            let mark = String::from_utf8(mark.unwrap_or_default()).expect("a text");
            let mut times = started..=now().as_secs();
            times.any(|time| mark == format!("0081;{time:08x};FerrisPass;"))
        };
        let folder = folder();
        let place = folder.path().join("Aufbau.command");
        let leaving = Leaving::new(a_file(Vec::new()));
        leaving.begin(&place).expect("a disk").expect("not stopped");
        let part = names_in(folder.path()).remove(0);
        assert!(is_marked(&folder.path().join(part)), "before it is written");
        leaving.clean_up();
        // And also where a file without a mark was before.
        for time in 0..2 {
            let target = Target::chosen(place.clone());
            assert_eq!(write(&a_file(vec![7; 10]), &target), Ok(true));
            assert!(is_marked(&place), "time {time}");
            put_another(&place, "without a mark");
            assert!(!is_marked(&place));
        }
    }

    /// macOS asks about the file that is there. If it is another one a moment
    /// later, or if there was none, nobody was asked.
    #[test]
    fn only_what_macos_asked_about_is_replaced() {
        let folder = folder();
        let place = folder.path().join("Vertrag.pdf");
        let file = a_file(vec![7; 10]);
        let nothing_was_there = Target::chosen(place.clone());
        put_another(&place, "one");
        let one_was_there = Target::chosen(place.clone());
        assert_eq!(write(&file, &nothing_was_there), Err(Trouble::Taken));
        assert_eq!(fs::read(&place).expect("it is there"), b"one");
        put_another(&place, "two");
        assert_eq!(write(&file, &one_was_there), Err(Trouble::Taken));
        assert_eq!(fs::read(&place).expect("it is there"), b"two");
        // The same file, and another program has written into it since.
        let two_was_there = Target::chosen(place.clone());
        for contents in ["six", "seven"] {
            fs::write(&place, contents).expect("written");
            assert_eq!(write(&file, &two_was_there), Err(Trouble::Taken));
            assert_eq!(fs::read_to_string(&place).expect("it is there"), contents);
        }
        assert_eq!(names_in(folder.path()), ["Vertrag.pdf"]);
    }

    /// The answer to a question about a name must not cost somebody all of
    /// their passwords. A link to a vault is only a link.
    #[test]
    fn no_vault_is_replaced() {
        let folder = folder();
        let vault = folder.path().join("Haushalt.kdbx");
        let kept = [&VAULT[..], b"and everything in it"].concat();
        fs::write(&vault, &kept).expect("written");
        let file = a_file(vec![7; 10]);
        let trouble = write(&file, &Target::chosen(vault.clone()));
        assert_eq!(trouble, Err(Trouble::IsAVault));
        assert_eq!(fs::read(&vault).expect("it is there"), kept);
        let link = folder.path().join("Vertrag.pdf");
        std::os::unix::fs::symlink(&vault, &link).expect("a link");
        assert_eq!(write(&file, &Target::chosen(link.clone())), Ok(true));
        assert_eq!(fs::read(&vault).expect("it is there"), kept);
        assert_eq!(fs::read(&link).expect("it is there"), file.contents());
        assert_eq!(names_in(folder.path()), ["Haushalt.kdbx", "Vertrag.pdf"]);
    }

    /// A vault can be one FerrisPass cannot look into: it is only in iCloud
    /// at the moment, or belongs to somebody else. What is too short for one
    /// is none.
    #[test]
    fn what_cannot_be_read_is_not_replaced() {
        let folder = folder();
        let place = folder.path().join("Haushalt.kdbx");
        let file = a_file(vec![7; 10]);
        fs::write(&place, "who knows").expect("written");
        set_mode(&place, 0o000);
        let trouble = write(&file, &Target::chosen(place.clone()));
        set_mode(&place, 0o600);
        assert_eq!(trouble, Err(Trouble::CannotLook));
        assert_eq!(fs::read(&place).expect("it is there"), b"who knows");
        for short in ["", "abc"] {
            fs::write(&place, short).expect("written");
            assert_eq!(write(&file, &Target::chosen(place.clone())), Ok(true));
        }
    }

    /// Somebody who locks hears of no trouble afterwards.
    #[test]
    fn a_stop_is_never_a_failure() {
        let folder = folder();
        let vault = folder.path().join("Haushalt.kdbx");
        fs::write(&vault, VAULT).expect("written");
        let leaving = Leaving::new(a_file(vec![7; 10]));
        leaving.stop();
        assert_eq!(leaving.write(&Target::chosen(vault)), Ok(false));
        assert_eq!(names_in(folder.path()), ["Haushalt.kdbx"]);
    }

    /// Some disks delete no file that is open, so whoever writes it tries
    /// again once it is closed.
    #[test]
    fn what_could_not_be_deleted_is_not_forgotten() {
        let folder = folder();
        let leaving = Leaving::new(a_file(vec![7; 10]));
        let begun = leaving.begin(&folder.path().join("Vertrag.pdf"));
        begun.expect("a disk").expect("nobody has stopped it");
        set_mode(folder.path(), 0o500);
        leaving.clean_up();
        set_mode(folder.path(), 0o700);
        assert_eq!(names_in(folder.path()).len(), 1);
        leaving.clean_up();
        assert!(names_in(folder.path()).is_empty());
    }

    /// What goes wrong leaves nothing half written behind.
    #[test]
    fn an_error_leaves_nothing_behind() {
        let folder = folder();
        let file = a_file(vec![7; 10]);
        let missing = Target::chosen(folder.path().join("Gibt es nicht/Vertrag.pdf"));
        let expected = Trouble::Disk(SaveTrouble::Missing);
        assert_eq!(write(&file, &missing), Err(expected));

        // It is written, and then a folder is in the way.
        let taken = folder.path().join("Vertrag.pdf");
        fs::create_dir(&taken).expect("a folder");
        fs::write(taken.join("Notiz.txt"), "here").expect("written");
        assert!(matches!(
            write(&file, &Target::chosen(taken.clone())),
            Err(Trouble::Disk(_))
        ));
        assert_eq!(names_in(&taken), ["Notiz.txt"]);
        assert_eq!(names_in(folder.path()), ["Vertrag.pdf"]);

        set_mode(&taken, 0o500);
        let trouble = write(&file, &Target::chosen(taken.join("Neu.pdf")));
        set_mode(&taken, 0o700);
        assert_eq!(trouble, Err(Trouble::Disk(SaveTrouble::NotAllowed)));
        assert_eq!(names_in(&taken), ["Notiz.txt"]);
    }

    /// Nobody waits for the rest of a large file after a lock.
    #[test]
    fn a_stop_ends_the_writing_with_the_next_piece() {
        struct Disk(Leaving, usize);
        impl io::Write for Disk {
            fn write(&mut self, piece: &[u8]) -> io::Result<usize> {
                self.1 += piece.len();
                self.0.stop();
                Ok(piece.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        for pieces in [3, 1] {
            let leaving = Leaving::new(a_file(Vec::new()));
            let mut disk = Disk(leaving.clone(), 0);
            let filled = leaving.fill(&mut disk, &vec![7; pieces * AT_ONCE]);
            // Also a stop during the last piece: the disk is not waited for.
            assert!(!filled.expect("this disk takes everything"));
            assert_eq!(disk.1, AT_ONCE);
        }
    }

    /// What can come between the choice of a place and the last step.
    #[derive(Clone, Copy, Debug)]
    enum Between {
        Begins,
        Stops,
        /// Whoever has stopped it takes away what is there.
        CleansUp,
        /// Another program puts a file there.
        Another,
    }

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::default() })]

        /// In whatever order things happen, the place holds the whole file or
        /// what others have put there, and nothing is left beside it. After a
        /// stop nothing comes up any more.
        #[test]
        fn all_of_it_or_nothing(
            one_was_there: bool,
            between in prop::collection::vec(
                prop::sample::select(vec![
                    Between::Begins, Between::Stops, Between::CleansUp, Between::Another,
                ]),
                0..6,
            ),
        ) {
            let folder = folder();
            let place = folder.path().join("Vertrag.pdf");
            let mut there = one_was_there.then(|| "0".to_string());
            if let Some(contents) = &there {
                fs::write(&place, contents).expect("written");
            }
            let target = Target::chosen(place.clone());
            let file = a_file(vec![7; 10]);
            let leaving = Leaving::new(file.clone());
            let (mut has_begun, mut is_stopped, mut is_another) = (false, false, false);
            for (at, next) in between.into_iter().enumerate() {
                match next {
                    Between::Begins if !has_begun => {
                        let out = leaving.begin(&place).expect("it can be written");
                        prop_assert_eq!(out.is_none(), is_stopped);
                        if let Some(mut out) = out {
                            out.write_all(file.contents()).expect("written");
                            has_begun = true;
                        }
                    }
                    Between::Stops => {
                        leaving.stop();
                        prop_assert!(leaving.take().is_none());
                        is_stopped = true;
                    }
                    Between::CleansUp if is_stopped => leaving.clean_up(),
                    Between::Another => {
                        let contents = format!("another, {at}");
                        put_another(&place, &contents);
                        there = Some(contents);
                        is_another = true;
                    }
                    Between::Begins | Between::CleansUp => {}
                }
            }
            let moved = leaving.move_to(&target);
            leaving.clean_up();
            let expected = if is_stopped || !has_begun {
                Ok(false)
            } else if is_another {
                Err(Trouble::Taken)
            } else {
                Ok(true)
            };
            prop_assert_eq!(moved, expected);
            let expected = match moved {
                Ok(true) => Some(file.contents().to_vec()),
                _ => there.map(String::into_bytes),
            };
            prop_assert_eq!(names_in(folder.path()).len(), usize::from(expected.is_some()));
            prop_assert_eq!(fs::read(&place).ok(), expected);
        }
    }
}
