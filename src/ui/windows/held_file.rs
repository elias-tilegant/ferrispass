//! A file from the Finder that is held over a window, and the area that says
//! what letting go does.

use gpui::{ExternalPaths, SharedString};

use crate::app::services::incoming;
use crate::app::start::flow::is_keepass;
use crate::tr;
use crate::ui::ds::components::start::DropArea;
use crate::ui::vm::panel::display_untrusted;
use crate::ui::vm::start::no_vault;

/// The file that is held over the window.
#[derive(Clone, PartialEq)]
pub(crate) struct HeldFile {
    /// As it may stand on the screen. Empty if it has none.
    name: SharedString,
    opens: bool,
}

impl HeldFile {
    /// Of several files the one that would be opened.
    pub(crate) fn of(files: &ExternalPaths) -> Self {
        let file = incoming::one_of(files.paths());
        let name = file.and_then(|file| file.file_name());
        Self {
            name: display_untrusted(&name.unwrap_or_default().to_string_lossy()),
            opens: file.is_none_or(|file| is_keepass(file)),
        }
    }

    pub(crate) fn area(&self) -> DropArea {
        if !self.opens {
            return DropArea::refuses(no_vault(&self.name));
        }
        let name = Some(self.name.clone()).filter(|name| !name.is_empty());
        DropArea::new(tr!("start.let_go"), name).held()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn it_is_the_file_that_would_be_opened() {
        let of = |files: &[&str]| {
            HeldFile::of(&ExternalPaths(files.iter().map(PathBuf::from).collect()))
        };
        for (files, name, opens) in [
            (&["/a/Haus.kdbx"][..], "Haus.kdbx", true),
            (&["/a/Haus.KDBX"], "Haus.KDBX", true),
            (&["/a/Foto.png"], "Foto.png", false),
            (&["/a/Foto.png", "/a/Haus.kdbx"], "Haus.kdbx", true),
            (&["/a/Foto.png", "/a/Brief.txt"], "Foto.png", false),
            // It says nothing about a file it knows nothing of.
            (&[], "", true),
        ] {
            let held = of(files);
            assert_eq!((held.name.as_ref(), held.opens), (name, opens), "{files:?}");
        }
        // A name that turns the text around stands there without that.
        let turned = of(&["/a/\u{202e}xdbk.exe"]);
        assert!(!turned.name.contains('\u{202e}'));
    }
}
