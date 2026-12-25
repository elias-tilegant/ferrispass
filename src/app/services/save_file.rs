//! "Save As…" for a file of an entry: the panel of macOS asks where, and the
//! file is written there.
//!
//! What leaves the vault this way is a copy that the vault no longer protects,
//! and the panel says so. The name in it comes out of the vault and is cleaned
//! first (`name`). Nothing is replaced that macOS has not asked about
//! (`write`).
//!
//! A lock closes the panel and stops what is being written, and so do quitting
//! and another vault on the screen: [`stop_all`] is part of the lock service's
//! wipe. The file itself is let go at once. What was begun on the disk is
//! deleted in the background, since a disk that hangs must not hold up a lock.

mod name;
mod write;

#[cfg(test)]
pub(crate) mod tests;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use async_channel::Sender;
use gpui::{AnyWindowHandle, App, AsyncApp, Global, SharedString, Task};

pub use write::Trouble;
use write::{Leaving, Target};

use crate::keepass::{EntryFile, SaveTrouble};
use crate::tr;

/// How it ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ended {
    Saved(PathBuf),
    /// Somebody cancelled, no panel came up, or a lock came first.
    Stopped,
    Failed(Trouble),
}

impl Trouble {
    /// One sentence for whoever wanted the file.
    pub fn says(self) -> SharedString {
        match self {
            Self::Taken => tr!("save_file.taken"),
            Self::IsAVault => tr!("save_file.is_a_vault"),
            Self::Disk(SaveTrouble::NoRoom) => tr!("save.why.no_room"),
            Self::Disk(SaveTrouble::NotAllowed) => tr!("save.why.not_allowed"),
            Self::Disk(_) => tr!("save.why.not_written"),
        }
    }
}

/// A file on its way out, from the press to the end.
#[derive(Clone)]
struct OnItsWay {
    file: Leaving,
    /// The panel while it asks.
    panel: Rc<RefCell<Option<system::SavePanel>>>,
    /// Hears the place, or nothing.
    place: Sender<Option<Target>>,
}

/// One can still be written while the panel asks about the next.
#[derive(Default)]
struct AllOnTheirWay(Vec<OnItsWay>);

impl Global for AllOnTheirWay {}

/// Asks over `window` where to save `file`, and writes it there. `then` hears
/// how that ended, once.
///
/// The panel comes up a moment later, and only if `window` is in front then:
/// another app can be there by now, and a lock can have come.
pub fn save_as(
    file: EntryFile,
    window: AnyWindowHandle,
    then: impl FnOnce(Ended, &mut App) + 'static,
    cx: &mut App,
) {
    let name = name::file_name(file.name());
    let (place, chosen) = async_channel::bounded(1);
    let this = OnItsWay {
        file: Leaving::new(file),
        panel: Rc::default(),
        place,
    };
    cx.default_global::<AllOnTheirWay>().0.push(this.clone());
    cx.spawn(async move |cx| {
        let target = if this.ask(&name, window, cx) {
            chosen.recv().await.ok().flatten()
        } else {
            None
        };
        this.panel.take();
        let ended = match target {
            Some(target) => this.write(target, cx).await,
            None => Ended::Stopped,
        };
        // Whatever it was, nothing of it waits any longer.
        this.file.stop();
        cx.update(|cx| {
            let all = &mut cx.default_global::<AllOnTheirWay>().0;
            all.retain(|one| !one.file.is_stopped());
            then(ended, cx);
        });
    })
    .detach();
}

impl OnItsWay {
    /// Opens the panel, and says whether it did.
    ///
    /// The app's state is not borrowed while it opens: the panel takes the
    /// window's place in front, and GPUI hears of that at once.
    fn ask(&self, name: &str, window: AnyWindowHandle, cx: &mut AsyncApp) -> bool {
        let window = window.update(cx, |_, window, _| {
            let is_in_front = window.is_window_active();
            is_in_front.then(|| system::window_of(window)).flatten()
        });
        let Some(window) = window.ok().flatten().filter(|_| !self.file.is_stopped()) else {
            return false;
        };
        let place = self.place.clone();
        let panel = system::open(name, &tr!("save_file.message"), &window, move |path| {
            // At this moment macOS has asked about what is there.
            let _ = place.try_send(path.map(Target::chosen));
        });
        let is_open = panel.is_some();
        self.panel.replace(panel);
        is_open
    }

    async fn write(&self, target: Target, cx: &AsyncApp) -> Ended {
        // A lock has taken it away.
        let Some(file) = self.file.take() else {
            return Ended::Stopped;
        };
        let leaving = self.file.clone();
        let written = cx.background_executor().spawn(async move {
            let written = leaving.write(&file, &target);
            (written, target.into_path())
        });
        match written.await {
            (Ok(true), path) => Ended::Saved(path),
            (Ok(false), _) => Ended::Stopped,
            (Err(trouble), _) => Ended::Failed(trouble),
        }
    }
}

/// Closes the panel and stops every file on its way. The task is done once
/// nothing is left of them on the disk; it goes on by itself when dropped with
/// `detach`.
pub(crate) fn stop_all(cx: &mut App) -> Task<()> {
    let all = std::mem::take(&mut cx.default_global::<AllOnTheirWay>().0);
    for one in &all {
        one.file.stop();
        let _ = one.place.try_send(None);
        if let Some(panel) = one.panel.take() {
            // Not in here, where the app's state is borrowed.
            cx.spawn(async move |_| panel.close()).detach();
        }
    }
    let files: Vec<Leaving> = all.into_iter().map(|one| one.file).collect();
    if files.is_empty() {
        return Task::ready(());
    }
    cx.background_executor()
        .spawn(async move { files.iter().for_each(Leaving::clean_up) })
}

#[cfg(all(target_os = "macos", not(test)))]
mod system {
    pub(super) use crate::platform::paper::window_of;
    pub(super) use crate::platform::save_panel::{SavePanel, open};
}

/// No panel comes up in a test.
#[cfg(test)]
pub(crate) mod system {
    use std::cell::RefCell;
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
    }

    /// The panel that is open.
    pub(crate) fn panel() -> Option<SavePanel> {
        let last = LAST.with_borrow(Clone::clone);
        last.filter(|panel| panel.hears.borrow().is_some())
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
        if panel().is_some() {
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
