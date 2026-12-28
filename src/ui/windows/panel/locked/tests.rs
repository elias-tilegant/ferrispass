//! The locked panel as the app opens it: the main window on the unlock screen
//! of a vault enrolled for Touch ID, then the panel as a second window. Secure
//! event input is a fake that counts its calls, the store is the in-memory
//! one, and "another app" is a window of its own that the test brings to the
//! front.

use std::cell::Cell;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::accesskit::Live;
use gpui::{AnyWindowHandle, AppContext as _, Entity, Keystroke, Role, TestAppContext};
use keepass::config::{DatabaseConfig, KdfConfig};
use keepass::db::fields;
use keepass::{Database, DatabaseKey};

use super::*;
use crate::app::actions;
use crate::app::services::clipboard::ClipboardService;
use crate::app::services::lock::fake_session_lock::FakeSessionLock;
use crate::app::time::wall_clock_for_test;
use crate::biometric::memory::InMemoryBiometricStore;
use crate::biometric::registry::{BiometricEnrollment, BiometricRegistry};
use crate::biometric::{BiometricError, BiometricStore, EnrollmentId};
use crate::clipboard::{AccessBehavior, fake::FakePasteboard};
use crate::i18n::{Language, shown_in};
use crate::platform::secure_input::fake::{self as secure, Fake, FakeApi};
use crate::platform::secure_input::{HoldError, OsStatus};
use crate::ui::ds::components::Snag;
use crate::ui::ds::components::probe;
use crate::ui::windows::panel;

/// The master password of every vault here.
const PASSWORD: &str = "correct horse battery staple";

/// What the tests type, and look for in every node.
const SENTINEL: &str = "sp-typed-7Qx";

thread_local! {
    /// How often the panel took key status back, on this thread.
    static KEY_TAKEN: Cell<usize> = const { Cell::new(0) };
}

/// Called where the panel makes itself the key window again.
pub(super) fn note_key_taken() {
    KEY_TAKEN.with(|taken| taken.set(taken.get() + 1));
}

fn key_taken() -> usize {
    KEY_TAKEN.with(Cell::get)
}

fn move_wall_clock(by: Duration) {
    wall_clock_for_test::move_forward(by);
}

/// Puts the wall clock back to the system's. A buffer begun after the clock
/// moved starts its 30 seconds at the system's time, so a test that types
/// again first puts the clock back.
fn reset_wall_clock() {
    wall_clock_for_test::reset();
}

/// What waits for the panel when it opens.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Setup {
    /// A vault on the unlock screen, enrolled, the sensor in reach.
    TouchId,
    /// No vault at all.
    NothingYet,
    /// A vault on the unlock screen whose file is gone.
    Missing,
}

/// The app locked, with the main window open and the panel closed.
struct Locked {
    state: Entity<AppState>,
    store: Arc<InMemoryBiometricStore>,
    secure: Fake,
    /// What the clipboard service writes to.
    pasteboard: FakePasteboard,
    path: PathBuf,
    /// A window that stands for another app.
    other: AnyWindowHandle,
    _dir: tempfile::TempDir,
}

/// A vault file in `dir` that opens with [`PASSWORD`], holding `titles`.
/// AES-KDF with few rounds keeps the open quick.
fn vault_file(dir: &Path, titles: &[&str]) -> PathBuf {
    let path = dir.join("team-beratung.kdbx");
    let mut database = Database::with_config(DatabaseConfig {
        kdf_config: KdfConfig::Aes { rounds: 1_000 },
        ..DatabaseConfig::default()
    });
    for title in titles {
        database
            .root_mut()
            .add_entry()
            .set_unprotected(fields::TITLE, *title);
    }
    let mut file = std::fs::File::create(&path).expect("create the vault file");
    database
        .save(&mut file, DatabaseKey::new().with_password(PASSWORD))
        .expect("write the vault file");
    path
}

fn locked_app(cx: &mut TestAppContext, setup: Setup) -> Locked {
    locked_app_with(cx, setup, FakeApi::new(), &["NHQ 100", "Salesforce"])
}

/// The app locked as `setup` says, secure input answered by `api`, the vault
/// holding `titles`.
fn locked_app_with(cx: &mut TestAppContext, setup: Setup, api: FakeApi, titles: &[&str]) -> Locked {
    reset_wall_clock();
    KEY_TAKEN.with(|taken| taken.set(0));
    crate::autotype::hotkey::fake::reset();
    crate::platform::activation::fake::reset();
    crate::platform::status_item::fake::reset();
    crate::ui::windows::panel::tests::apps::reset();
    let pasteboard = FakePasteboard::new(AccessBehavior::Default);
    let secure = cx.update(|cx| {
        gpui_component::init(cx);
        actions::init(cx);
        ClipboardService::install_for_test(cx, Box::new(pasteboard.clone()));
        secure::install(cx, api)
    });
    let dir = tempfile::tempdir().expect("a folder for the vault");
    let path = match setup {
        Setup::Missing => dir.path().join("gone").join("team-beratung.kdbx"),
        Setup::TouchId | Setup::NothingYet => vault_file(dir.path(), titles),
    };
    let store = Arc::new(InMemoryBiometricStore::available());
    let id = EnrollmentId::new_random();
    store.enroll(&id, PASSWORD).expect("enrol");
    let mut registry = BiometricRegistry::new();
    registry.upsert(
        path.clone(),
        BiometricEnrollment {
            id,
            keyfile: None,
            enrolled_at: chrono::Local::now(),
        },
    );
    let shared: Arc<dyn BiometricStore> = store.clone();
    let waiting = path.clone();
    let state = cx.new(|cx| {
        let mut state = AppState::with_biometric(shared, registry);
        if setup != Setup::NothingYet {
            state.request_password(waiting, cx);
        }
        state
    });
    // The main window reads the vault's header, as it does at launch.
    cx.update(|cx| crate::app::open_main_window_for_test(cx, state.clone()));
    cx.run_until_parked();
    let other = cx.add_window(|_, _| gpui::EmptyView).into();
    Locked {
        state,
        store,
        secure,
        pasteboard,
        path,
        other,
        _dir: dir,
    }
}

impl Locked {
    /// Opens the panel as the shortcut does. It is not the key window yet.
    fn open_panel(&self, cx: &mut TestAppContext) -> AnyWindowHandle {
        cx.update(panel::open);
        cx.run_until_parked();
        cx.update(|cx| panel::for_test(cx).0)
            .expect("the panel opened")
    }

    fn enables(&self) -> usize {
        self.secure.api.enables()
    }

    fn disables(&self) -> usize {
        self.secure.api.disables()
    }

    /// How often the Touch ID prompt was shown.
    fn retrieves(&self) -> usize {
        self.store.retrieve_calls().len()
    }

    /// The store gives `password` for the vault from now on.
    fn enrolled_password(&self, cx: &mut TestAppContext, password: &str) {
        let id = self.state.read_with(cx, |state, _| {
            state
                .biometric_registry()
                .get(&self.path)
                .expect("the vault is enrolled")
                .id
                .clone()
        });
        self.store.enroll(&id, password).expect("enrol");
    }

    /// The vault's state on the unlock screen, as the panel reads it.
    fn vault_is_open(&self, cx: &mut TestAppContext) -> bool {
        self.state.read_with(cx, |state, _| {
            matches!(state.vault_status(), VaultStatus::Open { .. })
        })
    }
}

/// Return, as the keyboard sends it, without running what it starts: the
/// prompt is up until the test lets the executor run.
fn press_return(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.dispatch_keystroke(
        window,
        Keystroke::parse_with_os("enter", gpui::OperatingSystem::Mac).expect("a keystroke"),
    );
}

fn is_key(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
    window
        .update(cx, |_, window, _| window.is_window_active())
        .expect("the window")
}

/// Return in the panel, and the Touch ID dialog taking key status from the
/// panel right after it, as on a Mac. The window of the other app stands
/// for the dialog: it becomes the key window once Return's handler is done,
/// and the panel's activation observer hears of it before macOS answers.
/// Returns while the prompt is up.
fn return_with_the_dialog(cx: &mut TestAppContext, app: &Locked, panel: AnyWindowHandle) {
    app.other
        .update(cx, |_, window, _| window.activate_window())
        .expect("the window for the dialog");
    press_return(cx, panel);
    while is_key(cx, panel) {
        assert!(cx.executor().tick(), "the dialog never took key status");
    }
    assert_eq!(key_taken(), 0, "macOS answered before the dialog was up");
}

/// A click on the unlock button, as its handler gets it.
fn click_unlock(cx: &mut TestAppContext, panel: AnyWindowHandle) {
    panel
        .update(cx, |_, window, cx| {
            let view = panel::view_for_test(cx).expect("the panel's view");
            view.update(cx, |view, cx| view.on_unlock_click(window, cx));
        })
        .expect("the panel");
    cx.run_until_parked();
}

/// The short state in the open panel's bar.
fn open_note(cx: &mut TestAppContext) -> Option<SharedString> {
    let vm = cx.update(|cx| panel::for_test(cx).1).expect("the model");
    vm.read_with(cx, |vm, _| note(&vm.bar(Default::default())))
}

/// The plain text in the state of `bar`.
fn note(bar: &BarModel) -> Option<SharedString> {
    match &bar.status {
        Some(BarStatus::Note(text)) => Some(text.clone()),
        _ => None,
    }
}

/// What the locked panel says now.
fn said(cx: &mut TestAppContext) -> SharedString {
    view(cx).read_with(cx, |view, cx| sentence(&view.look(cx)))
}

/// Where the panel's last frame drew the element marked `selector`.
fn bounds_of(
    cx: &mut TestAppContext,
    panel: AnyWindowHandle,
    selector: &'static str,
) -> Option<gpui::Bounds<gpui::Pixels>> {
    let mut window = gpui::VisualTestContext::from_window(panel, cx);
    window.run_until_parked();
    window.debug_bounds(selector)
}

/// What the panel searches for now.
fn search(cx: &mut TestAppContext) -> String {
    let vm = cx.update(|cx| panel::for_test(cx).1).expect("the model");
    vm.read_with(cx, |vm, _| vm.query().to_string())
}

/// What the panel's search field holds.
fn search_field(cx: &mut TestAppContext) -> String {
    view(cx).read_with(cx, |view, cx| view.search.read(cx).value().to_string())
}

/// Runs the calling test again in a child process of this test binary
/// whose home and temporary folder are a new, empty directory, and returns
/// `false` once that run has passed. In the child it returns `true`, and
/// the test goes on there. Opening a vault writes the list of recent vaults
/// under the home folder, so every test that opens one runs in a child.
fn in_a_home_of_its_own(test: &str) -> bool {
    const OWN_HOME: &str = "FERRISPASS_TEST_OWN_HOME";
    if let Some(home) = std::env::var_os(OWN_HOME) {
        assert_eq!(
            std::env::var_os("HOME"),
            Some(home),
            "a child run has to have the home it was given"
        );
        return true;
    }
    let home = tempfile::tempdir().expect("a temporary home");
    let module = module_path!()
        .split_once("::")
        .map_or(module_path!(), |(_, rest)| rest);
    let name = format!("{module}::{test}");
    let output = std::process::Command::new(std::env::current_exe().expect("the test binary"))
        .args([name.as_str(), "--exact", "--test-threads=1"])
        .env(OWN_HOME, home.path())
        .env("HOME", home.path())
        .env("TMPDIR", home.path())
        .output()
        .expect("run the test binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("test result: ok. 1 passed"),
        "{name} failed in a home of its own, {}:\n{stdout}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    false
}

fn view(cx: &mut TestAppContext) -> Entity<PanelView> {
    cx.update(|cx| panel::view_for_test(cx))
        .expect("the panel's view")
}

fn dots(cx: &mut TestAppContext) -> usize {
    view(cx).read_with(cx, |view, _| view.locked.dots_for_test())
}

fn has_buffer(cx: &mut TestAppContext) -> bool {
    view(cx).read_with(cx, |view, _| view.locked.has_buffer())
}

fn kind(cx: &mut TestAppContext) -> Kind {
    view(cx).read_with(cx, |view, _| view.locked.kind_for_test())
}

fn panel_is_open(cx: &mut TestAppContext) -> bool {
    cx.update(|cx| panel::is_open(cx))
}

/// Brings `window` to the front, as a click on it does.
fn activate(cx: &mut TestAppContext, window: AnyWindowHandle) {
    window
        .update(cx, |_, window, _| window.activate_window())
        .expect("a window to activate");
    cx.run_until_parked();
}

fn type_into(cx: &mut TestAppContext, window: AnyWindowHandle, text: &str) {
    cx.simulate_input(window, text);
    cx.run_until_parked();
}

fn keys(cx: &mut TestAppContext, window: AnyWindowHandle, keystrokes: &str) {
    for keystroke in keystrokes.split(' ') {
        cx.simulate_keystrokes(window, keystroke);
        panel::tests::let_go(cx, window, keystroke);
    }
}

/// One tick of the locked panel's clock.
fn tick(cx: &mut TestAppContext) {
    cx.executor().advance_clock(TICK);
    cx.run_until_parked();
}

/// The parts `build` makes for `look`, read one by one as assistive
/// technology gets them. For the cases a test sets up by hand; the open
/// panel is read with `drawn_parts`.
fn parts_of(cx: &mut TestAppContext, look: Look) -> Vec<probe::ComponentPart> {
    probe::in_frame(cx, move |_, cx| {
        let focus = cx.focus_handle();
        // Every element by name, so one added to `Built` does not compile
        // until it is read here.
        // A design system button writes its node only once the design system
        // has turned it into GPUI's; its name is `button_name`, which the
        // tests read instead.
        read_parts(build(&look, &focus, cx.ds().colors))
    })
}

/// Every element of `built` but the button, and what the bar says, as the
/// description the panel would hand to VoiceOver.
fn read_parts(built: Built) -> Vec<probe::ComponentPart> {
    let Built {
        field,
        placeholder,
        dots,
        title,
        sentence,
        button: _,
        bar,
    } = built;
    let mut parts = vec![
        probe::part("field", field),
        probe::part("dots", dots),
        probe::part("title", title),
        match sentence {
            Sentence::Plain(text) => probe::part("sentence", text),
            Sentence::Notice(notice) => probe::part("sentence", *notice),
        },
    ];
    parts.extend(placeholder.map(|text| probe::part("placeholder", text)));
    let said = panel::parts::action_bar(&bar).description_text();
    parts.push(probe::part("bar", gpui::Text::new("bar".into(), said)));
    parts
}

/// The parts of the open locked panel as its window draws them: what
/// `locked_parts` builds for the panel's own view as it is now, handlers
/// and text style included, read one by one as assistive technology gets
/// them. The button is not among them: only the design system turns it
/// into a node, so the tests read it by `button_name`.
fn drawn_parts(cx: &mut TestAppContext) -> Vec<probe::ComponentPart> {
    let view = view(cx);
    probe::in_frame(cx, move |_, cx| {
        read_parts(view.update(cx, |view, cx| view.locked_parts(cx)))
    })
}

/// Where `parts` hand `secret`, or two of its characters side by side, to
/// assistive technology more often than `quiet`, the same parts with nothing
/// typed: the part, the property and the text.
fn leaks(
    parts: &[probe::ComponentPart],
    quiet: &[probe::ComponentPart],
    secret: &str,
) -> Vec<String> {
    let chars: Vec<char> = secret.chars().collect();
    let mut pieces = vec![secret.to_string()];
    pieces.extend(chars.windows(2).map(|pair| pair.iter().collect::<String>()));
    let mut found = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        let before = parts[..index]
            .iter()
            .filter(|other| other.name == part.name)
            .count();
        let same = quiet
            .iter()
            .filter(|other| other.name == part.name)
            .nth(before);
        for (property, said) in part.texts() {
            let Some(said) = said else {
                continue;
            };
            let plain = same
                .and_then(|same| same.texts().into_iter().find(|(name, _)| *name == property))
                .and_then(|(_, text)| text)
                .unwrap_or_default();
            for piece in &pieces {
                if said.matches(piece.as_str()).count() > plain.matches(piece.as_str()).count() {
                    found.push(format!(
                        "the {property} of the {} holds {piece:?}: {said:?}",
                        part.name
                    ));
                }
            }
        }
    }
    found
}

