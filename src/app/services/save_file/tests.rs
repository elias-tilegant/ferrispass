//! From the press to the file, with a panel that is none.

use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::rc::Rc;

use gpui::{TestAppContext, VisualTestContext};
use tempfile::TempDir;
use zeroize::Zeroizing;

use super::system::{one_came_up, panel, the_next_does_not_open, while_it_opens};
use super::*;
use crate::app::services::lock::lock_waits;

/// How it ended, once it has.
type Heard = Rc<RefCell<Vec<Ended>>>;

/// It is at `place`, as it is there now.
fn saved(place: &Path) -> Ended {
    let looks = Written::now_at(place);
    assert!(looks.is_some(), "nothing is there");
    Ended::Saved(place.to_path_buf(), looks)
}

/// Some sticks keep the time of a file only to two seconds. A file from another
/// time is another one.
#[test]
fn a_file_is_known_by_its_time_to_two_seconds() {
    use std::time::{Duration, UNIX_EPOCH};

    let folder = TempDir::new().expect("a folder");
    let place = folder.path().join("Kopie.kdbx");
    let file = fs::File::create(&place).expect("a file");
    let at = |second: u64| {
        let time = UNIX_EPOCH + Duration::from_secs(second);
        file.set_modified(time).expect("a time");
    };
    at(1_800_000_000);
    let written = Written::now_at(&place).expect("it is there");
    for (second, is_the_same) in [(-3, false), (-2, true), (0, true), (2, true), (3, false)] {
        at(1_800_000_000_u64.saturating_add_signed(second));
        assert_eq!(written.is_at(&place), is_the_same, "{second} seconds");
    }
}

/// A file that is half written to `folder`.
pub(crate) fn half_written(folder: &Path, cx: &mut App) {
    let contents = Zeroizing::new(b"in the vault".to_vec());
    let file = EntryFile::new("Vertrag.pdf", contents).expect("it is small enough");
    let file = Leaving::new(file);
    let begun = file.begin(&folder.join("Vertrag.pdf"));
    begun.expect("a disk").expect("nobody has stopped it");
    cx.default_global::<AllOnTheirWay>().writing.push(file);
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
            let hears = move |step, _: &mut App| {
                if let Step::Ended(ended) = step {
                    hears.borrow_mut().push(ended);
                }
            };
            save_as(file, window.window_handle(), hears, cx);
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
        self.cx.update(|_, cx| {
            let all = cx.default_global::<AllOnTheirWay>();
            all.writing.len() + usize::from(all.asking.is_some())
        })
    }
}

#[gpui::test]
fn the_panel_asks_and_the_file_is_there(cx: &mut TestAppContext) {
    let mut app = bench(cx);
    let heard = app.press("../Vertrag: neu.pdf");
    app.cx.run_until_parked();
    let asks = panel().expect("the panel");
    assert_eq!(asks.name, "-Vertrag- neu.pdf");
    let says = "Outside the vault, the file is no longer protected.";
    assert_eq!(asks.message, says);
    assert!(heard.borrow().is_empty());
    let place = app.folder.path().join("Mein Vertrag.pdf");
    asks.answer(Some(place.clone()));
    app.cx.run_until_parked();
    assert_eq!(*heard.borrow(), [saved(&place)]);
    assert_eq!(fs::read(place).expect("it is there"), b"in the vault");
    assert_eq!((app.files(), app.on_their_way()), (1, 0));
}

/// "Saving" is said once somebody has chosen a place, and not before.
#[gpui::test]
fn whoever_wants_the_file_hears_that_it_is_written(cx: &mut TestAppContext) {
    let app = bench(cx);
    for chooses in [true, false] {
        let steps = Rc::new(RefCell::new(Vec::new()));
        let hears = steps.clone();
        let file = EntryFile::new("Vertrag.pdf", Zeroizing::new(vec![7; 10]));
        let file = file.expect("it is small enough");
        app.cx.update(|window, cx| {
            let hears = move |step, _: &mut App| hears.borrow_mut().push(step);
            save_as(file, window.window_handle(), hears, cx);
        });
        app.cx.run_until_parked();
        assert!(steps.borrow().is_empty(), "nobody has chosen yet");
        let place = app.folder.path().join("Vertrag.pdf");
        let chosen = chooses.then(|| place.clone());
        panel().expect("the panel").answer(chosen);
        app.cx.run_until_parked();
        let expected = match chooses {
            true => vec![Step::Writes, Step::Ended(saved(&place))],
            false => vec![Step::Ended(Ended::Stopped)],
        };
        assert_eq!(*steps.borrow(), expected);
    }
}

