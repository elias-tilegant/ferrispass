//! The one way FerrisPass's own copy actions put a secret on the clipboard.
//!
//! Every password, username, URL, TOTP code or custom field FerrisPass copies
//! with its own copy actions (the copy buttons and rows in the detail panel,
//! the copy shortcuts, Copy User Name/Password/One-Time Code/Address in the Edit
//! menu) goes through [`ClipboardService::write_secret`]. Copy and Cut on
//! text selected in an editor or search field, by key, Edit menu or context
//! menu, are the field's own plain copy and never come through here; a
//! protected field blocks them. The service is a GPUI global, so a caller
//! without a window gets the same path.
//!
//! The rules, each held by a test at the end of this file:
//!
//! 1. `write_secret` is the only way in. When the secret-aware write fails,
//!    nothing is written, a copy of ours that is still on the clipboard is
//!    cleared, and the caller gets the error. There is no fallback to a plain
//!    clipboard item that a history tool or Universal Clipboard would keep
//!    (`write_failure_fails_closed`).
//! 2. The caller passes the clear delay, from the user's setting. `None`
//!    ("Never") starts no timer, but the service still remembers the copy, so
//!    a lock can clear it (`never_setting_keeps_ownership_for_lock`). For a
//!    one-time code the delay ends with the code at the latest, also under
//!    "Never" (`clear_after` in `one_time_code.rs`).
//! 3. A new copy replaces the previous copy's timer. A timer that fires for a
//!    copy that is no longer the current one does nothing
//!    (`timer_clears_only_its_own_write`).
//! 4. Clearing always compares the pasteboard generation first. If anyone
//!    copied something after us, the clipboard stays as it is
//!    (`clear_leaves_newer_clipboard_alone`).
//! 5. Quitting clears our copy twice over: `request_quit` and the restart
//!    into an update call [`clear_owned`] before they ask the platform to
//!    quit, and [`install_quit_hook`] registers the same clear with
//!    `on_app_quit` for a quit that does not come through either action
//!    (`quit_clears_only_unchanged_own_copy`).
//! 6. At launch, before the first window, [`clear_own_copy_on_start`]
//!    removes a copy an earlier run left behind, a crash or a forced quit
//!    for example. It reads the access setting first and goes no further
//!    unless the user chose "Always Allow" for FerrisPass: with any other
//!    setting it does not even ask for the types on the pasteboard. With
//!    "Always Allow" it clears only when our marker type is there, and only
//!    if nothing was copied between that check and the clear. The decision
//!    is [`start_action`] (`start_clears_only_own_marked_copy`).
//! 7. Neither the service nor the launch check reads what is on the
//!    clipboard. [`Pasteboard`] has no method for it, a test pasteboard
//!    counts every read (`start_path_never_reads_content`), and a scan in
//!    `tests/architecture.rs` keeps the content readers of `NSPasteboard`
//!    out of the clipboard code outside its tests.
//! 8. Every lock ends in [`clear_owned`], with or without a window. The one
//!    place that calls it for a lock is `wipe` in `services::lock`, which
//!    also runs whenever the open vault closes in another way or another one
//!    takes its place (`lock_clears_clipboard_ownership` in
//!    `src/ui/legacy/shell/clipboard_tests.rs`, and
//!    `a_change_of_the_open_vault_wipes_without_a_window` in
//!    `src/app/services/lock/tests.rs`).
//!
//! A copy that waits, as a one-time code does for the next one, takes a
//! [`ClipboardMark`] when it starts to wait and asks
//! [`ClipboardService::copied_since`] before it writes. Whatever anyone
//! copied meanwhile, in FerrisPass or in another app, is the later wish and
//! stays (`a_mark_notices_every_copy_but_not_our_own_clear`).
//!
//! The service remembers the generation its write created, never the secret.
//!
//! Why the launch check is this careful: macOS asks the user before an app
//! reads another app's clipboard contents. A password manager that shows that
//! prompt at every launch teaches people to click it away. Asking for types
//! and the access setting shows nothing, and with any setting other than
//! "Always Allow" the check does not even do that much. A copy left behind
//! under those settings stays until something else is copied; it is still
//! concealed, transient and kept to this Mac.
//!
//! The marker type is the only sign of ownership a new launch has: the
//! generation of an earlier run's write is not kept anywhere. Any app can put
//! an item with that type on the clipboard, and with "Always Allow" a launch
//! clears it. That costs the other app the item it labelled as ours and
//! nothing else, and a clipboard history tool that puts one of our items
//! back gets it cleared, which is the point.

