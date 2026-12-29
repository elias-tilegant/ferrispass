//! A file from the Finder that is held over a window, and the area that says
//! what letting go does.

use std::path::PathBuf;

use gpui::{ExternalPaths, SharedString};

use crate::app::services::incoming;
use crate::app::start::flow::is_keepass;
use crate::keepass::repository::is_called_a_key_file;
use crate::tr;
use crate::ui::ds::components::start::DropArea;
use crate::ui::vm::panel::display_untrusted;
use crate::ui::vm::start::no_vault;

/// The file that is held over the window.
#[derive(Clone, PartialEq)]
pub(crate) struct HeldFile {
    /// As it may stand on the screen. Empty if it has none.
    name: SharedString,
    lets_go: LetsGo,
}

/// What letting go of it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LetsGo {
    Opens,
    /// It goes with the password that the page below asks for.
    IsTheKeyFile,
    Nothing,
}

impl HeldFile {
    /// Of several files the one that would be taken. `asks`: the page below is
    /// about unlocking a vault.
    pub(crate) fn of(files: &ExternalPaths, asks: bool) -> Self {
        let key_file = key_file_among(files).filter(|_| asks);
        let file = key_file.or_else(|| incoming::one_of(files.paths()));
        let name = file.and_then(|file| file.file_name());
        Self {
            name: display_untrusted(&name.unwrap_or_default().to_string_lossy()),
            lets_go: match file {
                _ if key_file.is_some() => LetsGo::IsTheKeyFile,
                Some(file) if !is_keepass(file) => LetsGo::Nothing,
                _ => LetsGo::Opens,
            },
        }
    }

    pub(crate) fn area(&self) -> DropArea {
        let words = match self.lets_go {
            LetsGo::Opens => tr!("start.let_go"),
            LetsGo::IsTheKeyFile => tr!("lock.key_file.let_go"),
            LetsGo::Nothing => return DropArea::refuses(no_vault(&self.name)),
        };
        let name = Some(self.name.clone()).filter(|name| !name.is_empty());
        DropArea::new(words, name).held()
    }
}

/// The one of `files` that a lock screen takes as its key file: the first that is
/// called one by its ending. Any other file is most likely a slip of the hand
/// there, and can still be chosen in the dialog. A vault among them comes first.
pub(crate) fn key_file_among(files: &ExternalPaths) -> Option<&PathBuf> {
    let files = files.paths();
    if files.iter().any(|file| is_keepass(file)) {
        return None;
    }
    files.iter().find(|file| is_called_a_key_file(file))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_the_file_that_would_be_opened() {
        let of = |files: &[&str]| {
            let files = ExternalPaths(files.iter().map(PathBuf::from).collect());
            [false, true].map(|asks| HeldFile::of(&files, asks))
        };
        use LetsGo::{IsTheKeyFile, Nothing, Opens};
        for (files, name, lets_go) in [
            (&["/a/Haus.kdbx"][..], "Haus.kdbx", [Opens; 2]),
            (&["/a/Haus.KDBX"], "Haus.KDBX", [Opens; 2]),
            (&["/a/Foto.png"], "Foto.png", [Nothing; 2]),
            (&["/a/Foto.png", "/a/Haus.kdbx"], "Haus.kdbx", [Opens; 2]),
            (&["/a/Foto.png", "/a/Brief.txt"], "Foto.png", [Nothing; 2]),
            // It says nothing about a file it knows nothing of.
            (&[], "", [Opens; 2]),
            // Only a page that asks for a password has something it is for.
            (&["/a/Haus.keyx"], "Haus.keyx", [Nothing, IsTheKeyFile]),
            (&["/a/Haus.KEY"], "Haus.KEY", [Nothing, IsTheKeyFile]),
            (&["/a/Haus.keyx", "/a/Haus.kdbx"], "Haus.kdbx", [Opens; 2]),
        ] {
            for (held, lets_go) in of(files).into_iter().zip(lets_go) {
                assert_eq!((&*held.name, held.lets_go), (name, lets_go), "{files:?}");
            }
        }
        // Beside others it is the one that is taken, and the one that is named.
        let several = ["/a/Foto.png", "/a/Haus.keyx", "/a/Alt.key"];
        let [opens, unlocks] = of(&several);
        assert_eq!((&*opens.name, opens.lets_go), ("Foto.png", Nothing));
        assert_eq!(
            (&*unlocks.name, unlocks.lets_go),
            ("Haus.keyx", IsTheKeyFile)
        );
        let files = ExternalPaths(several.iter().map(PathBuf::from).collect());
        assert_eq!(key_file_among(&files), Some(&PathBuf::from("/a/Haus.keyx")));
        // A name that turns the text around stands there without that.
        let [turned, _] = of(&["/a/\u{202e}xdbk.exe"]);
        assert!(!turned.name.contains('\u{202e}'));
    }
}
