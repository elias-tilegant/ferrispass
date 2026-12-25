//! The files of the entry or of the version that is shown: a line for each,
//! where somebody can save it.
//!
//! What is in a file is not here. The view reads it when a button is pressed,
//! by the place and the name the button was drawn with ([`FileId`]).

use std::hash::{BuildHasher as _, RandomState};
use std::sync::LazyLock;

use chrono::{DateTime, Utc};
use gpui::SharedString;

use super::{DetailVm, EntryKey, MainWindowVm, names};
use crate::app::read::OpenVault;
use crate::domain::{start_of, whole};
use crate::{tp, tr};

/// So many files have a line at first.
const AT_FIRST: usize = 5;

/// How many come with a press on the verb below them. That is all of them in
/// any entry somebody has made by hand. The page draws every line in each frame:
/// 100 take 14 ms at first and 8 ms after that, 1,000 take 115 and 75.
const AT_ONCE: usize = 100;

/// Which file a line is about, as it was when the line was made.
#[derive(Clone, PartialEq, Eq)]
pub struct FileId {
    /// Its place by the alphabet.
    pub at: usize,
    /// Its name as the vault has it, for the way back to the file. Of a very
    /// long one it is the start.
    pub(super) start: SharedString,
    /// The name goes on after that. Nobody can tell this from the start alone.
    pub(super) is_cut: bool,
    pub(super) number: u64,
}

impl FileId {
    fn new(at: usize, name: &str) -> Self {
        static NUMBERS: LazyLock<RandomState> = LazyLock::new(RandomState::new);
        let (start, is_cut) = (start_of(name), whole(name).is_none());
        // What was cut can be the start of several names.
        let number = NUMBERS.hash_one((start, is_cut.then_some(at)));
        Self {
            at,
            start: start.to_string().into(),
            is_cut,
            number,
        }
    }

    /// Whether the line was made for the file of this `name`, as far as anybody
    /// has looked at it.
    pub fn is_of(&self, name: &str) -> bool {
        start_of(name) == self.start.as_ref() && whole(name).is_none() == self.is_cut
    }

    /// The name for the page and the form. It is cleaned before it says that it
    /// was cut, so that one of signs nobody can see is not three dots.
    fn shown(&self) -> SharedString {
        let Some(name) = names::some_name(&self.start) else {
            return tr!("versions.unnamed_file");
        };
        if self.is_cut && !name.ends_with('\u{2026}') {
            return format!("{name}\u{2026}").into();
        }
        name
    }

    /// What stands for the name as long as the app runs, see
    /// [`CustomKey`](super::detail::CustomKey).
    pub fn number(&self) -> u64 {
        self.number
    }
}

/// What the window calls the file of this `name`.
pub fn file_name(name: &str) -> SharedString {
    FileId::new(0, name).shown()
}

#[derive(Clone, PartialEq, Eq)]
pub struct FileLine {
    pub id: FileId,
    /// Cleaned, for the page.
    pub name: SharedString,
    /// There is nothing in it.
    pub is_empty: bool,
}

/// The lines of the files. A file is not on the page twice.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct FileLines {
    pub lines: Vec<FileLine>,
    /// "7 more files", which the page shows when somebody presses it.
    pub more: Option<SharedString>,
    /// When the entry was changed last. What became of saving a file is about
    /// the entry as it was then.
    pub as_of: Option<DateTime<Utc>>,
}

/// Of which page of the entry all the files are shown, or many of them. Another
/// entry ends it, see `select`.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Unfolded {
    pub(super) version: Option<usize>,
    pub(super) most: usize,
}

pub(super) fn read(
    vault: &OpenVault<'_>,
    key: &EntryKey,
    version: Option<usize>,
    as_of: Option<DateTime<Utc>>,
    unfolded: Option<&Unfolded>,
) -> FileLines {
    let unfolded = unfolded.filter(|it| it.version == version);
    let most = unfolded.map_or(AT_FIRST, |it| it.most);
    let mut lines = Vec::new();
    let count = vault.name_files(key.as_str(), version, most, |name, is_empty| {
        let id = FileId::new(lines.len(), name);
        lines.push(FileLine {
            name: id.shown(),
            id,
            is_empty,
        });
    });
    let left_out = count - lines.len();
    FileLines {
        lines,
        more: (left_out > 0).then(|| tp!("save_file.more", left_out)),
        as_of,
    }
}

impl MainWindowVm {
    /// The page of an entry or of a version, which has the lines. The list of
    /// the versions has none.
    pub fn page_with_files(&self) -> Option<&DetailVm> {
        let version = self.open_version_page().map(|(page, _)| &page.page);
        version.or_else(|| self.page()?.entry())
    }

    /// Shows the files that have no line yet, with the next refresh.
    pub fn more_files(&mut self) {
        let version = self.open_version_page().map(|(_, number)| number);
        let page = self.page_with_files();
        self.unfolded = page.map(|page| Unfolded {
            version,
            most: page.files.lines.len() + AT_ONCE,
        });
    }
}

/// Without the names, which are the person's own text.
impl std::fmt::Debug for FileLines {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "FileLines({})", self.lines.len())
    }
}
