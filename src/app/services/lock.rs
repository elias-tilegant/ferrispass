//! Locks the vaults, with or without a window: when the user says so, when
//! nobody has used the app or the Mac for the time the settings give, and
//! when the Mac sleeps, locks its screen or changes users.
//!
//! The rules:
//!
//! 1. [`lock_all`] is the one way to lock. It does its work itself and at
//!    once, on the state and the services, and leaves nothing to an observer
//!    of a window: a window that closes in the same update never hears of the
//!    lock.
//! 2. The order is fixed: secure event input, a shortcut field that listens
//!    in the settings, the Auto-Type token, the quick access panel, the vaults
//!    (set aside while a save is open), our copy on the clipboard, the launch
//!    files, a file of an entry on its way to a disk, and then the views, which
//!    hear [`Locked`] once all of that is done.
//! 3. [`wipe`] is the one place that clears the clipboard and the launch
//!    files and stops such a file. A lock ends in it, and so do quitting,
//!    however the quit started, and any other change of the open vault, which
//!    this service sees by itself.
//!    `a_lock_and_its_wipe_have_one_place` in `tests/architecture.rs` holds
//!    who may call what.
//! 4. A view clears what is its own and nothing else.
//! 5. The idle check runs while a vault is unlocked, or a master password is
//!    on the pages of the first start or typed on the unlock screen, and one of
//!    the two idle times is set.
//!    When it is due says `activity::lock_is_due_with`, and nobody else.
//!    The watch on the session runs while there is anything a lock takes away,
//!    which includes a password typed on the unlock screen and an unlock under
//!    way: a vault must not open behind a locked screen. Both end with the lock
//!    and start again with the next vault.

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use gpui::{App, AppContext as _, Context, Entity, EventEmitter, Global, Subscription, Task};

use super::settings::{SettingsEvent, SettingsStore};
use super::{activity, clipboard, launches, save_file, save_retry, shortcuts};
#[cfg(target_os = "macos")]
use crate::app::VaultStatus;
use crate::app::state::About;
use crate::app::{AppState, actions};
use crate::platform::{last_picture, secure_input, system_idle};
#[cfg(target_os = "macos")]
use crate::session_lock::{SessionLockEvent, SessionLockMonitor};
use crate::ui::windows::{hud, panel};

/// How often the idle check looks at the clocks. Coarser than the usual
/// idle times, so the lock comes at most this much late.
pub(crate) const IDLE_CHECK_SECS: u64 = 5;

/// From the start of an unlock on, how long a wake-up report from macOS locks
/// nothing. Such reports trail in seconds after the user is back.
#[cfg(target_os = "macos")]
const POST_UNLOCK_GRACE: Duration = Duration::from_secs(5);

/// Why the vaults are locked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockReason {
    /// The lock button in the main window.
    Click,
    /// Cmd+L in the main window.
    Key,
    /// Lock everything in the menu of the app, the Dock or the menu bar item,
    /// or in the quick access panel. Cmd+L in any other window too.
    Menu,
    /// Closing the main window, which hides it.
    WindowClosed,
    /// Escape on the unlock screen with no other vault to go back to.
    UnlockCancelled,
    /// Nobody used the app, or the Mac, for the time the settings give.
    Idle,
    /// The Mac sleeps, its screen is locked, or another user is in front.
    Session,
}

impl LockReason {
    /// Nobody was asked. Such a lock doesn't wait for an answer about an
    /// unsaved entry, which would turn it off for anyone who left the editor
    /// open. The idle time can end later for one, and has its own end then.
    fn is_automatic(self) -> bool {
        matches!(self, Self::Idle | Self::Session)
    }

    /// The main window's view locks from inside its own update. It can't be
    /// asked anything then, and has looked at what it needs itself.
    fn is_from_the_view(self) -> bool {
        matches!(self, Self::Click | Self::Key | Self::UnlockCancelled)
    }
}

/// Everything is locked and wiped. For the views, which now clear what is
/// their own. They hear this before the state tells them that it changed.
#[derive(Clone, Copy, Debug)]
pub struct Locked {
    pub reason: LockReason,
    /// The lock threw away an entry the user had not saved.
    pub lost_draft: bool,
}

