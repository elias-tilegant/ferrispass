//! The files of an entry, as an editor holds them.
//!
//! An editor holds what is in them and not the number the vault has for them:
//! such a number can be another one after a merge, and what it stood for can
//! be gone.

use std::fs;
use std::io;
use std::path::Path;
use std::sync::Arc;

use keepass::db::{EntryId, Value};
use zeroize::Zeroizing;

use super::VaultDocument;
use crate::keepass::limits::MAX_NEW_FILE_BYTES;

#[cfg(test)]
mod tests;

/// A file of an entry. A clone shares the contents, and they are wiped when
/// the last one is dropped.
#[derive(Clone, PartialEq, Eq)]
pub struct EntryFile {
    name: String,
    contents: Arc<Zeroizing<Vec<u8>>>,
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
        let contents = fs::File::open(path).and_then(contents_of);
        Self::new(&name, contents.map_err(unreadable)?)
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// In bytes.
    pub fn size(&self) -> u64 {
        self.contents.len() as u64
    }

    /// The same file under a name that none of `taken` has: "Contract 2.pdf"
    /// next to "Contract.pdf".
    pub fn with_free_name<'a>(self, taken: impl Iterator<Item = &'a str> + Clone) -> Self {
        let is_free = |name: &str| !taken.clone().any(|other| other == name);
        if is_free(&self.name) {
            return self;
        }
        let (stem, ending) = match self.name.rfind('.') {
            Some(dot) if dot > 0 => self.name.split_at(dot),
            _ => (self.name.as_str(), ""),
        };
        let mut names = (2..).map(|number: u64| format!("{stem} {number}{ending}"));
        let name = names.find(|name| is_free(name)).unwrap_or_default();
        Self { name, ..self }
    }

    /// For the vault, which keeps it as unreadable in memory as a password.
    pub(super) fn value(&self) -> Value<Vec<u8>> {
        Value::protected(self.contents.to_vec())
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
fn contents_of(mut file: impl io::Read) -> io::Result<Zeroizing<Vec<u8>>> {
    // One byte more than fits is enough to know that it is too large.
    let mut room = Zeroizing::new(vec![0; MAX_NEW_FILE_BYTES as usize + 1]);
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
        let is_new = |name: &str| self.added.iter().any(|file| file.name == name);
        files.retain(|file| !self.removed.contains(&file.name) && !is_new(&file.name));
        files.extend(self.added);
        sort(files);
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
    let (removed, kept): (Vec<_>, Vec<_>) = current
        .iter()
        .partition(|file| opened.contains(file) && !mine.contains(file));
    let mut writes = FileWrites {
        removed: removed.iter().map(|file| file.name.clone()).collect(),
        added: Vec::new(),
    };
    for file in mine {
        if opened.contains(file) || current.contains(file) {
            continue;
        }
        let taken = kept.iter().copied().chain(&writes.added);
        let file = file.clone().with_free_name(taken.map(EntryFile::name));
        writes.added.push(file);
    }
    writes
}

/// The vault has them in no order.
pub(super) fn sort(files: &mut [EntryFile]) {
    files.sort_by(|one, other| one.name.cmp(&other.name));
}

impl VaultDocument {
    /// The files an entry has, whatever their size.
    pub(super) fn held_files(&self, entry_id: EntryId) -> Vec<EntryFile> {
        let Some(entry) = self.database.entry(entry_id) else {
            return Vec::new();
        };
        let mut files: Vec<EntryFile> = entry
            .named_attachments()
            .map(|(name, attachment)| EntryFile {
                name: name.to_string(),
                contents: Arc::new(Zeroizing::new(attachment.data.get().clone())),
            })
            .collect();
        sort(&mut files);
        files
    }
}
