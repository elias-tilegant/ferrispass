//! The settings the app goes by. They belong to the app and not to a window:
//! the main window, the quick access panel and the menu bar item read the
//! same value, so what the user set counts without a main window too.
//!
//! The rules:
//!
//! 1. settings.json is read once, when the settings are first asked for.
//!    From then on the value in memory counts, also when a write fails.
//! 2. A change is made to the value as it is now ([`SettingsStore::update`]
//!    takes a function, not a value). Nobody hands in settings built from
//!    ones read earlier, which would undo whatever changed in between.
//! 3. The file has one writer, `app::settings::write_newest`. It takes the
//!    newest settings once it has the lock on the file, so writes that
//!    overtake each other leave the newest value behind. It never replaces a
//!    file that is there and cannot be read.
//! 4. Where the window is goes the same way, but is written at once and not
//!    in the background: the app may be about to quit. A change whose write
//!    is still queued goes to disk with it.
//! 5. The app ends with [`SettingsStore::flush`], which writes what is still
//!    queued, however the quit started and before a restart into an update.
//! 6. If the file was there and could not be read, the app runs on the
//!    defaults, and those are not what the user chose. Until the user changes
//!    a setting, only the one field that is due is put into the file, if it
//!    can be read by then.

use std::sync::{Arc, Mutex, PoisonError};

use gpui::{App, AppContext as _, Context, Entity, EventEmitter, Global};

use crate::app::settings::{self, AppSettings, Once, WindowBoundsSetting};

/// The one [`SettingsStore`], see [`SettingsStore::handle`].
struct SharedSettings(Entity<SettingsStore>);

impl Global for SharedSettings {}

pub struct SettingsStore {
    value: AppSettings,
    /// The file was there and could not be read, and the user has not changed
    /// a setting since: `value` is not theirs, see rule 6.
    not_the_users: bool,
    /// The settings the next write takes to disk. `None` when a write has
    /// taken them already.
    unwritten: Arc<Mutex<Option<AppSettings>>>,
}

#[derive(Debug, Clone)]
pub enum SettingsEvent {
    /// The settings were `before` and are what the store says now. The lock
    /// and the main window only look at what holds now, which costs nothing
    /// if theirs is the same. `before` is for a listener whose work has to
    /// wait for a change of its own setting.
    Changed { before: Box<AppSettings> },
    /// A change could not be written to disk, for the reason given. It
    /// applies until the app quits.
    NotSaved { error: String },
}

impl EventEmitter<SettingsEvent> for SettingsStore {}

impl SettingsStore {
    /// The app's settings. Reads them from disk on first use.
    pub fn handle(cx: &mut App) -> Entity<Self> {
        if let Some(shared) = cx.try_global::<SharedSettings>() {
            return shared.0.clone();
        }
        let store = cx.new(|_| Self::from_disk());
        cx.set_global(SharedSettings(store.clone()));
        store
    }

    fn from_disk() -> Self {
        let read = settings::read();
        Self {
            not_the_users: read.is_err(),
            value: read.unwrap_or_default(),
            unwritten: Arc::default(),
        }
    }

    /// The settings for somebody who can only read the app. `None` before
    /// anything has called [`Self::handle`], which the start of the app does.
    pub fn shared(cx: &App) -> Option<&AppSettings> {
        Some(cx.try_global::<SharedSettings>()?.0.read(cx).get())
    }

    /// Whether FerrisPass looks into the cloud without being asked, which
    /// somebody can turn off. Not before the settings were read.
    pub fn looks_by_itself(cx: &App) -> bool {
        Self::shared(cx).is_some_and(|settings| settings.auto_sync_secs_clamped().is_some())
    }

    pub fn get(&self) -> &AppSettings {
        &self.value
    }

    /// Makes `change` to the settings and writes them in the background. If
    /// that fails, [`SettingsEvent::NotSaved`] says why.
    pub fn update(&mut self, change: impl FnOnce(&mut AppSettings), cx: &mut Context<Self>) {
        if !self.change(change, cx) {
            return;
        }
        #[cfg(test)]
        if cx.has_global::<MemoryOnly>() {
            return;
        }
        self.not_the_users = false;
        self.put_up_for_writing();
        let unwritten = self.unwritten.clone();
        let write = cx.background_spawn(async move { settings::write_newest(&unwritten) });
        cx.spawn(async move |this, cx| {
            if let Err(error) = write.await {
                let error = error.to_string();
                let _ = this.update(cx, |_, cx| cx.emit(SettingsEvent::NotSaved { error }));
            }
        })
        .detach();
    }

