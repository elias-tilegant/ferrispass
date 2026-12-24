//! The emergency sheet of a vault, on paper or as a PDF. The first start
//! offers it once with the master password next to it, to copy it down. The
//! settings can call the same functions at any time: the sheet itself never
//! holds a password (see `app::start::sheet`).

use std::io;
use std::path::{Path, PathBuf};

use gpui::{AnyWindowHandle, App, AppContext as _, Task};

use crate::app::start::sheet::EmergencySheet;
use crate::app::start::{Folders, Start};
use crate::sync::config::{self, SyncProvider};

/// The sheet for the vault at `vault`, printed today. It takes nothing out of
/// the vault, which may be locked.
pub fn for_vault(vault: &Path) -> EmergencySheet {
    let file = file_on_the_sheet(vault);
    let today = chrono::Local::now().date_naive();
    EmergencySheet::new(&file, &Folders::here(), system::name_of_this_mac(), today)
}

/// Whether that sheet has a place for the Apple Account too.
pub fn is_for_icloud(vault: &Path) -> bool {
    let file = file_on_the_sheet(vault);
    Folders::here().way_to(&file).0 == Start::ICloudDrive
}

/// A vault that is opened through a copy on this Mac is found in iCloud
/// Drive, and the sheet says so.
fn file_on_the_sheet(vault: &Path) -> PathBuf {
    config::load(vault)
        .ok()
        .flatten()
        .filter(|config| config.provider == SyncProvider::ICloudDrive)
        .map_or_else(|| vault.to_path_buf(), |config| config.remote_url.into())
}

/// Opens the print dialog for `sheet` on `window`, unless there is one
/// already. True once it was printed or saved from there. False if somebody
/// cancelled, and if no dialog came up.
///
/// It comes up a moment later, and only if `window` is in front then and it
/// `is_wanted`: another app can be there by now, the window can be in the Dock
/// or show something else, and a lock can have come.
pub fn print(
    sheet: &EmergencySheet,
    window: AnyWindowHandle,
    is_wanted: impl FnOnce(&App) -> bool + 'static,
    cx: &mut App,
) -> Task<bool> {
    let paper = system::paper();
    let pdf = system::pdf(sheet, paper);
    let title = sheet.file_name();
    // The dialog takes the window's place in front, and GPUI hears of that at
    // once. So it must not come up while the app's state is borrowed.
    cx.spawn(async move |cx| {
        let title = title.trim_end_matches(".pdf");
        if !cx.update(|cx| is_wanted(cx)) {
            return false;
        }
        let window = window.update(cx, |_, window, _| {
            let is_in_front = window.is_window_active();
            is_in_front.then(|| system::window_of(window)).flatten()
        });
        let answer = window
            .ok()
            .flatten()
            .zip(pdf)
            .and_then(|(window, pdf)| system::print(&pdf, paper, title, window));
        match answer {
            Some(answer) => answer.recv().await.unwrap_or(false),
            None => false,
        }
    })
}

/// Writes `sheet` as a PDF to `file`, which came out of the dialog for saving.
pub fn save_pdf(sheet: &EmergencySheet, file: PathBuf, cx: &mut App) -> Task<io::Result<()>> {
    let pdf = system::pdf(sheet, system::paper());
    cx.background_spawn(async move {
        let pdf = pdf.ok_or(io::ErrorKind::OutOfMemory)?;
        std::fs::write(file, pdf)
    })
}

#[cfg(all(target_os = "macos", not(test)))]
mod system {
    pub(super) use crate::platform::paper::{paper, pdf, print, window_of};
    pub(super) use crate::platform::person::name_of_this_mac;
}

/// Nothing is sent to a printer in a test, and no dialog comes up.
#[cfg(all(target_os = "macos", test))]
pub(crate) mod system {
    use std::cell::RefCell;

    use async_channel::{Receiver, Sender};
    use gpui::{AnyWindowHandle, Window};

    use crate::app::start::sheet::Paper;
    pub(super) use crate::platform::paper::pdf;

    thread_local! {
        /// The titles of what a dialog came up for, and the window it is on.
        pub(crate) static PRINTED: RefCell<Vec<(String, AnyWindowHandle)>> =
            const { RefCell::new(Vec::new()) };
        /// The dialog that is open.
        static DIALOG: RefCell<Option<Sender<bool>>> = const { RefCell::new(None) };
    }

    /// Somebody presses a button in the print dialog.
    pub(crate) fn answer_the_dialog(prints: bool) {
        let dialog = DIALOG.take().expect("no dialog is open");
        dialog.try_send(prints).expect("nobody waits for it");
    }

    pub(super) fn paper() -> Paper {
        Paper::A4
    }

    pub(super) fn window_of(window: &Window) -> Option<AnyWindowHandle> {
        Some(window.window_handle())
    }

    pub(super) fn print(
        pdf: &[u8],
        _: Paper,
        title: &str,
        window: AnyWindowHandle,
    ) -> Option<Receiver<bool>> {
        assert!(pdf.starts_with(b"%PDF-"));
        let (answer, answers) = async_channel::bounded(1);
        let open = DIALOG.replace(Some(answer));
        assert!(open.is_none(), "AppKit ends the app at a second dialog");
        PRINTED.with_borrow_mut(|printed| printed.push((title.to_owned(), window)));
        Some(answers)
    }

    pub(super) fn name_of_this_mac() -> String {
        "MacBook Air von Anna".to_owned()
    }
}

#[cfg(not(target_os = "macos"))]
mod system {
    use super::EmergencySheet;
    use crate::app::start::sheet::Paper;
    pub(super) use crate::platform::person::name_of_this_mac;

    pub(super) fn paper() -> Paper {
        Paper::A4
    }

    pub(super) fn pdf(_: &EmergencySheet, _: Paper) -> Option<Vec<u8>> {
        None
    }

    pub(super) fn window_of(_: &gpui::Window) -> Option<()> {
        None
    }

    pub(super) fn print(
        _: &[u8],
        _: Paper,
        _: &str,
        _: (),
    ) -> Option<async_channel::Receiver<bool>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::config::SyncConfig;
    use crate::ui::windows::panel::tests::run_in_own_home;

    /// The copy on this Mac is nothing to look for on another one.
    #[test]
    fn the_sheet_names_the_vault_in_icloud_drive_and_not_its_copy() {
        if !run_in_own_home(
            module_path!(),
            "the_sheet_names_the_vault_in_icloud_drive_and_not_its_copy",
        ) {
            return;
        }
        let copy = Path::new("/nonexistent/copy/Work.kdbx");
        let there = Path::new("/nonexistent/drive/Work.kdbx");
        assert_eq!(file_on_the_sheet(copy), copy);
        let mut sync = SyncConfig::new_icloud(
            copy.into(),
            there.into(),
            "not a bookmark".into(),
            "a revision".into(),
        );
        config::save(&sync).expect("kept");
        assert_eq!(file_on_the_sheet(copy), there);
        sync.provider = SyncProvider::SharePoint;
        config::save(&sync).expect("kept");
        assert_eq!(file_on_the_sheet(copy), copy);
    }
}
