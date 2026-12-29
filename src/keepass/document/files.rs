//! The files of an entry, as an editor holds them.
//!
//! An editor holds what is in them and not the number the vault has for them:
//! such a number can be another one after a merge, and what it stood for can
//! be gone.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::Path;
use std::sync::Arc;

use keepass::db::{AttachmentId, EntryId, EntryRef, Value};
use zeroize::Zeroizing;

use super::VaultDocument;
use super::editing::Unsaved;
use crate::domain;
use crate::keepass::limits::{MAX_FILES_OF_AN_ENTRY, MAX_NEW_FILE_BYTES};
use crate::keepass::packed::{Packed, Packer, Unpacker};

mod of_an_entry;
#[cfg(test)]
pub(super) mod tests;

/// A file of an entry. A clone shares the contents, and they are wiped when
/// the last one is dropped.
#[derive(Clone)]
pub struct EntryFile {
    name: String,
    contents: Arc<Zeroizing<Vec<u8>>>,
    /// Whether the vault keeps it as unreadable in memory as a password.
    is_protected: bool,
}

/// Whether it is protected depends on the program that has added it, and nobody
/// sees it. So it makes no other file of it for a person, see
/// [`EntryFile::is_exactly`].
impl PartialEq for EntryFile {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.contents == other.contents
    }
}

impl Eq for EntryFile {}

impl Packed for EntryFile {
    fn pack(&self, to: &mut Packer) {
        let Self {
            name,
            contents,
            is_protected,
        } = self;
        name.pack(to);
        is_protected.pack(to);
        to.put_shared(contents);
    }

    fn unpack(from: &mut Unpacker<'_>) -> Option<Self> {
        Some(Self {
            name: Packed::unpack(from)?,
            is_protected: Packed::unpack(from)?,
            contents: from.take_shared()?,
        })
    }
}

/// The name is the person's own text, so only the size is printed.
impl std::fmt::Debug for EntryFile {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("EntryFile")
            .field("size", &self.size())
            .finish_non_exhaustive()
    }
}

/// Why a file can't be added. Each names the file.
#[derive(Clone, PartialEq, Eq)]
pub enum FileTrouble {
    TooLarge(String),
    /// A folder, for one. Some documents are folders as well.
    NotAFile(String),
    Unreadable(String),
}

impl std::fmt::Debug for FileTrouble {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::TooLarge(_) => "TooLarge",
            Self::NotAFile(_) => "NotAFile",
            Self::Unreadable(_) => "Unreadable",
        })
    }
}

impl EntryFile {
    pub fn new(name: &str, contents: Zeroizing<Vec<u8>>) -> Result<Self, FileTrouble> {
        if contents.len() as u64 > MAX_NEW_FILE_BYTES {
            return Err(FileTrouble::TooLarge(name.to_string()));
        }
        Ok(Self {
            name: a_name(name),
            contents: Arc::new(contents),
            is_protected: true,
        })
    }