#[gpui::test]
fn somebody_can_change_their_mind(cx: &mut TestAppContext) {
    let mut app = bench(cx);
    let heard = app.press("Vertrag.pdf");
    app.cx.run_until_parked();
    let asks = panel().expect("the panel");
    assert_eq!(asks.name, "Vertrag.pdf");
    asks.answer(None);
    app.cx.run_until_parked();
    assert_eq!(*heard.borrow(), [Ended::Stopped]);
    assert_eq!((app.files(), app.on_their_way()), (0, 0));
}

/// There is one panel in the whole app, also when somebody presses twice
/// before it is there, or in another window.
#[gpui::test]
fn a_second_panel_does_not_come_up(cx: &mut TestAppContext) {
    let mut app = bench(cx);
    let first = app.press("Vertrag.pdf");
    let second = app.press("Rechnung.pdf");
    app.cx.run_until_parked();
    let third = app.press("Rechnung.pdf");
    app.cx.run_until_parked();
    assert_eq!(*second.borrow(), [Ended::Stopped]);
    assert_eq!(*third.borrow(), [Ended::Stopped]);
    let asks = panel().expect("the first panel");
    assert_eq!(asks.name, "Vertrag.pdf");
    let place = app.folder.path().join("Vertrag.pdf");
    asks.answer(Some(place.clone()));
    app.cx.run_until_parked();
    assert_eq!(*first.borrow(), [saved(&place)]);
    // And the next one asks again.
    app.press("Rechnung.pdf");
    app.cx.run_until_parked();
    assert_eq!(panel().expect("the next panel").name, "Rechnung.pdf");
}

/// The question about an unsaved entry is behind the panel. A file that is
/// being written goes on until the lock is there.
#[gpui::test]
fn a_lock_that_waits_closes_only_the_panel(cx: &mut TestAppContext) {
    let mut app = bench(cx);
    let folder = app.folder.path().to_path_buf();
    app.cx.update(|_, cx| half_written(&folder, cx));
    let waits = |app: &mut Bench<'_>| {
        app.cx.update(|_, cx| lock_waits(cx));
        app.cx.run_until_parked();
    };
    // Before the panel is there, and while it asks.
    let before = app.press("Vertrag.pdf");
    waits(&mut app);
    assert!(panel().is_none());
    let open = app.press("Vertrag.pdf");
    app.cx.run_until_parked();
    assert!(panel().is_some());
    waits(&mut app);
    assert!(panel().is_none(), "it stays open over the question");
    assert_eq!(*before.borrow(), [Ended::Stopped]);
    assert_eq!(*open.borrow(), [Ended::Stopped]);
    assert_eq!((app.files(), app.on_their_way()), (1, 1));
    app.lock();
    app.cx.run_until_parked();
    assert_eq!((app.files(), app.on_their_way()), (0, 0));
}

/// While macOS opens the panel, it tells the app that its window is no longer
/// in front, and whoever hears that can lock.
#[gpui::test]
fn a_lock_while_the_panel_opens_closes_it(cx: &mut TestAppContext) {
    let mut app = bench(cx);
    let context = app.cx.to_async();
    while_it_opens(move || context.update(|cx| stop_all(cx).detach()));
    let heard = app.press("Vertrag.pdf");
    app.cx.run_until_parked();
    assert!(panel().is_none(), "it stays open over the lock screen");
    assert_eq!(*heard.borrow(), [Ended::Stopped]);
    assert_eq!(app.on_their_way(), 0);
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
    assert!(!one_came_up(), "it shows for a moment over the lock screen");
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
    panel().expect("the panel").answer(Some(place.clone()));
    app.lock();
    app.cx.run_until_parked();
    assert_eq!(*heard.borrow(), [Ended::Stopped]);
    // Once it is on its way to the disk.
    let heard = app.press("Vertrag.pdf");
    app.cx.run_until_parked();
    panel().expect("the panel").answer(Some(place));
    let is_written = |cx: &mut App| !cx.default_global::<AllOnTheirWay>().writing.is_empty();
    while !app.cx.update(|_, cx| is_written(cx)) {
        assert!(app.cx.executor().tick(), "nobody writes it");
    }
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
    assert_eq!(*heard.borrow(), [Ended::Failed(Trouble::NoPanel)]);
}

