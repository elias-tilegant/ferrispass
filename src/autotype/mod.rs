//! KeePass-style auto-type: press a global hotkey, FerrisPass reads the
//! foreground window, finds a matching vault entry, and types the
//! credentials in via synthetic keystrokes.
//!
//! The submodules each own one concern:
//!
//! - `sequence` - parse and render the user's template
//!   (`{USERNAME}{TAB}{PASSWORD}{ENTER}`) into a `Vec<TypeOp>`.
//!   Pure, no IO, fully unit-tested.
//! - `matcher` - select entries from trustworthy foreground identity
//!   signals. Pure, no IO, fully unit-tested.
//! - `window` - read the foreground app and the title of its window.
//! - `browser` - tell whether that app shows web pages.
//! - `target` - decide which process gets the keystrokes, and check it before
//!   every step.
//! - `permissions` - probe / request the macOS Accessibility TCC bit.
//! - `hotkey` - register the global shortcuts through one manager and drain
//!   the event channel.
//! - `typer` - drive enigo to execute the rendered `TypeOp` stream.
//! - `mod.rs` (this file) - the `AutoTypeService` orchestrator that
//!   AppShell instantiates, and the `Outcome` enum that the UI uses
//!   to decide which notification to surface.
//!
//! All FFI lives in the four wrapper modules; the orchestrator and
//! the parser/matcher only manipulate Rust types, so unit tests run
//! anywhere without touching the OS.

mod browser;
pub mod hotkey;
pub mod matcher;
pub mod permissions;
pub mod sequence;
mod target;
pub mod typer;
pub mod window;

use std::{
    fmt,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use crate::domain::VaultSnapshot;

pub use hotkey::HotkeyRegistry;
pub use matcher::MatchedEntry;
pub use sequence::{DEFAULT_SEQUENCE, ParseError, RenderContext, TypeOp};
pub use window::ForegroundInfo;

/// Shared cancellation state for every auto-type attempt started from one
/// unlocked vault context. Locking the vault cancels all clones immediately;
/// reopening creates a new token, so stale countdowns and typing tasks cannot
/// resume against the new session.
#[derive(Default)]
struct CancellationState {
    cancelled: AtomicBool,
    dispatch_gate: Mutex<()>,
}

#[derive(Clone, Default)]
pub struct CancellationToken {
    state: Arc<CancellationState>,
}

impl CancellationToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        // Publish cancellation first so delays and in-flight text dispatches
        // stop cooperatively. Taking the gate afterwards makes `cancel()` a
        // barrier: when it returns, no OS input call authorized by this token
        // can still be running or start later.
        self.state.cancelled.store(true, Ordering::Release);
        drop(
            self.state
                .dispatch_gate
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        );
    }

    pub fn is_cancelled(&self) -> bool {
        self.state.cancelled.load(Ordering::Acquire)
    }

    pub(crate) fn dispatch_if_active<T>(&self, dispatch: impl FnOnce() -> T) -> Option<T> {
        let _gate = self
            .state
            .dispatch_gate
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        (!self.is_cancelled()).then(dispatch)
    }
}

impl fmt::Debug for CancellationToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CancellationToken")
            .field("cancelled", &self.is_cancelled())
            .finish()
    }
}