#[cfg(not(test))]
use crate::clipboard::SystemPasteboard;
use crate::clipboard::{AccessBehavior, ClipboardChangeCount, ClipboardError, Pasteboard};
#[cfg(not(target_os = "macos"))]
use gpui::ClipboardItem;
use gpui::{App, AppContext as _, Context, Entity, EventEmitter, Global, Subscription, Task};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

/// The pasteboard the service works on when nobody installed another one.
#[cfg(not(test))]
fn first_pasteboard() -> Box<dyn Pasteboard> {
    Box::new(SystemPasteboard)
}

/// Unit tests never write to the clipboard of the Mac, or clear it.
#[cfg(test)]
fn first_pasteboard() -> Box<dyn Pasteboard> {
    use crate::clipboard::fake::FakePasteboard;

    Box::new(FakePasteboard::new(AccessBehavior::Default))
}

/// How often observers re-render while a clear is pending, so a countdown
/// can show whole seconds.
const COUNTDOWN_TICK: Duration = Duration::from_secs(1);

/// What changed, for anything that shows the countdown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipboardEvent {
    /// A secret was copied. `deadline` is when it will be cleared, `None`
    /// when the user chose "Never".
    Written { deadline: Option<Instant> },
    /// The service cleared its copy and no longer holds one.
    Cleared,
    /// Something newer had replaced the copy. The clipboard was left alone,
    /// and the service no longer holds a copy.
    Replaced,
}

/// The time a copy has until it is cleared, on GPUI's clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Countdown {
    pub started: Instant,
    pub deadline: Instant,
}

impl Countdown {
    /// The time left at `now`, zero once it is over.
    pub fn left(&self, now: Instant) -> Duration {
        self.deadline.saturating_duration_since(now)
    }

    /// The share of the time that is left at `now`, from 1 down to 0.
    pub fn share_left(&self, now: Instant) -> f32 {
        let whole = self.deadline.saturating_duration_since(self.started);
        if whole.is_zero() {
            return 0.;
        }
        (self.left(now).as_secs_f32() / whole.as_secs_f32()).clamp(0., 1.)
    }

    /// The time that is left at `now` in `steps` equal parts of the whole
    /// time, counting the one that has begun: all of them at the start, 1 in
    /// the last part and 0 once it is over.
    pub fn steps_left(&self, now: Instant, steps: u8) -> u8 {
        let whole = self.deadline.saturating_duration_since(self.started);
        if whole.is_zero() {
            return 0;
        }
        // Whole nanoseconds, so a step ends exactly where the next begins.
        let left = self.left(now).min(whole).as_nanos() * u128::from(steps);
        u8::try_from(left.div_ceil(whole.as_nanos())).unwrap_or(steps)
    }
}

/// The state of the clipboard at one moment, to tell later whether anyone
/// has copied something since ([`ClipboardService::copied_since`]). It is a
/// number macOS counts up and says nothing about what is on the clipboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClipboardMark {
    generation: ClipboardChangeCount,
    /// Where the platform has no generation, only our own copies count.
    #[cfg(not(target_os = "macos"))]
    portable_copies: u64,
}

/// Identity of the copy the service wrote. It holds neither the copied value
/// nor a digest of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OwnedCopy {
    /// The pasteboard generation our write created.
    Native(ClipboardChangeCount),
    /// GPUI's plain clipboard has no generation, so a counter stands in.
    #[cfg(not(target_os = "macos"))]
    Portable(u64),
}

pub struct ClipboardService {
    pasteboard: Box<dyn Pasteboard>,
    /// The copy this service wrote and has not cleared yet.
    owned: Option<OwnedCopy>,
    /// The time until `clear_task` fires. `None` while no timer runs.
    countdown: Option<Countdown>,
    /// The clipboard before and after the service last cleared its own copy.
    /// Clearing counts the generation up as a copy does, but nobody copied
    /// anything.
    own_clear: Option<(ClipboardMark, ClipboardMark)>,
    /// Holding the task keeps the timer alive; replacing it cancels it.
    clear_task: Option<Task<()>>,
    /// Notifies observers once a second while a clear is pending.
    countdown_tick: Option<Task<()>>,
    /// The `on_app_quit` registration from [`install_quit_hook`].
    quit_hook: Option<Subscription>,
    #[cfg(not(target_os = "macos"))]
    next_portable_copy: u64,
}