// ------------------------------------------------------- secure input --

/// Opened, the panel is not the key window yet: another app is still in
/// front, and the panel opens with `focus: true` all the same. Nothing turns
/// secure input on, and keys typed then go nowhere.
#[gpui::test]
fn an_open_but_inactive_locked_panel_holds_no_secure_input(cx: &mut TestAppContext) {
    let app = locked_app(cx, Setup::TouchId);
    let panel = app.open_panel(cx);
    let active = panel
        .update(cx, |_, window, _| window.is_window_active())
        .expect("the panel");
    assert!(!active, "the test needs a panel that is not key");
    assert_eq!(
        kind(cx),
        Kind::TouchId {
            device_password: false
        }
    );
    assert_eq!(app.enables(), 0, "secure input before the panel was key");
    assert!(!has_buffer(cx));

    type_into(cx, panel, "nh");
    assert_eq!(app.enables(), 0);
    assert_eq!(dots(cx), 0, "keys went in without secure input");
    assert!(!has_buffer(cx));
    assert!(
        app.store.retrieve_calls().is_empty(),
        "opening asked Touch ID"
    );
    assert!(
        app.state
            .read_with(cx, |state, _| state.pending_unlock_path().is_some()),
        "the vault still waits on the unlock screen"
    );
}

/// The panel becoming key turns secure input on once, before any key.
/// Another activation without a wipe in between takes no second Enable, and
/// the keys after it go into the same buffer.
#[gpui::test]
fn activation_takes_secure_input_once_before_the_first_key(cx: &mut TestAppContext) {
    let app = locked_app(cx, Setup::TouchId);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    assert_eq!(app.enables(), 1, "secure input as the panel became key");
    assert!(has_buffer(cx));
    assert_eq!(dots(cx), 0, "before the first key");

    // The observer reports the panel key once more.
    panel
        .update(cx, |_, window, cx| {
            let view = panel::view_for_test(cx).expect("the panel's view");
            view.update(cx, |view, cx| view.on_activation(true, window, cx));
        })
        .expect("the panel");
    cx.run_until_parked();
    type_into(cx, panel, "nhq");
    assert_eq!(
        app.enables(),
        1,
        "a second activation took secure input again"
    );
    assert_eq!(app.disables(), 0);
    assert_eq!(dots(cx), 3);
}

/// When the buffer is wiped while the panel stays key and locked, the next
/// one begins at once, under secure input: after the 30 seconds and after
/// Escape. After closing, and after losing the keyboard to another app, no
/// new one begins.
#[gpui::test]
fn a_wiped_buffer_is_replaced_while_the_panel_is_key_and_locked(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("a_wiped_buffer_is_replaced_while_the_panel_is_key_and_locked") {
        return;
    }
    let app = locked_app(cx, Setup::TouchId);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, "nhq");

    move_wall_clock(Duration::from_secs(31));
    tick(cx);
    reset_wall_clock();
    assert_eq!((app.enables(), app.disables()), (2, 1), "expired");
    assert!(has_buffer(cx), "no new buffer after it expired");
    assert_eq!(dots(cx), 0);
    type_into(cx, panel, "sales");
    assert_eq!(dots(cx), 5, "the new buffer takes keys");

    keys(cx, panel, "escape");
    assert!(panel_is_open(cx), "the first Escape only wipes");
    assert_eq!((app.enables(), app.disables()), (3, 2), "Escape");
    assert!(has_buffer(cx), "no new buffer after Escape");
    assert_eq!(dots(cx), 0);

    cx.update(panel::close);
    cx.run_until_parked();
    assert_eq!((app.enables(), app.disables()), (3, 3), "closed");

    let panel = app.open_panel(cx);
    activate(cx, panel);
    assert_eq!((app.enables(), app.disables()), (4, 3));
    activate(cx, app.other);
    assert!(!panel_is_open(cx));
    assert_eq!(
        (app.enables(), app.disables()),
        (4, 4),
        "losing the keyboard to another app began a new buffer"
    );

    // macOS refuses secure input when the panel takes it back after Touch
    // ID: the text is wiped, and as soon as the panel is key again a new
    // buffer begins under secure input, which macOS gives again, while the
    // vault still opens. The store's password does not open the vault, so
    // the panel stays locked afterwards.
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, "nhq");
    app.enrolled_password(cx, "not the password");
    return_with_the_dialog(cx, &app, panel);
    let refusing =
        cx.update(|cx| secure::install(cx, FakeApi::refusing(HoldError::Os(OsStatus(-50)))));
    while key_taken() == 0 {
        assert!(cx.executor().tick(), "macOS never answered");
    }
    assert_eq!(
        dots(cx),
        0,
        "the text stayed although secure input was refused"
    );
    assert!(!has_buffer(cx));
    assert!(!refusing.held());
    let again = cx.update(|cx| secure::install(cx, FakeApi::new()));
    while !has_buffer(cx) {
        assert!(
            cx.executor().tick(),
            "no new buffer after the refused rearm"
        );
    }
    let under_way = view(cx).read_with(cx, |view, _| view.locked.attempt_for_test().is_some());
    assert!(under_way, "the new buffer waited for the attempt to end");
    assert_eq!(again.api.enables(), 1);
    assert!(again.held());
    assert_eq!(dots(cx), 0);
    cx.run_until_parked();
    assert!(
        !app.vault_is_open(cx),
        "the test needs the vault to stay locked"
    );
    assert!(has_buffer(cx));
    assert_eq!(again.api.enables(), 1, "a second buffer after the attempt");
}

/// macOS refuses secure input: there is no buffer, nothing typed goes in,
/// and the panel sends you to the main window.
#[gpui::test]
fn a_refused_secure_input_sends_to_the_main_window(cx: &mut TestAppContext) {
    let app = locked_app_with(
        cx,
        Setup::TouchId,
        FakeApi::refusing(HoldError::Os(OsStatus(-50))),
        &["NHQ 100"],
    );
    let panel = app.open_panel(cx);
    activate(cx, panel);
    assert_eq!(kind(cx), Kind::NeedsMainWindow);
    assert!(!has_buffer(cx));
    type_into(cx, panel, "nhq");
    assert_eq!(dots(cx), 0, "keys went in without secure input");
    assert!(!app.secure.held());
}

// ---------------------------------------------- the buffer and its clock --

/// The tick wipes the buffer once its 30 seconds are up, and secure input
/// goes with it.
#[gpui::test]
fn the_tick_calls_expire_if_due(cx: &mut TestAppContext) {
    let app = locked_app(cx, Setup::TouchId);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, "nhq");
    move_wall_clock(Duration::from_secs(29));
    tick(cx);
    assert_eq!(dots(cx), 3, "wiped before the 30 seconds were up");
    assert_eq!(app.disables(), 0);

    move_wall_clock(Duration::from_secs(1));
    tick(cx);
    assert_eq!(dots(cx), 0, "the tick left the text after 30 seconds");
    assert_eq!(app.disables(), 1, "secure input stayed with the old buffer");
}

/// A key wipes the buffer too once its 30 seconds are up, before it does
/// anything, without a tick first: Backspace and a character each find the
/// old text gone with its secure input, and a new buffer under secure input
/// of its own, which the character is the first key of.
#[gpui::test]
fn a_key_calls_expire_if_due(cx: &mut TestAppContext) {
    let app = locked_app(cx, Setup::TouchId);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    // GPUI's clock stays where it is from here on, so no tick runs.
    for (key, left) in [("backspace", 0), ("s", 1)] {
        type_into(cx, panel, "nhq");
        move_wall_clock(Duration::from_secs(30));
        let (enables, disables) = (app.enables(), app.disables());
        keys(cx, panel, key);
        reset_wall_clock();
        assert_eq!(dots(cx), left, "{key}: the key found the old text");
        assert_eq!(
            (app.enables(), app.disables()),
            (enables + 1, disables + 1),
            "{key}: the old buffer's secure input, then the new one's"
        );
        assert!(app.secure.held(), "{key}");
    }
}

/// Every way of closing the locked panel wipes what was typed and lets go
/// of secure input: the shortcut, Cmd+W, and Escape with nothing typed.
#[gpui::test]
fn closing_the_locked_panel_wipes_the_buffer(cx: &mut TestAppContext) {
    let app = locked_app(cx, Setup::TouchId);
    for (how, close) in [
        ("the shortcut", None),
        ("Cmd+W", Some("cmd-w")),
        ("Escape, twice", Some("escape escape")),
    ] {
        let panel = app.open_panel(cx);
        activate(cx, panel);
        type_into(cx, panel, "nhq");
        let view = view(cx);
        let before = app.disables();
        match close {
            None => {
                cx.update(panel::toggle);
                cx.run_until_parked();
            }
            Some(keystrokes) => keys(cx, panel, keystrokes),
        }
        assert!(!panel_is_open(cx), "{how} left the panel open");
        assert!(
            app.disables() > before,
            "{how}: secure input stayed on after closing"
        );
        assert!(!app.secure.held(), "{how}");
        view.read_with(cx, |view, _| {
            assert!(
                !view.locked.has_buffer(),
                "{how}: the buffer outlived the panel"
            );
            assert_eq!(view.locked.dots_for_test(), 0, "{how}");
        });
    }
}

/// A click into another app closes the locked panel and wipes the buffer.
#[gpui::test]
fn a_click_outside_wipes_and_closes(cx: &mut TestAppContext) {
    let app = locked_app(cx, Setup::TouchId);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, SENTINEL);
    let view = view(cx);
    activate(cx, app.other);
    assert!(!panel_is_open(cx));
    assert_eq!(app.disables(), 1);
    assert!(!app.secure.held());
    view.read_with(cx, |view, _| assert!(!view.locked.has_buffer()));
}

/// Escape wipes what was typed and the panel stays; the next Escape closes
/// it.
#[gpui::test]
fn escape_wipes_and_closes(cx: &mut TestAppContext) {
    let app = locked_app(cx, Setup::TouchId);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, "nhq");
    keys(cx, panel, "escape");
    assert!(panel_is_open(cx));
    assert_eq!(dots(cx), 0, "Escape left the text");
    assert_eq!(app.disables(), 1);
    keys(cx, panel, "escape");
    assert!(!panel_is_open(cx), "the second Escape closes");
    assert_eq!(app.disables(), 2);
    assert!(!app.secure.held());
}

// --------------------------------------------------- what it shows --