/// What happened on an auto-type attempt. Each variant maps to one
/// user-visible outcome, or to none. The caller (AppShell) picks the wording,
/// so there are no texts for people in here.
#[derive(Debug)]
pub enum Outcome {
    /// The vault context that authorized this attempt was locked or replaced.
    /// This is intentionally silent in the UI.
    Cancelled,
    /// Successfully typed credentials for `entry_title`. The caller can
    /// confirm it to somebody who did not see it happen.
    Typed { entry_title: String },
    /// No window is in front: the app that has the focus has none open, or
    /// the OS is in an unusual state (lock screen, screensaver).
    NoForeground,
    /// The user pressed the hotkey while FerrisPass itself was the
    /// foreground app. Auto-typing into our own UI would type the
    /// password into the password input - bad both UX-wise and
    /// security-wise.
    SelfForeground,
    /// macOS hasn't granted Accessibility permission. The caller
    /// should explain how to grant it.
    NotTrusted,
    /// No vault is open right now - there's no credential to type.
    VaultLocked,
    /// We read the foreground, and no entry matches it. The caller has the
    /// `ForegroundInfo` and names what FerrisPass saw.
    NoMatch,
    /// More than one entry matches, and only the user can tell which.
    SeveralMatches,
    /// The entry the user selected is gone or in the Trash.
    EntryGone,
    /// A window association fits, but the app in front is a browser, where
    /// none is used.
    HeldBackInBrowser,
    /// The matched entry doesn't have a password set.
    NoPassword,
    /// The entry's KeePass `AutoType/Enabled` flag is off - the user (in
    /// any KeePass client) explicitly excluded it from auto-typing, which
    /// binds the forced in-app route too.
    AutoTypeDisabled { entry_title: String },
    /// The user's sequence template is broken. The parse error says where.
    BadSequence(ParseError),
    /// enigo or the OS rejected the keystroke dispatch.
    TypingFailed(String),
    /// A different app has the keyboard. Focus moved there between the
    /// hotkey press and the keystroke dispatch (or during a `{DELAY}`
    /// pause), or the hotkey was pressed with a panel such as Spotlight
    /// open. The run was aborted before the cleartext password reached that
    /// app. Carries its name (empty when the foreground became unreadable
    /// mid-run).
    FocusChanged { app_name: String },
}

/// All inputs the orchestrator needs to perform one auto-type. We
/// pass this in rather than capturing references because the
/// AppShell-side data (snapshot, password resolver) lives behind
/// GPUI entity locks that we can't hold across the (potentially
/// blocking) typer call.
pub struct PerformInput<'a> {
    pub cancellation: CancellationToken,
    pub foreground: ForegroundInfo,
    pub snapshot: &'a VaultSnapshot,
    /// Closure rather than a direct ref so the caller can resolve
    /// the cleartext password however its data model permits
    /// (typically `VaultDocument::password_for_entry`).
    pub resolve_password: &'a dyn Fn(&str) -> Option<zeroize::Zeroizing<String>>,
    pub sequence_template: &'a str,
    /// Username override path: when the orchestrator's choice of
    /// `MatchedEntry` is forced from outside (e.g. the in-app "type
    /// for this entry" route), pass the id here. `None` =
    /// auto-pick by matcher score.
    pub force_entry_id: Option<String>,
}

/// Default inter-op delay used for the typing step. Exposed so a
/// future Settings-tunable "Typing speed" preference can override it
/// without touching `typer::DEFAULT_INTER_OP_MS`.
pub const DEFAULT_INTER_OP: Duration = Duration::from_millis(typer::DEFAULT_INTER_OP_MS);

/// Ready-to-type bundle returned by `prepare`. Owned (`Vec<TypeOp>`,
/// `String`) so it can cross a thread boundary - important because the
/// UI runs the actual keystroke dispatch on a background task while
/// keeping the foreground responsive. Carries the cleartext password
/// inside one of the `TypeOp::SecretText` ops; callers should drop the
/// `Plan` as soon as `execute` returns.
#[derive(Debug)]
pub struct TypePlan {
    pub cancellation: CancellationToken,
    pub entry_title: String,
    pub entry_id: String,
    pub ops: Vec<sequence::TypeOp>,
    /// The foreground window the plan was prepared against. `execute`
    /// re-reads the foreground right before dispatch (and after every
    /// `{DELAY}`) and aborts when focus has moved to a different app -
    /// the checks `prepare` ran are stale by the time the background
    /// task actually types.
    pub expected_foreground: ForegroundInfo,
    /// The user selected the entry. It then goes to whoever has the keyboard,
    /// and not only to the app in front (`target`).
    pub chosen: bool,
}

