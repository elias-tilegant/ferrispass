//! The files in the form.
//!
//! A new one is read when somebody chooses it and is in the vault once the
//! entry is saved, together with everything else in the form.

use std::collections::HashSet;

use super::EditSession;
use crate::domain::ByName;
use crate::i18n::Language;
use crate::keepass::limits::MAX_NEW_FILE_BYTES;
use crate::keepass::{EntryFile, FileTrouble};
use crate::{tp, tr};

#[cfg(test)]
mod tests;

const KILOBYTE: u64 = 1_000;
const MEGABYTE: u64 = 1_000_000;

impl EditSession {
    /// The files in the form by their names, which are all different.
    pub fn files(&self) -> &[EntryFile] {
        &self.fields().files
    }

    /// Adds a file from [`EntryFile::read`]. If the form has one of that name,
    /// the new one gets a number. Returns the name it has then.
    pub fn add_file(&mut self, file: EntryFile) -> String {
        let names: HashSet<&str> = self.files().iter().map(EntryFile::name).collect();
        let file = file.with_free_name(|name| names.contains(name));
        let name = file.name().to_string();
        let files = self.files_mut();
        files.push(file);
        sort(files);
        name
    }

    pub fn remove_file(&mut self, name: &str) {
        self.files_mut().retain(|file| file.name() != name);
    }

    /// What to say by the files once one that was saved before is removed: it is
    /// not gone, and whoever removes a secret has to know that. A new one that
    /// was taken out again leaves nothing behind.
    ///
    /// `keeps_versions` is [`crate::app::AppState::keeps_earlier_versions`].
    pub fn after_removal(&self, keeps_versions: bool) -> Option<String> {
        let saved = self.fields_in_file().files.iter();
        let removed = saved.filter(|file| !self.files().contains(file)).count();
        let stays = keeps_versions && removed > 0;
        stays.then(|| tp!("editor.file.kept", removed).to_string())
    }

    /// The file that the vault's file has under this name, or none, instead of
    /// the one in the form.
    pub(super) fn take_file_back(&mut self, name: &str) {
        let in_file = self.fields_in_file().files.iter();
        let was = in_file.filter(|file| file.name() == name).cloned();
        let was: Vec<EntryFile> = was.collect();
        self.remove_file(name);
        let files = self.files_mut();
        files.extend(was);
        sort(files);
    }
}

fn sort(files: &mut [EntryFile]) {
    files.sort_by_cached_key(|file| (ByName::of(file.name()), file.name().to_string()));
}

impl FileTrouble {
    pub fn text(&self) -> String {
        let limit = size_text(MAX_NEW_FILE_BYTES);
        match self {
            Self::TooLarge(name) => tr!("editor.file.too_large", name = name, limit = limit),
            Self::NotAFile(name) => tr!("editor.file.not_a_file", name = name),
            Self::Unreadable(name) => tr!("editor.file.unreadable", name = name),
        }
        .to_string()
    }
}

/// "182 KB" or "1.4 MB", counted as the Finder does.
pub fn size_text(bytes: u64) -> String {
    size_in(bytes, crate::i18n::current_language())
}

fn size_in(bytes: u64, language: Language) -> String {
    let kilobytes = bytes.div_ceil(KILOBYTE);
    if kilobytes < 1_000 {
        return format!("{kilobytes} KB");
    }
    let tenth = MEGABYTE / 10;
    let tenths = bytes / tenth + u64::from(bytes % tenth >= tenth / 2);
    let (whole, tenth) = (tenths / 10, tenths % 10);
    let whole = crate::i18n::fmt::integer(whole, language);
    let comma = match language {
        Language::English => '.',
        Language::German => ',',
    };
    if tenth == 0 {
        format!("{whole} MB")
    } else {
        format!("{whole}{comma}{tenth} MB")
    }
}