/// The field shows a dot for each key and never the keys: its node is a
/// text input named "Search" without a value, the dots are a text without
/// an id and a role, so GPUI writes no node for them, and no part holds the
/// typed text, nor two of its characters side by side more often than with
/// another text typed. The parts are read as the panel's window draws them, from
/// its own view, before and after typing. The button, which `drawn_parts`
/// does not read, is left to the two scans of the source:
/// `only_the_dots_show_how_much_was_typed` reads `build` and `button`, and
/// `only_build_names_what_the_locked_panel_draws` the rest of `locked.rs`.
#[gpui::test]
fn typed_keys_show_as_dots_and_never_as_a_value(cx: &mut TestAppContext) {
    let app = locked_app(cx, Setup::TouchId);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    // Another text than the one looked for, so that the sentence and the
    // bar say the same in both readings.
    type_into(cx, panel, "x");
    let quiet = drawn_parts(cx);
    assert!(is_key(cx, panel), "reading the panel took its keyboard");
    keys(cx, panel, "backspace");
    type_into(cx, panel, "sp-t");
    assert_eq!(dots(cx), 4);
    type_into(cx, panel, &SENTINEL[4..]);
    assert_eq!(dots(cx), SENTINEL.chars().count());

    let parts = drawn_parts(cx);
    assert_eq!(
        dots(cx),
        SENTINEL.chars().count(),
        "reading the panel wiped the text"
    );
    let field = parts
        .iter()
        .find(|part| part.name == "field")
        .expect("the field");
    assert_eq!(field.role, Some(Role::TextInput));
    assert_eq!(field.node.label(), Some(tr!("a11y.search").as_ref()));
    assert_eq!(field.node.value(), None, "the field has a value");
    let dots = parts
        .iter()
        .find(|part| part.name == "dots")
        .expect("the dots");
    assert_eq!(dots.role, None, "the dots have a node");
    assert_eq!(dots.id, None, "the dots have a node");
    // What the dots draw, which GPUI writes into no node for a text without
    // an id.
    assert_eq!(
        dots.node.value(),
        Some("\u{2022}".repeat(SENTINEL.chars().count()).as_str()),
        "a dot per key"
    );
    let found = leaks(&parts, &quiet, SENTINEL);
    assert!(
        found.is_empty(),
        "the typed text reaches assistive technology:\n{}",
        found.join("\n")
    );
}

/// In the locked panel no copy does anything: not Cmd+C, not the other copy
/// keys, not the field's own Copy and Cut as the Edit menu sends them, and
/// not after Select All. What was typed ahead stays where it is and reaches
/// neither the pasteboard GPUI writes to nor the clipboard service.
#[gpui::test]
fn no_copy_key_gets_the_typed_ahead_text_out_of_the_locked_panel(cx: &mut TestAppContext) {
    let app = locked_app(cx, Setup::TouchId);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, SENTINEL);
    let typed = SENTINEL.chars().count();
    assert_eq!(dots(cx), typed, "the test needs text");
    cx.executor().advance_clock(locked_panel::RETURN_SETTLE);
    let untouched = |cx: &mut TestAppContext, step: &str| {
        assert_eq!(cx.read_from_clipboard(), None, "{step}: an ordinary copy");
        assert_eq!(app.pasteboard.ledger().writes, 0, "{step}: a secret copy");
        assert_eq!(dots(cx), typed, "{step} changed what was typed");
        assert!(panel_is_open(cx), "{step} closed the panel");
    };
    for keystrokes in [
        "cmd-c",
        "cmd-a cmd-c",
        "cmd-x",
        "cmd-shift-c",
        "alt-cmd-c",
        "cmd-shift-u",
    ] {
        keys(cx, panel, keystrokes);
        untouched(cx, keystrokes);
    }
    let sent: [(&str, Box<dyn gpui::Action>); 8] = [
        ("Copy", Box::new(gpui_component::input::Copy)),
        ("Cut", Box::new(gpui_component::input::Cut)),
        ("Copy Username", Box::new(actions::CopyUsername)),
        ("Copy Password", Box::new(actions::CopyPassword)),
        ("Copy One-Time Code", Box::new(actions::CopyCode)),
        ("the user name key", Box::new(actions::PanelCopyUsername)),
        ("the password key", Box::new(actions::PanelCopyPassword)),
        ("the code key", Box::new(actions::PanelCopyCode)),
    ];
    for (step, action) in sent {
        panel
            .update(cx, |_, window, cx| window.dispatch_action(action, cx))
            .expect("the panel");
        cx.run_until_parked();
        untouched(cx, step);
    }
}

/// Each locked case says its sentence. The unlock button shows for Touch ID
/// only, and says "Mac password" when no sensor is in reach; the cases only
/// the main window helps with have a button that opens it, and there is none
/// while an unlock is under way. The bar repeats neither the button nor the
/// sentence: next to Touch ID it offers to open FerrisPass, and in every
/// other case it is empty.
#[gpui::test]
fn every_locked_case_renders_its_sentence(cx: &mut TestAppContext) {
    let cases = [
        (
            Kind::TouchId {
                device_password: false,
            },
            tr!("quick.locked.typed_ahead"),
            Some(tr!("quick.locked.unlock_touch_id")),
        ),
        (
            Kind::TouchId {
                device_password: true,
            },
            tr!("quick.locked.typed_ahead"),
            Some(tr!("quick.locked.unlock_mac_password")),
        ),
        (
            Kind::NeedsMainWindow,
            tr!("quick.locked.needs_main_window"),
            Some(tr!("quick.locked.open_app")),
        ),
        (
            Kind::NotSetUp,
            tr!("quick.locked.set_up_first"),
            Some(tr!("quick.locked.set_up")),
        ),
        (
            Kind::FileMissing(PathBuf::from("/Volumes/x/team-beratung.kdbx")),
            tr!("quick.locked.file_missing"),
            Some(tr!("quick.locked.open_app")),
        ),
        (Kind::Unlocking, tr!("quick.locked.typed_ahead"), None),
    ];
    for (kind, said, button) in cases {
        let shown_as = |dots| Look {
            kind: kind.clone(),
            dots,
            asks: false,
            reads: false,
            notice: None,
            hint: None,
            another_is_open: false,
            figure: Figure::Asleep,
        };
        let parts = parts_of(cx, shown_as(0));
        let value = |name: &str| {
            let part = parts.iter().find(|part| part.name == name).expect(name);
            assert_eq!(part.role, Some(Role::Label), "{kind:?}: {name}");
            part.node.value().map(str::to_string)
        };
        assert_eq!(value("sentence"), Some(said.to_string()), "{kind:?}");
        let expected = match &kind {
            Kind::NotSetUp => tr!("quick.locked.not_set_up"),
            Kind::Unlocking => tr!("quick.locked.unlocking"),
            Kind::FileMissing(_) => tr!("quick.locked.file_missing_title"),
            _ => tr!("quick.locked.title"),
        };
        assert_eq!(value("title"), Some(expected.to_string()), "{kind:?}");
        assert_eq!(button_name(&kind), button, "{kind:?}");
        let touch_id = matches!(kind, Kind::TouchId { .. });
        for dots in [0, 3] {
            let expected = BarModel {
                open_app: touch_id,
                ..BarModel::default()
            };
            let shown = bar(&shown_as(dots));
            assert!(shown == expected, "{kind:?}, {dots} typed: the bar");
        }
        // What the bar offers is another way than the button's.
        assert!(!(touch_id && button == Some(tr!("quick.locked.open_app"))));
    }
}

/// Return opens the main window where only that helps, as the button does.
/// While the header of the vault on the unlock screen is still being read,
/// Touch ID may follow, so Return does nothing yet.
#[gpui::test]
fn return_opens_the_main_window_where_only_that_helps(
    cx: &mut TestAppContext,
    nothing: &mut TestAppContext,
    missing: &mut TestAppContext,
) {
    // An app each, since the services of an app are installed once.
    for (cx, setup) in [(nothing, Setup::NothingYet), (missing, Setup::Missing)] {
        let app = locked_app(cx, setup);
        let panel = app.open_panel(cx);
        activate(cx, panel);
        keys(cx, panel, "enter");
        assert!(!panel_is_open(cx), "{setup:?}: the panel stayed");
        assert_eq!(app.retrieves(), 0, "{setup:?}: Touch ID");
    }

    let app = locked_app(cx, Setup::TouchId);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    app.state
        .update(cx, |state, _| state.assume_kdf_check_running());
    assert_eq!(
        app.state
            .read_with(cx, |state, _| { locked_panel::kind(state, false) }),
        Kind::NeedsMainWindow,
        "the test needs a header that is still being read"
    );
    panel
        .update(cx, |_, window, cx| {
            let view = panel::view_for_test(cx).expect("the panel's view");
            view.update(cx, |view, cx| view.on_return(window, cx));
        })
        .expect("the panel");
    assert!(panel_is_open(cx), "Return left before the header was read");
    assert_eq!(app.retrieves(), 0);

    // The button does not promise Return meanwhile. A click still works.
    let view = view(cx);
    view.update(cx, |view, cx| view.read_kind(cx));
    let look = view.read_with(cx, |view, cx| view.look(cx));
    assert_eq!(look.kind, Kind::NeedsMainWindow);
    assert!(look.reads);
    let is_default = |reads| button(&look.kind, reads).expect("a button").is_default();
    assert!(!is_default(true));
    assert!(is_default(false));
}

/// Next to Touch ID the bar offers to open FerrisPass: a click on it closes
/// the panel, as Cmd+O does, and asks for no Touch ID.
#[gpui::test]
fn the_bar_of_the_locked_panel_opens_ferrispass(cx: &mut TestAppContext) {
    let app = locked_app(cx, Setup::TouchId);
    for by_key in [false, true] {
        let panel = app.open_panel(cx);
        activate(cx, panel);
        let button = bounds_of(cx, panel, "fp-action-bar-buttons").expect("the button");
        if by_key {
            keys(cx, panel, "cmd-o");
        } else {
            let mut window = gpui::VisualTestContext::from_window(panel, cx);
            window.simulate_click(button.center(), gpui::Modifiers::none());
            cx.run_until_parked();
        }
        assert!(!panel_is_open(cx), "by key: {by_key}: the panel stayed");
        assert_eq!(app.retrieves(), 0, "by key: {by_key}: Touch ID");
    }
}

/// He is not there while any vault behind the lock holds changes that are in no
/// file: not over a lock that waits for a save, not once somebody unlocks that
/// vault, and not over another one either. His place stays.
#[gpui::test]
fn ferris_stays_away_while_changes_are_only_in_memory(cx: &mut TestAppContext) {
    // The folder of the vault does not exist.
    let app = crate::ui::windows::panel::tests::open_app(cx, &[]);
    let is_there = |cx: &mut TestAppContext| {
        in_large_text(cx);
        let panel = app.open_panel(cx);
        activate(cx, panel);
        assert_he_has_his_place(cx, panel);
        let is_there = bounds_of(cx, panel, "fp-ferris").is_some();
        cx.update(panel::close_and_forget);
        cx.run_until_parked();
        is_there
    };
    app.state.update(cx, |state, cx| state.save_async(cx));
    cx.run_until_parked();
    cx.update(|cx| {
        crate::app::services::lock::lock_all(crate::app::services::lock::LockReason::Menu, cx);
    });
    cx.run_until_parked();
    let status = |cx: &mut TestAppContext| {
        app.state
            .read_with(cx, |state, _| match state.vault_status() {
                VaultStatus::LockedPendingSave => "waits for a save",
                VaultStatus::AwaitingPassword { .. } => "asks for a password",
                _ => "something else",
            })
    };
    assert_eq!(status(cx), "waits for a save");
    assert!(!is_there(cx), "over a lock that waits for a save");

    app.state.update(cx, |state, cx| {
        state.pretend_the_reason_is(crate::keepass::SaveTrouble::BothChanged, cx);
        state.unlock_unsaved_vault(cx);
    });
    cx.run_until_parked();
    assert_eq!(status(cx), "asks for a password");
    assert!(!is_there(cx), "while somebody unlocks it");

    app.state.update(cx, |state, cx| {
        state.request_password("/nowhere/Other.kdbx".into(), cx);
    });
    cx.run_until_parked();
    assert_eq!(status(cx), "asks for a password");
    assert!(!is_there(cx), "over another vault");
}

/// Over a file that is gone Ferris holds the empty chest, and nobody is there
/// while the lock waits for a save: something can still be lost then.
#[gpui::test]
fn the_figure_goes_with_the_sentence(cx: &mut TestAppContext) {
    let kinds = [
        Kind::NotSetUp,
        Kind::NeedsMainWindow,
        Kind::Unlocking,
        Kind::TouchId {
            device_password: false,
        },
    ];
    for kind in &kinds {
        assert_eq!(figure(kind, false), Figure::Asleep);
        assert_eq!(figure(kind, true), Figure::Away);
    }
    let gone = Kind::FileMissing(PathBuf::from("/Volumes/x/team-beratung.kdbx"));
    assert_eq!(figure(&gone, false), Figure::Beside(Snag::Nothing));

    let app = locked_app(cx, Setup::Missing);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    let mut window = gpui::VisualTestContext::from_window(panel, cx);
    assert!(window.debug_bounds("fp-ferris").is_some());
    assert!(!crate::ui::ds::components::ferris::drawings::asleep());
}

/// What the pointer has set off over one file that is gone does not go on over
/// another one.
#[gpui::test]
fn ferris_moves_for_one_file_alone(cx: &mut TestAppContext) {
    let app = locked_app(cx, Setup::Missing);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    let is_still = || FerrisMoment::beside("", Snag::Nothing).rests_there();
    assert!(is_still());
    let him = bounds_of(cx, panel, "fp-ferris").expect("him").center();
    let mut window = gpui::VisualTestContext::from_window(panel, cx);
    window.simulate_mouse_move(him, None, gpui::Modifiers::none());
    window.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    gpui::VisualTestContext::from_window(panel, cx)
        .update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    assert!(!is_still(), "the pointer sets him off");
    app.state.update(cx, |state, cx| {
        state.request_password("/nowhere/Other.kdbx".into(), cx);
    });
    // Before the main window comes to the front, which stops him as well.
    assert!(is_still(), "he goes on over another file");
}