/// Run every check that doesn't require key dispatch: permission probe,
/// foreground sanity, entry selection (matcher or `force_entry_id`),
/// password resolution, sequence parse + render. Splitting this off
/// from `execute` lets the UI propagate accurate `Outcome` notifications
/// (including `TypingFailed`) instead of fire-and-forget the typer and
/// unconditionally claim success.
pub fn prepare(input: PerformInput<'_>) -> Result<TypePlan, Outcome> {
    if input.cancellation.is_cancelled() {
        return Err(Outcome::Cancelled);
    }
    if !permissions::is_trusted() {
        return Err(Outcome::NotTrusted);
    }
    plan(input)
}

/// What keeps the chosen entry from being typed, whichever window is in front
/// and whatever macOS allows. `prepare` finds the same again when it is time
/// to type. This is for whoever wants to know before, so that nobody waits for
/// a countdown or answers macOS for nothing.
pub fn stands_in_the_way(
    entry_id: &str,
    snapshot: &VaultSnapshot,
    sequence_template: &str,
) -> Option<Outcome> {
    if let Err(outcome) = chosen(entry_id, snapshot) {
        return Some(outcome);
    }
    let entry = snapshot.find_entry(entry_id);
    if !entry.is_some_and(|entry| entry.has_password) {
        return Some(Outcome::NoPassword);
    }
    let order = sequence::parse(sequence_template);
    order.err().map(Outcome::BadSequence)
}

/// The part of `prepare` that needs no permission.
fn plan(input: PerformInput<'_>) -> Result<TypePlan, Outcome> {
    let (entry_id, entry_title) = pick_entry(
        input.force_entry_id.as_deref(),
        input.snapshot,
        &input.foreground,
    )?;

    // Resolve username from the snapshot, password through the
    // caller-supplied closure (which reaches into the open vault).
    let username = input
        .snapshot
        .find_entry(&entry_id)
        .map(|e| e.username.clone())
        .unwrap_or_default();
    let Some(password) = (input.resolve_password)(&entry_id) else {
        return Err(Outcome::NoPassword);
    };

    let tokens = sequence::parse(input.sequence_template).map_err(Outcome::BadSequence)?;
    let ops = sequence::render(
        &tokens,
        &RenderContext {
            username,
            password: password.to_string(),
        },
    );

    if input.cancellation.is_cancelled() {
        return Err(Outcome::Cancelled);
    }

    Ok(TypePlan {
        cancellation: input.cancellation,
        entry_title,
        entry_id,
        ops,
        expected_foreground: input.foreground,
        chosen: input.force_entry_id.is_some(),
    })
}

/// Pick the entry: forced (in-app action) or the one match (hotkey route).
/// Returns its id and title.
fn pick_entry(
    forced: Option<&str>,
    snapshot: &VaultSnapshot,
    foreground: &ForegroundInfo,
) -> Result<(String, String), Outcome> {
    if let Some(forced) = forced {
        return chosen(forced, snapshot);
    }
    // Not for a chosen entry: the user may have opened a panel that leaves
    // FerrisPass in front. `target` refuses FerrisPass itself.
    if foreground.is_self() {
        return Err(Outcome::SelfForeground);
    }
    let ranked = matcher::rank(snapshot, foreground);
    match matcher::select_automatic(&ranked) {
        Some(top) => Ok((top.id.clone(), top.title.clone())),
        None if matcher::held_back_in_browser(snapshot, foreground) => {
            Err(Outcome::HeldBackInBrowser)
        }
        None if ranked.len() > 1 => Err(Outcome::SeveralMatches),
        None => Err(Outcome::NoMatch),
    }
}