/// What the launch check does with the clipboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartAction {
    /// The access setting is not "Always Allow": nothing past the setting
    /// was looked at.
    Untouched,
    /// "Always Allow", but our marker type is not on the clipboard.
    NotOurs,
    /// "Always Allow" and our marker type is there: clear it, unless
    /// something was copied meanwhile.
    ClearOwnCopy,
}

/// The one service, reachable from anywhere that has an `App`.
struct SharedClipboard(Entity<ClipboardService>);

impl Global for SharedClipboard {}

impl EventEmitter<ClipboardEvent> for ClipboardService {}

impl ClipboardService {
    fn new(pasteboard: Box<dyn Pasteboard>) -> Self {
        Self {
            pasteboard,
            owned: None,
            countdown: None,
            own_clear: None,
            clear_task: None,
            countdown_tick: None,
            quit_hook: None,
            #[cfg(not(target_os = "macos"))]
            next_portable_copy: 0,
        }
    }

    /// The service on the general pasteboard, installed on first use.
    pub fn handle(cx: &mut App) -> Entity<Self> {
        match cx.try_global::<SharedClipboard>() {
            Some(shared) => shared.0.clone(),
            None => Self::install(cx, first_pasteboard()),
        }
    }

    fn install(cx: &mut App, pasteboard: Box<dyn Pasteboard>) -> Entity<Self> {
        let service = cx.new(|_| Self::new(pasteboard));
        cx.set_global(SharedClipboard(service.clone()));
        service
    }

    /// Installs the service on a test pasteboard. Has to run before anything
    /// calls [`Self::handle`], or another one would already be in.
    #[cfg(test)]
    pub(crate) fn install_for_test(cx: &mut App, pasteboard: Box<dyn Pasteboard>) -> Entity<Self> {
        assert!(
            cx.try_global::<SharedClipboard>().is_none(),
            "the clipboard service is already installed"
        );
        Self::install(cx, pasteboard)
    }

    /// Put `value` on the clipboard and clear it after `clear_after`.
    ///
    /// A new copy replaces the previous one and its timer. On error nothing
    /// was written and no copy of ours is left on the clipboard.
    pub fn write_secret(
        &mut self,
        value: Zeroizing<String>,
        clear_after: Option<Duration>,
        cx: &mut Context<Self>,
    ) -> Result<(), ClipboardError> {
        let copy = match self.pasteboard.write_secret(&value) {
            Ok(generation) => OwnedCopy::Native(generation),
            #[cfg(not(target_os = "macos"))]
            Err(ClipboardError::Unsupported) => self.write_portable(&value, cx),
            Err(error) => {
                // Fail closed: a native write error must never downgrade to a
                // normal pasteboard item that clipboard history or Universal
                // Clipboard can retain. Clear any previous copy we own.
                self.clear_owned(cx);
                return Err(error);
            }
        };
        drop(value);
        self.owned = Some(copy);
        self.start_timer(copy, clear_after, cx);
        cx.emit(ClipboardEvent::Written {
            deadline: self.deadline(),
        });
        cx.notify();
        Ok(())
    }

    /// Clear our copy if it is still the newest thing on the clipboard, and
    /// forget it either way. Cancels the timer.
    pub fn clear_owned(&mut self, cx: &mut Context<Self>) {
        self.clear_task = None;
        self.countdown_tick = None;
        self.countdown = None;
        let Some(copy) = self.owned.take() else {
            return;
        };
        let cleared = match copy {
            OwnedCopy::Native(generation) => {
                let before = self.mark();
                let cleared = self.pasteboard.clear_if_unchanged(generation);
                if cleared {
                    self.own_clear = Some((before, self.mark()));
                }
                cleared
            }
            #[cfg(not(target_os = "macos"))]
            OwnedCopy::Portable(_) => {
                // GPUI has no portable clipboard generation. Clearing is
                // unconditional here, but only while our copy is still the
                // one the service owns; no secret is kept for comparison.
                cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
                true
            }
        };
        cx.emit(if cleared {
            ClipboardEvent::Cleared
        } else {
            ClipboardEvent::Replaced
        });
        cx.notify();
    }

    /// The state of the clipboard now, for [`Self::copied_since`].
    pub fn mark(&self) -> ClipboardMark {
        ClipboardMark {
            generation: self.pasteboard.change_count(),
            #[cfg(not(target_os = "macos"))]
            portable_copies: self.next_portable_copy,
        }
    }