fn in_large_text(cx: &mut TestAppContext) {
    use crate::app::settings::{TextSize, ThemeChoice};
    cx.update(|cx| crate::ui::ds::apply_choice(ThemeChoice::Light, TextSize::Large, None, cx));
}

/// His place has its whole size in large text, with the title below it and the
/// button below that.
fn assert_he_has_his_place(cx: &mut TestAppContext, panel: AnyWindowHandle) {
    use crate::app::settings::TextSize;
    let [large, usual] = [TextSize::Large, TextSize::Standard].map(crate::ui::ds::text_size_points);
    let mut part = |name| bounds_of(cx, panel, name).unwrap_or_else(|| panic!("{name}"));
    let place = part("fp-locked-figure");
    let whole = [1., 0.8].map(|side| FERRIS_WIDTH * side * large / usual);
    for (side, whole) in [place.size.width, place.size.height].into_iter().zip(whole) {
        assert!((side - px(whole)).abs() < px(0.1), "{place:?}");
    }
    let title = part("fp-panel-page-title");
    assert!(title.top() >= place.bottom(), "{place:?}, {title:?}");
    assert!(part("fp-panel-page-buttons").top() > title.bottom());
}

/// The panel says all it can at once: what went wrong, a hint in the bar and
/// the button.
#[gpui::test]
fn he_keeps_his_place_in_large_text(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("he_keeps_his_place_in_large_text") {
        return;
    }
    let app = locked_app(cx, Setup::TouchId);
    in_large_text(cx);
    let panel = panel::tests::open_with_overflow_hint(cx, app.state.clone());
    activate(cx, panel);
    view(cx).update(cx, |view, cx| {
        view.locked.notice = Some(Notice::Failed);
        cx.notify();
    });
    assert_eq!(said(cx), tr!("quick.locked.failed"));
    assert!(view(cx).read_with(cx, |view, cx| view.look(cx).hint.is_some()));
    assert_he_has_his_place(cx, panel);
}

/// When the vault's file goes away under typed text, the field goes, and so
/// do the text and secure input: nothing takes keys that nobody sees.
/// Return then opens the main window.
#[gpui::test]
fn typed_text_goes_when_the_field_goes(cx: &mut TestAppContext) {
    let app = locked_app(cx, Setup::TouchId);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, "nhq");
    assert!(app.secure.held());
    std::fs::remove_file(&app.path).expect("remove the vault file");
    app.state.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert!(matches!(kind(cx), Kind::FileMissing(_)));
    assert_eq!(dots(cx), 0);
    assert!(!has_buffer(cx));
    assert!(!app.secure.held(), "secure input without a field");
    keys(cx, panel, "enter");
    assert!(!panel_is_open(cx), "Return opens the main window");
}

/// The key that finds the typed text expired starts the next one, and the
/// panel still says that the text before it is gone.
#[gpui::test]
fn a_key_after_30_seconds_says_that_the_text_is_gone(cx: &mut TestAppContext) {
    let app = locked_app(cx, Setup::TouchId);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, "nhq");
    let s = Keystroke::parse_with_os("s", gpui::OperatingSystem::Mac).expect("a key");
    panel
        .update(cx, |_, window, cx| {
            move_wall_clock(Duration::from_secs(31));
            window.dispatch_keystroke(s, cx);
            reset_wall_clock();
        })
        .expect("the panel");
    cx.run_until_parked();
    assert_eq!(dots(cx), 1, "the next text begins with this key");
    assert_eq!(said(cx), tr!("quick.locked.expired"));
    type_into(cx, panel, "a");
    assert_eq!(said(cx), tr!("quick.locked.search_waits"));
}

/// macOS gives secure input, then refuses it once the Touch ID dialog has
/// gone: the text is dropped, no field is left that takes keys, also when the
/// state changes while the vault opens, and the open panel says that the text
/// is gone.
#[gpui::test]
fn text_lost_to_a_refused_secure_input_is_said(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("text_lost_to_a_refused_secure_input_is_said") {
        return;
    }
    let app = locked_app(cx, Setup::TouchId);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, "nhq");
    return_with_the_dialog(cx, &app, panel);
    app.secure.api.refuse_enables(OsStatus(-50));
    while key_taken() == 0 || !is_key(cx, panel) {
        assert!(cx.executor().tick(), "macOS never answered");
    }
    assert!(
        !app.vault_is_open(cx),
        "the test needs the vault still opening"
    );
    app.state.update(cx, |_, cx| cx.notify());
    let shown = view(cx).update(cx, |view, cx| {
        view.read_kind(cx);
        view.look(cx)
    });
    assert_eq!(
        shown.kind,
        Kind::NeedsMainWindow,
        "a field without a buffer"
    );
    assert_eq!(shown.dots, 0);
    cx.run_until_parked();
    assert!(app.vault_is_open(cx));
    assert_eq!(search(cx), "");
    assert_eq!(open_note(cx), Some(tr!("quick.footer.typed_dropped")));
}

/// The vault opens with nothing typed: there is no search to look at, and the
/// vault counts as open before the next one, so an exact match takes Return
/// at once.
#[gpui::test]
fn an_unlock_without_a_search_is_no_search(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("an_unlock_without_a_search_is_no_search") {
        return;
    }
    let app = locked_app(cx, Setup::TouchId);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    keys(cx, panel, "enter");
    assert!(app.vault_is_open(cx));
    assert_eq!(open_note(cx), None);
    let vm = cx.update(|cx| panel::for_test(cx).1).expect("the model");
    let debug = vm.read_with(cx, |vm, _| format!("{vm:?}"));
    assert!(debug.contains("vault_came_after_query: false"), "{debug}");
}

/// VoiceOver reads the field with what the page says: that FerrisPass is
/// locked, and what to do. Nothing typed is in it.
#[gpui::test]
fn the_field_says_that_ferrispass_is_locked(cx: &mut TestAppContext) {
    let app = locked_app(cx, Setup::TouchId);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    for (typed, sentence) in [
        ("", tr!("quick.locked.typed_ahead")),
        (SENTINEL, tr!("quick.locked.search_waits")),
    ] {
        type_into(cx, panel, typed);
        let parts = drawn_parts(cx);
        let field = parts.iter().find(|part| part.name == "field");
        let node = &field.expect("the field").node;
        assert_eq!(node.label(), Some(tr!("a11y.search").as_ref()));
        let said = format!("{}. {sentence}", tr!("quick.locked.title"));
        assert_eq!(node.description(), Some(said.as_str()));
    }
}

