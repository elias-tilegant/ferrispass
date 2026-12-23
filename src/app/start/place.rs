//! Where a new vault goes and what its file is called.

use std::path::{Path, PathBuf};

/// The folder FerrisPass makes for its vaults, in the home folder or in
/// iCloud Drive. Not in Documents: macOS can mirror that one to iCloud, and
/// asks before a program may look into it.
const FOLDER: &str = "FerrisPass";

/// The longest name, in bytes. Disks take 255. The file of a save in progress
/// and the lock next to the vault have some 30 more than the vault.
const LONGEST: usize = 200;

/// Where the file of a new vault goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    ThisMac,
    ICloudDrive,
    /// A folder somebody chose, such as one on a USB stick.
    Folder(PathBuf),
}

/// The folders of the person at this Mac.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folders {
    home: PathBuf,
    icloud_drive: Option<PathBuf>,
}

impl Folders {
    /// `icloud_drive` is `None` while it is off.
    pub fn new(home: PathBuf, icloud_drive: Option<PathBuf>) -> Self {
        Self { home, icloud_drive }
    }

    pub fn has_icloud_drive(&self) -> bool {
        self.icloud_drive.is_some()
    }

    /// The folder for a vault in `place`. `None` for iCloud Drive while it is
    /// off.
    pub fn folder(&self, place: &Place) -> Option<PathBuf> {
        match place {
            Place::ThisMac => Some(self.home.join(FOLDER)),
            Place::ICloudDrive => Some(self.icloud_drive.as_ref()?.join(FOLDER)),
            Place::Folder(folder) => Some(folder.clone()),
        }
    }

    /// The names of the folders that lead to `file`, for a person to follow
    /// in Finder.
    pub fn way_to(&self, file: &Path) -> (Start, Vec<String>) {
        let folder = file.parent().unwrap_or(file);
        let names = |rest: &Path| {
            rest.components()
                .filter_map(|part| match part {
                    std::path::Component::Normal(name) => Some(name.to_string_lossy().into_owned()),
                    _ => None,
                })
                .collect()
        };
        if let Some(drive) = &self.icloud_drive
            && let Ok(rest) = folder.strip_prefix(drive)
        {
            return (Start::ICloudDrive, names(rest));
        }
        if let Ok(rest) = folder.strip_prefix(&self.home) {
            return (Start::Home, names(rest));
        }
        // A disk or a stick goes by its name.
        let rest = folder.strip_prefix("/Volumes").unwrap_or(folder);
        (Start::Computer, names(rest))
    }
}

/// Where the way to a file begins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    Home,
    ICloudDrive,
    Computer,
}

/// The name of a new vault and of its file, made from what somebody typed.
///
/// What a disk, iCloud Drive or Windows doesn't take is left out here, and
/// the page shows the name that comes of it. So there is no wrong name to
/// complain about, only an empty one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileName(String);

impl FileName {
    /// `None` if nothing is left.
    pub fn from_typed(typed: &str) -> Option<Self> {
        let mut name = String::with_capacity(typed.len());
        for character in typed.chars() {
            match character {
                // A slash and a colon mean a folder on the Mac, the others
                // are taken on Windows and on most sticks.
                '/' | ':' | '\\' | '*' | '?' | '"' | '<' | '>' | '|' => name.push('-'),
                _ if character.is_control() || is_invisible(character) => name.push(' '),
                _ => name.push(character),
            }
        }
        // Each of these can bring up another one: "a.kdbx." ends in the ending
        // once the dot is gone.
        loop {
            let shorter = tidy(cut(without_ending(name.trim_end())));
            if shorter == name {
                break;
            }
            name = shorter;
        }
        (!name.is_empty()).then_some(Self(name))
    }

    /// The name of the vault.
    pub fn vault(&self) -> &str {
        &self.0
    }

    /// The name of its file.
    pub fn file(&self) -> String {
        format!("{}.kdbx", self.0)
    }
}

/// Somebody who types the ending means the file.
fn without_ending(name: &str) -> &str {
    let end = name.len().saturating_sub(".kdbx".len());
    match name.is_char_boundary(end) && name[end..].eq_ignore_ascii_case(".kdbx") {
        true => &name[..end],
        false => name,
    }
}

fn cut(name: &str) -> &str {
    &name[..name.floor_char_boundary(LONGEST)]
}

/// Without spaces around it, more than one in a row, and what hides a file or
/// keeps iCloud Drive from taking it at the beginning: a dot, and the tilde
/// of a temporary file. Windows drops a dot at the end.
fn tidy(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    let edge = |c: char| c == '.' || c.is_whitespace();
    words
        .join(" ")
        .trim_start_matches(|c| edge(c) || c == '~')
        .trim_end_matches(edge)
        .to_owned()
}

/// Characters without a sign of their own. Some turn the reading direction
/// around, and the name on the page would not be the one of the file.
fn is_invisible(character: char) -> bool {
    matches!(
        character,
        '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'
    )
}

#[cfg(test)]
mod tests;