/// Somebody locks everything, and the main window asks about an entry that is
/// not saved before it does. For the windows beside it: what is typed or to be
/// read there does not wait for the answer.
#[derive(Clone, Copy, Debug)]
pub struct LockWaits;

struct SharedLock(Entity<LockService>);

impl Global for SharedLock {}

pub struct LockService {
    state: Entity<AppState>,
    /// How often somebody or something wanted everything locked.
    locks: u64,
    /// The vault on screen and whether it was open, when last looked.
    vault_seen: (Option<PathBuf>, bool),
    idle_check: Option<Task<()>>,
    /// What the clocks said when they were last looked at, the start of the
    /// check included.
    last_check: Option<activity::Check>,
    #[cfg(target_os = "macos")]
    session_watch: Option<SessionWatch>,
    _subscriptions: [Subscription; 3],
}

/// The registration with macOS and the task that listens to it. Dropping it
/// ends both.
#[cfg(target_os = "macos")]
struct SessionWatch {
    _monitor: SessionLockMonitor,
    _task: Task<()>,
}

impl EventEmitter<Locked> for LockService {}
impl EventEmitter<LockWaits> for LockService {}

/// The app's lock service for `state`. The first call starts it.
pub fn install(state: &Entity<AppState>, cx: &mut App) -> Entity<LockService> {
    if let Some(shared) = cx.try_global::<SharedLock>()
        && shared.0.read(cx).state == *state
    {
        return shared.0.clone();
    }
    let service = cx.new(|cx| LockService::new(state.clone(), cx));
    cx.set_global(SharedLock(service.clone()));
    service
}

/// Locks every vault and wipes what is secret, for `reason`. Not from inside
/// an update of the state, the panel's window or, unless the reason is one of
/// its own, the main window's view.
pub fn lock_all(reason: LockReason, cx: &mut App) {
    let Some(service) = cx.try_global::<SharedLock>().map(|shared| shared.0.clone()) else {
        return;
    };
    let state = service.read(cx).state.clone();
    // While the vault is still there: which one is on the screen, and whether
    // an entry is unsaved, can't be told any more afterwards.
    let unsaved = !reason.is_from_the_view()
        && crate::app::with_shared_shell(cx, |shell, cx| shell.before_lock(cx)) == Some(true);
    let lost_draft = reason.is_automatic() && unsaved;

    secure_input::release_all(cx);
    // It takes every key of its window, and the next ones are the password.
    shortcuts::cancel(cx);
    state.update(cx, |state, _| state.rotate_auto_type_context());
    panel::close_and_forget(cx);
    hud::close(cx);
    // Queued before the state's own change, so that is the order in which
    // the views hear of the two. Both wait for the end of this update.
    service.update(cx, |service, cx| {
        service.locks += 1;
        cx.emit(Locked { reason, lost_draft });
    });
    state.update(cx, |state, cx| {
        let _ = state.lock_vault(cx);
    });
    wipe(cx);
    // With no vault open a window can still have shown something.
    last_picture::renew(cx);
}

/// Instead of [`lock_all`], while the main window asks. Every way to a lock
/// that somebody chooses has to come here then. It counts already: what is
/// about to open must not come up over the question.
pub(crate) fn lock_waits(cx: &mut App) {
    if let Some(service) = cx.try_global::<SharedLock>().map(|shared| shared.0.clone()) {
        service.update(cx, |service, cx| {
            service.locks += 1;
            cx.emit(LockWaits);
        });
    }
    last_picture::renew(cx);
    // The question is in the main window, behind that panel.
    save_file::stop_asking(cx);
}

/// How often somebody or something wanted everything locked. Whoever opens
/// something a moment later finds out by it that a lock came in between.
pub(crate) fn locks(cx: &App) -> u64 {
    cx.try_global::<SharedLock>()
        .map_or(0, |shared| shared.0.read(cx).locks)
}

/// Clears our copy on the clipboard, if it is still the newest thing there,
/// deletes the launch files and stops the files of entries that are being
/// saved to a disk.
pub(crate) fn wipe(cx: &mut App) {
    clipboard::clear_owned(cx);
    launches::delete_all(cx);
    save_file::stop_all(cx).detach();
}

