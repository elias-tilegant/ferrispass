//! "Save As…" for a file of an entry, and "Save an encrypted copy…" for a whole
//! vault: the panel of macOS asks where, and the file is written there.
//!
//! A file of an entry that leaves the vault this way is a copy that the vault
//! no longer protects, and the panel says so. A copy of a vault is encrypted
//! like the vault itself, before the first byte of it is on a disk. The name in
//! the panel comes out of the vault and is cleaned first (`name`). Nothing is
//! replaced that macOS has not asked about, and never a vault (`write`).
//!
//! A lock closes the panel and stops what is being written, and so do quitting
//! and another vault on the screen: [`stop_all`] is part of the lock service's
//! wipe. The file itself is let go at once. What was begun on the disk is
//! deleted in the background, since a disk that hangs must not hold up a lock.
//! A lock that asks about an unsaved entry first closes only the panel
//! ([`stop_asking`]).

mod name;
mod write;

#[cfg(test)]
pub(crate) mod tests;

use std::path::{Path, PathBuf};

use async_channel::Sender;
use chrono::NaiveDate;
use gpui::{AnyWindowHandle, App, AsyncApp, Global, SharedString, Task};

use write::{Leaving, Target, What};
pub use write::{Trouble, Written};

use crate::keepass::{EntryFile, SaveTrouble, VaultCopy};
use crate::tr;

/// What whoever wanted the file hears of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Somebody has chosen a place, and the file is being written there.
    Writes,
    /// The last step.
    Ended(Ended),
}

/// How it ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ended {
    /// Where it is, and what it looks like there. `None` if the disk does not
    /// say so any more.
    Saved(PathBuf, Option<Written>),
    /// Somebody cancelled, a lock came first, or the panel asks about another
    /// file.
    Stopped,
    Failed(Trouble),
}

impl Trouble {
    /// One sentence for whoever wanted the file.
    pub fn says(self) -> SharedString {
        match self {
            Self::Taken => tr!("save_file.taken"),
            Self::IsAVault => tr!("save_file.is_a_vault"),
            Self::CannotLook => tr!("save_file.cannot_look"),
            Self::OwnPlace => tr!("save_file.own_place"),
            Self::NoPanel => tr!("save_file.no_panel"),
            Self::Disk(SaveTrouble::NoRoom) => tr!("save.why.no_room"),
            Self::Disk(SaveTrouble::NotAllowed) => tr!("save.why.not_allowed"),
            Self::Disk(SaveTrouble::TooLarge) => tr!("save.why.too_large", limit = "250 MB"),
            Self::Disk(SaveTrouble::TooMuch) => tr!("save.why.too_much"),
            Self::Disk(SaveTrouble::OldFormat) => tr!("save.why.old_format"),
            Self::Disk(_) => tr!("save.why.not_written"),
        }
    }
}

/// The panel, from the press until somebody has answered it.
struct Asking {
    file: Leaving,
    /// Once it is open.
    panel: Option<system::SavePanel>,
    /// Hears the place, or nothing.
    place: Sender<Option<PathBuf>>,
}

/// The files on their way out of the vault.
#[derive(Default)]
struct AllOnTheirWay {
    /// There is one panel in the whole app.
    asking: Option<Asking>,
    /// One can still be written while the panel asks about the next.
    writing: Vec<Leaving>,
}

impl Global for AllOnTheirWay {}

/// Whether the panel asks about a file, or comes up in a moment. No other one
/// can be saved then.
pub fn asks(cx: &App) -> bool {
    let all = cx.try_global::<AllOnTheirWay>();
    all.is_some_and(|all| all.asking.is_some())
}

/// Asks over `window` where to save `file`, and writes it there. `hears` gets
/// each [`Step`] of that once. While the panel asks about another file nothing
/// comes up.
///
/// The panel opens a moment later, and only if `window` is in front then:
/// another app can be there by now, and a lock can have come. Without a lock
/// it is [`Trouble::NoPanel`] that no panel came up.
pub fn save_as(
    file: EntryFile,
    window: AnyWindowHandle,
    hears: impl FnMut(Step, &mut App) + 'static,
    cx: &mut App,
) {
    let in_the_panel = InThePanel {
        name: name::file_name(file.name()),
        message: tr!("save_file.message"),
    };
    begin(file.into(), in_the_panel, window, hears, cx);
}