/// FerrisPass is not locked while another vault is open behind the panel. The
/// title and VoiceOver speak of the one in the main window then, and follow
/// when the other one is locked or unlocked under the open panel.
#[gpui::test]
fn the_title_is_about_one_vault_while_another_is_open(cx: &mut TestAppContext) {
    let app = locked_app(cx, Setup::TouchId);
    let open_another = |cx: &mut TestAppContext| {
        let other = app.state.update(cx, |state, cx| {
            let path = Path::new("/nonexistent/ferrispass-locked-tests/Other.kdbx");
            let other = state.open_in_front_for_test(path, Database::new());
            state.request_password(app.path.clone(), cx);
            cx.notify();
            other
        });
        cx.run_until_parked();
        other
    };
    let says = |cx: &mut TestAppContext| {
        let parts = drawn_parts(cx);
        let node = |name: &str| {
            let part = parts.iter().find(|part| part.name == name);
            &part.expect(name).node
        };
        let title = node("title").value().map(str::to_string);
        let field = node("field").description().map(str::to_string);
        (title.expect("a title"), field.expect("a description"))
    };
    let all = "FerrisPass is locked";
    let one = "The vault in the main window is locked";
    let starts = "Your search starts after unlocking.";

    let other = open_another(cx);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    let hint = "You can already type your search.";
    assert_eq!(says(cx), (one.into(), format!("{one}. {hint}")));
    type_into(cx, panel, "nhq");
    assert_eq!(says(cx), (one.into(), format!("{one}. {starts}")));

    let drawn = Rc::new(Cell::new(0));
    let counts = drawn.clone();
    let shown = view(cx);
    cx.update(|cx| cx.observe(&shown, move |_, _| counts.set(counts.get() + 1)))
        .detach();
    app.state.update(cx, |state, cx| {
        state.close_for_test(other);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(drawn.take() > 0, "the panel is drawn again");
    assert_eq!(says(cx), (all.into(), format!("{all}. {starts}")));
    open_another(cx);
    assert!(drawn.take() > 0, "and once more");
    assert_eq!(says(cx), (one.into(), format!("{one}. {starts}")));
    assert!(panel_is_open(cx));
}

/// "There" is the main window, so it stands below the title that names it and
/// nowhere else. No page names it twice.
#[test]
fn there_is_said_below_the_main_window_only() {
    let touch_id = |device_password| Kind::TouchId { device_password };
    let kinds = [
        touch_id(false),
        touch_id(true),
        Kind::NeedsMainWindow,
        Kind::NotSetUp,
        Kind::FileMissing(PathBuf::from("/Volumes/x/team-beratung.kdbx")),
        Kind::Unlocking,
    ];
    let notices = [None, Some(Notice::Failed), Some(Notice::Expired)];
    for (language, window) in [
        (Language::English, "main window"),
        (Language::German, "Hauptfenster"),
    ] {
        shown_in::with(language, || {
            let mut there = 0;
            for (at, kind) in kinds.iter().enumerate() {
                for case in 0..24 {
                    let look = Look {
                        kind: kind.clone(),
                        dots: 3 * (case & 1),
                        asks: case & 2 != 0,
                        reads: false,
                        notice: notices[case / 8],
                        hint: None,
                        another_is_open: case & 4 != 0,
                        figure: Figure::Asleep,
                    };
                    let said = described(&look);
                    assert!(said.matches(window).count() <= 1, "{at}, {case}");
                    if sentence(&look) == tr!("quick.locked.unlock_there") {
                        assert_eq!(title(&look), tr!("quick.locked.title_of_one"));
                        there += 1;
                    }
                }
            }
            assert_eq!(there, 12, "without Touch ID and with another one open");
        });
    }
}

/// Nobody looks for a password field that could not help: the page does not say
/// that anything is locked, also while another vault is open. It names no vault.
#[test]
fn a_missing_file_is_the_title() {
    for language in Language::ALL {
        shown_in::with(language, || {
            for another_is_open in [false, true] {
                let look = Look {
                    kind: Kind::FileMissing(PathBuf::from("/Volumes/x/team-beratung.kdbx")),
                    figure: Figure::Beside(Snag::Nothing),
                    dots: 0,
                    asks: false,
                    reads: false,
                    notice: None,
                    hint: None,
                    another_is_open,
                };
                assert_eq!(title(&look), tr!("quick.locked.file_missing_title"));
                let says = described(&look).to_lowercase();
                for word in ["locked", "gesperrt", "beratung"] {
                    assert!(!says.contains(word), "{language:?} {word}");
                }
            }
        });
    }
}

/// Whether there is one vault or several, the page counts none. While all are
/// locked it has the words of the lock screen.
#[test]
fn the_locked_panel_does_not_count_the_vaults() {
    let titled = |another_is_open| {
        title(&Look {
            kind: Kind::NeedsMainWindow,
            dots: 0,
            asks: false,
            reads: false,
            notice: None,
            hint: None,
            another_is_open,
            figure: Figure::Asleep,
        })
    };
    for language in Language::ALL {
        shown_in::with(language, || {
            assert_eq!(titled(false), tr!("lock.title"));
            let words = [
                titled(false),
                titled(true),
                tr!("quick.locked.typed_ahead"),
                tr!("quick.locked.search_waits"),
                tr!("quick.locked.failed"),
                tr!("quick.locked.expired"),
                tr!("quick.locked.unlocking"),
                tr!("quick.locked.touch_id_reason"),
                tr!("quick.locked.needs_main_window"),
                tr!("quick.locked.unlock_there"),
                tr!("quick.locked.file_missing_title"),
                tr!("quick.locked.file_missing"),
            ];
            for words in words {
                let several = ["vaults", "tresore"];
                let says = words.to_lowercase();
                assert!(!several.iter().any(|it| says.contains(it)), "{words}");
            }
        });
    }
}

/// Text that runs out while the Touch ID dialog is up is named, whether the
/// vault opens or the prompt is cancelled.
#[gpui::test]
fn text_that_runs_out_under_the_dialog_is_said(
    cx: &mut TestAppContext,
    cancelled: &mut TestAppContext,
) {
    if !in_a_home_of_its_own("text_that_runs_out_under_the_dialog_is_said") {
        return;
    }
    for (cx, cancel) in [(cx, false), (cancelled, true)] {
        let app = locked_app(cx, Setup::TouchId);
        let panel = app.open_panel(cx);
        activate(cx, panel);
        type_into(cx, panel, "nhq");
        if cancel {
            app.store.fail_next_retrieve(BiometricError::UserCancelled);
        }
        return_with_the_dialog(cx, &app, panel);
        move_wall_clock(Duration::from_secs(31));
        // The tick itself, before macOS answers.
        panel
            .update(cx, |_, window, cx| {
                let view = panel::view_for_test(cx).expect("the panel's view");
                view.update(cx, |view, cx| view.tick(window, cx));
            })
            .expect("the panel");
        assert_eq!(dots(cx), 0, "the tick dropped the text");
        cx.run_until_parked();
        assert_eq!(app.vault_is_open(cx), !cancel);
        if cancel {
            assert_eq!(said(cx), tr!("quick.locked.expired"));
        } else {
            assert_eq!(open_note(cx), Some(tr!("quick.footer.typed_dropped")));
        }
        reset_wall_clock();
    }
}

/// A failed unlock says so until the text changes; a cancelled or withdrawn one
/// says nothing. Text dropped after its 30 seconds is named as well.
#[gpui::test]
fn a_failed_unlock_and_expired_text_are_said(
    cx: &mut TestAppContext,
    failed: &mut TestAppContext,
    other: &mut TestAppContext,
) {
    let app = locked_app(cx, Setup::TouchId);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    let idle = tr!("quick.locked.typed_ahead");
    assert_eq!(said(cx), idle);

    app.store.fail_next_retrieve(BiometricError::UserCancelled);
    press_return(cx, panel);
    cx.run_until_parked();
    assert_eq!(said(cx), idle, "cancelling is no failure");
    app.store.fail_next_retrieve(BiometricError::Interrupted);
    press_return(cx, panel);
    cx.run_until_parked();
    assert_eq!(said(cx), idle, "macOS withdrew the prompt");
    panel::tests::let_go(cx, panel, "enter");

    app.enrolled_password(cx, "not the password");
    press_return(cx, panel);
    cx.run_until_parked();
    if !matches!(kind(cx), Kind::TouchId { .. }) {
        assert_eq!(said(cx), tr!("quick.locked.needs_main_window"));
    }

    let cx = failed;
    let app = locked_app(cx, Setup::TouchId);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    app.store.fail_next_retrieve(BiometricError::AuthFailed);
    keys(cx, panel, "enter");
    assert!(matches!(kind(cx), Kind::TouchId { .. }));
    assert_eq!(said(cx), tr!("quick.locked.failed"));
    keys(cx, panel, "backspace");
    let unchanged = said(cx);
    assert_eq!(unchanged, tr!("quick.locked.failed"), "nothing changed");
    type_into(cx, panel, "n");
    assert_eq!(said(cx), tr!("quick.locked.search_waits"));

    let cx = other;
    let app = locked_app(cx, Setup::TouchId);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, "nhq");
    assert_eq!(said(cx), tr!("quick.locked.search_waits"));
    move_wall_clock(Duration::from_secs(31));
    tick(cx);
    assert_eq!(said(cx), tr!("quick.locked.expired"));
    reset_wall_clock();
    type_into(cx, panel, "n");
    assert_eq!(said(cx), tr!("quick.locked.search_waits"));
}

/// The locked panel shows a field where it takes keys, in the place and the
/// size of the search in the open panel, and no field where it takes none.
/// The bar is where it was too, and the window has the size it had: nothing
/// moves when the vault opens.
#[gpui::test]
fn the_locked_field_stands_where_the_search_will(
    cx: &mut TestAppContext,
    missing: &mut TestAppContext,
) {
    if !in_a_home_of_its_own("the_locked_field_stands_where_the_search_will") {
        return;
    }
    let app = locked_app(missing, Setup::Missing);
    let panel = app.open_panel(missing);
    activate(missing, panel);
    let text = bounds_of(missing, panel, "fp-search-line-text");
    assert_eq!(text, None, "no keys taken");
    let without_a_field = bounds_of(missing, panel, "fp-panel-page");

    let app = locked_app(cx, Setup::TouchId);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    let size = |cx: &mut TestAppContext| {
        panel
            .update(cx, |_, window, _| window.viewport_size())
            .expect("the panel")
    };
    let frame = |cx: &mut TestAppContext| {
        let parts = [
            "fp-search-line",
            "fp-search-line-glyph",
            "fp-search-line-text",
            "fp-search-line-edge",
            "fp-action-bar",
        ];
        (size(cx), parts.map(|part| bounds_of(cx, panel, part)))
    };
    assert_eq!(
        bounds_of(cx, panel, "fp-panel-page"),
        without_a_field,
        "the page stands where it does without the field"
    );
    let locked = frame(cx);
    assert!(locked.1.iter().all(Option::is_some), "{locked:?}");
    // The caret stands at the start of the text, and the placeholder begins
    // there too: the caret takes no room.
    let caret = drawn_caret(cx, panel);
    let text = bounds_of(cx, panel, "fp-search-line-text").expect("the field");
    let placeholder = bounds_of(cx, panel, "fp-locked-placeholder").expect("a placeholder");
    assert_eq!(placeholder.left(), text.left(), "the caret pushes the text");
    assert_eq!(caret.left(), text.left());
    let page = |cx: &mut TestAppContext| {
        ["fp-panel-page-title", "fp-panel-page-text"]
            .map(|part| bounds_of(cx, panel, part).expect(part).origin.y)
    };
    let title = page(cx);
    type_into(cx, panel, "nhq");
    assert_eq!(frame(cx), locked, "with something typed");
    assert_eq!(page(cx), title, "another sentence moves nothing");
    let state = app.state.clone();
    let attempt = state.update(cx, |state, cx| {
        let attempt = state.begin_biometric_unlock(cx);
        cx.notify();
        attempt
    });
    assert!(attempt.is_some(), "the test needs an unlock under way");
    cx.run_until_parked();
    assert_eq!(kind(cx), Kind::Unlocking);
    assert_eq!(page(cx), title, "nor does the button that goes");
    let path = app.path.clone();
    state.update(cx, |state, cx| {
        state.request_password(path, cx);
    });
    cx.run_until_parked();
    keys(cx, panel, "enter");
    assert!(app.vault_is_open(cx), "the test needs the vault open");
    assert_eq!(frame(cx), locked, "open");
    keys(cx, panel, "escape");
    assert_eq!(
        drawn_caret(cx, panel),
        caret,
        "the caret of the search has another place or size"
    );
}

/// Somebody has said on the lock screen which key file it is. That holds here as
/// well: Touch ID was turned on without one, and the vault has one since.
#[gpui::test]
fn the_key_file_from_the_lock_screen_counts_here(cx: &mut TestAppContext) {
    let app = locked_app(cx, Setup::TouchId);
    let key_file = app.path.with_file_name("Haus.keyx");
    std::fs::write(&key_file, [7; 32]).expect("write the key file");
    let key = DatabaseKey::new().with_password(PASSWORD);
    let key = key.with_keyfile(&mut &[7; 32][..]).expect("a key");
    let config = DatabaseConfig {
        kdf_config: KdfConfig::Aes { rounds: 1_000 },
        ..DatabaseConfig::default()
    };
    let mut file = std::fs::File::create(&app.path).expect("create the vault file");
    let database = Database::with_config(config);
    database.save(&mut file, key).expect("write the vault file");
    app.state.update(cx, |state, cx| {
        state.say_key_file(Some(key_file), cx);
    });
    let panel = app.open_panel(cx);
    keys(cx, panel, "enter");
    assert!(app.vault_is_open(cx));
}

/// The placeholder has the color the Kit gives the one of the search field,
/// in every look, so that nothing changes when the panel opens.
#[gpui::test]
fn the_placeholder_has_the_color_of_the_search(cx: &mut TestAppContext) {
    use gpui_component::{ActiveTheme as _, Theme};
    cx.update(|cx| {
        gpui_component::init(cx);
        for mode in crate::ui::ds::Mode::ALL {
            let color = mode.colors().text_secondary.hsla;
            Theme::global_mut(cx).muted_foreground = color;
            let mut drawn = placeholder_in_its_color(cx);
            assert_eq!(drawn.style().text.color, Some(color), "{mode:?}");
            assert_eq!(cx.theme().muted_foreground, color);
        }
    });
}

/// Where the panel's last frame painted the caret, in the locked panel's own
/// field or in the Kit's.
fn drawn_caret(cx: &mut TestAppContext, panel: AnyWindowHandle) -> gpui::Bounds<gpui::Pixels> {
    cx.run_until_parked();
    let found = panel
        .update(cx, |_, window, cx| {
            use gpui_component::ActiveTheme as _;
            let color = cx.theme().caret;
            let scale = window.scale_factor();
            let quads = window.painted_quads().into_iter();
            quads
                .filter(|quad| quad.background.as_solid() == Some(color))
                .map(|quad| quad.bounds.map(|side| px(side.0 / scale)))
                .collect::<Vec<_>>()
        })
        .expect("the panel");
    assert_eq!(found.len(), 1, "one caret: {found:?}");
    found[0]
}

/// While locked, the panel shows nothing from a vault: a vault with a
/// favorite and an entry used recently was open, the panel listed both,
/// then the vault was locked. The panel lists no row, and no part
/// `drawn_parts` reads names an entry in its node. The button it does not
/// read is the one `button` makes from the locked case, which the two scans
/// of the source hold: `only_the_dots_show_how_much_was_typed` in `build`
/// and `button`, `only_build_names_what_the_locked_panel_draws` in the rest
/// of `locked.rs`.
#[gpui::test]
fn the_locked_panel_shows_nothing_from_a_vault(cx: &mut TestAppContext) {
    let app = panel::tests::open_app(
        cx,
        &[
            panel::tests::entry("Salesforce").starred(),
            panel::tests::entry("Nordhafen VPN"),
        ],
    );
    let id = app.id(cx, "Nordhafen VPN");
    app.state.update(cx, |state, _| state.mark_entry_used(&id));
    app.open_panel(cx);
    let listed = cx
        .update(|cx| panel::for_test(cx).1)
        .expect("the model")
        .read_with(cx, |vm, _| vm.results().len());
    assert_eq!(listed, 2, "the test needs both entries listed while open");
    app.state.update(cx, |state, cx| {
        assert!(state.lock_vault(cx), "the lock waited for a save");
    });
    cx.run_until_parked();
    let panel = app.open_panel(cx);
    activate(cx, panel);
    let vm = cx.update(|cx| panel::for_test(cx).1).expect("the model");
    vm.read_with(cx, |vm, _| {
        assert!(vm.results().is_empty(), "rows while locked");
        assert_eq!(vm.vault_name(), None);
    });
    let parts = drawn_parts(cx);
    for part in &parts {
        for (property, text) in part.texts() {
            let Some(text) = text else {
                continue;
            };
            for title in ["Salesforce", "Nordhafen"] {
                assert!(
                    !text.contains(title),
                    "the {property} of the {} names {title}: {text:?}",
                    part.name
                );
            }
        }
    }
}

/// While locked, the panel names no vault, whatever the case and also when
/// its file is gone: not in a node, not in a text, not in the bar. Nor does
/// it after a confirmed Touch ID, while the vault still opens. The dialog of
/// macOS names none either, in `the_panel_prompt_names_no_vault`.
#[gpui::test]
fn the_locked_panel_names_no_vault(cx: &mut TestAppContext, missing: &mut TestAppContext) {
    if !in_a_home_of_its_own("the_locked_panel_names_no_vault") {
        return;
    }
    // Read on the spot: a frame of its own would let the unlock go on.
    let names = |cx: &mut TestAppContext| {
        let view = view(cx);
        let parts = cx.update(|cx| view.update(cx, |view, cx| read_parts(view.locked_parts(cx))));
        let texts: Vec<String> = parts
            .iter()
            .flat_map(|part| part.texts())
            .filter_map(|(_, text)| text.map(str::to_string))
            .collect();
        assert!(texts.len() > 3, "{texts:?}");
        texts.iter().any(|text| text.contains("team-beratung"))
    };
    let app = locked_app(missing, Setup::Missing);
    let panel = app.open_panel(missing);
    activate(missing, panel);
    assert!(matches!(kind(missing), Kind::FileMissing(_)));
    assert!(!names(missing), "the missing file");

    let app = locked_app(cx, Setup::TouchId);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    assert!(!names(cx), "locked");
    type_into(cx, panel, "nhq");
    assert!(!names(cx), "with a search waiting");
    return_with_the_dialog(cx, &app, panel);
    assert!(!names(cx), "under the Touch ID dialog");
    while key_taken() == 0 {
        assert!(cx.executor().tick(), "macOS never answered");
    }
    assert_eq!(kind(cx), Kind::Unlocking);
    assert!(!names(cx), "while the vault opens");
    let look = view(cx).read_with(cx, |view, cx| view.look(cx));
    cx.run_until_parked();
    assert!(app.vault_is_open(cx));

    // The title says that an unlock is under way. What stands under it says
    // something else that helps: when the search starts, or what to do about
    // the dialog.
    for (dots, asks, said) in [
        (3, false, tr!("quick.locked.search_waits")),
        (3, true, tr!("quick.locked.search_waits")),
        (0, true, tr!("quick.locked.confirm")),
        (0, false, tr!("quick.locked.typed_ahead")),
    ] {
        let shown = Look {
            dots,
            asks,
            ..look.clone()
        };
        assert_eq!(title(&shown), tr!("quick.locked.unlocking"));
        assert_eq!(sentence(&shown), said, "{dots} dots, asks: {asks}");
    }
}

/// What the panel says about an attempt that failed is in the color of an
/// error and read out at once, as in the bar of the open panel. Typed text
/// that is gone is something to mind and read out too. Neither names a vault.
/// Everything else on the page is plain text.
#[gpui::test]
fn a_failed_unlock_is_read_out(cx: &mut TestAppContext) {
    let look = |notice| Look {
        kind: Kind::TouchId {
            device_password: false,
        },
        dots: 0,
        asks: false,
        reads: false,
        notice,
        hint: None,
        another_is_open: false,
        figure: Figure::Asleep,
    };
    for (shown, live, said) in [
        (None, None, tr!("quick.locked.typed_ahead")),
        (
            Some(Notice::Failed),
            Some(Live::Assertive),
            tr!("quick.locked.failed"),
        ),
        (
            Some(Notice::Expired),
            Some(Live::Polite),
            tr!("quick.locked.expired"),
        ),
    ] {
        let parts = parts_of(cx, look(shown));
        let part = parts
            .iter()
            .find(|part| part.name == "sentence")
            .expect("the sentence");
        assert_eq!(part.role, Some(Role::Label), "{shown:?}");
        assert_eq!(part.node.live(), live, "{shown:?}");
        assert_eq!(part.node.value(), Some(said.as_ref()), "{shown:?}");
    }
}

/// Another vault is asked for while the dialog is up. The answer is for
/// nothing then, and the panel offers Touch ID for that vault again: it does
/// not go on saying that one is being unlocked.
#[gpui::test]
fn a_stale_answer_leaves_no_unlock_on_the_page(cx: &mut TestAppContext) {
    let app = locked_app(cx, Setup::TouchId);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    press_return(cx, panel);
    let state = app.state.clone();
    state.update(cx, |state, cx| {
        // A newer attempt that is over before the first one is answered.
        state.clear_biometric_attempt_public();
        assert!(state.begin_biometric_unlock(cx).is_some());
        cx.notify();
    });
    cx.run_until_parked();
    assert!(!app.vault_is_open(cx), "the test needs a stale answer");
    assert!(matches!(kind(cx), Kind::TouchId { .. }), "{:?}", kind(cx));
    assert!(has_buffer(cx));
}

// --------------------------------------------------------- Touch ID --

/// Touch ID starts from the panel on Return and on a click of the unlock
/// button, and on nothing else: not when the panel opens, nor for keys, nor
/// when it becomes key again, nor for a tick, nor when the buffer expires,
/// nor after macOS withdrew the prompt.
#[gpui::test]
fn return_and_the_button_are_the_only_ways_to_touch_id(cx: &mut TestAppContext) {
    let app = locked_app(cx, Setup::TouchId);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, "nhq");
    panel
        .update(cx, |_, window, cx| {
            let view = panel::view_for_test(cx).expect("the panel's view");
            view.update(cx, |view, cx| view.on_activation(true, window, cx));
        })
        .expect("the panel");
    tick(cx);
    move_wall_clock(Duration::from_secs(31));
    tick(cx);
    reset_wall_clock();
    assert_eq!(app.retrieves(), 0, "Touch ID without Return or a click");

    app.store.fail_next_retrieve(BiometricError::Interrupted);
    keys(cx, panel, "enter");
    assert_eq!(app.retrieves(), 1, "Return");
    tick(cx);
    activate(cx, app.other);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    tick(cx);
    assert_eq!(app.retrieves(), 1, "a withdrawn prompt was asked again");

    app.store.fail_next_retrieve(BiometricError::UserCancelled);
    click_unlock(cx, panel);
    assert_eq!(app.retrieves(), 2, "the unlock button");
}