/// macOS opens none, as when another sheet hangs on the window. Whoever has
/// pressed hears of it, and can press again. After a lock nobody waits.
#[gpui::test]
fn a_panel_that_does_not_open_is_said(cx: &mut TestAppContext) {
    let mut app = bench(cx);
    let asks_now = |app: &mut Bench| app.cx.update(|_, cx| asks(cx));
    assert!(!asks_now(&mut app));
    the_next_does_not_open();
    let heard = app.press("Vertrag.pdf");
    assert!(asks_now(&mut app), "before it is there");
    app.cx.run_until_parked();
    assert_eq!(*heard.borrow(), [Ended::Failed(Trouble::NoPanel)]);
    assert_eq!((asks_now(&mut app), app.on_their_way()), (false, 0));

    let context = app.cx.to_async();
    while_it_opens(move || context.update(|cx| stop_all(cx).detach()));
    the_next_does_not_open();
    let heard = app.press("Vertrag.pdf");
    app.cx.run_until_parked();
    assert_eq!(*heard.borrow(), [Ended::Stopped]);

    app.press("Vertrag.pdf");
    app.cx.run_until_parked();
    assert!(panel().is_some() && asks_now(&mut app));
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

/// A copy of the vault at `own`, as the sheet about a failed save asks for it.
fn press_copy(app: &mut Bench<'_>, own: &Path) -> Heard {
    use crate::domain::{VaultGroup, VaultSnapshot};
    let heard = Heard::default();
    let hears = heard.clone();
    let database = ::keepass::db::Database::with_config(::keepass::config::DatabaseConfig {
        kdf_config: ::keepass::config::KdfConfig::Aes { rounds: 1_000 },
        ..Default::default()
    });
    let snapshot = VaultSnapshot::new(VaultGroup::default());
    let vault = crate::keepass::VaultDocument::new(database, snapshot, "pw".to_string(), None);
    let today = NaiveDate::from_ymd_opt(2026, 12, 28).expect("a day");
    app.cx.update(|window, cx| {
        let hears = move |step, _: &mut App| {
            if let Step::Ended(ended) = step {
                hears.borrow_mut().push(ended);
            }
        };
        let window = window.window_handle();
        let message = "What opens it.".into();
        save_a_copy(vault.copy(), own, message, today, window, hears, cx);
    });
    app.cx.run_until_parked();
    heard
}

/// The panel suggests a name that tells the copy from the vault, and what is
/// written is a vault that opens with the same password. FerrisPass has made
/// it, so it has no mark of a download, and nobody else may read it.
#[gpui::test]
fn a_copy_of_the_vault_is_a_vault(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;
    let mut app = bench(cx);
    let own = app.folder.path().join("Haushalt.kdbx");
    let heard = press_copy(&mut app, &own);
    let asks = panel().expect("the panel");
    assert_eq!(asks.name, "Haushalt 2026-12-28.kdbx");
    assert_eq!(asks.message, "What opens it.");
    let place = app.folder.path().join(&asks.name);
    asks.answer(Some(place.clone()));
    app.cx.run_until_parked();
    assert_eq!(*heard.borrow(), [saved(&place)]);
    let open = crate::keepass::KeePassRepository::open_with_password(&place, "pw");
    assert!(open.is_ok(), "it does not open");
    let mode = fs::metadata(&place).expect("it is there").permissions();
    assert_eq!(mode.mode() & 0o777, 0o600);
    #[cfg(target_os = "macos")]
    assert_eq!(xattr::get(&place, "com.apple.quarantine").unwrap(), None);
    assert_eq!((app.files(), app.on_their_way()), (1, 0));
}

/// Neither the vault's own file nor another vault is ever replaced by a copy.
/// Where the own file is gone, or something else is there by now, its place is
/// still not one for a copy: the next save would take that for the work of
/// another program.
#[gpui::test]
fn a_copy_replaces_no_vault_and_stays_out_of_its_place(cx: &mut TestAppContext) {
    let mut app = bench(cx);
    let own = app.folder.path().join("Haushalt.kdbx");
    let other = app.folder.path().join("Verein.kdbx");
    let vault = [0x03, 0xD9, 0xA2, 0x9A, 0x67];
    fs::write(&other, vault).expect("written");
    let own_place = "That is the place of the vault’s own file. Choose another name or another \
                     folder.";
    let is_a_vault = "That is a vault, and FerrisPass does not replace it. Choose another name.";
    let cases: [(&Path, Option<&[u8]>, &str); 4] = [
        (&own, Some(&vault), own_place),
        (&own, Some(b"no vault"), own_place),
        (&own, None, own_place),
        (&other, None, is_a_vault),
    ];
    for (place, there, expected) in cases {
        match there {
            Some(bytes) => fs::write(&own, bytes).expect("written"),
            None => drop(fs::remove_file(&own)),
        }
        let heard = press_copy(&mut app, &own);
        panel()
            .expect("the panel")
            .answer(Some(place.to_path_buf()));
        app.cx.run_until_parked();
        let heard = heard.borrow();
        let [Ended::Failed(trouble)] = heard[..] else {
            panic!("it has not failed");
        };
        assert_eq!(trouble.says(), expected);
        assert_eq!(fs::read(&own).ok().as_deref(), there);
        assert_eq!(fs::read(&other).expect("the other vault"), vault);
    }
    assert_eq!(app.on_their_way(), 0);
}

/// The lock ends it like any other file: nothing of it is left.
#[gpui::test]
fn a_lock_ends_a_copy(cx: &mut TestAppContext) {
    let mut app = bench(cx);
    let own = app.folder.path().join("Haushalt.kdbx");
    let heard = press_copy(&mut app, &own);
    let place = app.folder.path().join("Kopie.kdbx");
    panel().expect("the panel").answer(Some(place));
    let is_written = |cx: &mut App| !cx.default_global::<AllOnTheirWay>().writing.is_empty();
    while !app.cx.update(|_, cx| is_written(cx)) {
        assert!(app.cx.executor().tick(), "nobody writes it");
    }
    app.lock();
    app.cx.run_until_parked();
    assert_eq!(*heard.borrow(), [Ended::Stopped]);
    assert_eq!((app.files(), app.on_their_way()), (0, 0));
}

/// A write that goes wrong just before the lock is no trouble any more: nobody
/// can do anything about it, and the lock screen is no place for the words.
#[gpui::test]
fn a_lock_right_after_a_failure_is_a_stop(cx: &mut TestAppContext) {
    let mut app = bench(cx);
    let own = app.folder.path().join("Haushalt.kdbx");
    let place = app.folder.path().join("Gibt es nicht/Kopie.kdbx");
    let mut stopped = 0;
    for ticks in 0..6 {
        let heard = press_copy(&mut app, &own);
        panel().expect("the panel").answer(Some(place.clone()));
        let is_written = |cx: &mut App| !cx.default_global::<AllOnTheirWay>().writing.is_empty();
        while !app.cx.update(|_, cx| is_written(cx)) {
            assert!(app.cx.executor().tick(), "nobody writes it");
        }
        for _ in 0..ticks {
            app.cx.executor().tick();
        }
        let was_told = !heard.borrow().is_empty();
        app.lock();
        app.cx.run_until_parked();
        if !was_told {
            assert_eq!(*heard.borrow(), [Ended::Stopped], "after {ticks}");
            stopped += 1;
        }
    }
    assert!(stopped > 1, "the lock never came in time");
}