/// The same for a copy of the vault whose file is at `own`. The panel suggests
/// the name of that file with `today` behind it, and `message` says what opens
/// the copy. The copy goes anywhere but there, and takes the place of no other
/// vault.
pub fn save_a_copy(
    copy: VaultCopy,
    own: &Path,
    message: SharedString,
    today: NaiveDate,
    window: AnyWindowHandle,
    hears: impl FnMut(Step, &mut App) + 'static,
    cx: &mut App,
) {
    let vault = own.file_stem().unwrap_or_default().to_string_lossy();
    let in_the_panel = InThePanel {
        name: name::file_name(&format!("{vault} {today}.kdbx")),
        message,
    };
    let what = What::Vault {
        copy: Box::new(copy),
        own: own.to_path_buf(),
    };
    begin(what, in_the_panel, window, hears, cx);
}

/// What stands in the panel of macOS.
struct InThePanel {
    name: String,
    message: SharedString,
}

fn begin(
    what: What,
    in_the_panel: InThePanel,
    window: AnyWindowHandle,
    mut hears: impl FnMut(Step, &mut App) + 'static,
    cx: &mut App,
) {
    let all = cx.default_global::<AllOnTheirWay>();
    if all.asking.is_some() {
        cx.defer(move |cx| hears(Step::Ended(Ended::Stopped), cx));
        return;
    }
    let file = Leaving::new(what);
    let (place, chosen) = async_channel::bounded(1);
    all.asking = Some(Asking {
        file: file.clone(),
        panel: None,
        place: place.clone(),
    });
    cx.spawn(async move |cx| {
        let place = match ask(&file, &in_the_panel, window, place, cx) {
            Ok(()) => chosen.recv().await.ok().flatten().ok_or(Ended::Stopped),
            Err(ended) => Err(ended),
        };
        cx.update(|cx| {
            let all = cx.default_global::<AllOnTheirWay>();
            all.asking.take_if(|asking| asking.file.is(&file));
            if place.is_ok() && !file.is_stopped() {
                all.writing.push(file.clone());
                hears(Step::Writes, cx);
            }
        });
        let ended = match place {
            Ok(place) => write_to(&file, place, cx).await,
            Err(ended) => ended,
        };
        let ended = match ended {
            // The stop came later than the trouble, and before anybody has
            // heard of that.
            Ended::Failed(_) if file.is_stopped() => Ended::Stopped,
            ended => ended,
        };
        // Whatever it was, nothing of it waits any longer.
        file.stop();
        cx.update(|cx| {
            let all = cx.default_global::<AllOnTheirWay>();
            all.writing.retain(|one| !one.is(&file));
            hears(Step::Ended(ended), cx);
        });
    })
    .detach();
}

/// Opens the panel, or says how it ended without one.
///
/// The app's state is not borrowed while it opens: the panel takes the
/// window's place in front, and GPUI hears of that at once.
fn ask(
    file: &Leaving,
    in_the_panel: &InThePanel,
    window: AnyWindowHandle,
    place: Sender<Option<PathBuf>>,
    cx: &mut AsyncApp,
) -> Result<(), Ended> {
    if file.is_stopped() {
        return Err(Ended::Stopped);
    }
    let window = window.update(cx, |_, window, _| {
        let is_in_front = window.is_window_active();
        is_in_front.then(|| system::window_of(window)).flatten()
    });
    let Some(window) = window.ok().flatten() else {
        return Err(Ended::Failed(Trouble::NoPanel));
    };
    let InThePanel { name, message } = in_the_panel;
    let panel = system::open(name, message, &window, move |path| {
        let _ = place.try_send(path);
    });
    // A lock can come while macOS opens it.
    if file.is_stopped() {
        if let Some(panel) = panel {
            panel.close();
        }
        return Err(Ended::Stopped);
    }
    let Some(panel) = panel else {
        return Err(Ended::Failed(Trouble::NoPanel));
    };
    cx.update(|cx| {
        if let Some(asking) = &mut cx.default_global::<AllOnTheirWay>().asking {
            asking.panel = Some(panel);
        }
    });
    Ok(())
}

async fn write_to(file: &Leaving, place: PathBuf, cx: &AsyncApp) -> Ended {
    let file = file.clone();
    let written = cx.background_executor().spawn(async move {
        // First of all, because macOS has asked about what is there now.
        let target = Target::chosen(place);
        let written = file.write(&target);
        let place = target.into_path();
        match written {
            Ok(true) => {
                let looks = Written::now_at(&place);
                Ended::Saved(place, looks)
            }
            Ok(false) => Ended::Stopped,
            Err(trouble) => Ended::Failed(trouble),
        }
    });
    written.await
}