/// After Touch ID answers, the panel takes the keyboard back before Return
/// counts again: a Return while the prompt is up starts nothing, the panel
/// is made key and its field focused once macOS has answered, and the next
/// Return starts the next attempt.
#[gpui::test]
fn the_panel_regains_key_and_focus_before_it_takes_return(cx: &mut TestAppContext) {
    let app = locked_app(cx, Setup::TouchId);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, "nhq");
    app.store.fail_next_retrieve(BiometricError::UserCancelled);
    return_with_the_dialog(cx, &app, panel);
    press_return(cx, panel);
    panel
        .update(cx, |_, window, cx| window.blur(cx))
        .expect("the panel");
    cx.run_until_parked();

    assert_eq!(
        app.retrieves(),
        1,
        "a Return while the prompt was up started one"
    );
    assert_eq!(key_taken(), 1, "the panel did not take key status back");
    assert!(is_key(cx, panel), "the panel is not the key window again");
    assert!(!is_key(cx, app.other));
    let focused = panel.update(cx, |_, window, cx| {
        let view = panel::view_for_test(cx).expect("the panel's view");
        view.read(cx).focus.is_focused(window)
    });
    assert_eq!(
        focused.ok(),
        Some(true),
        "the field did not get the keyboard back"
    );
    assert_eq!(dots(cx), 3);

    app.store.fail_next_retrieve(BiometricError::UserCancelled);
    keys(cx, panel, "enter");
    assert_eq!(
        app.retrieves(),
        2,
        "Return after the answer started nothing"
    );
}

/// While the Touch ID dialog has key status, secure input is off and keys
/// go nowhere; the panel stays open. Once macOS has answered, secure input
/// is on again, with the text and its clock as they were.
#[gpui::test]
fn secure_input_is_released_while_the_dialog_is_key_and_taken_again_after(cx: &mut TestAppContext) {
    let app = locked_app(cx, Setup::TouchId);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, "nhq");
    assert_eq!((app.enables(), app.disables()), (1, 0));

    app.store.fail_next_retrieve(BiometricError::UserCancelled);
    return_with_the_dialog(cx, &app, panel);
    assert_eq!(app.disables(), 1, "secure input stayed on under the dialog");
    assert!(!app.secure.held());
    assert!(panel_is_open(cx), "the dialog closed the panel");
    cx.dispatch_keystroke(
        panel,
        Keystroke::parse_with_os("x", gpui::OperatingSystem::Mac).expect("a key"),
    );
    assert_eq!(dots(cx), 3, "a key went in without secure input");
    move_wall_clock(Duration::from_secs(20));
    cx.run_until_parked();

    assert_eq!(
        app.enables(),
        2,
        "secure input not taken again after the dialog"
    );
    assert!(app.secure.held());
    assert_eq!(dots(cx), 3, "the text changed through the dialog");
    // The clock ran on through the dialog: ten more seconds make thirty.
    move_wall_clock(Duration::from_secs(10));
    tick(cx);
    assert_eq!(dots(cx), 0, "the 30 seconds started again after the dialog");
}

/// macOS withdrew the prompt: nothing else is asked, the buffer stays, and
/// only Return or the button asks again.
#[gpui::test]
fn an_interrupted_prompt_is_not_asked_again_from_the_panel(cx: &mut TestAppContext) {
    let app = locked_app(cx, Setup::TouchId);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, "nhq");
    app.store.fail_next_retrieve(BiometricError::Interrupted);
    keys(cx, panel, "enter");
    for _ in 0..3 {
        tick(cx);
    }
    activate(cx, panel);
    assert_eq!(app.retrieves(), 1, "the panel asked again on its own");
    assert_eq!(
        kind(cx),
        Kind::TouchId {
            device_password: false
        }
    );
    assert_eq!(dots(cx), 3, "the buffer went with the withdrawn prompt");
    assert_eq!(search(cx), "");
}

/// What was typed becomes the search only once the panel's own unlock
/// opened the vault. A cancelled prompt, a withdrawn one, a password that
/// does not open the vault leave the buffer and give no search. An answer
/// that came after the user moved on gives none either. Opened, the buffer is used up and
/// its text is the search, in the model and in the field.
#[gpui::test]
fn the_typed_text_becomes_the_search_only_after_opened(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("the_typed_text_becomes_the_search_only_after_opened") {
        return;
    }
    let app = locked_app(cx, Setup::TouchId);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, "nhq");
    let other = app.path.with_file_name("elbe.kdbx");

    for answer in ["cancelled", "withdrawn", "not opened", "stale"] {
        match answer {
            "cancelled" => app.store.fail_next_retrieve(BiometricError::UserCancelled),
            "withdrawn" => app.store.fail_next_retrieve(BiometricError::Interrupted),
            "not opened" => app.enrolled_password(cx, "not the password"),
            _ => app.enrolled_password(cx, PASSWORD),
        }
        press_return(cx, panel);
        if answer == "stale" {
            // Another vault is asked for while the prompt is up.
            app.state
                .update(cx, |state, cx| state.request_password(other.clone(), cx));
        }
        cx.run_until_parked();
        assert!(app.retrieves() > 0, "{answer}: no prompt");
        if answer == "withdrawn" {
            // The dialog is gone, and the key that asked for it still down.
            let before = app.retrieves();
            press_return(cx, panel);
            cx.run_until_parked();
            assert_eq!(app.retrieves(), before, "the held key asked again");
        }
        panel::tests::let_go(cx, panel, "enter");
        assert!(!app.vault_is_open(cx), "{answer}: the vault opened");
        assert_eq!(search(cx), "", "{answer}: the typed text became the search");
        // The other vault has no file, so there is no field to keep text in.
        let left = if answer == "stale" { 0 } else { 3 };
        assert_eq!(dots(cx), left, "{answer}: the buffer");
        if answer == "stale" {
            app.state
                .update(cx, |state, cx| state.request_password(app.path.clone(), cx));
            cx.run_until_parked();
            type_into(cx, panel, "nhq");
        }
    }

    app.enrolled_password(cx, PASSWORD);
    keys(cx, panel, "enter");
    assert!(app.vault_is_open(cx), "the test needs the vault open");
    assert_eq!(search(cx), "nhq");
    assert_eq!(search_field(cx), "nhq");
    assert!(!has_buffer(cx), "the buffer outlived the handover");
    assert!(
        !app.secure.held(),
        "secure input stayed with the handed-over text"
    );
}

/// The vault opens some other way while the locked panel is open, here with
/// the master password in the main window: what was typed is wiped as it
/// opens and secure input goes with it, although the panel stays open, and
/// none of it becomes the search.
#[gpui::test]
fn a_vault_opened_another_way_gets_nothing_of_what_was_typed(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("a_vault_opened_another_way_gets_nothing_of_what_was_typed") {
        return;
    }
    let app = locked_app(cx, Setup::TouchId);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, SENTINEL);
    let view = view(cx);
    assert!(app.secure.held());

    let document = crate::keepass::KeePassRepository::open(&app.path, PASSWORD, None)
        .expect("open the vault file");
    app.state.update(cx, |state, cx| {
        state.begin_open(app.path.clone(), cx);
        assert!(
            state.finish_open_attempt(app.path.clone(), Ok(document), cx),
            "the vault did not open"
        );
    });
    cx.run_until_parked();
    assert!(app.vault_is_open(cx), "the test needs the vault open");
    assert!(panel_is_open(cx), "the test needs the panel open");
    assert!(
        !app.secure.held(),
        "secure input stayed on after the vault opened another way"
    );
    view.read_with(cx, |view, _| {
        assert!(
            !view.locked.has_buffer(),
            "the text outlived the vault opening"
        );
        assert_eq!(view.locked.dots_for_test(), 0);
    });
    assert_eq!(app.retrieves(), 0, "the test needs no Touch ID");
    assert_eq!(search(cx), "", "the typed text became the search");
    assert_eq!(search_field(cx), "");
}

/// Several words without a single match look like a password typed into
/// the wrong window: they are dropped and the search stays empty. One word
/// with a match, and several words with a match, become the search.
#[gpui::test]
fn a_password_like_buffer_never_becomes_the_search(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("a_password_like_buffer_never_becomes_the_search") {
        return;
    }
    let app = locked_app(cx, Setup::TouchId);
    // Two words that match nothing in a vault with NHQ 100 and Salesforce,
    // then one word and two words that find NHQ 100.
    for (typed, searched) in [("zebra 747", ""), ("nhq", "nhq"), ("nhq 100", "nhq 100")] {
        let panel = app.open_panel(cx);
        activate(cx, panel);
        type_into(cx, panel, typed);
        keys(cx, panel, "enter");
        assert!(
            app.vault_is_open(cx),
            "{typed}: the test needs the vault open"
        );
        assert_eq!(search(cx), searched, "{typed}");
        assert_eq!(search_field(cx), searched, "{typed}");
        assert_eq!(
            open_note(cx),
            searched
                .is_empty()
                .then(|| tr!("quick.footer.typed_dropped")),
            "{typed}: the bar says when the text is gone"
        );
        assert!(!has_buffer(cx), "{typed}");
        cx.update(panel::close);
        app.state.update(cx, |state, cx| {
            assert!(state.lock_vault(cx), "the lock waited for a save");
        });
        cx.run_until_parked();
    }
}

/// The 30 seconds run out while the Touch ID dialog is up: the vault opens
/// with an empty search, and nothing of the text is left.
#[gpui::test]
fn an_expired_buffer_opens_an_empty_search(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("an_expired_buffer_opens_an_empty_search") {
        return;
    }
    let app = locked_app(cx, Setup::TouchId);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, "nhq");
    return_with_the_dialog(cx, &app, panel);
    move_wall_clock(Duration::from_secs(31));
    cx.executor().advance_clock(TICK);
    cx.run_until_parked();
    assert!(app.vault_is_open(cx), "the test needs the vault open");
    assert_eq!(search(cx), "", "expired text became the search");
    assert_eq!(open_note(cx), Some(tr!("quick.footer.typed_dropped")));
    assert_eq!(search_field(cx), "");
    assert!(!has_buffer(cx));
}