    /// Whether anyone, FerrisPass or another app, has copied something since
    /// `mark` was taken. The service clearing its own copy does not count.
    /// Between two copies there is at most one such clear, so the last one is
    /// all it has to remember.
    pub fn copied_since(&self, mark: ClipboardMark) -> bool {
        let now = self.mark();
        now != mark && self.own_clear != Some((mark, now))
    }

    /// When the pending clear fires. `None` when nothing is pending or the
    /// user chose "Never".
    pub fn deadline(&self) -> Option<Instant> {
        self.countdown.map(|countdown| countdown.deadline)
    }

    /// How long the pending clear has been running and how long it has left,
    /// for the thread that shows it. `None` like [`Self::deadline`].
    pub fn countdown(&self) -> Option<Countdown> {
        self.countdown
    }

    /// Whether the copy the service wrote is still what is on the
    /// clipboard, going by the generation alone. It changes nothing: what
    /// the service does with a copy that was replaced is decided when it
    /// clears.
    pub fn copy_is_current(&self) -> bool {
        match self.owned {
            None => false,
            Some(OwnedCopy::Native(generation)) => self.pasteboard.change_count() == generation,
            // GPUI's plain clipboard cannot tell.
            #[cfg(not(target_os = "macos"))]
            Some(OwnedCopy::Portable(_)) => true,
        }
    }

    /// Whether the service holds a copy it will clear on lock or quit.
    pub fn has_pending(&self) -> bool {
        self.owned.is_some()
    }

    #[cfg(not(target_os = "macos"))]
    fn write_portable(&mut self, value: &str, cx: &mut Context<Self>) -> OwnedCopy {
        cx.write_to_clipboard(ClipboardItem::new_string(value.to_string()));
        self.next_portable_copy = self.next_portable_copy.wrapping_add(1);
        OwnedCopy::Portable(self.next_portable_copy)
    }

    fn start_timer(
        &mut self,
        copy: OwnedCopy,
        clear_after: Option<Duration>,
        cx: &mut Context<Self>,
    ) {
        // Replacing the slots drops the previous timer and tick, which
        // cancels them.
        self.clear_task = None;
        self.countdown_tick = None;
        self.countdown = None;
        // "Never", or a delay too long to represent: no timer. The copy stays
        // owned, so a lock still clears it.
        // GPUI's clock is the system clock in the app and one the tests move.
        let started = cx.background_executor().now();
        let Some((clear_after, deadline)) =
            clear_after.and_then(|after| started.checked_add(after).map(|at| (after, at)))
        else {
            return;
        };
        self.countdown = Some(Countdown { started, deadline });
        self.countdown_tick = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(COUNTDOWN_TICK).await;
                let ticking = this
                    .update(cx, |service, cx| {
                        if service.countdown.is_none() {
                            return false;
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !ticking {
                    break;
                }
            }
        }));
        self.clear_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(clear_after).await;
            let _ = this.update(cx, |service, cx| service.clear_after_timer(copy, cx));
        }));
    }

    /// The timer started for `copy` fired. A replaced timer can still be woken
    /// before its task is dropped, so it may only clear the copy it was
    /// started for.
    fn clear_after_timer(&mut self, copy: OwnedCopy, cx: &mut Context<Self>) {
        if self.owned != Some(copy) {
            return;
        }
        self.clear_owned(cx);
    }
}

/// Clear our copy from anywhere in the app. Before the first copy the service
/// may not be installed yet, and then there is nothing to clear.
pub fn clear_owned(cx: &mut App) {
    let Some(service) = cx
        .try_global::<SharedClipboard>()
        .map(|shared| shared.0.clone())
    else {
        return;
    };
    service.update(cx, |service, cx| service.clear_owned(cx));
}

/// Clear our copy when the app quits, however the quit started. GPUI runs
/// the hook from the platform's terminate callback; installing it twice
/// registers it once.
pub fn install_quit_hook(cx: &mut App) {
    ClipboardService::handle(cx).update(cx, |service, cx| {
        if service.quit_hook.is_none() {
            service.quit_hook = Some(cx.on_app_quit(|service, cx| {
                service.clear_owned(cx);
                async {}
            }));
        }
    });
}