    /// Reads a file somebody chose. It can be on a slow disk or a server, so
    /// this belongs on a background thread.
    pub fn read(path: &Path) -> Result<Self, FileTrouble> {
        let name = a_name(&path.file_name().unwrap_or_default().to_string_lossy());
        let unreadable = |_| FileTrouble::Unreadable(name.clone());
        // Asked before opening: opening a pipe waits for whoever writes to it.
        let about = fs::metadata(path).map_err(unreadable)?;
        if !about.is_file() {
            return Err(FileTrouble::NotAFile(name));
        }
        let contents = fs::File::open(path);
        let contents = contents.and_then(|file| contents_of(file, MAX_NEW_FILE_BYTES as usize));
        Self::new(&name, contents.map_err(unreadable)?)
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Not to be copied: they are wiped with the file.
    pub(crate) fn contents(&self) -> &[u8] {
        &self.contents
    }

    /// In bytes.
    pub fn size(&self) -> u64 {
        self.contents.len() as u64
    }

    /// The same file under a name that is not taken: "Contract 2.pdf" next to
    /// "Contract.pdf". There can be a hundred thousand of them with a number
    /// already, and `is_taken` is asked about each.
    pub fn with_free_name(self, is_taken: impl Fn(&str) -> bool) -> Self {
        if !is_taken(&self.name) {
            return self;
        }
        let (stem, ending) = match self.name.rfind('.') {
            Some(dot) if dot > 0 => self.name.split_at(dot),
            _ => (self.name.as_str(), ""),
        };
        let mut names = (2..).map(|number: u64| format!("{stem} {number}{ending}"));
        let name = names.find(|name| !is_taken(name)).unwrap_or_default();
        Self { name, ..self }
    }

    /// For the vault.
    pub(super) fn value(&self) -> Value<Vec<u8>> {
        let contents = self.contents.to_vec();
        if self.is_protected {
            Value::protected(contents)
        } else {
            Value::unprotected(contents)
        }
    }

    /// Whether a vault with the one is the same as with the other. A merge
    /// protects both if only one is protected.
    pub(super) fn is_exactly(&self, other: &Self) -> bool {
        self == other && self.is_protected == other.is_protected
    }
}

/// The vault is XML, which has no way to write most of the signs replaced here.
fn a_name(name: &str) -> String {
    let is_none = |sign: char| sign.is_control() || matches!(sign, '\u{fffe}' | '\u{ffff}');
    match name.replace(is_none, "_") {
        name if name.is_empty() => "_".to_string(),
        name => name,
    }
}

/// Reads into memory that has room for all of it from the start. A list that
/// grows is copied, and nobody wipes the memory it had before.
///
/// Of a file with more than `most` bytes it is one byte more, which is enough
/// to know that it is too large.
pub(crate) fn contents_of(mut file: impl io::Read, most: usize) -> io::Result<Zeroizing<Vec<u8>>> {
    let mut room = Zeroizing::new(vec![0; most + 1]);
    let mut size = 0;
    loop {
        match file.read(&mut room[size..]) {
            Ok(0) => return Ok(Zeroizing::new(room[..size].to_vec())),
            Ok(more) => size += more,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}

/// What an edit does to the files of an entry.
#[derive(Default, PartialEq, Eq)]
pub struct FileWrites {
    /// By name, and before anything is added.
    pub removed: Vec<String>,
    pub added: Vec<EntryFile>,
}

impl std::fmt::Debug for FileWrites {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("FileWrites")
            .field("removed", &self.removed.len())
            .field("added", &self.added.len())
            .finish()
    }
}

impl FileWrites {
    pub(super) fn is_empty(&self) -> bool {
        self.removed.is_empty() && self.added.is_empty()
    }

    /// Does the same to a list of files.
    pub(super) fn apply_to(self, files: &mut Vec<EntryFile>) {
        let added = self.added.iter().map(EntryFile::name);
        let gone: HashSet<&str> = self
            .removed
            .iter()
            .map(String::as_str)
            .chain(added)
            .collect();
        files.retain(|file| !gone.contains(file.name()));
        files.extend(self.added);
        sort(files);
    }
}

/// The files of one version of an entry by their names, which are all
/// different. An entry can have a hundred thousand, so nobody looks for one in
/// the list.
pub(super) type ByName<'a> = HashMap<&'a str, &'a EntryFile>;

pub(super) fn by_name(files: &[EntryFile]) -> ByName<'_> {
    files.iter().map(|file| (file.name(), file)).collect()
}

/// Which contents are the same. A file under many names is looked at once: the
/// vault is read anew for each merge, and two copies of a large file take a
/// while to compare.
#[derive(Default)]
struct Compared(HashMap<[*const Zeroizing<Vec<u8>>; 2], bool>);

impl Compared {
    /// Whether `file` is in `version`, with the same name and contents.
    fn is_in(&mut self, version: &ByName, file: &EntryFile) -> bool {
        version.get(file.name()).is_some_and(|other| {
            let both = [Arc::as_ptr(&file.contents), Arc::as_ptr(&other.contents)];
            let is_same = || file.contents == other.contents;
            *self.0.entry(both).or_insert_with(is_same)
        })
    }
}

/// Files are a set, as tags are, so there is never a question about them. A
/// file with other contents is another file: one that was replaced elsewhere
/// stays although it was removed here, and of two new ones with one name the
/// one from here gets another.
pub(super) fn merge_files(
    opened: &[EntryFile],
    mine: &[EntryFile],
    current: &[EntryFile],
) -> FileWrites {
    // Most edits are about something else. A file is not compared with itself.
    if opened == mine {
        return FileWrites::default();
    }
    let mut compared = Compared::default();
    let [before, here, there] = [opened, mine, current].map(by_name);
    let mut writes = FileWrites::default();
    let mut taken = HashSet::new();
    for file in current {
        if compared.is_in(&before, file) && !compared.is_in(&here, file) {
            writes.removed.push(file.name.clone());
        } else {
            taken.insert(file.name.clone());
        }
    }
    for file in mine {
        if compared.is_in(&before, file) || compared.is_in(&there, file) {
            continue;
        }
        let file = file.clone().with_free_name(|name| taken.contains(name));
        taken.insert(file.name.clone());
        writes.added.push(file);
    }
    writes
}

/// How much it would take to write `sizes`, each of a file of one entry, once
/// more. That is once for each name, also where the vault has one file under
/// many.
pub(super) fn are_too_large(sizes: impl Iterator<Item = u64>) -> bool {
    sizes.fold(0, u64::saturating_add) > MAX_FILES_OF_AN_ENTRY
}

/// See [`EntryFile::is_exactly`].
pub(super) fn are_exactly(files: &[EntryFile], others: &[EntryFile]) -> bool {
    files.len() == others.len()
        && files
            .iter()
            .zip(others)
            .all(|(file, other)| file.is_exactly(other))
}

/// The vault has them in no order.
pub(super) fn sort(files: &mut [EntryFile]) {
    files.sort_by_cached_key(|file| (domain::ByName::of(&file.name), file.name.clone()));
}

/// Contents somebody holds already. A file is large, and all the versions of an
/// entry can have the same one, so what is equal is in memory once.
#[derive(Default)]
pub(super) struct Contents(Vec<Arc<Zeroizing<Vec<u8>>>>);

impl Contents {
    pub(super) fn of<'a>(files: impl Iterator<Item = &'a EntryFile>) -> Self {
        let mut contents = Self::default();
        for file in files {
            let is_there = contents.0.iter().any(|it| Arc::ptr_eq(it, &file.contents));
            if !is_there {
                contents.0.push(Arc::clone(&file.contents));
            }
        }
        contents
    }