/// Locks if nobody has used the app or the Mac for longer than the settings
/// allow, and returns whether it did. The idle check comes here on every
/// tick, and the menu bar item before a click or a command, since an open
/// menu can hold up the tick. The click itself hides how long nobody was
/// there, so what the clocks said at the last look counts as well.
pub(crate) fn lock_if_overdue(cx: &mut App) -> bool {
    let Some(service) = cx.try_global::<SharedLock>().map(|shared| shared.0.clone()) else {
        return false;
    };
    if !service.read(cx).state.read(cx).locks_when_idle() {
        return false;
    }
    let check = look_at_the_clocks(cx);
    let before = service.update(cx, |service, _| service.last_check.replace(check));
    let check = before.map_or(check, |before| check.after(&before));
    if !is_overdue(check, cx) {
        return false;
    }
    lock_all(LockReason::Idle, cx);
    true
}

#[cfg(test)]
pub(crate) fn idle_check_runs(cx: &App) -> bool {
    cx.try_global::<SharedLock>()
        .is_some_and(|shared| shared.0.read(cx).idle_check.is_some())
}

/// As if a menu had held up the checks for so long.
#[cfg(test)]
pub(crate) fn hold_up_the_checks(time: Duration, cx: &mut App) {
    let service = cx.global::<SharedLock>().0.clone();
    service.update(cx, |service, _| {
        let last = service.last_check.expect("the check runs");
        service.last_check = Some(last.earlier(time));
    });
}

/// The clocks against the settings. With the Mac idle time set, the Mac's
/// clock counts against that, or the app's own clock when macOS cannot say.
/// Without it the Mac's clock counts only beside the app's, for an entry with
/// changes that this lock would throw away.
fn is_overdue(check: activity::Check, cx: &mut App) -> bool {
    let (app_threshold, mac_threshold) = idle_times(cx);
    let cx: &App = cx;
    activity::lock_is_due_with(
        check.app_idle,
        check.mac_idle,
        || crate::app::read_shared_shell(cx, |shell| shell.loses_at_a_lock(cx)) == Some(true),
        app_threshold,
        mac_threshold,
    )
}

/// The Mac's clock is read each time, also while it does not count: a later
/// check may need to know what it said.
fn look_at_the_clocks(cx: &App) -> activity::Check {
    let steady = cx.background_executor().now();
    activity::Check::new(SystemTime::now(), steady, system_idle::idle_for(cx))
}

/// The app's and the Mac's idle time from the settings, `None` for off.
fn idle_times(cx: &mut App) -> (Option<Duration>, Option<Duration>) {
    let settings = SettingsStore::handle(cx).read(cx).get();
    (
        settings.auto_lock_secs.map(Duration::from_secs),
        settings.mac_idle_lock_secs.map(Duration::from_secs),
    )
}

impl LockService {
    fn new(state: Entity<AppState>, cx: &mut Context<Self>) -> Self {
        let settings = SettingsStore::handle(cx);
        let mut service = Self {
            locks: 0,
            vault_seen: state.read(cx).vault_on_screen(),
            idle_check: None,
            last_check: None,
            #[cfg(target_os = "macos")]
            session_watch: None,
            _subscriptions: [
                cx.observe(&state, Self::state_changed),
                cx.subscribe(&settings, |service, _, event: &SettingsEvent, cx| {
                    if matches!(event, SettingsEvent::Changed { .. }) {
                        service.sync_idle_check(cx);
                    }
                }),
                // The Quit command wipes before it asks the platform to quit.
                // Quit in the Dock, logging out and shutting down come here
                // alone, and the tasks that own the launch files end with the
                // process, so the files would stay.
                // The settings come last: a disk that hangs must not hold up
                // the rest.
                cx.on_app_quit(|_, cx| {
                    let half_written = save_file::stop_all(cx);
                    wipe(cx);
                    SettingsStore::flush(cx);
                    half_written
                }),
            ],
            state,
        };
        // The app starts with nothing unlocked, but often with a vault that
        // waits for its password.
        service.sync_session_watch(cx);
        service
    }