/// Remove a copy an earlier run left on the clipboard. Runs once at launch,
/// before the first window; see rule 6 at the top of this file.
pub fn clear_own_copy_on_start(cx: &mut App) -> StartAction {
    ClipboardService::handle(cx).update(cx, |service, _| check_at_launch(&mut *service.pasteboard))
}

/// The launch decision. Only "Always Allow" lets the check look at the
/// clipboard at all, so `has_own_marker` is called for that setting alone.
pub fn start_action(
    behavior: AccessBehavior,
    has_own_marker: impl FnOnce() -> bool,
) -> StartAction {
    if behavior != AccessBehavior::AlwaysAllow {
        return StartAction::Untouched;
    }
    if has_own_marker() {
        StartAction::ClearOwnCopy
    } else {
        StartAction::NotOurs
    }
}

/// The launch check over any pasteboard: [`start_action`] with the marker
/// check, then the clear it asks for.
fn check_at_launch(pasteboard: &mut dyn Pasteboard) -> StartAction {
    let behavior = pasteboard.access_behavior();
    let mut generation = None;
    let action = start_action(behavior, || {
        // Taken before the marker check. A copy made between the two moves
        // the generation on, and the clear below then leaves it alone.
        generation = Some(pasteboard.change_count());
        pasteboard.has_own_marker()
    });
    if let (StartAction::ClearOwnCopy, Some(generation)) = (action, generation) {
        pasteboard.clear_if_unchanged(generation);
    }
    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clipboard::AccessBehavior;
    use crate::clipboard::fake::FakePasteboard;
    use gpui::TestAppContext;
    use std::cell::RefCell;
    use std::rc::Rc;

    const TEN_SECONDS: Duration = Duration::from_secs(10);

    fn install(cx: &mut TestAppContext, pasteboard: &FakePasteboard) -> Entity<ClipboardService> {
        cx.update(|cx| ClipboardService::install_for_test(cx, Box::new(pasteboard.clone())))
    }

    fn copy(
        cx: &mut TestAppContext,
        service: &Entity<ClipboardService>,
        text: &str,
        clear_after: Option<Duration>,
    ) -> Result<(), ClipboardError> {
        service.update(cx, |service, cx| {
            service.write_secret(Zeroizing::new(text.to_string()), clear_after, cx)
        })
    }

    fn pending(cx: &mut TestAppContext, service: &Entity<ClipboardService>) -> bool {
        service.read_with(cx, |service, _| service.has_pending())
    }

    fn text(pasteboard: &FakePasteboard) -> Option<String> {
        pasteboard.ledger().text.clone()
    }

    #[gpui::test]
    fn write_failure_fails_closed(cx: &mut TestAppContext) {
        let pasteboard = FakePasteboard::new(AccessBehavior::Default);
        let service = install(cx, &pasteboard);
        copy(cx, &service, "first-secret", Some(TEN_SECONDS)).expect("first copy");

        pasteboard.fail_writes(true);
        let result = copy(cx, &service, "second-secret", Some(TEN_SECONDS));

        assert_eq!(result, Err(ClipboardError::WriteFailed));
        assert_eq!(
            pasteboard.ledger().writes,
            1,
            "the failed write wrote nothing"
        );
        assert_eq!(
            text(&pasteboard),
            None,
            "the earlier copy has to go when a newer one fails"
        );
        assert_eq!(pasteboard.ledger().clears, 1);
        service.read_with(cx, |service, _| {
            assert!(!service.has_pending());
            assert_eq!(service.deadline(), None, "no countdown for a failed copy");
        });
    }

    #[gpui::test]
    fn timer_clears_only_its_own_write(cx: &mut TestAppContext) {
        let pasteboard = FakePasteboard::new(AccessBehavior::Default);
        let service = install(cx, &pasteboard);

        copy(cx, &service, "first", Some(TEN_SECONDS)).expect("first copy");
        let first = OwnedCopy::Native(ClipboardChangeCount::from_raw(
            pasteboard.ledger().generation,
        ));
        copy(cx, &service, "second", Some(Duration::from_secs(30))).expect("second copy");

        // The first copy's ten seconds pass. Its timer was replaced.
        cx.executor().advance_clock(Duration::from_secs(11));
        cx.run_until_parked();
        assert_eq!(text(&pasteboard).as_deref(), Some("second"));
        assert!(pending(cx, &service));

        // A timer for the first copy that still gets to run changes nothing.
        service.update(cx, |service, cx| service.clear_after_timer(first, cx));
        assert_eq!(text(&pasteboard).as_deref(), Some("second"));
        assert!(pending(cx, &service));
        assert_eq!(pasteboard.ledger().clear_attempts, 0);

        // The second copy's own timer clears it.
        cx.executor().advance_clock(Duration::from_secs(20));
        cx.run_until_parked();
        assert_eq!(text(&pasteboard), None);
        assert!(!pending(cx, &service));
        assert_eq!(service.read_with(cx, |service, _| service.deadline()), None);
    }

    #[gpui::test]
    fn never_setting_keeps_ownership_for_lock(cx: &mut TestAppContext) {
        let pasteboard = FakePasteboard::new(AccessBehavior::Default);
        let service = install(cx, &pasteboard);

        copy(cx, &service, "secret", None).expect("copy");
        service.read_with(cx, |service, _| {
            assert!(service.has_pending(), "\"Never\" still owns the copy");
            assert_eq!(service.deadline(), None, "\"Never\" shows no countdown");
        });

        cx.executor()
            .advance_clock(Duration::from_secs(24 * 60 * 60));
        cx.run_until_parked();
        assert_eq!(text(&pasteboard).as_deref(), Some("secret"));
        assert_eq!(pasteboard.ledger().clear_attempts, 0);

        // What a lock does.
        cx.update(clear_owned);
        assert_eq!(text(&pasteboard), None);
        assert!(!pending(cx, &service));
    }

    #[gpui::test]
    fn clear_leaves_newer_clipboard_alone(cx: &mut TestAppContext) {
        let pasteboard = FakePasteboard::new(AccessBehavior::Default);
        let service = install(cx, &pasteboard);

        copy(cx, &service, "secret", Some(TEN_SECONDS)).expect("copy");
        pasteboard.foreign_write("a note");
        service.update(cx, |service, cx| service.clear_owned(cx));
        assert_eq!(text(&pasteboard).as_deref(), Some("a note"));
        assert_eq!(pasteboard.ledger().clears, 0);
        assert!(
            !pending(cx, &service),
            "the copy is no longer ours to clear"
        );

        // The same when the timer is the one clearing.
        copy(cx, &service, "secret", Some(TEN_SECONDS)).expect("copy");
        pasteboard.foreign_write("another note");
        cx.executor().advance_clock(Duration::from_secs(11));
        cx.run_until_parked();
        assert_eq!(text(&pasteboard).as_deref(), Some("another note"));
        assert_eq!(pasteboard.ledger().clears, 0);
        assert_eq!(pasteboard.ledger().clear_attempts, 2);
        assert!(!pending(cx, &service));
    }

    const EVERY_BEHAVIOR: [AccessBehavior; 4] = [
        AccessBehavior::Default,
        AccessBehavior::Ask,
        AccessBehavior::AlwaysAllow,
        AccessBehavior::AlwaysDeny,
    ];

    /// The clipboard as a launch finds it: a copy an earlier run left behind,
    /// or another app's text.
    fn at_launch(behavior: AccessBehavior, ours: bool) -> FakePasteboard {
        let pasteboard = FakePasteboard::new(behavior);
        if ours {
            pasteboard.leave_own_copy("left-behind-secret");
        } else {
            pasteboard.foreign_write("someone else's text");
        }
        pasteboard
    }

    #[test]
    fn start_path_never_reads_content() {
        // The ledger does count reads: one through the test pasteboard shows.
        let witness = FakePasteboard::new(AccessBehavior::AlwaysAllow);
        witness.read_content();
        assert_eq!(witness.ledger().content_reads, 1);

        for behavior in EVERY_BEHAVIOR {
            for ours in [true, false] {
                let pasteboard = at_launch(behavior, ours);
                check_at_launch(&mut pasteboard.clone());
                let ledger = pasteboard.ledger();
                assert_eq!(ledger.content_reads, 0, "{behavior:?}, ours: {ours}");
                assert_eq!(
                    ledger.writes, 0,
                    "{behavior:?}, ours: {ours}: the launch check never writes"
                );
            }
        }
    }

    #[test]
    fn start_clears_only_own_marked_copy() {
        // "Always Allow" and our marker: cleared.
        let pasteboard = at_launch(AccessBehavior::AlwaysAllow, true);
        assert_eq!(
            check_at_launch(&mut pasteboard.clone()),
            StartAction::ClearOwnCopy
        );
        assert_eq!(text(&pasteboard), None);
        assert_eq!(pasteboard.ledger().clears, 1);

        // "Always Allow" and another app's text: looked at, left alone.
        let pasteboard = at_launch(AccessBehavior::AlwaysAllow, false);
        assert_eq!(
            check_at_launch(&mut pasteboard.clone()),
            StartAction::NotOurs
        );
        assert_eq!(
            text(&pasteboard).as_deref(),
            Some("someone else's text"),
            "another app's clipboard was cleared at launch"
        );
        assert_eq!(pasteboard.ledger().has_own_marker_calls, 1);
        assert_eq!(pasteboard.ledger().clear_attempts, 0);

        // Our marker, but another app copies right after the check: the
        // generation taken before the check no longer matches.
        let pasteboard = at_launch(AccessBehavior::AlwaysAllow, true);
        pasteboard.copy_after_marker_check("copied during the check");
        assert_eq!(
            check_at_launch(&mut pasteboard.clone()),
            StartAction::ClearOwnCopy
        );
        assert_eq!(
            text(&pasteboard).as_deref(),
            Some("copied during the check")
        );
        assert_eq!(pasteboard.ledger().clears, 0);

        // Any other setting: the setting is read and nothing else, whatever
        // is on the clipboard.
        for behavior in [
            AccessBehavior::Default,
            AccessBehavior::Ask,
            AccessBehavior::AlwaysDeny,
        ] {
            for ours in [true, false] {
                let pasteboard = at_launch(behavior, ours);
                let before = text(&pasteboard);
                assert_eq!(
                    check_at_launch(&mut pasteboard.clone()),
                    StartAction::Untouched,
                    "{behavior:?}, ours: {ours}"
                );
                assert_eq!(text(&pasteboard), before, "{behavior:?}, ours: {ours}");
                let ledger = pasteboard.ledger();
                assert_eq!(ledger.access_behavior_calls, 1);
                assert_eq!(
                    ledger.has_own_marker_calls, 0,
                    "{behavior:?}, ours: {ours}: asked for the pasteboard types"
                );
                assert_eq!(ledger.change_count_calls, 0, "{behavior:?}, ours: {ours}");
                assert_eq!(ledger.clear_attempts, 0, "{behavior:?}, ours: {ours}");
            }
        }
    }

    #[gpui::test]
    fn launch_check_uses_the_service_pasteboard(cx: &mut TestAppContext) {
        let pasteboard = at_launch(AccessBehavior::AlwaysAllow, true);
        install(cx, &pasteboard);
        assert_eq!(
            cx.update(clear_own_copy_on_start),
            StartAction::ClearOwnCopy
        );
        assert_eq!(text(&pasteboard), None);
    }

    #[gpui::test]
    fn quit_clears_only_unchanged_own_copy(cx: &mut TestAppContext) {
        let pasteboard = FakePasteboard::new(AccessBehavior::Default);
        let service = install(cx, &pasteboard);
        cx.update(install_quit_hook);

        // Cmd+Q and the Quit menu item end in `actions::quit`, which clears
        // before it asks the platform to quit. The test platform's quit does
        // nothing, so only that direct clear can have run here.
        copy(cx, &service, "secret", None).expect("copy");
        cx.update(crate::app::actions::quit);
        assert_eq!(text(&pasteboard), None, "quitting left our copy behind");
        assert!(!pending(cx, &service));

        // Something copied after us stays.
        copy(cx, &service, "secret", None).expect("copy");
        pasteboard.foreign_write("a note");
        cx.update(crate::app::actions::quit);
        assert_eq!(text(&pasteboard).as_deref(), Some("a note"));

        // Restarting into an update quits this process the same way.
        copy(cx, &service, "secret", None).expect("copy");
        cx.update(crate::app::actions::restart);
        assert_eq!(
            text(&pasteboard),
            None,
            "restarting to update left our copy behind"
        );

        // Any quit runs the app's quit handlers, and the hook clears there.
        copy(cx, &service, "secret", None).expect("copy");
        cx.quit();
        assert_eq!(
            text(&pasteboard),
            None,
            "the quit hook left our copy behind"
        );
    }

    /// The countdown runs from the copy to the deadline on GPUI's clock, and
    /// a copy something newer has replaced is told apart from one that was
    /// cleared, before the clear and at it.
    #[gpui::test]
    fn a_replaced_copy_is_told_apart_from_a_cleared_one(cx: &mut TestAppContext) {
        let pasteboard = FakePasteboard::new(AccessBehavior::Default);
        let service = install(cx, &pasteboard);
        let events = Rc::new(RefCell::new(Vec::new()));
        cx.update(|cx| {
            let events = events.clone();
            cx.subscribe(&service, move |_, event: &ClipboardEvent, _| {
                events.borrow_mut().push(*event);
            })
            .detach();
        });
        assert!(!service.read_with(cx, |service, _| service.copy_is_current()));

        for replaced in [false, true] {
            events.borrow_mut().clear();
            copy(cx, &service, "secret", Some(TEN_SECONDS)).expect("copy");
            let countdown = service
                .read_with(cx, |service, _| service.countdown())
                .expect("a countdown");
            assert_eq!(countdown.left(countdown.started), TEN_SECONDS);
            assert_eq!(countdown.share_left(countdown.started), 1.);
            cx.executor().advance_clock(TEN_SECONDS / 4);
            let share = countdown.share_left(cx.executor().now());
            assert!((share - 0.75).abs() < 0.01, "{share}");

            if replaced {
                pasteboard.foreign_write("a note");
            }
            let (current, pending) = service.read_with(cx, |service, _| {
                (service.copy_is_current(), service.has_pending())
            });
            assert_eq!(current, !replaced);
            assert!(pending, "asking changes nothing");

            cx.executor().advance_clock(TEN_SECONDS);
            cx.run_until_parked();
            let last = events.borrow().last().copied();
            let expected = if replaced {
                ClipboardEvent::Replaced
            } else {
                ClipboardEvent::Cleared
            };
            assert_eq!(last, Some(expected));
            assert_eq!(
                service.read_with(cx, |service, _| service.countdown()),
                None
            );
        }
        assert_eq!(pasteboard.ledger().content_reads, 0);
    }

    /// A copy that waits asks this before it writes: every copy since the
    /// mark counts, our own and one of another app, and also one after our
    /// clear. The clear itself does not, and nothing is read for it.
    #[gpui::test]
    fn a_mark_notices_every_copy_but_not_our_own_clear(cx: &mut TestAppContext) {
        let pasteboard = FakePasteboard::new(AccessBehavior::Default);
        let service = install(cx, &pasteboard);
        let mark = |cx: &mut TestAppContext| service.read_with(cx, |service, _| service.mark());
        let copied = |cx: &mut TestAppContext, mark: ClipboardMark| {
            service.read_with(cx, |service, _| service.copied_since(mark))
        };

        let empty = mark(cx);
        assert!(!copied(cx, empty), "nothing happened");
        copy(cx, &service, "secret", Some(TEN_SECONDS)).expect("copy");
        assert!(copied(cx, empty), "our own copy");

        let ours = mark(cx);
        cx.executor().advance_clock(TEN_SECONDS);
        cx.run_until_parked();
        assert_eq!(text(&pasteboard), None, "the test needs a clear");
        assert!(!copied(cx, ours), "the clear counted as a copy");
        assert!(copied(cx, empty), "the clear hid the copy before it");
        pasteboard.foreign_write("a note");
        assert!(copied(cx, ours), "the clear hid a copy after it");

        let theirs = mark(cx);
        assert!(!copied(cx, theirs));
        pasteboard.foreign_write("another note");
        assert!(copied(cx, theirs), "a copy of another app");
        assert_eq!(pasteboard.ledger().content_reads, 0);
    }

    #[gpui::test]
    fn events_announce_the_countdown(cx: &mut TestAppContext) {
        let pasteboard = FakePasteboard::new(AccessBehavior::Default);
        let service = install(cx, &pasteboard);
        let events = Rc::new(RefCell::new(Vec::new()));
        cx.update(|cx| {
            let events = events.clone();
            cx.subscribe(&service, move |_, event: &ClipboardEvent, _| {
                events.borrow_mut().push(*event);
            })
            .detach();
        });

        copy(cx, &service, "secret", Some(TEN_SECONDS)).expect("copy");
        copy(cx, &service, "secret", None).expect("copy");
        service.update(cx, |service, cx| service.clear_owned(cx));
        cx.run_until_parked();

        let events = events.borrow();
        assert!(
            matches!(
                events.as_slice(),
                [
                    ClipboardEvent::Written { deadline: Some(_) },
                    ClipboardEvent::Written { deadline: None },
                    ClipboardEvent::Cleared,
                ]
            ),
            "unexpected events: {events:?}"
        );
    }
}