    /// The files of an entry or of an earlier version. `numbers` is what has
    /// been read from this database so far: in another one, or after a change,
    /// the same number can be another file.
    pub(super) fn files_of(
        &mut self,
        entry: &EntryRef<'_>,
        numbers: &mut HashMap<AttachmentId, Arc<Zeroizing<Vec<u8>>>>,
    ) -> Vec<EntryFile> {
        let files = entry.named_attachments().map(|(name, attachment)| {
            let contents = numbers.entry(attachment.id()).or_insert_with(|| {
                let read = attachment.data.get();
                if let Some(known) = self.0.iter().find(|it| it.as_slice() == read.as_slice()) {
                    return Arc::clone(known);
                }
                let contents = Arc::new(Zeroizing::new(read.clone()));
                self.0.push(Arc::clone(&contents));
                contents
            });
            EntryFile {
                name: name.to_string(),
                contents: Arc::clone(contents),
                is_protected: attachment.data.is_protected(),
            }
        });
        let mut files: Vec<EntryFile> = files.collect();
        sort(&mut files);
        files
    }
}

impl VaultDocument {
    /// The files an entry has, whatever their size. A vault can have one file
    /// under a hundred thousand names, and its contents are copied once.
    pub(super) fn held_files(&self, entry_id: EntryId) -> Vec<EntryFile> {
        let Some(entry) = self.database.entry(entry_id) else {
            return Vec::new();
        };
        let mut contents = self.contents_of(&entry_id.to_string());
        contents.files_of(&entry, &mut HashMap::new())
    }

    /// What an unsaved edit of the entry holds of its files.
    pub(super) fn contents_of(&self, entry_id: &str) -> Contents {
        let edit = self.unsaved.get(entry_id);
        Contents::of(edit.into_iter().flat_map(Unsaved::files))
    }
}