/// Closes the panel. What is being written goes on. For a lock that waits for
/// an answer about an unsaved entry, which is behind the panel.
pub(crate) fn stop_asking(cx: &mut App) {
    let Some(asking) = cx.default_global::<AllOnTheirWay>().asking.take() else {
        return;
    };
    asking.file.stop();
    let _ = asking.place.try_send(None);
    if let Some(panel) = asking.panel {
        // Not in here, where the app's state is borrowed.
        cx.spawn(async move |_| panel.close()).detach();
    }
}

/// Closes the panel and stops every file on its way. The task is done once
/// nothing is left of them on the disk; it goes on by itself when dropped with
/// `detach`.
pub(crate) fn stop_all(cx: &mut App) -> Task<()> {
    stop_asking(cx);
    let files = std::mem::take(&mut cx.default_global::<AllOnTheirWay>().writing);
    if files.is_empty() {
        return Task::ready(());
    }
    files.iter().for_each(Leaving::stop);
    // Each by itself: a disk that hangs must not cost the others the moment
    // that quitting gives them.
    let disks = cx.background_executor();
    let all: Vec<_> = files
        .into_iter()
        .map(|file| disks.spawn(async move { file.clean_up() }))
        .collect();
    disks.spawn(async move {
        for one in all {
            one.await;
        }
    })
}

#[cfg(all(target_os = "macos", not(test)))]
mod system {
    pub(super) use crate::platform::paper::window_of;
    pub(super) use crate::platform::save_panel::{SavePanel, open};
}

/// No panel comes up in a test.
#[cfg(test)]
pub(crate) mod system {
    use std::cell::{Cell, RefCell};
    use std::path::PathBuf;
    use std::rc::Rc;

    use gpui::{AnyWindowHandle, Window};

    type Hears = Box<dyn FnOnce(Option<PathBuf>)>;

    /// A panel that has come up, and what stood in it.
    #[derive(Clone)]
    pub(crate) struct SavePanel {
        pub name: String,
        pub message: String,
        hears: Rc<RefCell<Option<Hears>>>,
    }

    thread_local! {
        static LAST: RefCell<Option<SavePanel>> = const { RefCell::new(None) };
        static MEANWHILE: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
        static REFUSES: Cell<bool> = const { Cell::new(false) };
    }

    /// macOS does not open the next panel, as when the window has another sheet.
    pub(crate) fn the_next_does_not_open() {
        REFUSES.set(true);
    }

    /// The panel that is open.
    pub(crate) fn panel() -> Option<SavePanel> {
        let last = LAST.with_borrow(Clone::clone);
        last.filter(|panel| panel.hears.borrow().is_some())
    }

    /// Whether one has ever come up, also if it has closed again.
    pub(crate) fn one_came_up() -> bool {
        LAST.with_borrow(Option::is_some)
    }

    /// Does `this` while the next panel opens. macOS tells the app then that
    /// its window is no longer in front.
    pub(crate) fn while_it_opens(this: impl FnOnce() + 'static) {
        MEANWHILE.set(Some(Box::new(this)));
    }

    impl SavePanel {
        /// Somebody presses "Save" or "Cancel".
        pub(crate) fn answer(&self, place: Option<PathBuf>) {
            let hears = self.hears.take().expect("the panel is open");
            hears(place);
        }

        pub(super) fn close(&self) {
            if let Some(hears) = self.hears.take() {
                hears(None);
            }
        }
    }

    pub(super) fn window_of(window: &Window) -> Option<AnyWindowHandle> {
        Some(window.window_handle())
    }

    pub(super) fn open(
        name: &str,
        message: &str,
        _: &AnyWindowHandle,
        ended: impl FnOnce(Option<PathBuf>) + 'static,
    ) -> Option<SavePanel> {
        assert!(panel().is_none(), "a second panel comes up");
        if let Some(this) = MEANWHILE.take() {
            this();
        }
        if REFUSES.take() {
            return None;
        }
        let opened = SavePanel {
            name: name.to_owned(),
            message: message.to_owned(),
            hears: Rc::new(RefCell::new(Some(Box::new(ended)))),
        };
        LAST.set(Some(opened.clone()));
        Some(opened)
    }
}

#[cfg(all(not(target_os = "macos"), not(test)))]
mod system {
    use std::path::PathBuf;

    pub(super) struct SavePanel;

    impl SavePanel {
        pub(super) fn close(&self) {}
    }

    pub(super) fn window_of(_: &gpui::Window) -> Option<()> {
        None
    }

    pub(super) fn open(
        _: &str,
        _: &str,
        (): &(),
        _: impl FnOnce(Option<PathBuf>) + 'static,
    ) -> Option<SavePanel> {
        None
    }
}