/// Return waits while an unlock is under way: a second Return starts no
/// second prompt, and the vault opens from the first. Once it is open,
/// Return acts on the results again.
#[gpui::test]
fn return_waits_while_an_unlock_is_under_way(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("return_waits_while_an_unlock_is_under_way") {
        return;
    }
    let app = locked_app(cx, Setup::TouchId);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, "sales");
    press_return(cx, panel);
    assert_eq!(kind(cx), Kind::Unlocking);
    let attempt = view(cx).read_with(cx, |view, _| view.locked.attempt_for_test());
    assert!(attempt.is_some(), "the attempt did not start");
    // A press of its own, without the attempt going on in between.
    view(cx).update(cx, |view, _| view.press_is_over());
    press_return(cx, panel);
    assert_eq!(
        view(cx).read_with(cx, |view, _| view.locked.attempt_for_test()),
        attempt,
        "a second Return went for another attempt"
    );
    click_unlock(cx, panel);
    assert_eq!(
        app.retrieves(),
        1,
        "a second prompt while one was under way"
    );
    assert!(
        app.vault_is_open(cx),
        "the first attempt did not open the vault"
    );
    assert_eq!(search(cx), "sales");

    // Open, Return runs the main action of the entry it found: Salesforce
    // has no address and no password, so the main window shows it. The Return
    // that asked for Touch ID and is still held is not that one.
    for _ in 0..20 {
        cx.executor().advance_clock(locked_panel::RETURN_SETTLE);
        cx.run_until_parked();
        press_return(cx, panel);
        assert!(panel_is_open(cx), "the held key ran the first result");
    }
    keys(cx, panel, "enter");
    assert!(panel_is_open(cx), "the held key ran the first result");
    keys(cx, panel, "enter");
    assert!(!panel_is_open(cx), "Return did not act on the entry");
    let main_is_key = cx
        .update(|cx| crate::app::actions::main_window(cx))
        .is_some_and(|main| is_key(cx, main));
    assert!(main_is_key, "the main window did not come forward");
}

/// Should the panel be key again while the prompt is still up, it takes
/// secure input back at once, with the text as it was, and the answer
/// takes it no second time.
#[gpui::test]
fn the_panel_key_again_during_the_prompt_takes_secure_input_back(cx: &mut TestAppContext) {
    let app = locked_app(cx, Setup::TouchId);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, "nhq");
    app.store.fail_next_retrieve(BiometricError::UserCancelled);
    return_with_the_dialog(cx, &app, panel);
    assert!(!app.secure.held());

    panel
        .update(cx, |_, window, cx| {
            let view = panel::view_for_test(cx).expect("the panel's view");
            view.update(cx, |view, cx| view.on_activation(true, window, cx));
        })
        .expect("the panel");
    assert!(app.secure.held(), "the key panel holds no secure input");
    assert_eq!(app.enables(), 2);
    cx.dispatch_keystroke(
        panel,
        Keystroke::parse_with_os("x", gpui::OperatingSystem::Mac).expect("a key"),
    );
    assert_eq!(
        dots(cx),
        3,
        "a key meant for the dialog went into the search"
    );
    for _ in 0..2 {
        cx.dispatch_keystroke(
            panel,
            Keystroke::parse_with_os("escape", gpui::OperatingSystem::Mac).expect("a key"),
        );
    }
    assert!(
        panel_is_open(cx),
        "Escape closed the panel under the dialog"
    );
    assert_eq!(dots(cx), 3, "Escape under the dialog wiped the search");
    cx.run_until_parked();
    assert_eq!(
        app.enables(),
        2,
        "the answer took secure input a second time"
    );
    assert!(app.secure.held());
    assert_eq!(dots(cx), 3);
    type_into(cx, panel, "x");
    assert_eq!(dots(cx), 4, "keys count again after the answer");
}

/// The Touch ID dialog keeps the keyboard for as long as you take, so a
/// panel without it stays while the dialog is up. The answer starts the wait
/// again: macOS may give the keyboard to another app instead.
#[gpui::test]
fn the_panel_waits_for_the_keyboard_again_after_the_dialog(cx: &mut TestAppContext) {
    let app = locked_app(cx, Setup::TouchId);
    app.open_panel(cx);
    let view = view(cx);
    assert!(view.read_with(cx, |view, _| view.waits_for_key()));
    view.update(cx, |view, _| view.locked.prompt_up = true);
    cx.executor().advance_clock(panel::view::KEY_WAIT * 2);
    cx.run_until_parked();
    assert!(panel_is_open(cx), "closed under the dialog");

    let panel = cx.update(|cx| panel::for_test(cx).0).expect("the panel");
    activate(cx, panel);
    assert!(!view.read_with(cx, |view, _| view.waits_for_key()));
    panel
        .update(cx, |_, window, cx| {
            view.update(cx, |view, cx| {
                view.on_answered(window, cx);
                assert!(view.waits_for_key(), "no wait after the answer");
            });
        })
        .expect("the panel");
}

/// Once macOS has answered, the dialog is gone. Losing key status while
/// the vault still opens is a click into another app: the panel closes and
/// wipes what was typed, and the vault opens with nothing of it.
#[gpui::test]
fn a_click_outside_while_the_vault_opens_wipes_and_closes(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("a_click_outside_while_the_vault_opens_wipes_and_closes") {
        return;
    }
    let app = locked_app(cx, Setup::TouchId);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, SENTINEL);
    return_with_the_dialog(cx, &app, panel);
    while key_taken() == 0 {
        assert!(cx.executor().tick(), "macOS never answered");
    }
    let view = view(cx);
    assert_eq!(
        kind(cx),
        Kind::Unlocking,
        "the test needs the vault still opening"
    );
    panel
        .update(cx, |_, window, cx| {
            view.update(cx, |view, cx| view.on_activation(false, window, cx));
        })
        .expect("the panel");
    cx.run_until_parked();
    assert!(app.vault_is_open(cx), "the test needs the vault open");
    assert!(!panel_is_open(cx), "a click outside left the panel open");
    view.read_with(cx, |view, _| {
        assert!(
            !view.locked.has_buffer(),
            "the text outlived the click outside"
        );
        assert_eq!(view.locked.dots_for_test(), 0);
    });
    assert!(!app.secure.held());
    assert_eq!(
        search(cx),
        "",
        "the text typed before the click became the search"
    );
}

/// Nothing in the locked panel's file writes to a log, prints, or formats
/// a text, so nothing typed can reach one that way.
#[test]
fn the_locked_panel_never_logs() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui/windows/panel/locked.rs");
    let code = probe::code_only(&std::fs::read_to_string(&path).expect("read locked.rs"));
    let code = code
        .split("#[cfg(test)]\npub(crate) mod tests;")
        .next()
        .unwrap_or_default();
    let mut found = Vec::new();
    for pattern in [
        "log::",
        "println!",
        "eprintln!",
        "print!(",
        "eprint!(",
        "dbg!",
        "format!(",
        "format_args!(",
        "write!(",
        "writeln!(",
        "panic!(",
        "{:?}",
    ] {
        if code.contains(pattern) {
            found.push(pattern);
        }
    }
    assert!(found.is_empty(), "locked.rs writes or formats: {found:?}");
    assert!(
        code.contains("fn on_locked_key_down("),
        "the scan reads the panel"
    );
}

/// The code of `locked.rs` without its comments and its tests, line for
/// line as in the file.
fn locked_code() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui/windows/panel/locked.rs");
    let code = probe::code_only(&std::fs::read_to_string(&path).expect("read locked.rs"));
    code.split("#[cfg(test)]\npub(crate) mod tests;")
        .next()
        .unwrap_or_default()
        .to_string()
}

/// Where the body of `function` is in `code`, braces included.
fn body_of(code: &str, function: &str) -> Range<usize> {
    let start = code
        .find(function)
        .unwrap_or_else(|| panic!("{function} in locked.rs"));
    let open = start + code[start..].find('{').expect("a body");
    open..open + probe::braced(&code[open..]).len()
}

/// Only `build`, `button` and `bar` give an element of the locked panel an
/// id, a role, a name, a value, a shortcut or a text of its own. The rest of
/// `locked.rs`, `locked_parts` with the handlers and `assemble` with the
/// layout among it, gives none, so what the locked panel hands to assistive
/// technology is what those three make: the parts `drawn_parts` reads, what
/// the bar says among them, and the button, which the tests read by its
/// name. The list names GPUI's
/// calls that give an element a node, a role or a text; the constructors
/// of the design system's components that take a name, a label or a text
/// (`Button::`, `Switch::`, `SecretField::`, `TextField::`, `Chip::`,
/// `Tile::`, `Shortcut::`, `Row::`, `RowParts`, `VaultBadge::`,
/// `SearchLine::`, `ActionBar::`, `BarStatus::` and `BarNotice::`); and the
/// builder methods of the design system that set a text assistive
/// technology reads: a name, a description, a value or a shortcut.
/// `SearchGroup::new`, `ResultList::new` and `OtpRing::new`, which take an id or a name as well, are not in it.
/// States such as `.toggled(` or `.selected(` it leaves alone. Read
/// through `code_only`, so comments and the tests do not count; a call
/// made through a macro or a function in another file is past it.
/// Where an element is put inside another it does not look:
/// `only_the_dots_show_how_much_was_typed` does, in `build` and `button`.
#[test]
fn only_build_names_what_the_locked_panel_draws() {
    let mut code = locked_code();
    for function in ["fn build(", "fn button(", "fn bar("] {
        let body = body_of(&code, function);
        // Blanked rather than cut, so a line found below is the line in
        // the file.
        let blank: String = code[body.clone()]
            .chars()
            .map(|c| if c == '\n' { '\n' } else { ' ' })
            .collect();
        code.replace_range(body, &blank);
    }
    for function in ["fn locked_parts(", "fn assemble(", "fn render_locked("] {
        assert!(code.contains(function), "the scan reads {function}");
    }
    let mut found = Vec::new();
    for (number, line) in code.lines().enumerate() {
        for call in [
            ".id(",
            ".role(",
            "Role::",
            "aria_",
            "a11y_",
            "accessibility_",
            "tooltip",
            "Text::new(",
            "text!(",
            "ElementId::",
            "with_id(",
            "InteractiveText",
            "Label",
            ".description(",
            // The design system's constructors that take a name, a label
            // or a text.
            "Button::",
            "Switch::",
            "SecretField::",
            "TextField::",
            "Chip::",
            "Tile::",
            "Shortcut::",
            "Row::",
            "RowParts",
            "VaultBadge::",
            "SearchLine::",
            "ActionBar::",
            "BarStatus::",
            "BarNotice::",
            // The design system's builder methods: a shortcut, the parts
            // of a row's name, a value, a sentence, the bar's texts.
            ".shortcut(",
            ".shortcut_index(",
            ".role_word(",
            ".customer(",
            ".client(",
            ".user(",
            ".vault(",
            ".verb(",
            ".value(",
            ".assistive(",
            ".code(",
            ".next_code(",
            ".note(",
            ".error(",
            ".primary(",
            ".status(",
            ".notice(",
            ".standalone(",
        ] {
            if line.contains(call) {
                found.push(format!("locked.rs:{}: {}", number + 1, line.trim()));
            }
        }
    }
    assert!(
        found.is_empty(),
        "an element of the locked panel gets a node or a text outside build:\n{}",
        found.join("\n")
    );
}

/// How many characters were typed reaches no node through `build`: it
/// reads the number once, for the dots, a text without an id. `build` and
/// `button` put nothing inside an element, so nothing inside the field
/// comes from them but the dots, which `assemble` puts there. And `build`
/// hands the button on as `button` makes it from the locked case, so the
/// button, whose node only the design system writes, gets nothing of what
/// was typed. `bar`, which `build` calls, reads only whether anything was
/// typed, and `drawn_parts` reads what the bar says. Read
/// through `code_only`. It sees an element put inside another only as
/// `.child(` or `.children(`: `.extend(`, `ParentElement::child(` and the
/// number read under another name, as in `let Look { dots: n, .. } = look;`,
/// are past it, and so is a function in another file.
#[test]
fn only_the_dots_show_how_much_was_typed() {
    let code = locked_code();
    let build = body_of(&code, "fn build(");
    let bodies = [build.clone(), body_of(&code, "fn button(")];
    let mut reads = Vec::new();
    let mut inside = Vec::new();
    let mut start = 0;
    for (number, line) in code.split('\n').enumerate() {
        let end = start + line.len();
        if bodies
            .iter()
            .any(|body| start < body.end && body.start < end)
        {
            let at = format!("locked.rs:{}: {}", number + 1, line.trim());
            for _ in line.matches(".dots") {
                reads.push(at.clone());
            }
            if line.contains(".child(") || line.contains(".children(") {
                inside.push(at);
            }
        }
        start = end + 1;
    }
    assert!(
        reads.len() == 1 && reads[0].ends_with("dots: Text::new_inaccessible(dots(look.dots)),"),
        "build reads how much was typed for more than the dots, or draws the dots with a node:\n{}",
        reads.join("\n")
    );
    assert!(
        inside.is_empty(),
        "build puts an element inside another:\n{}",
        inside.join("\n")
    );
    assert!(
        code[build].contains("button: button(&look.kind, look.reads),"),
        "build changes the button that `button` makes"
    );
}

#[gpui::test]
fn a_click_on_a_locked_item_opens_the_panel_without_starting_touch_id(cx: &mut TestAppContext) {
    use crate::app::services::menubar;
    use crate::platform::status_item::fake as item;
    let app = locked_app(cx, Setup::TouchId);
    item::enable();
    cx.update(|cx| menubar::install(app.state.clone(), cx));
    item::click();
    cx.run_until_parked();
    let handle = cx
        .update(|cx| panel::for_test(cx).0)
        .expect("the locked panel");
    activate(cx, handle);
    assert_eq!(app.retrieves(), 0);
    for _ in 0..10 {
        tick(cx);
    }
    move_wall_clock(Duration::from_secs(31));
    tick(cx);
    reset_wall_clock();
    assert_eq!(app.retrieves(), 0);

    let rows = item::configured_menu();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows.last().unwrap().key, Some('q'));
    for index in 0..rows.len() - 1 {
        item::right_click();
        tick(cx);
        assert_eq!(app.retrieves(), 0);
        item::choose(index);
        tick(cx);
        assert_eq!(app.retrieves(), 0);
    }
    app.state.update(cx, |state, cx| state.close_overlay(cx));
    cx.executor().advance_clock(Duration::from_millis(400));
    item::click();
    cx.run_until_parked();
    let handle = cx
        .update(|cx| panel::for_test(cx).0)
        .expect("the panel again");
    activate(cx, handle);
    app.store.fail_next_retrieve(BiometricError::Interrupted);
    keys(cx, handle, "enter");
    assert_eq!(app.retrieves(), 1);
}