/// The id and the title of the entry somebody chose, if it may be typed.
fn chosen(entry_id: &str, snapshot: &VaultSnapshot) -> Result<(String, String), Outcome> {
    // The id has to be in the snapshot: one of an entry that is deleted by now
    // must not type what it had.
    match snapshot.find_entry(entry_id) {
        // The KeePass per-entry Enabled flag is a deliberate opt-out
        // (set in any client); it binds the explicit route too.
        Some(entry) if !entry.auto_type_enabled => Err(Outcome::AutoTypeDisabled {
            entry_title: entry.title.clone(),
        }),
        // In a browser as well: the user chose the entry and the window.
        Some(entry) if !entry.in_recycle_bin => Ok((entry.id.clone(), entry.title.clone())),
        _ => Err(Outcome::EntryGone),
    }
}

/// Execute a previously-prepared plan. Translates the typer's result
/// directly into the `Typed` / `TypingFailed` / `FocusChanged` outcome
/// so the caller can show a notification that reflects what *actually*
/// happened.
///
/// The target is found once, before the first step (`target`). Immediately
/// before every dispatch, the foreground is re-read and compared against the
/// app the plan was prepared for, and the keyboard has to be with the target.
/// This includes a last-moment check before each `SecretText` operation. Only
/// the *app* is compared (`ForegroundInfo::same_app`): window titles
/// legitimately change during multi-step login flows. That also means a change
/// of window or browser tab within the app goes unnoticed; only a trusted
/// active-tab URL integration could tell tabs apart. That is one reason why
/// the hotkey picks no entry in a browser; there the user selects the entry.
///
/// `plan.ops` holds the cleartext password inside a `TypeOp::SecretText`.
/// Drop the `Plan` (or let it go out of scope) immediately after this
/// returns.
pub fn execute(plan: TypePlan) -> Outcome {
    run(plan, &target::MacOs, |plan, guard| {
        typer::perform(&plan.ops, DEFAULT_INTER_OP, guard, &plan.cancellation)
    })
}

/// `execute` with the system taken out. `type_ops` types the operations and
/// asks the guard before each one.
fn run(
    plan: TypePlan,
    focus: &impl target::Focus,
    type_ops: impl FnOnce(&TypePlan, &dyn Fn() -> Result<(), String>) -> Result<(), typer::TyperError>,
) -> Outcome {
    // Check before querying the foreground or initializing the input backend.
    // A plan cancelled while queued on the background executor must make no OS
    // calls and must never dispatch its retained cleartext operations.
    if plan.cancellation.is_cancelled() {
        return Outcome::Cancelled;
    }

    let typed =
        target::Target::find(&plan.expected_foreground, plan.chosen, focus).and_then(|target| {
            type_ops(&plan, &|| target.check(focus)).map_err(|error| match error {
                typer::TyperError::Cancelled => Outcome::Cancelled,
                typer::TyperError::FocusChanged { app_name } => Outcome::FocusChanged { app_name },
                error => Outcome::TypingFailed(error.to_string()),
            })
        });
    if plan.cancellation.is_cancelled() {
        return Outcome::Cancelled;
    }
    match typed {
        Ok(()) => Outcome::Typed {
            entry_title: plan.entry_title,
        },
        Err(outcome) => outcome,
    }
    // `plan` (and the cleartext password inside) drops here.
}

