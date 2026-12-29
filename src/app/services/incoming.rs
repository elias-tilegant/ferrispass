//! Vault files that come from outside: opened in the Finder with FerrisPass,
//! or dropped on the main window.
//!
//! macOS hands a file from the Finder over at any time, also while it still
//! starts the app for it. So [`listen`] comes before the app runs, and the
//! files wait until [`install`] takes them. A second FerrisPass is never
//! started for a file: the one that runs gets it.

use std::path::{Path, PathBuf};

use async_channel::{Receiver, Sender};
use gpui::{App, Application};

use super::first_start;
use crate::app::actions::main_window;
use crate::app::start::flow::is_keepass;
use crate::app::with_shared_shell;
use crate::ui::windows::in_turn::in_turn;

/// The files macOS has handed over so far and will hand over.
pub fn listen(application: &Application) -> Receiver<PathBuf> {
    let (sender, files) = async_channel::unbounded();
    application.on_open_urls(move |urls| hand_over(&urls, &sender));
    files
}

fn hand_over(urls: &[String], files: &Sender<PathBuf>) {
    if let Some(file) = vault_among(urls) {
        // Nobody listens any more once the app quits.
        let _ = files.try_send(file);
    }
}

/// One lock screen is all there can be, so of several files the first vault
/// is taken. A file of another kind goes on as well, and the window says that
/// it is not a vault.
fn vault_among(urls: &[String]) -> Option<PathBuf> {
    let files: Vec<PathBuf> = urls
        .iter()
        .filter_map(|url| url::Url::parse(url).ok()?.to_file_path().ok())
        .collect();
    one_of(&files).cloned()
}

/// The one of these files to open.
pub fn one_of(files: &[PathBuf]) -> Option<&PathBuf> {
    let vault = files.iter().find(|file| is_keepass(file));
    vault.or_else(|| files.first())
}

/// Opens the files from the Finder from now on.
pub fn install(files: Receiver<PathBuf>, cx: &mut App) {
    cx.spawn(async move |cx| {
        while let Ok(file) = files.recv().await {
            cx.update(|cx| open(file, cx));
        }
    })
    .detach();
}

/// Goes to the lock screen of `file`, in the first start if one is under way
/// and in the main window otherwise.
pub fn open(file: PathBuf, cx: &mut App) {
    if is_for_the_first_start(&file, cx) {
        return;
    }
    crate::ui::windows::start::open_the_main_window(cx);
    // The window may still be opening. It is there by the next turn, and if
    // FerrisPass knows no vault it is the one of the first start.
    in_turn(cx, async move |cx| {
        cx.update(|cx| {
            if is_for_the_first_start(&file, cx) {
                return;
            }
            let Some(main) = main_window(cx) else { return };
            let _ = main.update(cx, |_, window, cx| {
                with_shared_shell(cx, |shell, cx| {
                    shell.open_vault_from_outside(file, window, cx);
                })
            });
        });
    });
}

fn is_for_the_first_start(file: &Path, cx: &mut App) -> bool {
    let took = first_start::running(cx)
        .is_some_and(|start| start.update(cx, |start, cx| start.take_file(file.into(), cx)));
    if took {
        cx.activate(true);
    }
    took
}

#[cfg(test)]
mod tests {
    use super::*;

    fn urls(urls: &[&str]) -> Vec<String> {
        urls.iter().map(|url| url.to_string()).collect()
    }

    #[test]
    fn a_url_from_the_finder_is_a_file() {
        let (sender, files) = async_channel::unbounded();
        let came = |given: &[&str]| {
            hand_over(&urls(given), &sender);
            files.try_recv().ok()
        };
        let file = |path: &str| Some(PathBuf::from(path));
        assert_eq!(
            came(&["file:///Users/anna/Meine%20Ablage/Pers%C3%B6nlich.kdbx"]),
            file("/Users/anna/Meine Ablage/Persönlich.kdbx")
        );
        // The vault among other things, and only the first one.
        assert_eq!(
            came(&["file:///a.pdf", "file:///b.KDBX", "file:///c.kdbx"]),
            file("/b.KDBX")
        );
        assert_eq!(came(&["file:///a.pdf"]), file("/a.pdf"));
        for other in [
            "https://example.com/a.kdbx",
            "ferrispass://a.kdbx",
            "",
            "/a.kdbx",
        ] {
            assert_eq!(came(&[other]), None, "{other:?}");
        }
        assert_eq!(came(&[]), None);
    }
}