    /// Stores where the main window is, for the next launch.
    ///
    /// The one write that says nothing when it fails: nobody asked for it,
    /// and the cost is that the window opens where it did last time.
    pub fn remember_window(&mut self, bounds: WindowBoundsSetting, cx: &mut Context<Self>) {
        let moved =
            bounds.is_usable() && self.change(|settings| settings.window = Some(bounds), cx);
        if moved && self.not_the_users {
            let _ = settings::remember_window(bounds);
            return;
        }
        if moved {
            self.put_up_for_writing();
        }
        let _ = settings::write_newest(&self.unwritten);
    }

    /// Writes a change that is not on disk yet, for an app about to end: the
    /// task that would write it may not run again. A write under way is waited
    /// for, and one that failed is tried once more. Nobody is told if this
    /// one fails.
    pub(crate) fn flush(cx: &App) {
        if let Some(shared) = cx.try_global::<SharedSettings>() {
            let _ = settings::write_newest(&shared.0.read(cx).unwritten);
        }
    }

    /// Notes that the reminder about the hidden menu bar item was shown.
    pub fn note_notch_hint_shown(&mut self, cx: &mut Context<Self>) {
        self.note(Once::NotchHint, cx);
    }

    /// Notes that the user has a favorite now. `true` if it is the first one
    /// on this Mac.
    pub fn note_first_star(&mut self, cx: &mut Context<Self>) -> bool {
        self.note(Once::FirstStar, cx)
    }

    /// Notes what does not happen a second time, and says whether it was the
    /// first time. It stays that way in this session even if the write fails.
    /// That write touches the one field only and leaves a damaged file as it
    /// is.
    fn note(&mut self, once: Once, cx: &mut Context<Self>) -> bool {
        let first = self.change(|settings| once.note(settings), cx);
        if first {
            cx.background_spawn(async move {
                let _ = settings::remember_once(once);
            })
            .detach();
        }
        first
    }

    /// Changes the value in memory and says so. Returns `false` if it is
    /// what it was.
    fn change(&mut self, change: impl FnOnce(&mut AppSettings), cx: &mut Context<Self>) -> bool {
        let before = Box::new(self.value.clone());
        change(&mut self.value);
        if self.value == *before {
            return false;
        }
        if self.value.confirmed_kdf_costs != before.confirmed_kdf_costs {
            crate::keepass::limits::set_confirmed_kdf_costs(&self.value.confirmed_kdf_costs);
        }
        cx.emit(SettingsEvent::Changed { before });
        cx.notify();
        true
    }

    fn put_up_for_writing(&self) {
        *self
            .unwritten
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(self.value.clone());
    }
}

/// From here on the settings of this test are the defaults and never reach
/// the file, which tests that run side by side share.
#[cfg(test)]
pub(crate) fn keep_in_memory(cx: &mut App) {
    let store = cx.new(|_| SettingsStore {
        value: AppSettings::default(),
        not_the_users: false,
        unwritten: Arc::default(),
    });
    cx.set_global(SharedSettings(store));
    cx.set_global(MemoryOnly);
}

#[cfg(test)]
struct MemoryOnly;

#[cfg(test)]
impl Global for MemoryOnly {}

