//! From the press to the file, with a panel that is none.

use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::rc::Rc;

use gpui::{TestAppContext, VisualTestContext};
use tempfile::TempDir;
use zeroize::Zeroizing;

use super::system::panel;
use super::*;

/// What `then` has heard so far.
type Heard = Rc<RefCell<Vec<Ended>>>;

/// A file that is half written to `folder`.
pub(crate) fn half_written(folder: &Path, cx: &mut App) {
    let contents = Zeroizing::new(b"in the vault".to_vec());
    let file = EntryFile::new("Vertrag.pdf", contents).expect("it is small enough");
    let file = Leaving::new(file);
    let begun = file.begin(&folder.join("Vertrag.pdf"));
    begun.expect("a disk").expect("nobody has stopped it");
    let (place, _) = async_channel::bounded(1);
    let panel = Rc::default();
    let all = &mut cx.default_global::<AllOnTheirWay>().0;
    all.push(OnItsWay { file, panel, place });
}

struct Bench<'a> {
    cx: &'a mut VisualTestContext,
    folder: TempDir,
}

/// A window in front, and an empty folder.
fn bench(cx: &mut TestAppContext) -> Bench<'_> {
    let cx = cx.add_empty_window();
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let folder = tempfile::tempdir().expect("a folder");
    Bench { cx, folder }
}

impl Bench<'_> {
    /// Presses "Save As…" at a file called `name`. The panel comes up with the
    /// next turn of the app.
    fn press(&mut self, name: &str) -> Heard {
        let heard = Heard::default();
        let hears = heard.clone();
        let file = EntryFile::new(name, Zeroizing::new(b"in the vault".to_vec()));
        let file = file.expect("it is small enough");
        self.cx.update(|window, cx| {
            let then = move |ended, _: &mut App| hears.borrow_mut().push(ended);
            save_as(file, window.window_handle(), then, cx);
        });
        heard
    }

    fn lock(&mut self) {
        self.cx.update(|_, cx| stop_all(cx).detach());
    }

    fn files(&self) -> usize {
        fs::read_dir(self.folder.path())
            .expect("the folder")
            .count()
    }

    fn on_their_way(&mut self) -> usize {
        self.cx
            .update(|_, cx| cx.default_global::<AllOnTheirWay>().0.len())
    }
}

#[gpui::test]
fn the_panel_asks_and_the_file_is_there(cx: &mut TestAppContext) {
    let mut app = bench(cx);
    let heard = app.press("../Vertrag: neu.pdf");
    app.cx.run_until_parked();
    let asks = panel().expect("the panel");
    assert_eq!(asks.name, "-Vertrag- neu.pdf");
    let says = "The vault does not protect the saved file any more.";
    assert_eq!(asks.message, says);
    assert!(heard.borrow().is_empty());
    let place = app.folder.path().join("Mein Vertrag.pdf");
    asks.answer(Some(place.clone()));
    app.cx.run_until_parked();
    assert_eq!(*heard.borrow(), [Ended::Saved(place.clone())]);
    assert_eq!(fs::read(place).expect("it is there"), b"in the vault");
    assert_eq!((app.files(), app.on_their_way()), (1, 0));
}

#[gpui::test]
fn somebody_can_change_their_mind(cx: &mut TestAppContext) {
    let mut app = bench(cx);
    let heard = app.press("Vertrag.pdf");
    app.cx.run_until_parked();
    // A second panel does not come up over the first.
    let second = app.press("Rechnung.pdf");
    app.cx.run_until_parked();
    assert_eq!(*second.borrow(), [Ended::Stopped]);
    let asks = panel().expect("the first panel");
    assert_eq!(asks.name, "Vertrag.pdf");
    asks.answer(None);
    app.cx.run_until_parked();
    assert_eq!(*heard.borrow(), [Ended::Stopped]);
    assert_eq!((app.files(), app.on_their_way()), (0, 0));
}

/// A lock closes the panel, and nothing is written whatever somebody has
/// pressed in it at that moment.
#[gpui::test]
fn a_lock_ends_it_at_any_time(cx: &mut TestAppContext) {
    let mut app = bench(cx);
    // Before the panel is there.
    let heard = app.press("Vertrag.pdf");
    app.lock();
    app.cx.run_until_parked();
    assert!(panel().is_none());
    assert_eq!(*heard.borrow(), [Ended::Stopped]);
    // While it asks.
    let heard = app.press("Vertrag.pdf");
    app.cx.run_until_parked();
    assert!(panel().is_some());
    app.lock();
    app.cx.run_until_parked();
    assert!(panel().is_none(), "it stays open over the lock screen");
    assert_eq!(*heard.borrow(), [Ended::Stopped]);
    // Right after "Save", and before anything is written.
    let heard = app.press("Vertrag.pdf");
    app.cx.run_until_parked();
    let place = app.folder.path().join("Vertrag.pdf");
    panel().expect("the panel").answer(Some(place));
    app.lock();
    app.cx.run_until_parked();
    assert_eq!(*heard.borrow(), [Ended::Stopped]);
    assert_eq!((app.files(), app.on_their_way()), (0, 0));
}

/// Another app can be in front by the time the panel would come up.
#[gpui::test]
fn no_panel_comes_up_behind_another_app(cx: &mut TestAppContext) {
    let mut app = bench(cx);
    app.cx.deactivate_window();
    let heard = app.press("Vertrag.pdf");
    app.cx.run_until_parked();
    assert!(panel().is_none());
    assert_eq!(*heard.borrow(), [Ended::Stopped]);
}

/// Whoever wanted the file hears why there is none.
#[gpui::test]
fn a_failure_is_said(cx: &mut TestAppContext) {
    let mut app = bench(cx);
    let vault = app.folder.path().join("Haushalt.kdbx");
    fs::write(&vault, [0x03, 0xD9, 0xA2, 0x9A, 0x67]).expect("written");
    let missing = app.folder.path().join("Gibt es nicht/Vertrag.pdf");
    let not_written = "The file could not be written.";
    let is_a_vault = "That is a vault, and FerrisPass does not replace it. Choose another name.";
    for (place, expected) in [(&vault, is_a_vault), (&missing, not_written)] {
        let heard = app.press("Vertrag.pdf");
        app.cx.run_until_parked();
        panel()
            .expect("the panel")
            .answer(Some(Path::to_path_buf(place)));
        app.cx.run_until_parked();
        let heard = heard.borrow();
        let [Ended::Failed(trouble)] = heard[..] else {
            panic!("it has not failed");
        };
        assert_eq!(trouble.says(), expected);
    }
    assert_eq!((app.files(), app.on_their_way()), (1, 0));
}