    fn state_changed(&mut self, state: Entity<AppState>, cx: &mut Context<Self>) {
        self.sync_idle_check(cx);
        self.sync_session_watch(cx);
        self.leave_word_of_a_failed_save(cx);
        let vault = state.read(cx).vault_on_screen();
        if self.vault_seen != vault {
            let (_, is_open) = vault;
            let (_, was_open) = std::mem::replace(&mut self.vault_seen, vault);
            // Another vault may ask for its password in the same window.
            shortcuts::cancel(cx);
            wipe(cx);
            // An open vault is not for a window nobody can see.
            if was_open && !is_open {
                last_picture::renew(cx);
            }
        }
    }

    /// Runs the idle check while there is something it is for, also a parked
    /// vault behind an unlock screen, and either idle time is set.
    fn sync_idle_check(&mut self, cx: &mut Context<Self>) {
        let on = self.state.read(cx).locks_when_idle() && idle_times(cx) != (None, None);
        if !on {
            self.idle_check = None;
        } else if self.idle_check.is_none() {
            // Idle time from before this vault was opened doesn't count. The
            // check does not end with a lock but with what it was for: that can
            // stay a moment longer, and another vault can be open by then.
            activity::reset(SystemTime::now());
            self.last_check = Some(look_at_the_clocks(cx));
            self.idle_check = Some(cx.spawn(async move |_, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_secs(IDLE_CHECK_SECS))
                        .await;
                    cx.update(lock_if_overdue);
                }
            }));
        }
    }

    #[cfg(target_os = "macos")]
    fn sync_session_watch(&mut self, cx: &mut Context<Self>) {
        if !self.state.read(cx).has_anything_to_lock() {
            self.session_watch = None;
        } else if self.session_watch.is_none() {
            let monitor = SessionLockMonitor::new();
            let (events, lock_latch) = session_lock_events(&monitor, cx);
            let task = cx.spawn(async move |_, cx| {
                while events.recv().await.is_ok() {
                    // Sleep and lock transitions commonly emit several events
                    // in a burst. Drain the queue, then consult the latch: it
                    // is the authoritative record of a lock and survives even
                    // events dropped by a full channel.
                    while events.try_recv().is_ok() {}
                    let event = if lock_latch.swap(false, std::sync::atomic::Ordering::AcqRel) {
                        SessionLockEvent::Lock
                    } else {
                        SessionLockEvent::PostWake
                    };
                    cx.update(|cx| session_changed(event, cx));
                }
            });
            self.session_watch = Some(SessionWatch {
                _monitor: monitor,
                _task: task,
            });
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn sync_session_watch(&mut self, _: &mut Context<Self>) {}

    /// The main window shows a lock that waits for a save, and why the save
    /// failed. Without that window nobody is told, so the next one gets a
    /// notice. A later save that works takes it back with the lock's end.
    fn leave_word_of_a_failed_save(&self, cx: &mut Context<Self>) {
        let Some(vault) = self.state.read(cx).failed_save_behind_the_lock() else {
            return;
        };
        if actions::real_main_window(cx).is_some_and(|main| cx.windows().contains(&main)) {
            return;
        }
        let notice = crate::tr!("lock.not_saved", vault = vault);
        self.state
            .update(cx, |state, _| state.leave_notice(notice, About::Lock));
    }
}

/// What a report from macOS does. A wake-up locks as well, in case the Mac
/// went to sleep before the app heard of it, but only if it finds something
/// that a lock would have closed. The report can come seconds after the user
/// is back, and by then they may be typing a password on the lock screen or
/// into the quick access panel, whose next keys would go to the app in front
/// if a lock took it away. What was typed into the panel has its 30 seconds
/// checked here, since the clock behind them stood still during the sleep.
///
/// So there has to be a vault that is unlocked, or one that is being opened
/// for longer than a user who is back would have been at it: an unlock from
/// before the sleep, however late its vault opens. The same goes for a master
/// password on a page or on the lock screen that nobody has touched for as
/// long, unless an unlock has just begun: a lock would end that one, also if
/// the password is in the other window. A vault that is locked and only
/// waits for its last save gets another try at that save. Neither comes at the
/// price of an open panel. And whoever has just started the unlock of every
/// vault that is open is back.
#[cfg(target_os = "macos")]
fn session_changed(event: SessionLockEvent, cx: &mut App) {
    if event == SessionLockEvent::PostWake {
        // The disk or the network folder may be back, whether or not this
        // wake-up locks.
        save_retry::try_now(cx);
    }
    let Some(shared) = cx.try_global::<SharedLock>() else {
        return;
    };
    let state = shared.0.read(cx).state.read(cx);
    let has_just_sent_one = state.is_opening() && state.unlock_started_within(POST_UNLOCK_GRACE);
    let something_to_lock = state.has_any_unlocked()
        || state.is_opening() && !has_just_sent_one
        || !panel::is_open(cx)
            && (matches!(state.vault_status(), VaultStatus::LockedPendingSave)
                || !has_just_sent_one && state.has_left_a_secret_for(POST_UNLOCK_GRACE));
    let user_is_back = state.unlocked_within(POST_UNLOCK_GRACE);
    if event == SessionLockEvent::PostWake && (user_is_back || !something_to_lock) {
        panel::locked::look_at_the_clock(cx);
        return;
    }
    lock_all(LockReason::Session, cx);
}

/// The monitor's events and its latch. A test that installed a
/// [`fake_session_lock`] gets that one's instead, so it can send a lock
/// without locking the Mac.
#[cfg(target_os = "macos")]
fn session_lock_events(
    monitor: &SessionLockMonitor,
    #[cfg_attr(not(test), allow(unused_variables))] cx: &App,
) -> (
    async_channel::Receiver<SessionLockEvent>,
    std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    #[cfg(test)]
    if let Some(fake) = cx.try_global::<fake_session_lock::Installed>() {
        return fake.connect();
    }
    (monitor.events(), monitor.lock_latch())
}

/// Reports from macOS for tests: what a test sends here reaches the service
/// the way the monitor's events do.
#[cfg(all(test, target_os = "macos"))]
pub(crate) mod fake_session_lock {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use async_channel::{Receiver, Sender};

    use crate::session_lock::SessionLockEvent;

    type Line = (Sender<SessionLockEvent>, Arc<AtomicBool>);

    /// One line for each watch the service started, the last one its current
    /// one. A watch that ended has dropped its receiver.
    #[derive(Clone, Default)]
    pub(crate) struct FakeSessionLock(Rc<RefCell<Vec<Line>>>);

    pub(super) struct Installed(FakeSessionLock);

    impl gpui::Global for Installed {}

    impl Installed {
        pub(super) fn connect(&self) -> (Receiver<SessionLockEvent>, Arc<AtomicBool>) {
            let (sender, events) = async_channel::bounded(8);
            let lock_latch = Arc::new(AtomicBool::new(false));
            self.0.0.borrow_mut().push((sender, lock_latch.clone()));
            (events, lock_latch)
        }
    }

    impl FakeSessionLock {
        /// From here on the service listens to the returned fake and not to
        /// macOS. Comes before the service is installed.
        pub(crate) fn install(cx: &mut gpui::App) -> Self {
            let fake = Self::default();
            cx.set_global(Installed(fake.clone()));
            fake
        }

        /// What the monitor does when the screen locks, the screen saver
        /// starts or the Mac goes to sleep: set the latch, then wake the task.
        pub(crate) fn lock(&self) {
            for (sender, lock_latch) in self.0.borrow().iter() {
                lock_latch.store(true, Ordering::Release);
                let _ = sender.try_send(SessionLockEvent::Lock);
            }
        }

        /// What it does after the Mac woke up.
        pub(crate) fn wake(&self) {
            for (sender, _) in self.0.borrow().iter() {
                let _ = sender.try_send(SessionLockEvent::PostWake);
            }
        }

        /// The same, handled before this returns, for a test that holds
        /// other tasks midway.
        pub(crate) fn wake_at_once(cx: &mut gpui::App) {
            super::session_changed(SessionLockEvent::PostWake, cx);
        }

        /// How many watches were started, and how many of them still listen.
        pub(crate) fn watches(&self) -> (usize, usize) {
            let lines = self.0.borrow();
            let listening = lines.iter().filter(|(sender, _)| !sender.is_closed());
            (lines.len(), listening.count())
        }
    }
}

#[cfg(test)]
mod tests;