/// Changes the settings in memory and writes nothing, for tests: those that
/// run side by side share the file.
#[cfg(test)]
pub(crate) fn change_in_memory(cx: &mut App, change: impl FnOnce(&mut AppSettings)) {
    SettingsStore::handle(cx).update(cx, |store, cx| {
        store.change(change, cx);
    });
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui::TestAppContext;

    use super::*;
    use crate::ui::windows::panel::tests::run_in_own_home;

    const PLACE: WindowBoundsSetting = WindowBoundsSetting {
        x: 120.0,
        y: 80.0,
        width: 1000.0,
        height: 700.0,
    };
    const ELSEWHERE: WindowBoundsSetting = WindowBoundsSetting { x: 300.0, ..PLACE };

    /// The store writes to disk when it is told where the window is, and the
    /// change made just before is still queued then. Neither may undo the
    /// other, in either order: a write takes the newest settings, not those
    /// it was queued with, and the window's place is a change to the same
    /// settings, not to a copy read from the file.
    #[gpui::test]
    fn a_queued_change_and_the_windows_place_are_both_kept(cx: &mut TestAppContext) {
        if !run_in_own_home(
            module_path!(),
            "a_queued_change_and_the_windows_place_are_both_kept",
        ) {
            return;
        }
        let store = cx.update(SettingsStore::handle);

        store.update(cx, |store, cx| {
            store.update(|settings| settings.auto_lock_secs = Some(73), cx);
            store.remember_window(PLACE, cx);
        });
        // The queued write has not run. The app could quit now.
        let saved = settings::load();
        assert_eq!(saved.window, Some(PLACE));
        assert_eq!(saved.auto_lock_secs, Some(73), "the change is not on disk");
        cx.run_until_parked();
        assert_eq!(settings::load(), saved, "the queued write changed the file");

        store.update(cx, |store, cx| {
            store.update(|settings| settings.clipboard_clear_secs = Some(17), cx);
            store.remember_window(ELSEWHERE, cx);
            store.update(|settings| settings.launch_cleanup_secs = 45, cx);
        });
        cx.run_until_parked();
        let saved = settings::load();
        assert_eq!(saved.window, Some(ELSEWHERE));
        assert_eq!(saved.auto_lock_secs, Some(73));
        assert_eq!(saved.clipboard_clear_secs, Some(17));
        assert_eq!(saved.launch_cleanup_secs, 45);
        store.read_with(cx, |store, _| assert_eq!(*store.get(), saved));
    }

    /// Who listens learns what the settings were before. Setting a value
    /// that is there already says and writes nothing.
    #[gpui::test]
    fn a_change_says_what_it_replaced(cx: &mut TestAppContext) {
        if !run_in_own_home(module_path!(), "a_change_says_what_it_replaced") {
            return;
        }
        let store = cx.update(SettingsStore::handle);
        let heard = Rc::new(RefCell::new(Vec::new()));
        cx.update(|cx| {
            let heard = heard.clone();
            cx.subscribe(&store, move |store, event: &SettingsEvent, cx| {
                if let SettingsEvent::Changed { before } = event {
                    let now = store.read(cx).get().auto_lock_secs;
                    heard.borrow_mut().push((before.auto_lock_secs, now));
                }
            })
            .detach();
        });

        store.update(cx, |store, cx| {
            store.update(|settings| settings.auto_lock_secs = Some(73), cx)
        });
        cx.run_until_parked();
        store.update(cx, |store, cx| {
            store.update(|settings| settings.auto_lock_secs = Some(73), cx)
        });
        cx.run_until_parked();
        assert_eq!(*heard.borrow(), [(Some(240), Some(73))]);
    }

    /// A write that fails is reported, the change stays in effect, and it
    /// reaches the disk when the app next writes, at the latest on quitting.
    #[gpui::test]
    fn a_change_that_was_not_written_goes_with_the_next_one(cx: &mut TestAppContext) {
        if !run_in_own_home(
            module_path!(),
            "a_change_that_was_not_written_goes_with_the_next_one",
        ) {
            return;
        }
        let store = cx.update(SettingsStore::handle);
        let failures = Rc::new(RefCell::new(0));
        cx.update(|cx| {
            let failures = failures.clone();
            cx.subscribe(&store, move |_, event: &SettingsEvent, _| {
                if matches!(event, SettingsEvent::NotSaved { .. }) {
                    *failures.borrow_mut() += 1;
                }
            })
            .detach();
        });
        store.update(cx, |store, cx| store.remember_window(PLACE, cx));
        // A folder where the temporary file goes.
        let in_the_way = crate::sync::config::app_support_dir()
            .unwrap()
            .join("settings.json.tmp");
        std::fs::create_dir_all(&in_the_way).unwrap();

        store.update(cx, |store, cx| {
            store.update(|settings| settings.auto_lock_secs = Some(73), cx)
        });
        cx.run_until_parked();
        assert_eq!(*failures.borrow(), 1);
        store.read_with(cx, |store, _| {
            assert_eq!(store.get().auto_lock_secs, Some(73));
        });

        std::fs::remove_dir(&in_the_way).unwrap();
        // The window is where it was, so only the change is left to write.
        store.update(cx, |store, cx| store.remember_window(PLACE, cx));
        let saved = settings::load();
        assert_eq!(saved.window, Some(PLACE));
        assert_eq!(saved.auto_lock_secs, Some(73));
    }

    /// The user's own file, with a short auto-lock.
    fn the_users_file() -> Vec<u8> {
        serde_json::to_vec(&AppSettings {
            auto_lock_secs: Some(73),
            clipboard_clear_secs: Some(17),
            ..AppSettings::default()
        })
        .unwrap()
    }

    fn settings_file() -> std::path::PathBuf {
        let folder = crate::sync::config::app_support_dir().unwrap();
        std::fs::create_dir_all(&folder).unwrap();
        folder.join("settings.json")
    }

    /// A file that is there and cannot be read holds settings nobody has seen.
    /// The app runs on the defaults then, and neither the window's place nor
    /// the reminder nor a change by the user may put those in its place.
    #[gpui::test]
    fn a_file_that_cannot_be_read_is_not_replaced(cx: &mut TestAppContext) {
        if !run_in_own_home(module_path!(), "a_file_that_cannot_be_read_is_not_replaced") {
            return;
        }
        let file = settings_file();
        // Not UTF-8, in a field the app does not know.
        let mut damaged = the_users_file();
        damaged.pop();
        damaged.extend(b",\"note\":\"\xff\"}");
        std::fs::write(&file, &damaged).unwrap();

        for reminder_shown in [false, true] {
            let store = cx.new(|_| SettingsStore::from_disk());
            let failures = Rc::new(RefCell::new(0));
            cx.update(|cx| {
                let failures = failures.clone();
                cx.subscribe(&store, move |_, event: &SettingsEvent, _| {
                    if matches!(event, SettingsEvent::NotSaved { .. }) {
                        *failures.borrow_mut() += 1;
                    }
                })
                .detach();
            });
            store.update(cx, |store, cx| {
                if reminder_shown {
                    store.note_notch_hint_shown(cx);
                }
                store.remember_window(PLACE, cx);
            });
            cx.run_until_parked();
            assert_eq!(std::fs::read(&file).unwrap(), damaged);

            store.update(cx, |store, cx| {
                store.update(|settings| settings.auto_lock_secs = Some(60), cx);
            });
            cx.run_until_parked();
            assert_eq!(*failures.borrow(), 1, "the user has to be told");
            store.update(cx, |store, cx| store.remember_window(ELSEWHERE, cx));
            assert_eq!(std::fs::read(&file).unwrap(), damaged);
        }
    }

    /// The same file, readable again before the app writes for the first
    /// time: the window's place joins what the user had chosen.
    #[gpui::test]
    fn a_file_that_can_be_read_again_keeps_the_users_settings(cx: &mut TestAppContext) {
        if !run_in_own_home(
            module_path!(),
            "a_file_that_can_be_read_again_keeps_the_users_settings",
        ) {
            return;
        }
        let file = settings_file();
        // A folder in its place fails to read for every user, root too.
        std::fs::create_dir(&file).unwrap();
        let store = cx.new(|_| SettingsStore::from_disk());
        std::fs::remove_dir(&file).unwrap();
        std::fs::write(&file, the_users_file()).unwrap();

        store.update(cx, |store, cx| store.remember_window(PLACE, cx));
        let saved = settings::load();
        assert_eq!(saved.window, Some(PLACE));
        assert_eq!(saved.auto_lock_secs, Some(73));
        assert_eq!(saved.clipboard_clear_secs, Some(17));

        // From a change by the user on, what they see is what is stored.
        store.update(cx, |store, cx| {
            store.update(|settings| settings.auto_lock_secs = Some(60), cx);
            store.remember_window(ELSEWHERE, cx);
        });
        cx.run_until_parked();
        let saved = settings::load();
        store.read_with(cx, |store, _| assert_eq!(*store.get(), saved));
        assert_eq!(saved.window, Some(ELSEWHERE));
        assert_eq!(saved.auto_lock_secs, Some(60));
    }
}
