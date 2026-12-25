//! Other programs that bring a vault to a cloud, because its file is in their
//! folder. FerrisPass has nothing to do with them.

use std::path::Path;

/// Who syncs a file, as far as its folder says it for certain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OtherSync {
    Of(&'static str),
    /// It is the folder of such a program, and FerrisPass does not know which.
    Unknown,
}

/// macOS gives each of these programs a folder in here, and nobody else has
/// one. A folder that is only called "Dropbox" can be anything.
const THEIR_FOLDERS: &str = "Library/CloudStorage";

/// What their folders are called, up to a "-" with the account after it.
const NAMES: [(&str, &str); 4] = [
    ("Box", "Box"),
    ("Dropbox", "Dropbox"),
    ("GoogleDrive", "Google Drive"),
    ("OneDrive", "OneDrive"),
];

/// Looks at the file, for the person whose home folder is `home`. `None` as well
/// if the file is not there.
pub fn who_syncs(home: &Path, file: &Path) -> Option<OtherSync> {
    // Some of them put a link into the home folder.
    let file = file.canonicalize().ok()?;
    let folders = home.join(THEIR_FOLDERS).canonicalize().ok()?;
    let mut inside = file.strip_prefix(folders).ok()?.components();
    let folder = inside.next()?.as_os_str().to_string_lossy();
    // The file itself is no folder of anybody.
    inside.next()?;
    let program = folder.split('-').next();
    let known = NAMES.into_iter().find(|(name, _)| Some(*name) == program);
    Some(known.map_or(OtherSync::Unknown, |(_, name)| OtherSync::Of(name)))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn only_a_folder_of_macos_says_who_syncs() {
        let home = tempfile::tempdir().expect("a folder");
        let at = |path: &str| home.path().join(path);
        let who = |path: &str| {
            let file = at(path);
            fs::create_dir_all(file.parent().expect("a folder")).expect("it is made");
            fs::write(&file, "").expect("a file");
            who_syncs(home.path(), &file)
        };
        assert_eq!(who("Documents/Haus.kdbx"), None);
        let known = [
            ("Dropbox", "Dropbox"),
            ("Dropbox-Nordhafen", "Dropbox"),
            ("GoogleDrive-anna@example.invalid/My Drive", "Google Drive"),
            ("OneDrive-Personal", "OneDrive"),
            ("OneDrive-SharedLibraries-Nordhafen/Team", "OneDrive"),
            ("Box-Box", "Box"),
        ];
        for (number, (folder, name)) in known.into_iter().enumerate() {
            let file = format!("Library/CloudStorage/{folder}/Haus.kdbx");
            assert_eq!(who(&file), Some(OtherSync::Of(name)), "{number}");
        }
        for folder in ["Boxer", "Wolke-Anna", "onedrive"] {
            let file = format!("Library/CloudStorage/{folder}/Haus.kdbx");
            assert_eq!(who(&file), Some(OtherSync::Unknown), "{folder}");
        }
        assert_eq!(who("Library/CloudStorage/Haus.kdbx"), None);
        // Anybody can call a folder that.
        for folder in [
            "Dropbox",
            "OneDrive - Nordhafen",
            "x/Library/CloudStorage/Box",
        ] {
            assert_eq!(who(&format!("{folder}/Haus.kdbx")), None, "{folder}");
        }
        assert_eq!(
            who_syncs(home.path(), &at("Library/CloudStorage/Dropbox/no.kdbx")),
            None
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_link_into_the_folder_counts() {
        let home = tempfile::tempdir().expect("a folder");
        let theirs = home.path().join("Library/CloudStorage/Dropbox");
        fs::create_dir_all(&theirs).expect("their folder");
        fs::write(theirs.join("Haus.kdbx"), "").expect("a file");
        let link = home.path().join("Dropbox");
        std::os::unix::fs::symlink(&theirs, &link).expect("a link");
        let who = who_syncs(home.path(), &link.join("Haus.kdbx"));
        assert_eq!(who, Some(OtherSync::Of("Dropbox")));
    }
}