#[gpui::test]
fn the_hint_leaves_secure_input_on_in_the_locked_panel(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("the_hint_leaves_secure_input_on_in_the_locked_panel") {
        return;
    }
    let app = locked_app(cx, Setup::TouchId);
    let handle = panel::tests::open_with_overflow_hint(cx, app.state.clone());
    activate(cx, handle);
    assert!(is_key(cx, handle));
    assert_eq!((app.enables(), app.disables()), (1, 0));
    panel::tests::quick_key(cx);
    assert_eq!((app.enables(), app.disables()), (1, 1));
    panel::tests::quick_key(cx);
    let handle = cx.update(|cx| panel::for_test(cx).0).unwrap();
    activate(cx, handle);
    assert!(panel::tests::painted_hint().is_none());
    assert_eq!((app.enables(), app.disables()), (2, 1));
    panel::tests::quick_key(cx);
    assert_eq!((app.enables(), app.disables()), (2, 2));
}

#[gpui::test]
fn the_hint_leaves_the_typed_ahead_buffer_alone(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("the_hint_leaves_the_typed_ahead_buffer_alone") {
        return;
    }
    let app = locked_app(cx, Setup::TouchId);
    let handle = panel::tests::open_with_overflow_hint(cx, app.state.clone());
    activate(cx, handle);
    type_into(cx, handle, "n");
    panel::tests::clear_painted_hint();
    type_into(cx, handle, "hq");
    assert_eq!(dots(cx), 3);
    assert!(has_buffer(cx));
    let said = view(cx).read_with(cx, |view, cx| note(&bar(&view.look(cx))));
    assert_eq!(said, None, "the bar is quiet once something is typed");
    assert_eq!(panel::tests::painted_hint(), None);
    assert_eq!(search(cx), "");
    keys(cx, handle, "enter");
    assert!(app.vault_is_open(cx));
    assert_eq!(search(cx), "nhq");
    assert_eq!(search_field(cx), "nhq");
}

#[gpui::test]
fn the_hint_never_starts_touch_id(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("the_hint_never_starts_touch_id") {
        return;
    }
    let app = locked_app(cx, Setup::TouchId);
    let handle = panel::tests::open_with_overflow_hint(cx, app.state.clone());
    assert_eq!(app.retrieves(), 0);
    activate(cx, handle);
    assert!(crate::app::settings::load().notch_hint_shown);
    for _ in 0..10 {
        tick(cx);
        assert_eq!(app.retrieves(), 0);
    }
    app.store.fail_next_retrieve(BiometricError::Interrupted);
    keys(cx, handle, "enter");
    assert_eq!(app.retrieves(), 1);
}

fn choose_locked_menu_row(cx: &mut TestAppContext, index: usize) {
    use crate::platform::status_item::fake as item;
    item::right_click();
    tick(cx);
    assert_eq!(item::configured_menu().len(), 4);
    item::choose(index);
    tick(cx);
}

fn check_main_window_from_menu(cx: &mut TestAppContext, index: usize) {
    let app = locked_app(cx, Setup::TouchId);
    let main = cx.update(|cx| actions::main_window(cx).unwrap());
    activate(cx, app.other);
    panel::tests::install_item(cx, app.state.clone());
    app.store.fail_next_retrieve(BiometricError::UserCancelled);
    choose_locked_menu_row(cx, index);
    assert_eq!(app.retrieves(), 0);
    // App activation alone does not give a GPUI test window key status.
    activate(cx, main);
    assert_eq!(app.retrieves(), 0, "activation asked for Touch ID");
    assert_eq!(crate::ui::windows::settings::tests::is_open(cx), index == 2);
    activate(cx, app.other);
    activate(cx, main);
    assert_eq!(app.retrieves(), 0, "returning to the main window");
    cx.dispatch_action(main, actions::SubmitBiometricUnlock);
    cx.run_until_parked();
    assert_eq!(app.retrieves(), 1, "the explicit button must still work");
}

#[gpui::test]
fn menu_open_waits_for_confirmation_after_activation(cx: &mut TestAppContext) {
    if in_a_home_of_its_own("menu_open_waits_for_confirmation_after_activation") {
        check_main_window_from_menu(cx, 1);
    }
}

#[gpui::test]
fn menu_settings_waits_for_confirmation_even_after_dismissal(cx: &mut TestAppContext) {
    if in_a_home_of_its_own("menu_settings_waits_for_confirmation_even_after_dismissal") {
        check_main_window_from_menu(cx, 2);
    }
}

#[gpui::test]
fn menu_click_after_lock_waits_for_confirmation_with_main_in_front(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("menu_click_after_lock_waits_for_confirmation_with_main_in_front") {
        return;
    }
    let app = locked_app(cx, Setup::TouchId);
    let main = cx.update(|cx| actions::main_window(cx).unwrap());
    let first = app.open_panel(cx);
    activate(cx, first);
    keys(cx, first, "enter");
    assert!(app.vault_is_open(cx));
    cx.update(panel::close);
    app.state.update(cx, |state, cx| {
        let _ = state.lock_vault(cx);
    });
    cx.run_until_parked();
    // The lock led to the lock screen, where Touch ID waits as well.
    assert!(app.state.read_with(cx, |s, _| !s.recents().is_empty()
        && matches!(
            s.vault_status(),
            crate::app::VaultStatus::AwaitingPassword { .. }
        )));
    activate(cx, main);
    panel::tests::install_item(cx, app.state.clone());
    assert_eq!(app.retrieves(), 1);
    app.store.fail_next_retrieve(BiometricError::Interrupted);
    crate::platform::status_item::fake::click();
    cx.run_until_parked();
    assert_eq!(app.retrieves(), 1, "opening the recent vault");
    let handle = cx.update(|cx| panel::for_test(cx).0).unwrap();
    activate(cx, handle);
    keys(cx, handle, "escape");
    activate(cx, main);
    tick(cx);
    assert_eq!(app.retrieves(), 1, "returning focus after dismissal");
    crate::platform::status_item::fake::right_click();
    tick(cx);
    crate::platform::status_item::fake::choose(0);
    cx.run_until_parked();
    let handle = cx.update(|cx| panel::for_test(cx).0).unwrap();
    activate(cx, handle);
    tick(cx);
    assert_eq!(app.retrieves(), 1);
    click_unlock(cx, handle);
    assert_eq!(app.retrieves(), 2, "one request for one button press");
}

#[gpui::test]
fn shortcut_dismissal_waits_for_confirmation_until_a_new_visit(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("shortcut_dismissal_waits_for_confirmation_until_a_new_visit") {
        return;
    }
    let app = locked_app(cx, Setup::TouchId);
    let main = cx.update(|cx| actions::main_window(cx).unwrap());
    activate(cx, app.other);
    app.store.fail_next_retrieve(BiometricError::UserCancelled);
    panel::tests::install_item(cx, app.state.clone());
    panel::tests::quick_key(cx);
    let handle = cx.update(|cx| panel::for_test(cx).0).unwrap();
    activate(cx, handle);
    panel::tests::quick_key(cx);
    activate(cx, main);
    assert_eq!(app.retrieves(), 0);
    // A fresh visit through the main window should retain normal startup behavior.
    app.state.update(cx, |state, cx| {
        let _ = state.lock_vault(cx);
    });
    cx.run_until_parked();
    app.state
        .update(cx, |state, cx| state.request_password(app.path.clone(), cx));
    cx.run_until_parked();
    assert_eq!(app.retrieves(), 1);
}

/// An accepted system prompt can still lead to an open error. Returning to
/// the main window must not prompt again until the user asks for it.
#[gpui::test]
fn menu_panel_open_failure_waits_for_a_new_confirmation(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("menu_panel_open_failure_waits_for_a_new_confirmation") {
        return;
    }
    let app = locked_app(cx, Setup::TouchId);
    let main = cx.update(|cx| actions::main_window(cx).unwrap());
    activate(cx, app.other);
    panel::tests::install_item(cx, app.state.clone());
    app.enrolled_password(cx, "not the password");
    crate::platform::status_item::fake::click();
    cx.run_until_parked();
    let panel = cx
        .update(|cx| panel::for_test(cx).0)
        .expect("menu bar opened the panel");
    activate(cx, panel);
    assert_eq!(app.retrieves(), 0);
    keys(cx, panel, "enter");
    assert_eq!(app.retrieves(), 1);
    assert!(!app.vault_is_open(cx));
    assert!(app.state.read_with(cx, |state, _| {
        state.unlock_prompt().is_some_and(|p| p.error.is_some())
    }));
    cx.update(panel::close);
    activate(cx, main);
    tick(cx);
    assert_eq!(app.retrieves(), 1, "returning focus started another prompt");
    app.store.fail_next_retrieve(BiometricError::UserCancelled);
    cx.dispatch_action(main, actions::SubmitBiometricUnlock);
    cx.run_until_parked();
    assert_eq!(app.retrieves(), 2, "manual retry must still work");
}

// ------------------------------------------------ what macOS reports --

/// The Mac woke up and the panel stays open. Text from more than 30 seconds
/// ago, sleep included, is gone once the report is in, before the next tick.
/// Younger text stays: the user may be typing it.
#[gpui::test]
fn a_wake_up_wipes_text_from_before_a_long_sleep(cx: &mut TestAppContext) {
    let session = cx.update(FakeSessionLock::install);
    let app = locked_app(cx, Setup::TouchId);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, "nhq");
    // GPUI's clock stays where it is from here on, so no tick runs.
    for (asleep, left) in [(10, 3), (20, 0)] {
        move_wall_clock(Duration::from_secs(asleep));
        session.wake();
        cx.run_until_parked();
        assert!(panel_is_open(cx), "the panel is gone");
        assert_eq!(dots(cx), left, "after {asleep} seconds more");
        assert!(app.secure.held(), "the key panel takes keys unshielded");
    }
    reset_wall_clock();
}

/// macOS has given the password and the key is being derived. The state still
/// says that the vault waits for its password. If the unlock was started
/// before the Mac slept, the report ends it, and the vault does not open. If
/// it was started just now, the panel stays and the vault opens.
#[gpui::test]
fn a_wake_up_ends_a_touch_id_unlock_from_before_the_sleep(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("a_wake_up_ends_a_touch_id_unlock_from_before_the_sleep") {
        return;
    }
    let session = cx.update(FakeSessionLock::install);
    let app = locked_app(cx, Setup::TouchId);
    // The one that opens comes first: the panel offers a vault again after a
    // lock if it was open before.
    for (asleep, opens) in [(1, true), (3600, false)] {
        let panel = app.open_panel(cx);
        activate(cx, panel);
        press_return(cx, panel);
        while !app
            .state
            .read_with(cx, |state, _| state.biometric_answer_is_in())
        {
            assert!(cx.executor().tick(), "the prompt was never answered");
        }
        move_wall_clock(Duration::from_secs(asleep));
        cx.update(FakeSessionLock::wake_at_once);
        assert_eq!(cx.update(|cx| panel::is_open(cx)), opens, "{asleep}");
        cx.run_until_parked();
        assert_eq!(app.vault_is_open(cx), opens, "{asleep}");
        // Five seconds since the prompt went up, four since the vault opened.
        move_wall_clock(Duration::from_secs(4));
        session.wake();
        cx.run_until_parked();
        assert!(!app.vault_is_open(cx), "{asleep}");
        reset_wall_clock();
    }
}

/// The app was locked before and somebody left the lock screen, so no vault is
/// open or waits for its password, and nothing watches the Mac's lock screen.
/// Opening the panel puts the last
/// vault on the unlock screen, and with it the watch is back: a lock takes the
/// typed text, secure input and the panel.
#[gpui::test]
fn a_session_lock_takes_what_was_typed_after_an_earlier_lock(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("a_session_lock_takes_what_was_typed_after_an_earlier_lock") {
        return;
    }
    let session = cx.update(FakeSessionLock::install);
    let app = locked_app(cx, Setup::TouchId);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    keys(cx, panel, "enter");
    assert!(app.vault_is_open(cx), "the test needs a recent vault");
    session.lock();
    cx.run_until_parked();
    // The main window would bring its vault back by itself.
    let main = cx.update(|cx| actions::main_window(cx)).expect("a window");
    main.update(cx, |_, window, _| window.remove_window())
        .expect("the main window");
    app.state
        .update(cx, |state, cx| state.leave_lock_screen(cx));
    cx.run_until_parked();
    app.state.read_with(cx, |state, _| {
        assert!(matches!(state.vault_status(), VaultStatus::Empty));
    });
    let (started, listening) = session.watches();
    assert_eq!(listening, 0);

    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, "nhq");
    assert_eq!(dots(cx), 3);
    assert!(app.secure.held());
    assert_eq!(session.watches(), (started + 1, 1));
    let typed = view(cx);

    session.lock();
    cx.run_until_parked();
    assert!(!panel_is_open(cx), "the panel outlived the lock");
    assert!(!app.secure.held(), "secure input outlived the lock");
    typed.read_with(cx, |view, _| {
        assert!(!view.locked.has_buffer(), "the text outlived the lock");
    });
    // There is no window that would ask for the vault again, so nothing is
    // left to watch over.
    app.state.read_with(cx, |state, _| {
        assert!(matches!(state.vault_status(), VaultStatus::Empty));
    });
    assert_eq!(session.watches(), (started + 1, 0));
}