/// Run the full auto-type pipeline once. Returns an `Outcome` that
/// the caller surfaces in the UI. Never panics - every failure mode
/// resolves to a specific `Outcome` variant.
///
/// Synchronous all the way through. The UI uses `prepare` + `execute`
/// separately so it can off-load the (blocking) typer call onto a
/// background task while keeping the foreground responsive; this
/// `perform` wrapper exists for tests and callers that don't need
/// that split.
pub fn perform(input: PerformInput<'_>) -> Outcome {
    match prepare(input) {
        Ok(plan) => execute(plan),
        Err(outcome) => outcome,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{VaultEntry, VaultGroup};

    #[test]
    fn cancellation_is_shared_across_clones() {
        let token = CancellationToken::new();
        let clone = token.clone();

        assert!(!clone.is_cancelled());
        token.cancel();
        assert!(clone.is_cancelled());
    }

    fn in_front(app_name: &str, window_title: &str) -> ForegroundInfo {
        ForegroundInfo {
            pid: 42,
            app_name: app_name.into(),
            window_title: window_title.into(),
            browser: app_name == "Safari",
        }
    }

    /// Entries that all have the association `*GitHub*`.
    fn snapshot(ids: &[&str]) -> VaultSnapshot {
        let entry = |id: &&str| {
            let mut entry = VaultEntry::new(*id, "GitHub", "alice", "https://github.com", true);
            entry.auto_type_windows = vec!["*GitHub*".into()];
            entry
        };
        let entries = ids.iter().map(entry).collect();
        VaultSnapshot::new(VaultGroup::new("root", "Root", vec![], entries))
    }

    #[test]
    fn cancelled_plan_stops_before_foreground_or_input_backend_access() {
        let cancellation = CancellationToken::new();
        cancellation.cancel();
        let plan = TypePlan {
            cancellation,
            entry_title: "Account".into(),
            entry_id: "entry-id".into(),
            ops: vec![TypeOp::SecretText("must-not-be-typed".into())],
            expected_foreground: in_front("Target", "Login"),
            chosen: true,
        };

        assert!(matches!(execute(plan), Outcome::Cancelled));
    }

    #[test]
    fn in_a_browser_only_the_chosen_entry_is_typed() {
        let snapshot = snapshot(&["id"]);
        let page = |title| in_front("Safari", title);

        // The hotkey, with an association that fits and without one.
        assert!(matches!(
            pick_entry(None, &snapshot, &page("Sign in to GitHub")),
            Err(Outcome::HeldBackInBrowser)
        ));
        assert!(matches!(
            pick_entry(None, &snapshot, &page("Something else")),
            Err(Outcome::NoMatch)
        ));
        // The entry the user selected.
        let chosen = pick_entry(Some("id"), &snapshot, &page("Sign in to GitHub"));
        assert_eq!(chosen.expect("the chosen entry").0, "id");
    }

    #[test]
    fn several_matches_are_not_called_no_match() {
        let window = in_front("TextEdit", "GitHub login");
        assert!(matches!(
            pick_entry(None, &snapshot(&["work", "home"]), &window),
            Err(Outcome::SeveralMatches)
        ));
        assert!(pick_entry(None, &snapshot(&["work"]), &window).is_ok());
    }

    #[test]
    fn a_selected_entry_that_is_gone_is_not_called_no_match() {
        let window = in_front("TextEdit", "GitHub login");
        let mut trashed = snapshot(&["id"]);
        trashed.root.entries[0].in_recycle_bin = true;
        for snapshot in [snapshot(&["another"]), trashed] {
            assert!(matches!(
                pick_entry(Some("id"), &snapshot, &window),
                Err(Outcome::EntryGone)
            ));
        }
    }

    #[test]
    fn the_plan_knows_whether_the_user_chose_the_entry() {
        let snapshot = snapshot(&["id"]);
        let plan_for = |front: &ForegroundInfo, chosen: bool| {
            plan(PerformInput {
                cancellation: CancellationToken::new(),
                foreground: front.clone(),
                snapshot: &snapshot,
                resolve_password: &|_| Some(zeroize::Zeroizing::new("secret".into())),
                sequence_template: DEFAULT_SEQUENCE,
                force_entry_id: chosen.then(|| "id".into()),
            })
        };
        let window = in_front("TextEdit", "GitHub login");
        for chosen in [true, false] {
            let plan = plan_for(&window, chosen).expect("a plan");
            assert_eq!(plan.chosen, chosen);
        }

        // FerrisPass in front ends the hotkey here. For a chosen entry a panel
        // may have the keyboard, which only the worker thread asks about.
        let own = in_front("FerrisPass", "GitHub login");
        assert!(matches!(
            plan_for(&own, false),
            Err(Outcome::SelfForeground)
        ));
        assert!(plan_for(&own, true).is_ok());
    }
}
