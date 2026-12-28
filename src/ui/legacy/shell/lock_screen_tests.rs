//! The lock screen in a window of the real shell: where the caret goes,
//! what Return does, what a wrong password leaves behind, and that Ferris
//! keeps nobody waiting. What shows for which facts is tested in
//! `ui::vm::lock`.

use super::*;
use crate::app::VaultStatus;
use crate::app::services::clipboard::ClipboardService;
use crate::app::services::lock as lock_service;
use crate::app::services::settings::change_in_memory;
use crate::app::unlock::failure::UnlockFailure;
use crate::biometric::memory::InMemoryBiometricStore;
use crate::biometric::registry::{BiometricEnrollment, BiometricRegistry};
use crate::biometric::{BiometricError, BiometricStore, EnrollmentId};
use crate::clipboard::{AccessBehavior, fake::FakePasteboard};
use crate::i18n::{Language, shown_in};
use crate::keepass::limits::{Argon2Variant, KdfCost};
use crate::platform::secure_input::fake::FakeApi;
use crate::ui::ds::components::announced;
use crate::ui::ds::components::ferris::drawings;
use crate::ui::ds::components::main_window::heard::{self, Heard};
use crate::ui::ds::components::{BreathPhase, Snag};
use crate::ui::ds::motion::{self, Input};
use crate::ui::ds::typography::u;
use crate::ui::vm::lock::{Ask, Figure, KeyFile, Stage, Way};
use crate::ui::vm::question::QUESTION_RESTS;
use crate::ui::vm::start::no_vault;
use crate::ui::widgets::secret_input::Secret;
use crate::ui::windows::main::STRIP;
use gpui::{Bounds, Modifiers, Pixels, TestAppContext, VisualTestContext, WindowHandle};
use gpui_base::test_support::ElementSnapshot;
use gpui_component::Root;
use keepass::config::{DatabaseConfig, KdfConfig};
use keepass::{Database, DatabaseKey};
use std::sync::Arc;

mod draft;
mod unsaved;

/// The sentence about the file of this vault.
fn missing(lock: &Lock) -> SharedString {
    crate::tr!(
        "lock.error.file_missing",
        vault = crate::ui::vm::panel::vault_name(&lock.path)
    )
}

/// More than FerrisPass accepts without asking.
const COST: KdfCost = KdfCost {
    variant: Argon2Variant::Argon2id,
    memory: 1024 * 1024 * 1024,
    iterations: 40,
    parallelism: 4,
};

/// A dialog of the app that asks for nothing.
fn news() -> Overlay {
    Overlay::News(crate::news::About::Running)
}

/// Every element of the lock screen that takes part in unlocking.
const ACTIONS: [&str; 2] = ["unlock-submit", "fp-capsule-field"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TouchId {
    Ready,
    LidClosed,
    /// The Mac has it, the vault does not use it.
    NotSetUp,
    NoSensor,
}

struct Lock {
    state: Entity<AppState>,
    store: Arc<InMemoryBiometricStore>,
    shell: Entity<AppShell>,
    window: WindowHandle<Root>,
    path: PathBuf,
    _dir: tempfile::TempDir,
}

fn write_vault(path: &std::path::Path) {
    write_vault_with(path, &[]);
}

/// The same with an entry for each of `titles`.
fn write_vault_with(path: &std::path::Path, titles: &[&str]) {
    let mut database = Database::with_config(DatabaseConfig {
        kdf_config: KdfConfig::Aes { rounds: 1_000 },
        ..DatabaseConfig::default()
    });
    for title in titles {
        let mut root = database.root_mut();
        let mut entry = root.add_entry();
        entry.set_unprotected(keepass::db::fields::TITLE, *title);
        entry.set_protected(keepass::db::fields::PASSWORD, "pw of the entry");
    }
    let mut file = std::fs::File::create(path).expect("create the vault file");
    database
        .save(&mut file, DatabaseKey::new().with_password("pw"))
        .expect("write the vault file");
}

fn enrolment(id: EnrollmentId) -> BiometricEnrollment {
    BiometricEnrollment {
        id,
        keyfile: None,
        enrolled_at: chrono::Local::now(),
    }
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

/// What the shell needs, once per test: the GPUI Kit, the actions, and
/// fakes for the clipboard and secure input.
fn app(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_component::init(cx);
        crate::app::actions::init(cx);
        cx.set_reduce_motion(false);
        ClipboardService::install_for_test(
            cx,
            Box::new(FakePasteboard::new(AccessBehavior::Default)),
        );
        secure_input::fake::install(cx, FakeApi::new());
    });
}

/// The lock screen of a vault that opens with "pw", in the window in front.
/// `exists`: whether its file is there. The automatic Touch ID prompt is
/// off, since these tests are about the screen that waits.
fn lock(cx: &mut TestAppContext, touch_id: TouchId, exists: bool) -> Lock {
    lock_with(cx, touch_id, exists, "pw")
}

/// The same, with `saved` as the password that Touch ID gives.
fn lock_with(cx: &mut TestAppContext, touch_id: TouchId, exists: bool, saved: &str) -> Lock {
    let dir = tempfile::tempdir().expect("a folder for the vault");
    let path = dir.path().join("nordhafen.kdbx");
    if exists {
        write_vault(&path);
    }
    let store = Arc::new(match touch_id {
        TouchId::Ready | TouchId::NotSetUp => InMemoryBiometricStore::available(),
        TouchId::LidClosed => InMemoryBiometricStore::supported_but_unavailable(),
        TouchId::NoSensor => InMemoryBiometricStore::unavailable(),
    });
    let mut registry = BiometricRegistry::new();
    if matches!(touch_id, TouchId::Ready | TouchId::LidClosed) {
        let id = EnrollmentId::new_random();
        // A sensor out of reach takes no new enrolment, and none is needed.
        let _ = store.enroll(&id, saved);
        registry.upsert(path.clone(), enrolment(id));
    }
    let shared: Arc<dyn BiometricStore> = store.clone();
    let waiting = path.clone();
    let state = cx.new(|cx| {
        let mut state = AppState::with_biometric(shared, registry);
        state.request_password(waiting, cx);
        state.require_biometric_confirmation();
        state
    });
    let mut shell = None;
    let window = cx.add_window(|window, cx| {
        let view = cx.new(|cx| AppShell::new(state.clone(), window, cx));
        shell = Some(view.clone());
        Root::new(view, window, cx)
    });
    let lock = Lock {
        state,
        store,
        shell: shell.expect("the shell"),
        window,
        path,
        _dir: dir,
    };
    lock.activate(cx);
    assert_eq!(lock.store.retrieve_calls().len(), 0, "a prompt by itself");
    lock
}

impl Lock {
    fn handle(&self) -> AnyWindowHandle {
        self.window.into()
    }

    fn view(&self, cx: &TestAppContext) -> VisualTestContext {
        VisualTestContext::from_window(self.handle(), cx)
    }

    fn activate(&self, cx: &mut TestAppContext) {
        self.handle()
            .update(cx, |_, window, _| window.activate_window())
            .expect("the window");
        cx.run_until_parked();
    }

    fn in_window<R>(
        &self,
        cx: &mut TestAppContext,
        f: impl FnOnce(&mut AppShell, &mut Window, &mut Context<AppShell>) -> R,
    ) -> R {
        self.handle()
            .update(cx, |_, window, cx| {
                self.shell.update(cx, |shell, cx| f(shell, window, cx))
            })
            .expect("the window")
    }

    fn stage(&self, cx: &mut TestAppContext) -> Option<Stage> {
        self.in_window(cx, |shell, window, cx| {
            shell.lock_screen(window, cx).map(|screen| screen.stage)
        })
    }

    fn ask(&self, cx: &mut TestAppContext) -> Ask {
        match self.stage(cx) {
            Some(Stage::Ask(ask)) => ask,
            stage => panic!("the screen waits, but shows {stage:?}"),
        }
    }

    /// Why nothing opens this vault, on a screen without a field.
    fn unusable(&self, cx: &mut TestAppContext) -> Option<SharedString> {
        assert!(self.bounds(cx, "fp-capsule-field").is_none());
        match self.stage(cx) {
            Some(Stage::Unusable { why, .. }) => Some(why),
            _ => None,
        }
    }

    fn password_has_focus(&self, cx: &mut TestAppContext) -> bool {
        self.in_window(cx, |shell, window, cx| {
            shell
                .password_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
        })
    }

    fn typed(&self, cx: &mut TestAppContext) -> usize {
        self.in_window(cx, |shell, _, cx| {
            shell.password_input.read(cx).value().len()
        })
    }

    fn is_open(&self, cx: &TestAppContext) -> bool {
        cx.read(|cx| matches!(self.state.read(cx).vault_status(), VaultStatus::Open { .. }))
    }

    /// What stands in the search of the open vault.
    fn searched_for(&self, cx: &mut TestAppContext) -> String {
        let view = self.in_window(cx, |shell, _, _| shell.main_view_for_test());
        view.read_with(cx, |view, cx| view.typed_into_the_search(cx))
    }

    /// Whether the other vaults are offered, over this screen.
    fn offers_the_others(&self, cx: &mut TestAppContext) -> bool {
        self.stage(cx).is_some()
            && cx.read(|cx| *self.state.read(cx).overlay() == Overlay::VaultSwitcher)
    }

    /// The chest in the sidebar locks everything.
    fn click_the_lock(&self, cx: &mut TestAppContext) {
        let chest = self.bounds(cx, "fp-chest").expect("the chest");
        self.view(cx)
            .simulate_click(chest.center(), Modifiers::default());
        cx.run_until_parked();
    }

    fn leaving(&self, cx: &TestAppContext) -> bool {
        cx.read(|cx| self.shell.read(cx).leaving.is_some())
    }

    /// Types `password` and sends it the way `input` does.
    fn send(&self, cx: &mut TestAppContext, password: &str, input: Input) {
        self.in_window(cx, |shell, window, cx| {
            shell.show_password_field(window, cx)
        });
        cx.run_until_parked();
        cx.simulate_input(self.handle(), password);
        match input {
            Input::Keyboard => cx.simulate_keystrokes(self.handle(), "enter"),
            _ => self.click(cx, "unlock-submit"),
        }
        cx.run_until_parked();
    }

    /// Clicks near the right end of the element, where the button stands in
    /// a password field.
    fn click(&self, cx: &mut TestAppContext, selector: &'static str) {
        let mut view = self.view(cx);
        let bounds = view.debug_bounds(selector).expect(selector);
        let right = gpui::point(bounds.right() - gpui::px(30.), bounds.center().y);
        view.simulate_click(right, Modifiers::default());
    }

    /// The buttons and switches on the screen.
    fn controls(&self, cx: &TestAppContext) -> Vec<ElementSnapshot> {
        self.view(cx)
            .update(|window, _| gpui_base::test_support::snapshots(window))
            .into_iter()
            .filter(|node| {
                matches!(
                    node.role(),
                    Some(gpui::Role::Button | gpui::Role::DefaultButton | gpui::Role::Switch)
                )
            })
            .collect()
    }

    /// The one that VoiceOver reads as `name`.
    fn control(&self, cx: &TestAppContext, name: &str) -> Option<ElementSnapshot> {
        self.controls(cx)
            .into_iter()
            .find(|node| node.label() == Some(name))
    }

    /// Clicks the button or the switch with this name, like a mouse does.
    fn press(&self, cx: &mut TestAppContext, name: &str) {
        let control = self.control(cx, name).expect(name);
        self.view(cx)
            .simulate_click(control.bounds().center(), Modifiers::default());
        cx.run_until_parked();
    }

    /// Presses Tab until the button or the switch with this name has the
    /// focus.
    fn tab_to(&self, cx: &mut TestAppContext, name: &str) {
        for _ in 0..12 {
            cx.simulate_keystrokes(self.handle(), "tab");
            cx.run_until_parked();
            if self.control(cx, name).expect(name).focused() == Some(true) {
                return;
            }
        }
        panic!("Tab does not reach {name}");
    }

    /// Presses a key and lets it go, which is when a button takes it.
    fn key(&self, cx: &mut TestAppContext, key: &str) {
        cx.simulate_keystrokes(self.handle(), key);
        self.view(cx).simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse_with_os(key, gpui::OperatingSystem::Mac)
                .expect("a key"),
        });
        cx.run_until_parked();
    }

    fn type_and_return(&self, cx: &mut TestAppContext, password: &str) {
        cx.simulate_input(self.handle(), password);
        self.key(cx, "enter");
    }

    fn bounds(&self, cx: &TestAppContext, selector: &'static str) -> Option<Bounds<Pixels>> {
        self.view(cx).debug_bounds(selector)
    }

    /// Copper is for the one action.
    fn assert_one_copper_surface(&self, cx: &mut TestAppContext, state: &str) {
        self.handle()
            .update(cx, |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
                #[cfg(debug_assertions)]
                {
                    let surfaces = crate::ui::ds::components::copper::surfaces(window, cx);
                    assert!(surfaces <= 1, "{surfaces} copper surfaces: {state}");
                }
                #[cfg(not(debug_assertions))]
                let _ = state;
            })
            .expect("the window");
    }

    /// The next frame of the display, `later`. Returns how many asked for
    /// it; without one, nothing is drawn for it.
    fn next_frame(&self, cx: &mut TestAppContext, later: Duration) -> usize {
        cx.executor().advance_clock(later);
        cx.run_until_parked();
        let asked = self
            .view(cx)
            .update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
        asked
    }

    /// Which of the two titles are drawn, on the screen or on the picture of it
    /// that fades.
    fn drawn_title(&self, cx: &mut TestAppContext) -> Vec<&'static str> {
        self.draw(cx);
        let titles = [
            ("lock-title FerrisPass is locked", "FerrisPass is locked"),
            ("lock-title This vault is locked", "This vault is locked"),
        ];
        let drawn = titles
            .into_iter()
            .filter(|(selector, _)| self.bounds(cx, selector).is_some());
        drawn.map(|(_, words)| words).collect()
    }

    /// The title in the tree that VoiceOver gets, as a heading.
    fn spoken_title(&self, cx: &mut TestAppContext) -> Option<String> {
        self.draw(cx);
        let tree = self
            .view(cx)
            .update(|window, _| window.debug_a11y_tree_json());
        let tree: serde_json::Value =
            serde_json::from_str(&tree.expect("VoiceOver is on")).expect("a tree");
        let nodes = tree["nodes"].as_object().expect("its nodes");
        let title = nodes.values().find(|node| {
            let id = node["element_id"].as_str();
            id.is_some_and(|id| id.contains("lock-title"))
        })?;
        assert_eq!(title["aria"]["role"], "Heading");
        let words = title["aria"]["label"].as_str();
        Some(words.expect("its name").to_string())
    }

    fn draw(&self, cx: &mut TestAppContext) {
        self.view(cx).update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }

    /// The vault's file has been read, and the screen asks about its cost.
    fn ask_about_cost(&self, cx: &mut TestAppContext) {
        self.state.update(cx, |state, cx| {
            state.note_kdf_check(self.path.clone(), Some(COST), cx)
        });
        cx.run_until_parked();
        assert!(self.ask(cx).cost.is_some());
    }

    /// Whether the cost was allowed, now and for the next time.
    fn cost_is_allowed(&self, cx: &TestAppContext) -> bool {
        cx.read(|cx| {
            let settings = self.shell.read(cx).settings(cx);
            settings.confirmed_kdf_costs.contains(&COST)
        })
    }

    /// Touch ID opens the vault, as the dialog of macOS answers it.
    fn unlock_with_touch_id(&self, cx: &mut TestAppContext) {
        cx.dispatch_action(self.handle(), crate::app::actions::SubmitBiometricUnlock);
        cx.run_until_parked();
        assert_eq!(self.store.retrieve_calls().len(), 1);
    }
}

#[gpui::test]
fn the_password_field_has_the_caret_at_once_when_touch_id_cannot_be_used(cx: &mut TestAppContext) {
    app(cx);
    for touch_id in [TouchId::NoSensor, TouchId::NotSetUp] {
        let lock = lock(cx, touch_id, true);
        assert!(lock.password_has_focus(cx), "{touch_id:?}");
        assert!(lock.bounds(cx, "fp-capsule-field").is_some());
        assert!(
            cx.read(|cx| lock.shell.read(cx).secure_input.is_some()),
            "secure input holds from the first key on"
        );
        cx.simulate_input(lock.handle(), "pw");
        assert_eq!(lock.typed(cx), 2);
    }
    // The lid is closed, and the settings allow no Mac password.
    let lock = lock(cx, TouchId::LidClosed, true);
    lock.in_window(cx, |shell, window, cx| {
        change_in_memory(cx, |settings| {
            settings.biometric_allow_passcode_fallback = false
        });
        shell.sync_lock_visit(window, cx);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(lock.password_has_focus(cx));
}

#[gpui::test]
fn with_touch_id_there_is_one_button_and_no_field(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::Ready, true);
    assert!(!lock.password_has_focus(cx));
    assert!(lock.bounds(cx, "unlock-submit").is_some());
    assert!(lock.bounds(cx, "fp-capsule-field").is_none());
    assert!(cx.read(|cx| lock.shell.read(cx).secure_input.is_none()));
    assert_eq!(lock.ask(cx).way, Way::TouchId);
}

/// The one copper button shows Return, and Return does what it says.
#[gpui::test]
fn return_asks_for_touch_id_while_that_is_the_button(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::Ready, true);
    lock.store.fail_next_retrieve(BiometricError::UserCancelled);
    cx.simulate_keystrokes(lock.handle(), "enter");
    cx.run_until_parked();
    assert_eq!(lock.store.retrieve_calls().len(), 1, "Return asks");
    assert!(lock.bounds(cx, "fp-capsule-field").is_none());
    assert_eq!(lock.ask(cx).error, None, "a cancelled dialog is no error");

    // With the field on the screen Return sends the password, and Touch ID
    // is the quiet button.
    lock.press(cx, &Way::MasterPassword.second(false));
    assert!(lock.password_has_focus(cx));
    cx.simulate_keystrokes(lock.handle(), "enter");
    cx.run_until_parked();
    assert_eq!(
        lock.ask(cx).error,
        Some(crate::tr!("lock.error.nothing_entered"))
    );
    assert!(lock.password_has_focus(cx));
    assert_eq!(lock.store.retrieve_calls().len(), 1, "not a second time");
}

#[gpui::test]
fn return_on_a_button_with_the_focus_presses_that_button(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("return_on_a_button_with_the_focus_presses_that_button") {
        return;
    }
    app(cx);
    let lock = lock(cx, TouchId::Ready, true);
    // Tab to the copper button.
    cx.simulate_keystrokes(lock.handle(), "tab");
    cx.simulate_keystrokes(lock.handle(), "enter");
    lock.view(cx).simulate_event(gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse_with_os("enter", gpui::OperatingSystem::Mac)
            .expect("a key"),
    });
    cx.run_until_parked();
    assert!(lock.is_open(cx), "the focused button is Touch ID");
    assert_eq!(lock.store.retrieve_calls().len(), 1);
}

#[gpui::test]
fn the_caret_stays_out_after_a_dialog_of_macos(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    assert!(lock.password_has_focus(cx));
    let generation = lock.state.update(cx, |state, cx| {
        state
            .begin_biometric_unlock(cx)
            .map(|launch| launch.generation)
    });
    // Without an enrolment there is no dialog; with one, the field pauses.
    assert!(generation.is_none());

    let lock = self::lock(cx, TouchId::Ready, true);
    let launch = lock
        .state
        .update(cx, |state, cx| state.begin_biometric_unlock(cx))
        .expect("the dialog");
    cx.run_until_parked();
    assert_eq!(lock.stage(cx), Some(Stage::Confirm(Way::TouchId)));
    for selector in ACTIONS {
        assert!(
            lock.bounds(cx, selector).is_none(),
            "{selector} under a dialog"
        );
    }
    lock.state.update(cx, |state, cx| {
        // The password is the only way in from here on.
        state.install_biometric(lock.store.clone(), BiometricRegistry::new());
        state.fail_biometric_unlock(
            lock.path.clone(),
            launch.generation,
            BiometricError::Invalidated,
            cx,
        );
    });
    cx.run_until_parked();
    cx.simulate_input(lock.handle(), "x");
    assert_eq!(lock.typed(cx), 0, "typed for the dialog, not for the field");
    // Return has nothing to send, and brings the caret.
    let error = lock.ask(cx).error;
    assert_eq!(error, Some(crate::tr!("lock.error.touch_id_gone")));
    lock.key(cx, "enter");
    assert!(lock.password_has_focus(cx));
    assert_eq!(lock.ask(cx).error, error);
}

#[gpui::test]
fn a_missing_file_leaves_no_field_until_it_is_back(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, false);
    assert_eq!(lock.unusable(cx), Some(missing(&lock)));
    assert!(!lock.password_has_focus(cx));
    assert!(lock.bounds(cx, "fp-capsule-field").is_none());
    // Return has nothing to send.
    cx.simulate_keystrokes(lock.handle(), "enter");
    cx.run_until_parked();
    assert_eq!(lock.unusable(cx), Some(missing(&lock)));

    write_vault(&lock.path);
    lock.view(cx).deactivate_window();
    lock.activate(cx);
    assert!(lock.ask(cx).password.is_some(), "the file is back");
    assert!(lock.password_has_focus(cx));
}

/// Whoever has put the file back in Finder and still sees this window can ask
/// for another look, and hears if that changed nothing. The reason stands above
/// the buttons, and what came of the press moves neither of them.
#[gpui::test]
fn a_missing_file_can_be_looked_for_again(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, false);
    let look_again = crate::tr!("lock.look_again");
    let answer = |cx: &mut TestAppContext| match lock.stage(cx) {
        Some(Stage::Unusable { error, .. }) => error,
        stage => panic!("the file is missing, but the screen shows {stage:?}"),
    };
    let buttons = |cx: &mut TestAppContext| {
        let choose = crate::tr!("lock.choose_vault");
        [choose, look_again.clone()].map(|name| lock.control(cx, &name).expect("a button").bounds())
    };
    let before = buttons(cx);
    let reason = lock.bounds(cx, "fp-text-field-error").expect("the reason");
    assert!(reason.bottom() < before[0].top() && before[0].bottom() < before[1].top());
    assert_eq!(answer(cx), None);
    // The second press is heard as well.
    for _ in 0..2 {
        lock.press(cx, &look_again);
        assert_eq!(answer(cx), Some(crate::tr!("lock.still_missing")));
        assert_eq!(buttons(cx), before);
    }
    write_vault(&lock.path);
    lock.press(cx, &look_again);
    assert!(lock.ask(cx).password.is_some(), "the file is back");
    assert_eq!(lock.ask(cx).error, None, "and nothing says otherwise");
    assert!(lock.password_has_focus(cx));
}

/// The answer to a look goes by itself once the file is there. A look that the
/// window takes by itself says nothing.
#[gpui::test]
fn a_look_nobody_asked_for_is_silent(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, false);
    let error = |cx: &mut TestAppContext| match lock.stage(cx) {
        Some(Stage::Unusable { error, .. }) => error,
        stage => panic!("the file is missing, but the screen shows {stage:?}"),
    };
    lock.view(cx).deactivate_window();
    lock.activate(cx);
    assert_eq!(error(cx), None);
    lock.press(cx, &crate::tr!("lock.look_again"));
    assert!(error(cx).is_some());
    write_vault(&lock.path);
    lock.view(cx).deactivate_window();
    lock.activate(cx);
    assert_eq!(lock.ask(cx).error, None);
}

/// Another look helps where a file is missing, and nowhere else.
#[gpui::test]
fn a_file_that_is_no_vault_gets_no_other_look(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    let look_again = crate::tr!("lock.look_again");
    assert!(lock.control(cx, &look_again).is_none());
    std::fs::write(&lock.path, b"not a vault").expect("write the file");
    lock.send(cx, "pw", Input::Keyboard);
    assert!(lock.unusable(cx).is_some());
    assert!(lock.control(cx, &look_again).is_none());
}

#[gpui::test]
fn a_file_that_goes_missing_while_typing_is_reported_and_then_shown(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    cx.simulate_input(lock.handle(), "p");
    std::fs::remove_file(&lock.path).expect("remove the vault");
    lock.view(cx).deactivate_window();
    lock.activate(cx);
    assert!(
        lock.ask(cx).password.is_some(),
        "the field went away from under what was typed"
    );
    cx.simulate_input(lock.handle(), "w");
    cx.simulate_keystrokes(lock.handle(), "enter");
    cx.run_until_parked();
    assert_eq!(lock.unusable(cx), Some(missing(&lock)));
}

/// Something stands in the field, and Touch ID is asked instead: the field
/// stays, and the screen still says that there is no file.
#[gpui::test]
fn a_missing_file_is_said_next_to_a_field_that_stays(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::Ready, true);
    lock.press(cx, &Way::MasterPassword.second(false));
    cx.simulate_input(lock.handle(), "p");
    std::fs::remove_file(&lock.path).expect("remove the vault");
    lock.press(cx, &Way::TouchId.second(false));
    assert_eq!(lock.store.retrieve_calls().len(), 1);
    assert_eq!(lock.typed(cx), 1);
    let ask = lock.ask(cx);
    assert_eq!(ask.error, Some(missing(&lock)));
    assert!(!ask.password.expect("the field").wrong);
}

/// The field is gone, and with it what was typed there. When the file has
/// changed it comes back empty and shows dots.
#[gpui::test]
fn no_password_waits_behind_a_vault_that_none_opens(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::Ready, true);
    let vault = std::fs::read(&lock.path).expect("read the vault");
    lock.press(cx, &Way::MasterPassword.second(false));
    cx.simulate_input(lock.handle(), "typed");
    let masked = |cx: &mut TestAppContext, masked: Option<bool>| {
        lock.in_window(cx, |shell, window, cx| {
            shell.password_input.update(cx, |input, cx| {
                if let Some(masked) = masked {
                    input.set_masked(masked, window, cx);
                }
                input.presentation().is_masked()
            })
        })
    };
    assert!(!masked(cx, Some(false)), "shown with the eye");
    std::fs::write(&lock.path, b"not a vault").expect("write the file");
    lock.press(cx, &Way::TouchId.second(false));
    assert_eq!(
        lock.unusable(cx),
        Some(crate::tr!("lock.error.not_a_vault"))
    );
    assert_eq!(lock.typed(cx), 0);
    std::fs::write(&lock.path, vault).expect("put the vault back");
    lock.view(cx).deactivate_window();
    lock.activate(cx);
    assert!(lock.ask(cx).password.is_some(), "the field is back");
    assert_eq!(lock.typed(cx), 0);
    assert!(masked(cx, None));
}

#[gpui::test]
fn a_wrong_password_shakes_the_field_once_and_the_third_adds_a_hint(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    for typed in 1..=3 {
        lock.send(cx, "wrong", Input::Keyboard);
        let ask = lock.ask(cx);
        assert_eq!(ask.error, Some(crate::tr!("msg.wrong_master_password")));
        let field = ask.password.expect("the field");
        assert!(field.wrong, "the error is text and an edge");
        assert_eq!(field.written_down, typed == 3, "wrong {typed} times");
        assert!(lock.password_has_focus(cx), "ready for the next try");
        assert_eq!(lock.typed(cx), 0);

        // It moves to the side and back, and then rests for good.
        let ferris = lock.bounds(cx, "fp-ferris");
        let rest = lock.bounds(cx, "unlock-submit").unwrap().left();
        let mut way = Vec::new();
        for _ in 0..12 {
            let asked = lock.next_frame(cx, Duration::from_millis(27));
            let left = lock.bounds(cx, "fp-capsule-field").unwrap().left();
            way.push((asked, f32::from(left - rest)));
        }
        let (asked, places): (Vec<usize>, Vec<f32>) = way.into_iter().unzip();
        assert!(places[0] > 3.0, "to the right at first: {places:?}");
        assert!(places.iter().any(|x| *x < -2.0), "and back: {places:?}");
        assert_eq!(places[11], 0.0, "it rests: {places:?}");
        assert!(asked[..11].iter().all(|asked| *asked > 0), "{asked:?}");
        // The input still tells macOS where the last move has left its caret.
        lock.next_frame(cx, Duration::from_millis(27));
        assert_eq!(
            lock.next_frame(cx, Duration::from_millis(27)),
            0,
            "at rest it asks for no frame"
        );
        assert_eq!(lock.bounds(cx, "fp-ferris"), ferris, "Ferris stays put");
    }
}

/// Ferris answers the attempt, also one that Return has sent, and nothing
/// waits for him: the sentence, the field and the caret are there in the first
/// frame, and a key pressed in the middle of his "no" goes into the field.
#[gpui::test]
fn ferris_says_no_and_holds_nothing_up(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    let place = lock.bounds(cx, "fp-ferris");
    let everything = |cx: &mut TestAppContext| {
        ["lock-title FerrisPass is locked", "lock-vault"].map(|part| lock.bounds(cx, part))
    };
    let words = everything(cx);
    for by in [Input::Keyboard, Input::Pointer, Input::Keyboard] {
        lock.send(cx, "wrong", by);
        let ask = lock.ask(cx);
        assert_eq!(ask.error, Some(crate::tr!("msg.wrong_master_password")));
        assert!(lock.password_has_focus(cx), "{by:?}: ready at once");
        // The same answer each time.
        for _ in 0..8 {
            assert!(lock.next_frame(cx, Duration::from_millis(37)) > 0);
            let moves = drawings::eyes_open() && !drawings::has_said_no();
            assert!(moves, "{by:?}: he moves");
        }
        lock.next_frame(cx, Duration::from_millis(37));
        assert!(drawings::has_said_no(), "{by:?}: and an eye stays open");
        assert_eq!(lock.bounds(cx, "fp-ferris"), place, "{by:?}");
        assert_eq!(everything(cx), words, "{by:?}");
    }
    lock.next_frame(cx, Duration::from_secs(60));
    assert!(drawings::has_said_no(), "until somebody types again");

    // The first key ends it, at rest and on the way.
    cx.simulate_input(lock.handle(), "p");
    cx.run_until_parked();
    assert!(drawings::asleep());
    lock.key(cx, "enter");
    lock.next_frame(cx, Duration::from_millis(80));
    assert!(drawings::eyes_open() && !drawings::has_said_no());
    cx.simulate_input(lock.handle(), "pw");
    assert_eq!(lock.typed(cx), 2, "nothing typed is lost");
    lock.next_frame(cx, Duration::from_millis(8));
    assert!(drawings::asleep());
    lock.key(cx, "enter");
    assert!(!drawings::has_said_no());
}

/// With Reduce Motion the eye is open from the first frame on, and nothing
/// moves.
#[gpui::test]
fn with_reduce_motion_ferris_says_no_with_a_look(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    cx.update(|cx| cx.set_reduce_motion(true));
    for _ in 0..2 {
        lock.send(cx, "wrong", Input::Keyboard);
        assert!(drawings::has_said_no());
        lock.next_frame(cx, Duration::from_millis(27));
        assert_eq!(lock.next_frame(cx, Duration::from_millis(27)), 0);
        assert!(drawings::has_said_no());
        cx.simulate_input(lock.handle(), "p");
        cx.run_until_parked();
        assert!(drawings::asleep());
        lock.key(cx, "backspace");
    }
}

/// Another vault, and an answer about something else: he has nothing to say
/// to either.
#[gpui::test]
fn ferris_says_no_about_this_password_alone(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    lock.send(cx, "wrong", Input::Keyboard);
    lock.next_frame(cx, Duration::from_millis(400));
    assert!(drawings::has_said_no());
    lock.in_window(cx, |shell, _, cx| {
        shell.answer("Something else.".into(), cx)
    });
    cx.run_until_parked();
    assert!(drawings::asleep());

    lock.send(cx, "wrong", Input::Keyboard);
    lock.next_frame(cx, Duration::from_millis(400));
    assert!(drawings::has_said_no());
    let other = lock.path.with_file_name("other.kdbx");
    write_vault(&other);
    lock.state
        .update(cx, |state, cx| state.request_password(other, cx));
    cx.run_until_parked();
    assert!(drawings::asleep());
}

/// Whether the file is there is answered so fast that no frame may lie between
/// two vaults whose files are gone. What the pointer set off is for one of them.
#[gpui::test]
fn ferris_moves_for_one_vault_alone(cx: &mut TestAppContext) {
    use crate::ui::ds::components::{FerrisMoment, Snag};
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, false);
    let is_still = || FerrisMoment::beside("", Snag::Nothing).rests_there();
    assert!(is_still());
    let him = lock.bounds(cx, "fp-ferris").expect("him").center();
    let mut view = lock.view(cx);
    view.simulate_mouse_move(him, None, Modifiers::default());
    view.run_until_parked();
    lock.next_frame(cx, Duration::from_millis(200));
    assert!(!is_still(), "the pointer sets him off");
    let other = lock.path.with_file_name("gone as well.kdbx");
    lock.state.update(cx, |state, cx| {
        state.request_password(other, cx);
        state.set_unlock_error(UnlockFailure::FileMissing, cx);
    });
    assert!(is_still(), "he goes on for another vault");
}

/// A file that is gone and one that is no vault have a picture of their own,
/// where he slept, and nothing below it moves for that.
#[gpui::test]
fn the_figure_tells_what_is_wrong_with_the_file(cx: &mut TestAppContext) {
    app(cx);
    let place = lock(cx, TouchId::NoSensor, true).bounds(cx, "lock-figure");
    let gone = lock(cx, TouchId::NoSensor, false);
    let shows = |lock: &Lock, cx: &mut TestAppContext| {
        lock.in_window(cx, |shell, window, cx| {
            shell.lock_screen(window, cx).expect("the screen").figure
        })
    };
    assert_eq!(shows(&gone, cx), Figure::Beside(Snag::Nothing));
    assert_eq!(gone.bounds(cx, "lock-figure"), place);
    assert!(!drawings::asleep());

    let shut = lock(cx, TouchId::NoSensor, true);
    std::fs::write(&shut.path, b"not a vault").expect("write the file");
    shut.send(cx, "pw", Input::Keyboard);
    assert_eq!(shows(&shut, cx), Figure::Beside(Snag::Shut));
    assert_eq!(shut.bounds(cx, "lock-figure"), place);
    assert!(!drawings::asleep());
}

/// The answer comes in while another window is in front, or that window comes
/// to the front while the field still moves.
#[gpui::test]
fn no_field_shakes_in_the_background(cx: &mut TestAppContext) {
    app(cx);
    for sent_in_front in [false, true] {
        let lock = lock(cx, TouchId::NoSensor, true);
        let rest = lock.bounds(cx, "fp-capsule-field");
        cx.simulate_input(lock.handle(), "wrong");
        if sent_in_front {
            lock.key(cx, "enter");
            assert!(lock.next_frame(cx, Duration::from_millis(27)) > 0);
            assert_ne!(lock.bounds(cx, "fp-capsule-field"), rest, "it moves");
            lock.view(cx).deactivate_window();
        } else {
            lock.view(cx).deactivate_window();
            lock.in_window(cx, |shell, window, cx| shell.submit_password(window, cx));
        }
        cx.run_until_parked();
        assert!(lock.ask(cx).password.expect("the field").wrong);
        assert!(cx.read(|cx| lock.shell.read(cx).visit.shake.is_some()));
        assert_eq!(lock.bounds(cx, "fp-capsule-field"), rest);
        // What was asked for in front may still come in.
        lock.next_frame(cx, Duration::from_millis(27));
        assert_eq!(
            lock.next_frame(cx, Duration::from_millis(27)),
            0,
            "sent in front: {sent_in_front}"
        );
        assert_eq!(lock.bounds(cx, "fp-capsule-field"), rest);
    }
}

#[gpui::test]
fn with_reduce_motion_a_wrong_password_is_text_alone(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    cx.update(|cx| cx.set_reduce_motion(true));
    lock.send(cx, "wrong", Input::Keyboard);
    assert_eq!(
        lock.ask(cx).error,
        Some(crate::tr!("msg.wrong_master_password"))
    );
    assert!(cx.read(|cx| lock.shell.read(cx).visit.shake.is_none()));
    let place = lock.bounds(cx, "fp-capsule-field");
    // The input tells macOS where its caret is.
    lock.next_frame(cx, Duration::from_millis(27));
    for _ in 0..12 {
        assert_eq!(lock.next_frame(cx, Duration::from_millis(27)), 0);
        assert_eq!(lock.bounds(cx, "fp-capsule-field"), place);
    }
}

#[gpui::test]
fn the_count_of_wrong_passwords_ends_with_the_visit(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    for _ in 0..3 {
        lock.send(cx, "wrong", Input::Keyboard);
    }
    assert!(lock.ask(cx).password.expect("the field").written_down);
    // Another vault, and back.
    let other = lock.path.with_file_name("other.kdbx");
    write_vault(&other);
    for path in [other, lock.path.clone()] {
        lock.state
            .update(cx, |state, cx| state.request_password(path, cx));
        cx.run_until_parked();
    }
    lock.send(cx, "wrong", Input::Keyboard);
    assert!(!lock.ask(cx).password.expect("the field").written_down);
}

/// The answer about one vault comes in while another is on the screen.
#[gpui::test]
fn a_wrong_password_says_nothing_about_the_next_vault(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    let other = lock.path.with_file_name("other.kdbx");
    write_vault(&other);
    lock.in_window(cx, |shell, window, cx| {
        shell.password_input.update(cx, |input, cx| {
            input.set_value("wrong", window, cx);
        });
        shell.submit_password(window, cx);
    });
    lock.state
        .update(cx, |state, cx| state.request_password(other, cx));
    cx.run_until_parked();
    assert_eq!(lock.ask(cx).error, None);
    cx.read(|cx| {
        let visit = &lock.shell.read(cx).visit;
        assert!(visit.shake.is_none());
        assert_eq!(visit.wrong_passwords, 0);
    });
}

/// What the password gets wrong is told apart from the file. Neither shakes
/// for something nobody typed.
#[gpui::test]
fn only_a_wrong_password_shakes_the_field(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    std::fs::write(&lock.path, b"not a vault").expect("write the file");
    lock.send(cx, "pw", Input::Keyboard);
    assert_eq!(
        lock.unusable(cx),
        Some(crate::tr!("lock.error.not_a_vault"))
    );
    cx.read(|cx| {
        let visit = &lock.shell.read(cx).visit;
        assert!(visit.shake.is_none());
        assert_eq!(visit.wrong_passwords, 0);
    });
}

#[gpui::test]
fn a_password_that_stays_in_the_keychain_is_said_on_the_screen(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::Ready, true);
    let forget = |cx: &mut TestAppContext| {
        cx.dispatch_action(lock.handle(), crate::app::actions::ForgetBiometric);
        cx.run_until_parked();
    };
    lock.store
        .fail_next_forget(BiometricError::Backend("locked".into()));
    forget(cx);
    assert_eq!(lock.store.entry_count(), 1);
    assert_eq!(
        lock.ask(cx).error,
        Some(crate::tr!("lock.error.touch_id_kept"))
    );
    // A dialog of macOS takes it away, whatever becomes of it.
    lock.store.fail_next_retrieve(BiometricError::UserCancelled);
    lock.press(cx, &Way::TouchId.button(false));
    assert_eq!(lock.ask(cx).error, None);
    lock.store
        .fail_next_forget(BiometricError::Backend("locked".into()));
    forget(cx);
    // So does the next password.
    lock.press(cx, &Way::MasterPassword.second(false));
    cx.simulate_input(lock.handle(), "wrong");
    cx.simulate_keystrokes(lock.handle(), "enter");
    cx.run_until_parked();
    assert_eq!(
        lock.ask(cx).error,
        Some(crate::tr!("msg.wrong_master_password"))
    );
}

#[gpui::test]
fn a_key_file_next_to_the_vault_does_not_bring_up_the_password(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::Ready, true);
    let other = lock.path.with_file_name("with-key.kdbx");
    write_vault(&other);
    std::fs::write(other.with_extension("key"), b"key").expect("write the key file");
    let id = EnrollmentId::new_random();
    lock.store.enroll(&id, "pw").expect("enrol");
    lock.state.update(cx, |state, _| {
        let mut registry = BiometricRegistry::new();
        registry.upsert(other.clone(), enrolment(id));
        state.install_biometric(lock.store.clone(), registry);
    });
    lock.in_window(cx, |shell, window, cx| {
        shell.select_vault_path(other.clone(), window, cx);
        // Not the prompt that comes by itself.
        shell
            .state
            .update(cx, |state, _| state.require_biometric_confirmation());
    });
    cx.run_until_parked();
    assert_eq!(lock.ask(cx).way, Way::TouchId, "one button, no field");
    // A path of one's own is a wish for the fields.
    lock.in_window(cx, |shell, window, cx| {
        shell.keyfile_input.update(cx, |input, cx| {
            input.set_value("/tmp/other.key", window, cx)
        });
    });
    cx.run_until_parked();
    assert_eq!(lock.ask(cx).way, Way::MasterPassword);
}

/// The field is the same for every vault, and names the key file of the one
/// on the screen.
#[gpui::test]
fn the_key_file_of_one_vault_is_not_named_for_the_next(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    let other = lock.path.with_file_name("with-key.kdbx");
    write_vault(&other);
    std::fs::write(other.with_extension("key"), b"key").expect("write the key file");
    let named = |cx: &mut TestAppContext, path: &PathBuf| {
        lock.in_window(cx, |shell, window, cx| {
            shell.select_vault_path(path.clone(), window, cx);
        });
        cx.run_until_parked();
        lock.in_window(cx, |shell, _, cx| {
            shell
                .keyfile_input
                .read(cx)
                .presentation()
                .placeholder()
                .clone()
        })
    };
    let none = crate::tr!("lock.key_file.placeholder");
    assert_eq!(named(cx, &other), "with-key.key");
    assert_eq!(named(cx, &lock.path), none);
    assert_eq!(named(cx, &other), "with-key.key");
}

/// The sentence stands below the field it is about, and nothing below the
/// password.
#[gpui::test]
fn a_key_file_that_cannot_be_read_is_said_below_its_field(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    lock.press(cx, &crate::tr!("lock.key_file.use"));
    let gone = lock.path.with_file_name("gone.key");
    cx.simulate_input(lock.handle(), &gone.display().to_string());
    lock.in_window(cx, |shell, window, cx| {
        shell.show_password_field(window, cx)
    });
    lock.type_and_return(cx, "pw");
    assert_eq!(lock.ask(cx).error, Some(crate::tr!("lock.error.key_file")));
    let password = lock.bounds(cx, "unlock-submit").expect("the password");
    let key_file = lock.bounds(cx, "lock-key-file").expect("the key file");
    let said = lock
        .bounds(cx, "fp-text-field-error")
        .expect("the sentence");
    assert_eq!(key_file.top(), password.bottom(), "nothing between them");
    assert!(said.top() > key_file.top() && said.bottom() <= key_file.bottom());
}

/// Touch ID was set up with a key file, so whoever types the password needs
/// its field, and sees it without asking.
#[gpui::test]
fn a_key_file_that_touch_id_uses_shows_next_to_the_password(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::Ready, true);
    lock.state.update(cx, |state, _| {
        let mut registry = BiometricRegistry::new();
        registry.upsert(
            lock.path.clone(),
            BiometricEnrollment {
                keyfile: Some(lock.path.with_file_name("elsewhere.key")),
                ..enrolment(EnrollmentId::new_random())
            },
        );
        state.install_biometric(lock.store.clone(), registry);
    });
    assert_eq!(lock.ask(cx).password, None, "one button, no field");
    lock.press(cx, &Way::MasterPassword.second(false));
    let field = lock.ask(cx).password.expect("the field");
    assert_eq!(field.key_file, KeyFile::Field);
}

/// The caret stood in the password field of the vault before. The next one
/// begins with its own way in.
#[gpui::test]
fn another_vault_begins_with_its_own_way_in(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::Ready, true);
    let other = lock.path.with_file_name("other.kdbx");
    write_vault(&other);
    lock.state
        .update(cx, |state, cx| state.request_password(other, cx));
    cx.run_until_parked();
    assert!(lock.password_has_focus(cx), "the other has no Touch ID");
    lock.state.update(cx, |state, cx| {
        state.request_password(lock.path.clone(), cx);
        state.require_biometric_confirmation();
    });
    cx.run_until_parked();
    assert_eq!(lock.ask(cx).way, Way::TouchId);
    assert!(!lock.password_has_focus(cx));
}

/// FerrisPass is not locked while another vault is open. The screen speaks of
/// the one it is for then, whose name stands below, and says the same while it
/// fades. The vault that has just been unlocked is not another one: a screen
/// that spoke of all of FerrisPass still does while it fades.
#[gpui::test]
fn the_title_is_about_one_vault_while_another_is_open(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("the_title_is_about_one_vault_while_another_is_open") {
        return;
    }
    const ALL: &str = "FerrisPass is locked";
    const ONE: &str = "This vault is locked";
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    lock.view(cx).simulate_accessibility_activation();
    let fades = |cx: &TestAppContext| cx.read(|cx| lock.shell.read(cx).leaving.is_some());
    let says = |cx: &mut TestAppContext| (lock.drawn_title(cx), lock.spoken_title(cx), fades(cx));
    let (all, one) = (Some(ALL.to_string()), Some(ONE.to_string()));
    assert_eq!(says(cx), (vec![ALL], all.clone(), false));
    lock.send(cx, "pw", Input::Pointer);
    assert!(lock.is_open(cx));
    assert_eq!(says(cx), (vec![ALL], None, true), "a picture has no node");

    let other = lock.path.with_file_name("other.kdbx");
    write_vault(&other);
    lock.state
        .update(cx, |state, cx| state.request_password(other, cx));
    cx.run_until_parked();
    assert_eq!(says(cx), (vec![ONE], one, false));
    lock.send(cx, "pw", Input::Pointer);
    assert_eq!(says(cx), (vec![ONE], None, true));

    lock.state.update(cx, |state, cx| {
        let _ = state.lock_vault(cx);
    });
    cx.run_until_parked();
    assert_eq!(says(cx), (vec![ALL], all, false));
}

#[gpui::test]
fn caps_lock_is_named_while_a_password_can_be_typed(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    let named =
        |cx: &mut TestAppContext| lock.ask(cx).password.is_some_and(|field| field.caps_lock);
    assert!(!named(cx));
    lock.view(cx).simulate_capslock_change(true);
    cx.run_until_parked();
    assert!(named(cx));
    lock.view(cx).simulate_capslock_change(false);
    cx.run_until_parked();
    assert!(!named(cx));
}

/// The figure, the title and the name keep their place in every state, and
/// the screen has one copper surface at most.
#[gpui::test]
fn nothing_above_the_button_moves_from_state_to_state(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::Ready, true);
    let at_rest = (lock.bounds(cx, "fp-ferris"), lock.bounds(cx, "lock-vault"));
    let figure = at_rest.0.expect("the figure");
    assert_eq!(f32::from(figure.size.width), 120.0);
    assert_eq!(f32::from(figure.size.height), 96.0);
    let button = lock.bounds(cx, "unlock-submit").expect("the button");
    assert_eq!(f32::from(button.size.width), 320.0);
    assert_eq!(f32::from(button.size.height), 44.0);
    assert_eq!(figure.center().x, button.center().x, "one column");

    let check = |cx: &mut TestAppContext, state: &str| {
        cx.run_until_parked();
        assert_eq!(
            (lock.bounds(cx, "fp-ferris"), lock.bounds(cx, "lock-vault")),
            at_rest,
            "{state}"
        );
        lock.assert_one_copper_surface(cx, state);
    };
    check(cx, "Touch ID is ready");
    lock.in_window(cx, |shell, window, cx| {
        shell.show_password_field(window, cx)
    });
    check(cx, "the password field");
    lock.state.update(cx, |state, cx| {
        state.set_unlock_error(UnlockFailure::WrongPassword { key_file: false }, cx);
    });
    check(cx, "a wrong password");
    lock.state.update(cx, |state, cx| {
        state.begin_biometric_unlock(cx).expect("the dialog");
    });
    check(cx, "the dialog of macOS");
    lock.state
        .update(cx, |state, cx| state.begin_open(lock.path.clone(), cx));
    check(cx, "the vault opens");
    assert_eq!(lock.stage(cx), Some(Stage::Opening));
}

/// The vault is there, and takes keys and clicks, in the same frame in which
/// Ferris begins to wake up.
#[gpui::test]
fn the_vault_never_waits_for_ferris(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("the_vault_never_waits_for_ferris") {
        return;
    }
    app(cx);
    let lock = lock(cx, TouchId::Ready, true);
    write_vault_with(&lock.path, &["Mailbox"]);
    lock.unlock_with_touch_id(cx);
    assert!(lock.is_open(cx));
    assert!(lock.leaving(cx), "he wakes up");
    assert!(lock.bounds(cx, "fp-wake-up").is_some());
    assert_eq!(lock.stage(cx), None, "the lock screen is gone");
    cx.simulate_keystrokes(lock.handle(), "cmd-f");
    cx.simulate_input(lock.handle(), "nord");
    assert_eq!(lock.searched_for(cx), "nord");
    assert!(lock.leaving(cx), "all of it while he wakes up");
    for _ in 0..31 {
        assert!(lock.next_frame(cx, Duration::from_millis(10)) > 0);
        assert!(lock.leaving(cx));
    }
    cx.executor().advance_clock(Duration::from_millis(10));
    cx.run_until_parked();
    assert!(!lock.leaving(cx), "nothing is left of it after 320 ms");
    assert!(lock.bounds(cx, "fp-wake-up").is_none());
    lock.next_frame(cx, Duration::from_millis(10));
    assert_eq!(lock.next_frame(cx, Duration::from_millis(10)), 0);
}

/// Whether something was copied that is cleared later.
fn a_copy_runs(cx: &mut TestAppContext) -> bool {
    cx.update(|cx| ClipboardService::handle(cx).read(cx).deadline().is_some())
}

/// The list has the keyboard from the first frame on, whichever way the vault
/// was unlocked, and keeps it when the lock screen is gone.
#[gpui::test]
fn the_new_window_takes_keys_at_once_and_uses_no_entry(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("the_new_window_takes_keys_at_once_and_uses_no_entry") {
        return;
    }
    app(cx);
    for way in ["touch id", "click", "return"] {
        let lock = lock(cx, TouchId::Ready, true);
        write_vault_with(&lock.path, &["Mailbox", "Portal", "Router"]);
        let view = lock.in_window(cx, |shell, _, _| shell.main_view_for_test());
        let figure = lock.bounds(cx, "fp-ferris").expect("the figure");
        match way {
            "touch id" => lock.unlock_with_touch_id(cx),
            "click" => lock.send(cx, "pw", Input::Pointer),
            _ => lock.send(cx, "pw", Input::Keyboard),
        }
        assert!(lock.is_open(cx), "{way}");
        assert_eq!(lock.leaving(cx), way != "return", "{way}");
        if way == "touch id" {
            let fades = lock.bounds(cx, "fp-ferris").expect("the figure");
            assert_eq!(fades.origin.y, figure.origin.y, "it stays where it is");
        }
        let shown = |cx: &TestAppContext| view.read_with(cx, |view, _| view.shown_title());
        cx.simulate_keystrokes(lock.handle(), "down");
        assert_eq!(shown(cx).as_deref(), Some("Mailbox"), "{way}");

        cx.simulate_keystrokes(lock.handle(), "cmd-shift-c cmd-y cmd-backspace");
        let fades = lock.leaving(cx);
        assert_eq!(a_copy_runs(cx), !fades, "{way}");
        if !fades {
            cx.update(crate::app::services::clipboard::clear_owned);
            continue;
        }
        assert_eq!(shown(cx).as_deref(), Some("Mailbox"), "it is still there");
        lock.next_frame(cx, Duration::from_millis(320));
        assert!(!lock.leaving(cx));
        cx.simulate_keystrokes(lock.handle(), "down");
        assert_eq!(shown(cx).as_deref(), Some("Portal"), "{way}");
        cx.simulate_keystrokes(lock.handle(), "cmd-shift-c");
        assert!(a_copy_runs(cx), "{way}");
        cx.update(crate::app::services::clipboard::clear_owned);
    }
}

#[gpui::test]
fn after_return_the_vault_stands_there_at_once(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("after_return_the_vault_stands_there_at_once") {
        return;
    }
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    lock.send(cx, "pw", Input::Keyboard);
    assert!(lock.is_open(cx));
    assert!(!lock.leaving(cx));
    assert!(lock.bounds(cx, "fp-wake-up").is_none());
}

#[gpui::test]
fn after_a_click_on_unlock_ferris_wakes_up(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("after_a_click_on_unlock_ferris_wakes_up") {
        return;
    }
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    lock.send(cx, "pw", Input::Pointer);
    assert!(lock.is_open(cx));
    assert!(lock.leaving(cx));
}

#[gpui::test]
fn with_reduce_motion_the_lock_screen_only_fades(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("with_reduce_motion_the_lock_screen_only_fades") {
        return;
    }
    app(cx);
    let lock = lock(cx, TouchId::Ready, true);
    cx.update(|cx| cx.set_reduce_motion(true));
    lock.unlock_with_touch_id(cx);
    assert!(lock.leaving(cx));
    cx.executor().advance_clock(motion::REDUCED_FADE);
    cx.run_until_parked();
    assert!(!lock.leaving(cx), "120 ms, not 320");
}

#[gpui::test]
fn ferris_does_not_wake_up_in_a_window_that_is_not_in_front(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("ferris_does_not_wake_up_in_a_window_that_is_not_in_front") {
        return;
    }
    app(cx);
    let lock = lock(cx, TouchId::Ready, true);
    lock.view(cx).deactivate_window();
    cx.run_until_parked();
    let document = KeePassRepository::open(&lock.path, "pw", None).expect("open the vault");
    lock.state.update(cx, |state, cx| {
        state.begin_open(lock.path.clone(), cx);
        assert!(state.finish_open_attempt(lock.path.clone(), Ok(document), cx));
    });
    cx.run_until_parked();
    assert!(lock.is_open(cx));
    assert!(!lock.leaving(cx));

    // And one that is waking up stops when another window comes in front.
    let lock = self::lock(cx, TouchId::Ready, true);
    lock.unlock_with_touch_id(cx);
    assert!(lock.leaving(cx));
    lock.view(cx).deactivate_window();
    cx.run_until_parked();
    assert!(!lock.leaving(cx));
}

/// Drawings of the figure in `seconds` on a display with 120 Hz.
fn drawn_in(cx: &mut TestAppContext, lock: &Lock, seconds: u32) -> usize {
    drawings::take();
    for _ in 0..seconds * 120 {
        lock.next_frame(cx, Duration::from_nanos(1_000_000_000 / 120));
    }
    drawings::take()
}

#[gpui::test]
fn the_lock_screen_draws_nothing_in_the_background(cx: &mut TestAppContext) {
    app(cx);
    // Without a field, and with one whose caret blinks in front.
    for touch_id in [TouchId::Ready, TouchId::NoSensor] {
        let lock = lock(cx, touch_id, true);
        let front = drawn_in(cx, &lock, 5);
        assert!(front >= 40, "Ferris breathes in front: {front} in 5 s");
        assert!(front <= 60, "{touch_id:?}: {front} drawings in 5 s");
        lock.view(cx).deactivate_window();
        cx.run_until_parked();
        assert_eq!(drawn_in(cx, &lock, 5), 0, "{touch_id:?} in the background");
        lock.activate(cx);
        cx.update(|cx| cx.set_reduce_motion(true));
        cx.run_until_parked();
        // The caret still blinks; Ferris does not ask for more.
        let still = drawn_in(cx, &lock, 5);
        assert!(still <= 12, "{touch_id:?}: {still} with Reduce Motion");
        lock.view(cx).deactivate_window();
        cx.run_until_parked();
    }
}

/// The question comes up while the password is being typed. The Return at its
/// end was meant for the password, however long typing it took.
#[gpui::test]
fn the_return_after_a_password_does_not_allow_a_cost(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("the_return_after_a_password_does_not_allow_a_cost") {
        return;
    }
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    cx.simulate_input(lock.handle(), "p");
    lock.ask_about_cost(cx);
    cx.executor().advance_clock(Duration::from_secs(5));
    lock.type_and_return(cx, "w");
    assert!(lock.ask(cx).cost.is_some(), "the question stays");
    assert_eq!(lock.typed(cx), 2, "and so does the password");
    assert!(lock.password_has_focus(cx));
    assert!(!lock.cost_is_allowed(cx));
    // The next one is an answer, once there was time to read the question.
    cx.executor().advance_clock(Duration::from_millis(900));
    lock.key(cx, "enter");
    assert!(!lock.cost_is_allowed(cx));
    cx.executor().advance_clock(Duration::from_secs(1));
    lock.key(cx, "enter");
    assert!(lock.is_open(cx));
    assert!(lock.cost_is_allowed(cx));
}

/// Return asks for Touch ID while that is the one button, and a question
/// comes up under the finger.
#[gpui::test]
fn return_does_not_allow_a_cost_that_nobody_has_read(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("return_does_not_allow_a_cost_that_nobody_has_read") {
        return;
    }
    app(cx);
    let lock = lock(cx, TouchId::Ready, true);
    let second = Duration::from_secs(1);
    let turned_away = |cx: &mut TestAppContext, when: &str| {
        lock.key(cx, "enter");
        assert_eq!(lock.store.retrieve_calls().len(), 0, "{when}");
        assert!(!lock.cost_is_allowed(cx), "{when}");
        assert!(lock.ask(cx).cost.is_some(), "{when}");
        cx.executor().advance_clock(second);
    };
    lock.ask_about_cost(cx);
    let button = lock.bounds(cx, "unlock-submit").expect("the button");
    assert_eq!(f32::from(button.size.width), 440.0, "for a longer label");
    turned_away(cx, "as it comes up");
    lock.view(cx).deactivate_window();
    lock.activate(cx);
    turned_away(cx, "as the window comes to the front");
    lock.state
        .update(cx, |state, cx| state.open_overlay(news(), cx));
    cx.run_until_parked();
    cx.executor().advance_clock(second);
    lock.state.update(cx, |state, cx| state.close_overlay(cx));
    cx.run_until_parked();
    turned_away(cx, "as a dialog of the app goes");
    lock.key(cx, "enter");
    assert_eq!(lock.store.retrieve_calls().len(), 1);
    assert!(lock.cost_is_allowed(cx));
}

#[gpui::test]
fn a_click_allows_a_cost_at_once(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("a_click_allows_a_cost_at_once") {
        return;
    }
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    cx.simulate_input(lock.handle(), "pw");
    let before = lock.bounds(cx, "fp-capsule-field").expect("the field");
    lock.ask_about_cost(cx);
    let button = lock.bounds(cx, "fp-capsule-field").expect("the field");
    assert!(
        button.top() > before.bottom(),
        "a click on where the button was allows nothing"
    );
    lock.press(cx, &Way::MasterPassword.button(true));
    assert!(lock.is_open(cx));
    assert!(lock.cost_is_allowed(cx));
}

/// The keys of the window end up on something only while the focus is on
/// something that is drawn. A click and Tab both take it to the button, and
/// the button is gone as soon as macOS asks.
#[gpui::test]
fn after_touch_id_the_shortcuts_of_the_open_vault_work(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("after_touch_id_the_shortcuts_of_the_open_vault_work") {
        return;
    }
    app(cx);
    for by_key in [false, true] {
        let lock = lock(cx, TouchId::Ready, true);
        write_vault_with(&lock.path, &["Mailbox"]);
        let touch_id = Way::TouchId.button(false);
        if by_key {
            lock.tab_to(cx, &touch_id);
            lock.key(cx, "enter");
        } else {
            lock.press(cx, &touch_id);
        }
        assert!(lock.is_open(cx), "by key: {by_key}");
        cx.simulate_keystrokes(lock.handle(), "cmd-f");
        cx.simulate_input(lock.handle(), "nord");
        assert_eq!(lock.searched_for(cx), "nord", "by key: {by_key}");
        cx.simulate_keystrokes(lock.handle(), "cmd-l");
        cx.run_until_parked();
        assert!(!lock.is_open(cx), "Cmd+L locks, by key: {by_key}");
    }
}

#[gpui::test]
fn after_a_cancelled_dialog_return_and_escape_work(cx: &mut TestAppContext) {
    app(cx);
    for by_key in [false, true] {
        let lock = lock(cx, TouchId::Ready, true);
        let ask = |cx: &mut TestAppContext| {
            lock.store.fail_next_retrieve(BiometricError::UserCancelled);
            let touch_id = Way::TouchId.button(false);
            if by_key {
                lock.tab_to(cx, &touch_id);
                lock.key(cx, "enter");
            } else {
                lock.press(cx, &touch_id);
            }
            assert_eq!(lock.ask(cx).way, Way::TouchId, "the screen waits again");
        };
        ask(cx);
        assert!(!lock.password_has_focus(cx), "nothing by itself");
        lock.store.fail_next_retrieve(BiometricError::UserCancelled);
        let asked = lock.store.retrieve_calls().len();
        cx.simulate_keystrokes(lock.handle(), "enter");
        cx.run_until_parked();
        assert_eq!(
            lock.store.retrieve_calls().len(),
            asked + 1,
            "Return asks once more, by key: {by_key}"
        );

        let lock = self::lock(cx, TouchId::Ready, true);
        lock.store.fail_next_retrieve(BiometricError::UserCancelled);
        lock.press(cx, &Way::TouchId.button(false));
        cx.simulate_keystrokes(lock.handle(), "escape");
        cx.run_until_parked();
        assert!(lock.offers_the_others(cx), "Esc leads on");
    }
}

/// The password is typed, the switch for Touch ID is turned on, and Return
/// sends the password: the switch answers to Space.
#[gpui::test]
fn return_sends_the_password_after_the_switch_was_turned_on(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("return_sends_the_password_after_the_switch_was_turned_on") {
        return;
    }
    app(cx);
    for by_key in [false, true] {
        let lock = lock(cx, TouchId::NotSetUp, true);
        let switch = crate::tr!("lock.touch_id.enable");
        cx.simulate_input(lock.handle(), "pw");
        if by_key {
            lock.tab_to(cx, &switch);
            lock.key(cx, "space");
        } else {
            lock.press(cx, &switch);
        }
        assert!(
            cx.read(|cx| lock.state.read(cx).pending_biometric_enrollment()),
            "the switch is on, by key: {by_key}"
        );
        assert_eq!(lock.typed(cx), 2);
        lock.key(cx, "enter");
        assert!(lock.is_open(cx), "Return opens it, by key: {by_key}");
        assert_eq!(lock.store.entry_count(), 1, "stored, by key: {by_key}");
    }
}

/// The eye in the field and the switch below it are pressed while someone
/// types. The caret is where it was after that.
#[gpui::test]
fn a_click_next_to_the_field_leaves_the_caret_in_it(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NotSetUp, true);
    cx.simulate_input(lock.handle(), "p");
    lock.press(cx, &crate::tr!("lock.touch_id.enable"));
    assert!(lock.password_has_focus(cx));
    cx.simulate_input(lock.handle(), "w");
    let eye = lock
        .controls(cx)
        .into_iter()
        .find(|node| node.path().last() == Some(&"reveal".into()))
        .expect("the eye in the field");
    lock.view(cx)
        .simulate_click(eye.bounds().center(), Modifiers::default());
    cx.run_until_parked();
    assert!(lock.password_has_focus(cx));
    assert_eq!(lock.typed(cx), 2);
}

#[gpui::test]
fn forgetting_touch_id_puts_the_caret_into_the_field(cx: &mut TestAppContext) {
    app(cx);
    for by_key in [false, true] {
        let lock = lock(cx, TouchId::Ready, true);
        let forget = crate::tr!("lock.touch_id.forget");
        if by_key {
            lock.tab_to(cx, &forget);
            lock.key(cx, "enter");
        } else {
            lock.press(cx, &forget);
        }
        assert_eq!(lock.store.entry_count(), 0);
        assert!(lock.ask(cx).password.is_some(), "the one way that is left");
        assert!(lock.password_has_focus(cx), "by key: {by_key}");
    }
}

/// The button is gone afterwards, and the rest of the screen is as it was.
#[gpui::test]
fn forgetting_touch_id_next_to_the_field_leaves_the_focus_on_the_screen(cx: &mut TestAppContext) {
    app(cx);
    let forget = crate::tr!("lock.touch_id.forget");
    let lock = lock(cx, TouchId::Ready, true);
    lock.in_window(cx, |shell, window, cx| {
        shell.show_password_field(window, cx)
    });
    cx.run_until_parked();
    lock.press(cx, &forget);
    assert!(lock.password_has_focus(cx), "next to the field");

    // Without a field the keys go to the window.
    let lock = self::lock(cx, TouchId::Ready, false);
    assert_eq!(lock.unusable(cx), Some(missing(&lock)));
    lock.press(cx, &forget);
    assert_eq!(lock.store.entry_count(), 0);
    cx.simulate_keystrokes(lock.handle(), "escape");
    cx.run_until_parked();
    assert!(lock.offers_the_others(cx), "next to a missing file");
}

/// The file goes while the focus is on the button for Touch ID, which goes
/// with it.
#[gpui::test]
fn a_file_that_goes_missing_takes_no_key_with_it(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::Ready, true);
    lock.tab_to(cx, &Way::TouchId.button(false));
    std::fs::remove_file(&lock.path).expect("remove the vault");
    lock.view(cx).deactivate_window();
    lock.activate(cx);
    assert_eq!(lock.unusable(cx), Some(missing(&lock)));
    cx.simulate_keystrokes(lock.handle(), "escape");
    cx.run_until_parked();
    assert!(lock.offers_the_others(cx));
}

/// The button at the left says where it leads. A vault that can't be opened
/// has that button in the middle of the screen, so there is no second one.
#[gpui::test]
fn the_way_out_says_where_it_leads(cx: &mut TestAppContext) {
    app(cx);
    let (choose, back) = (crate::tr!("lock.choose_vault"), crate::tr!("common.back"));
    let named = |lock: &Lock, cx: &TestAppContext, name: &str| {
        let is_named = |node: &ElementSnapshot| node.label() == Some(name);
        lock.controls(cx)
            .iter()
            .filter(|node| is_named(node))
            .count()
    };
    let lock = self::lock(cx, TouchId::Ready, true);
    assert_eq!((named(&lock, cx, &choose), named(&lock, cx, &back)), (1, 0));
    lock.press(cx, &choose);
    assert!(lock.offers_the_others(cx));

    let lock = self::lock(cx, TouchId::NoSensor, false);
    assert!(lock.unusable(cx).is_some());
    assert_eq!((named(&lock, cx, &choose), named(&lock, cx, &back)), (1, 0));
}

/// The caret goes into the field once, as it comes up. Whoever has gone on
/// to another control stays there.
#[gpui::test]
fn the_caret_does_not_come_back_by_itself(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::Ready, true);
    lock.press(cx, &Way::MasterPassword.second(false));
    assert!(lock.password_has_focus(cx));
    let way_out = crate::tr!("lock.choose_vault");
    lock.tab_to(cx, &way_out);
    lock.state.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    let focused = |cx: &TestAppContext| lock.control(cx, &way_out).expect("the button").focused();
    assert_eq!(focused(cx), Some(true), "the caret took the focus");
    // Nor when the window comes back to the front.
    lock.view(cx).deactivate_window();
    lock.activate(cx);
    assert_eq!(focused(cx), Some(true), "the caret took the focus");
}

/// Touch ID gives a password from before it was changed. Nobody typed it, so
/// the field shows no typing mistake, and Touch ID is no way in any more.
#[gpui::test]
fn a_saved_password_that_no_longer_fits_leads_to_the_field(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock_with(cx, TouchId::Ready, true, "before");
    lock.press(cx, &Way::TouchId.button(false));
    let ask = lock.ask(cx);
    assert_eq!(ask.error, Some(crate::tr!("lock.error.saved_password")));
    assert!(ask.password.is_some());
    cx.read(|cx| {
        let visit = &lock.shell.read(cx).visit;
        assert!(visit.shake.is_none());
        assert_eq!(visit.wrong_passwords, 0);
    });
    assert_eq!(ask.second, None, "the same password again");
    assert!(lock.password_has_focus(cx));
    // It stays that way when the password typed next is wrong as well.
    lock.type_and_return(cx, "wrong");
    assert_eq!(lock.ask(cx).second, None);
}

#[gpui::test]
fn the_caret_does_not_wait_for_the_disk(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    let other = lock.path.with_file_name("other.kdbx");
    write_vault(&other);
    lock.in_window(cx, |shell, window, cx| {
        window.focus(&shell.focus_handle, cx);
    });
    lock.state
        .update(cx, |state, cx| state.request_password(other, cx));
    // The look at the disk runs in the background and has not begun.
    assert!(lock.password_has_focus(cx));
}

#[gpui::test]
fn a_wrong_password_sent_with_a_click_leaves_the_caret_in_the_field(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    lock.send(cx, "wrong", Input::Pointer);
    assert!(lock.ask(cx).password.expect("the field").wrong);
    assert!(lock.password_has_focus(cx));
}

#[gpui::test]
fn no_caret_goes_into_a_window_in_the_background(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    let other = lock.path.with_file_name("other.kdbx");
    write_vault(&other);
    lock.view(cx).deactivate_window();
    lock.in_window(cx, |shell, window, cx| {
        window.focus(&shell.focus_handle, cx);
    });
    lock.state
        .update(cx, |state, cx| state.request_password(other, cx));
    cx.run_until_parked();
    assert!(!lock.password_has_focus(cx), "behind another window");
    lock.activate(cx);
    assert!(lock.password_has_focus(cx), "once it is in front");
}

/// The lid is closed or opened while another window is in front. Nothing in
/// the app changes with it, and the screen comes back as another one.
#[gpui::test]
fn the_caret_follows_the_lid(cx: &mut TestAppContext) {
    app(cx);
    let no_mac_password = |lock: &Lock, cx: &mut TestAppContext| {
        lock.in_window(cx, |shell, window, cx| {
            change_in_memory(cx, |settings| {
                settings.biometric_allow_passcode_fallback = false
            });
            shell.sync_lock_visit(window, cx);
        });
    };
    // Closed: the button with the focus is gone, and the field is there.
    let lock = lock(cx, TouchId::Ready, true);
    no_mac_password(&lock, cx);
    lock.tab_to(cx, &Way::MasterPassword.second(false));
    lock.view(cx).deactivate_window();
    lock.store.set_available(false);
    lock.activate(cx);
    assert!(lock.ask(cx).password.is_some());
    assert!(lock.password_has_focus(cx), "the caret is in the field");

    // Opened: the field that waited for the caret is gone.
    let lock = self::lock(cx, TouchId::Ready, true);
    no_mac_password(&lock, cx);
    lock.view(cx).deactivate_window();
    lock.store.set_available(false);
    lock.state.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert!(lock.ask(cx).password.is_some());
    lock.store.set_available(true);
    lock.activate(cx);
    assert_eq!(lock.ask(cx).way, Way::TouchId, "Touch ID is the way again");
    assert!(!lock.password_has_focus(cx));
}

/// The file dialog lies over no lock screen of its own, and choosing the
/// same file again is like choosing it for the first time.
#[gpui::test]
fn the_vault_on_the_screen_can_be_chosen_again(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    lock.send(cx, "wrong", Input::Keyboard);
    lock.in_window(cx, |shell, window, cx| {
        shell.select_vault_path(lock.path.clone(), window, cx);
    });
    cx.run_until_parked();
    assert_eq!(lock.ask(cx).error, None);
    assert!(lock.password_has_focus(cx));
}

/// A dialog that has nothing to type into leaves the focus where it was. What
/// is typed over it is not for the field below.
#[gpui::test]
fn no_key_reaches_the_field_under_a_dialog_of_the_app(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    cx.simulate_input(lock.handle(), "p");
    lock.state
        .update(cx, |state, cx| state.open_overlay(news(), cx));
    cx.run_until_parked();
    assert!(!lock.password_has_focus(cx));
    assert!(cx.read(|cx| lock.shell.read(cx).secure_input.is_none()));
    lock.type_and_return(cx, "w");
    assert_eq!(lock.typed(cx), 1);
    lock.state.update(cx, |state, cx| state.close_overlay(cx));
    cx.run_until_parked();
    assert_eq!(lock.ask(cx).error, None, "it was not sent");
    assert!(lock.password_has_focus(cx), "the caret is back");
}

/// The search of a vault that was locked still has the focus, and is gone.
#[gpui::test]
fn the_lock_screen_takes_the_focus_from_what_was_there_before(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("the_lock_screen_takes_the_focus_from_what_was_there_before") {
        return;
    }
    app(cx);
    for touch_id in [TouchId::Ready, TouchId::NoSensor] {
        let lock = lock(cx, touch_id, true);
        lock.send(cx, "pw", Input::Keyboard);
        assert!(lock.is_open(cx));
        cx.simulate_keystrokes(lock.handle(), "cmd-f");
        cx.simulate_keystrokes(lock.handle(), "cmd-l");
        cx.run_until_parked();
        if touch_id == TouchId::Ready {
            assert_eq!(lock.ask(cx).password, None);
            lock.store.fail_next_retrieve(BiometricError::UserCancelled);
            let asked = lock.store.retrieve_calls().len();
            cx.simulate_keystrokes(lock.handle(), "enter");
            cx.run_until_parked();
            assert_eq!(lock.store.retrieve_calls().len(), asked + 1);
        } else {
            assert!(lock.password_has_focus(cx));
        }
        cx.simulate_keystrokes(lock.handle(), "escape");
        cx.run_until_parked();
        assert!(lock.offers_the_others(cx), "{touch_id:?}: Esc leads on");
    }
}

/// macOS has answered, and the vault takes its time to open: the screen says
/// so and does not go on asking for a finger.
#[gpui::test]
fn after_the_finger_the_screen_says_that_the_vault_opens(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("after_the_finger_the_screen_says_that_the_vault_opens") {
        return;
    }
    app(cx);
    let lock = lock(cx, TouchId::Ready, true);
    lock.in_window(cx, |shell, window, cx| {
        shell.submit_biometric_unlock(window, cx)
    });
    let mut stages = Vec::new();
    while !lock.is_open(cx) {
        if let Some(stage) = lock.stage(cx)
            && stages.last() != Some(&stage)
        {
            stages.push(stage);
        }
        assert!(cx.executor().tick(), "the vault never opened: {stages:?}");
    }
    assert_eq!(
        stages,
        [Stage::Confirm(Way::TouchId), Stage::Opening],
        "one line after the other"
    );
}

/// The password was sent with Return, and a finger opened the vault later:
/// what completed the unlock is the finger.
#[gpui::test]
fn what_opened_the_vault_is_the_last_answer(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("what_opened_the_vault_is_the_last_answer") {
        return;
    }
    app(cx);
    let lock = lock(cx, TouchId::Ready, true);
    lock.send(cx, "wrong", Input::Keyboard);
    lock.unlock_with_touch_id(cx);
    assert!(lock.is_open(cx));
    assert!(lock.leaving(cx), "Ferris wakes up for a finger");
}

/// Two vaults of the same name are told apart, on the lock screen and while
/// it fades over the open vault.
#[gpui::test]
fn a_vault_with_the_name_of_another_says_where_it_is(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("a_vault_with_the_name_of_another_says_where_it_is") {
        return;
    }
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    let shown = |cx: &mut TestAppContext| {
        lock.in_window(cx, |shell, window, cx| {
            shell.lock_screen(window, cx).map(|screen| screen.vault)
        })
    };
    assert_eq!(shown(cx), Some("nordhafen".into()));
    let folder = lock.path.with_file_name("clients");
    std::fs::create_dir(&folder).expect("a folder");
    let twin = folder.join("nordhafen.kdbx");
    write_vault(&twin);
    // The first one opens and is a recent vault from then on.
    lock.send(cx, "pw", Input::Keyboard);
    assert!(lock.is_open(cx));
    lock.state
        .update(cx, |state, cx| state.request_password(twin, cx));
    cx.run_until_parked();
    assert_eq!(shown(cx), Some("nordhafen in clients".into()));
    lock.send(cx, "pw", Input::Pointer);
    let leaving = cx.read(|cx| {
        let leaving = lock.shell.read(cx).leaving.as_ref();
        leaving.map(|leaving| leaving.vault.clone())
    });
    assert_eq!(leaving, Some("nordhafen in clients".into()));
}

/// Under a dialog of the app nothing breathes.
#[gpui::test]
fn ferris_rests_under_a_dialog_of_the_app(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::Ready, true);
    assert!(drawn_in(cx, &lock, 1) > 0, "he breathes");
    let breath = |cx: &TestAppContext| cx.read(|cx| format!("{:?}", lock.shell.read(cx).breath()));
    let asleep = format!("{:?}", BreathPhase::default());
    assert_ne!(breath(cx), asleep);
    lock.state.update(cx, |state, cx| {
        state.open_overlay(Overlay::VaultSwitcher, cx)
    });
    cx.run_until_parked();
    lock.next_frame(cx, Duration::from_millis(200));
    assert_eq!(drawn_in(cx, &lock, 2), 0, "he rests under a dialog");
    assert_eq!(breath(cx), asleep, "he wakes up out of what shows");
}

/// Nobody would see him wake up there.
#[gpui::test]
fn ferris_does_not_wake_up_under_a_dialog_of_the_app(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("ferris_does_not_wake_up_under_a_dialog_of_the_app") {
        return;
    }
    app(cx);
    let lock = lock(cx, TouchId::Ready, true);
    lock.state
        .update(cx, |state, cx| state.open_overlay(news(), cx));
    cx.run_until_parked();
    let document = KeePassRepository::open(&lock.path, "pw", None).expect("open the vault");
    lock.state.update(cx, |state, cx| {
        state.begin_open(lock.path.clone(), cx);
        assert!(state.finish_open_attempt(lock.path.clone(), Ok(document), cx));
    });
    cx.run_until_parked();
    assert!(lock.is_open(cx));
    assert!(!lock.leaving(cx), "he wakes up under a dialog");
}

/// A folder that cannot be read says nothing about the file in it.
#[cfg(unix)]
#[gpui::test]
fn a_place_that_cannot_be_read_is_not_a_missing_file(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    let folder = lock.path.with_file_name("private");
    std::fs::create_dir(&folder).expect("a folder");
    let path = folder.join("team.kdbx");
    write_vault(&path);
    let allow = |mode| {
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode))
            .expect("change who may read the folder");
    };
    allow(0o000);
    assert!(path.try_exists().is_err(), "the test needs an error here");
    lock.state
        .update(cx, |state, cx| state.request_password(path, cx));
    cx.run_until_parked();
    let field = lock.ask(cx).password.is_some();
    lock.type_and_return(cx, "pw");
    let error = lock.ask(cx).error;
    allow(0o700);
    assert!(field, "the field is there");
    assert_eq!(error, Some(crate::tr!("lock.error.not_allowed")));
}

/// No password opens a file that is no vault. The screen says so and offers
/// another one, until the file has changed.
#[gpui::test]
fn a_file_that_is_no_vault_leaves_no_field_until_it_has_changed(cx: &mut TestAppContext) {
    app(cx);
    for touch_id in [TouchId::Ready, TouchId::NoSensor] {
        let lock = lock(cx, touch_id, true);
        let vault = std::fs::read(&lock.path).expect("read the vault");
        std::fs::write(&lock.path, b"not a vault").expect("write the file");
        lock.send(cx, "pw", Input::Keyboard);
        let why = Some(crate::tr!("lock.error.not_a_vault"));
        assert_eq!(lock.unusable(cx), why, "{touch_id:?}");
        let choose = crate::tr!("lock.choose_vault");
        assert!(lock.control(cx, &choose).is_some());
        assert!(!lock.password_has_focus(cx));
        cx.simulate_keystrokes(lock.handle(), "enter");
        cx.run_until_parked();
        assert_eq!(lock.unusable(cx), why, "Return has nothing to send");

        // Coming back to the window alone changes nothing about the file.
        lock.view(cx).deactivate_window();
        lock.activate(cx);
        assert_eq!(lock.unusable(cx), why);
        std::fs::write(&lock.path, vault).expect("put the vault back");
        lock.view(cx).deactivate_window();
        lock.activate(cx);
        assert_eq!(lock.ask(cx).error, None, "it is another file now");
        assert!(lock.password_has_focus(cx));
    }
}

/// The three ways a file comes to the window.
const WAYS: [&str; 3] = ["the dialog", "the Finder", "a drop"];

impl Lock {
    fn bring(&self, cx: &mut TestAppContext, way: &str, file: PathBuf) {
        match way {
            "the dialog" => {
                cx.dispatch_action(self.handle(), crate::app::actions::OpenVault);
                cx.run_until_parked();
                cx.simulate_path_prompt_response(|_| Some(vec![file]));
            }
            "the Finder" => self.in_window(cx, |shell, window, cx| {
                shell.open_vault_from_outside(file, window, cx);
            }),
            _ => {
                let position = gpui::point(px(400.), px(300.));
                let paths = gpui::ExternalPaths([file].into_iter().collect());
                let mut view = self.view(cx);
                view.simulate_event(gpui::FileDropEvent::Entered { position, paths });
                view.simulate_event(gpui::FileDropEvent::Pending { position });
                view.simulate_event(gpui::FileDropEvent::Submit { position });
            }
        }
        cx.run_until_parked();
    }
}

/// The area lies in the place of the lock screen, with the margin of the
/// window around it, and what somebody has typed is still there afterwards.
#[gpui::test]
fn a_held_file_covers_the_lock_screen(cx: &mut TestAppContext) {
    app(cx);
    for file in ["Reisen.kdbx", "Foto.png"] {
        let lock = lock(cx, TouchId::NoSensor, true);
        cx.simulate_input(lock.handle(), "half");
        let position = gpui::point(px(400.), px(300.));
        let paths = gpui::ExternalPaths(
            [PathBuf::from("/nonexistent").join(file)]
                .into_iter()
                .collect(),
        );
        let mut view = lock.view(cx);
        view.simulate_event(gpui::FileDropEvent::Entered { position, paths });
        view.simulate_event(gpui::FileDropEvent::Pending { position });
        view.run_until_parked();
        let area = view.debug_bounds("fp-drop-area").expect(file);
        let window = view.update(|window, _| window.viewport_size());
        assert_eq!(area.left(), px(8.));
        assert_eq!(
            (area.right(), area.bottom()),
            (window.width - px(8.), window.height - px(8.))
        );
        assert_eq!(
            area.top(),
            u(STRIP).to_pixels(view.update(|window, _| window.rem_size()))
        );
        view.simulate_event(gpui::FileDropEvent::Exited);
        view.run_until_parked();
        assert!(view.debug_bounds("fp-drop-area").is_none());
        cx.simulate_input(lock.handle(), "way");
        let typed = lock.in_window(cx, |shell, _, cx| {
            shell.password_input.read(cx).value() == "halfway"
        });
        assert!(typed, "{file}");
    }
}

/// Closing the slip at the foot with a key leaves the keyboard on nothing, so
/// the field gets it back, with what was typed.
#[gpui::test]
fn the_field_has_the_keyboard_again_after_the_slip(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    cx.simulate_input(lock.handle(), "half");
    lock.state.update(cx, |state, cx| {
        state.leave_pending_notice("one");
        cx.notify();
    });
    cx.run_until_parked();
    let on_the_slip = |cx: &mut TestAppContext| {
        lock.in_window(cx, |shell, window, cx| {
            shell.notices.read(cx).has_the_keyboard(window, cx)
        })
    };
    let comes_to_it = (0..12).any(|_| {
        cx.simulate_keystrokes(lock.handle(), "tab");
        cx.run_until_parked();
        on_the_slip(cx)
    });
    assert!(comes_to_it);
    cx.executor().advance_clock(QUESTION_RESTS);
    cx.run_until_parked();
    lock.key(cx, "escape");
    cx.run_until_parked();
    assert!(lock.view(cx).debug_bounds("fp-slip").is_none());
    assert!(lock.password_has_focus(cx));
    cx.simulate_input(lock.handle(), "way");
    assert_eq!(lock.typed(cx), 7);
}

/// macOS may refuse to shield the field and do it the next time the caret
/// comes into it.
#[gpui::test]
fn what_others_can_read_is_said_for_as_long_as_it_is_so(cx: &mut TestAppContext) {
    app(cx);
    let shield = cx.update(|cx| secure_input::fake::install(cx, FakeApi::new()));
    shield.api.refuse_enables(secure_input::OsStatus(-50));
    let lock = lock(cx, TouchId::NoSensor, true);
    let is_said_after_the_caret_comes = |cx: &mut TestAppContext| {
        lock.in_window(cx, |_, window, cx| window.blur(cx));
        cx.run_until_parked();
        lock.in_window(cx, |shell, window, cx| shell.caret_comes_back(window, cx));
        cx.run_until_parked();
        let field = lock.ask(cx).password.expect("the field");
        field.others_can_read
    };
    assert!(is_said_after_the_caret_comes(cx));
    shield.api.allow_enables();
    assert!(!is_said_after_the_caret_comes(cx));
}

/// A file that cannot be a vault takes nothing away from the lock screen, and
/// is no reason to call the password wrong. The next letter is about the
/// password again.
#[gpui::test]
fn a_file_that_is_no_vault_is_said_below_the_field(cx: &mut TestAppContext) {
    app(cx);
    for language in [Language::English, Language::German] {
        for way in WAYS {
            shown_in::with(language, || no_vault_below_the_field(way, cx));
        }
    }
}

fn no_vault_below_the_field(way: &str, cx: &mut TestAppContext) {
    let words = no_vault("Rechnung.pdf");
    assert!(words.contains("Rechnung.pdf") && words.contains(".kdbx"));
    let lock = lock(cx, TouchId::NoSensor, true);
    cx.simulate_input(lock.handle(), "half");
    lock.bring(cx, way, "/nonexistent/Rechnung.pdf".into());
    let ask = lock.ask(cx);
    assert_eq!(ask.error.as_ref(), Some(&words), "{way}");
    assert!(!ask.password.is_some_and(|field| field.wrong), "{way}");
    let path = (lock.state).read_with(cx, |state, _| state.current_vault_path());
    assert_eq!(path.as_ref(), Some(&lock.path), "{way}");
    assert_eq!(lock.typed(cx), 4, "{way}: what was typed stays");
    assert!(lock.password_has_focus(cx), "{way}");
    cx.simulate_input(lock.handle(), "x");
    cx.run_until_parked();
    assert_eq!(lock.ask(cx).error, None, "{way}");
}

/// What lies over the screen would hide the answer. The list of vaults and the
/// page about a version only offer something, so they make room for it.
#[gpui::test]
fn what_lies_over_the_screen_makes_room_for_an_answer(cx: &mut TestAppContext) {
    app(cx);
    let words = no_vault("Rechnung.pdf");
    for over in [Overlay::VaultSwitcher, news()] {
        for touch_id in [TouchId::NoSensor, TouchId::Ready] {
            let lock = lock(cx, touch_id, true);
            lock.state
                .update(cx, |state, cx| state.open_overlay(over.clone(), cx));
            cx.run_until_parked();
            lock.bring(cx, "the Finder", "/nonexistent/Rechnung.pdf".into());
            let overlay = (lock.state).read_with(cx, |state, _| state.overlay().clone());
            assert_eq!(overlay, Overlay::None, "{over:?}");
            assert_eq!(lock.ask(cx).error.as_ref(), Some(&words), "{over:?}");
        }
    }
}

/// The file brings the window to the front, and Touch ID asks by itself then.
/// The sentence stays until somebody does something.
#[gpui::test]
fn a_prompt_that_comes_by_itself_leaves_the_answer(cx: &mut TestAppContext) {
    app(cx);
    let words = no_vault("Rechnung.pdf");
    let lock = lock(cx, TouchId::Ready, true);
    lock.view(cx).deactivate_window();
    let other = lock.path.with_file_name("beside.kdbx");
    write_vault(&other);
    let id = EnrollmentId::new_random();
    lock.store.enroll(&id, "pw").expect("enrol");
    lock.state.update(cx, |state, _| {
        let mut registry = BiometricRegistry::new();
        registry.upsert(other.clone(), enrolment(id));
        state.install_biometric(lock.store.clone(), registry);
    });
    lock.in_window(cx, |shell, window, cx| {
        shell.select_vault_path(other, window, cx);
    });
    cx.run_until_parked();
    assert_eq!(lock.store.retrieve_calls().len(), 0);

    lock.store.fail_next_retrieve(BiometricError::UserCancelled);
    lock.bring(cx, "the Finder", "/nonexistent/Rechnung.pdf".into());
    lock.activate(cx);
    assert_eq!(lock.store.retrieve_calls().len(), 1, "it asks by itself");
    assert_eq!(lock.ask(cx).error.as_ref(), Some(&words));

    lock.store.fail_next_retrieve(BiometricError::UserCancelled);
    lock.press(cx, &Way::TouchId.button(false));
    assert_eq!(lock.ask(cx).error, None);
}

/// With Touch ID there is no field, and a vault that nothing opens has none
/// either. Each has a line for it.
#[gpui::test]
fn a_file_that_is_no_vault_is_said_without_a_field(cx: &mut TestAppContext) {
    app(cx);
    let words = no_vault("Rechnung.pdf");
    let asks = lock(cx, TouchId::Ready, true);
    asks.bring(cx, "a drop", "/nonexistent/Rechnung.pdf".into());
    assert_eq!(asks.ask(cx).error.as_ref(), Some(&words));

    let lock = lock(cx, TouchId::NoSensor, true);
    std::fs::write(&lock.path, b"not a vault").expect("write the file");
    lock.send(cx, "pw", Input::Keyboard);
    lock.bring(cx, "a drop", "/nonexistent/Rechnung.pdf".into());
    let Some(Stage::Unusable { error, .. }) = lock.stage(cx) else {
        panic!("nothing opens it");
    };
    assert_eq!(error, Some(words));
}

/// The sentence ends with the try it came into: a wrong password comes first,
/// and the open vault says it. It is not there again after a lock.
#[gpui::test]
fn a_file_that_comes_while_the_vault_opens_is_said_afterwards(cx: &mut TestAppContext) {
    app(cx);
    let words = no_vault("Rechnung.pdf");
    // A vault without an entry has no list. The slip says it there.
    for titles in [&["Mailbox"][..], &[]] {
        let lock = lock(cx, TouchId::NoSensor, true);
        write_vault_with(&lock.path, titles);
        let send = |password: &str, cx: &mut TestAppContext| {
            cx.simulate_input(lock.handle(), password);
            lock.in_window(cx, |shell, window, cx| {
                shell.submit_password(window, cx);
                let state = shell.state.read(cx);
                assert!(matches!(state.vault_status(), VaultStatus::Opening { .. }));
                shell.open_vault_from_outside("/nonexistent/Rechnung.pdf".into(), window, cx);
            });
            cx.run_until_parked();
        };
        send("wrong", cx);
        let wrong = Some(crate::tr!("msg.wrong_master_password"));
        assert_eq!(lock.ask(cx).error, wrong);

        lock.in_window(cx, |shell, window, cx| {
            shell.clear_typed_password(window, cx);
        });
        if !in_a_home_of_its_own("a_file_that_comes_while_the_vault_opens_is_said_afterwards") {
            return;
        }
        send("pw", cx);
        assert!(lock.is_open(cx));
        let said = heard::again(&mut lock.view(cx));
        let mut said = said.iter().flat_map(Heard::texts);
        assert!(said.any(|text| text.contains(words.as_ref())), "{titles:?}");
        cx.update(|cx| lock_service::lock_all(LockReason::Menu, cx));
        cx.run_until_parked();
        assert_eq!(lock.ask(cx).error, None);
    }
}

/// Where the figure stands in a window of each size, in each language and
/// at both text sizes, and how far each state may take it from there.
mod places {
    use super::*;
    use crate::app::settings::{TextSize, ThemeChoice};
    use crate::ui::ds::tokens::ActiveTokens as _;
    use crate::ui::ds::{self, A11yPrefs, Appearance};
    use crate::ui::windows::main::LEAST_SIZE;

    /// The window as it first opens, one of the pictures, and the smallest.
    const SIZES: [(f32, f32); 3] = [(1120., 760.), (960., 700.), LEAST_SIZE];

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum State {
        TouchId,
        LidClosed,
        Confirm,
        Opening,
        Field,
        Wrong,
        ThirdWrong,
        Cost,
        CostWithField,
        Missing,
        TooLarge,
        KeyFile,
        KeyFileThirdWrong,
    }

    impl State {
        const ALL: [Self; 13] = [
            Self::TouchId,
            Self::LidClosed,
            Self::Confirm,
            Self::Opening,
            Self::Field,
            Self::Wrong,
            Self::ThirdWrong,
            Self::Cost,
            Self::CostWithField,
            Self::Missing,
            Self::TooLarge,
            Self::KeyFile,
            Self::KeyFileThirdWrong,
        ];

        /// A window that shows this state.
        fn show(self, cx: &mut TestAppContext) -> Lock {
            let touch_id = match self {
                Self::LidClosed => TouchId::LidClosed,
                Self::KeyFile | Self::KeyFileThirdWrong => TouchId::NotSetUp,
                _ => TouchId::Ready,
            };
            let lock = lock(cx, touch_id, self != Self::Missing);
            lock.state.update(cx, |state, cx| match self {
                Self::Confirm => {
                    state.begin_biometric_unlock(cx).expect("the dialog");
                }
                Self::Opening => state.begin_open(lock.path.clone(), cx),
                Self::Cost | Self::CostWithField => {
                    state.note_kdf_check(lock.path.clone(), Some(COST), cx)
                }
                Self::TooLarge => {
                    let limit = crate::keepass::limits::LimitExceeded::Memory;
                    state.set_unlock_error(UnlockFailure::Limit(limit), cx);
                }
                _ => {}
            });
            lock.in_window(cx, |shell, window, cx| match self {
                Self::Field | Self::Wrong | Self::ThirdWrong | Self::CostWithField => {
                    shell.show_password_field(window, cx)
                }
                Self::KeyFile | Self::KeyFileThirdWrong => shell.show_key_file_field(window, cx),
                _ => {}
            });
            cx.run_until_parked();
            let wrong = match self {
                Self::Wrong => 1,
                Self::ThirdWrong | Self::KeyFileThirdWrong => 3,
                _ => 0,
            };
            for _ in 0..wrong {
                lock.send(cx, "wrong", Input::Keyboard);
            }
            if wrong == 3 {
                lock.view(cx).simulate_capslock_change(true);
            }
            cx.run_until_parked();
            lock
        }
    }

    fn dress(cx: &mut TestAppContext, text: TextSize) {
        cx.update(|cx| {
            ds::apply(
                cx,
                Appearance {
                    choice: ThemeChoice::Light,
                    prefs: A11yPrefs::default(),
                    text_size: ds::text_size_points(text),
                },
            );
            cx.refresh_windows();
        });
        cx.run_until_parked();
    }

    /// The figure, the name and the end of the content, in points at text
    /// size 13, and how far the content scrolls.
    #[derive(Clone, Copy, Debug)]
    struct Place {
        figure: (f32, f32),
        name: f32,
        scrolls: f32,
    }

    fn look(lock: &Lock, cx: &mut TestAppContext, text: TextSize, size: (f32, f32)) -> Place {
        lock.view(cx)
            .simulate_resize(gpui::size(gpui::px(size.0), gpui::px(size.1)));
        cx.run_until_parked();
        let unit = ds::text_size_points(text) / ds::text_size_points(TextSize::Standard);
        // Whichever picture stands there.
        let figure = lock.bounds(cx, "lock-figure").expect("the figure");
        let name = lock.bounds(cx, "lock-vault").expect("the name");
        let scrolls = lock.in_window(cx, |shell, _, _| {
            f32::from(shell.lock_scroll().max_offset().y)
        });
        Place {
            figure: (
                f32::from(figure.top()) / unit,
                f32::from(figure.size.height) / unit,
            ),
            name: f32::from(name.top()) / unit,
            scrolls: scrolls / unit,
        }
    }

    impl State {
        /// How much more room this state needs in these tests than it has
        /// in the app, in points. The font of the tests is wider than the
        /// app's, and the three sentences under a third wrong password take
        /// up to four more lines in it. With the app's own fonts no state
        /// moves the figure at any of these sizes, which the pictures show.
        fn wider_font(self, language: Language) -> f32 {
            match (self, language) {
                (Self::ThirdWrong, Language::German) => 32.0,
                (Self::KeyFileThirdWrong, Language::German) => 64.0,
                (Self::KeyFileThirdWrong, Language::English) => 32.0,
                _ => 0.0,
            }
        }
    }

    /// The figure, the title and the name keep their place from state to
    /// state, in a window of any size, and every state fits into it.
    #[gpui::test]
    fn the_figure_keeps_its_place_in_every_state_and_window(cx: &mut TestAppContext) {
        app(cx);
        const TEXTS: [TextSize; 2] = [TextSize::Standard, TextSize::Large];
        let looks = || {
            TEXTS
                .into_iter()
                .flat_map(|text| SIZES.map(|size| (text, size)))
        };
        for language in Language::ALL {
            shown_in::with(language, || {
                let mut at_rest = Vec::new();
                for state in State::ALL {
                    let lock = state.show(cx);
                    lock.assert_one_copper_surface(cx, &format!("{state:?}"));
                    let mut places = Vec::new();
                    for text in TEXTS {
                        dress(cx, text);
                        places.extend(SIZES.map(|size| look(&lock, cx, text, size)));
                    }
                    if at_rest.is_empty() {
                        at_rest.clone_from(&places);
                    }
                    let more = state.wider_font(language);
                    for ((look, place), rest) in looks().zip(places).zip(&at_rest) {
                        let case = format!("{language:?} {look:?} {state:?}: {place:?}, {rest:?}");
                        let up = rest.figure.0 - place.figure.0;
                        assert!(up > -0.6 && up < more + 0.6, "moves the figure: {case}");
                        assert_eq!(place.figure.1, rest.figure.1, "{case}");
                        let name = rest.name - place.name;
                        assert!((name - up).abs() < 0.6, "the name goes along: {case}");
                        assert!(place.scrolls < more + 0.6, "does not fit: {case}");
                    }
                }
                // The default window has it in the middle, and only the
                // lowest one with large text has a smaller figure.
                let [first, _, lowest, _, _, lowest_large] = at_rest[..] else {
                    panic!("six looks: {at_rest:?}");
                };
                assert_eq!(first.figure, (233.0, 96.0));
                assert_eq!(lowest.figure.1, 96.0);
                assert!(lowest_large.figure.1 < 90.0);
                assert!(
                    lowest_large.figure.0 >= 15.0,
                    "room above: {lowest_large:?}"
                );
            });
        }
    }

    /// Where even that is not enough, the content scrolls, and a field that
    /// gets the focus is in view.
    #[gpui::test]
    fn the_key_file_field_comes_into_view_with_the_focus(cx: &mut TestAppContext) {
        app(cx);
        shown_in::with(Language::German, || {
            let lock = State::KeyFileThirdWrong.show(cx);
            dress(cx, TextSize::Large);
            let place = look(&lock, cx, TextSize::Large, SIZES[2]);
            assert!(place.scrolls > 20.0, "the test needs a cut: {place:?}");
            let below = |cx: &mut TestAppContext| {
                let field = lock.bounds(cx, "lock-key-file").expect("the field");
                let content = lock.bounds(cx, "lock-content").expect("the content");
                f32::from(field.bottom() - content.bottom())
            };
            assert!(below(cx) > 0.0, "the test needs the field cut");
            lock.in_window(cx, |shell, window, cx| {
                shell
                    .keyfile_input
                    .update(cx, |input, cx| input.focus(window, cx));
            });
            cx.run_until_parked();
            // The content scrolls with the frame after the one the focus asked for.
            lock.next_frame(cx, Duration::from_millis(27));
            lock.in_window(cx, |_, window, _| window.refresh());
            cx.run_until_parked();
            assert!(below(cx) <= 0.0, "cut at the edge: {}", below(cx));
        });
    }

    /// The first frame of the wake-up lies over the last one of the lock
    /// screen, also where the figure is smaller.
    #[gpui::test]
    fn ferris_wakes_up_where_he_slept(cx: &mut TestAppContext) {
        if !in_a_home_of_its_own("places::ferris_wakes_up_where_he_slept") {
            return;
        }
        app(cx);
        for size in SIZES {
            let lock = State::TouchId.show(cx);
            dress(cx, TextSize::Large);
            look(&lock, cx, TextSize::Large, size);
            let slept = lock.bounds(cx, "fp-ferris");
            assert!(slept.is_some());
            lock.unlock_with_touch_id(cx);
            assert!(lock.bounds(cx, "fp-wake-up").is_some());
            assert_eq!(lock.bounds(cx, "fp-ferris"), slept, "{size:?}");
            // Behind the next one.
            lock.view(cx).deactivate_window();
            cx.run_until_parked();
        }
    }

    /// So does he in a window that is too low for the screen, and where somebody
    /// has scrolled down.
    #[gpui::test]
    fn ferris_wakes_up_where_he_was_scrolled_to(cx: &mut TestAppContext) {
        if !in_a_home_of_its_own("places::ferris_wakes_up_where_he_was_scrolled_to") {
            return;
        }
        app(cx);
        let mut seen = [0; 2];
        let states = [State::TouchId, State::ThirdWrong];
        let heights = (240..600).step_by(40);
        let all = heights.flat_map(|high| states.map(|state| (state, high as f32)));
        for (state, high) in all {
            for is_down in [false, true] {
                let lock = state.show(cx);
                dress(cx, TextSize::Large);
                look(&lock, cx, TextSize::Large, (860., high));
                if is_down {
                    scroll_down(&lock, cx);
                }
                lock.in_window(cx, |shell, window, cx| {
                    shell.submit_biometric_unlock(window, cx)
                });
                while lock.stage(cx) != Some(Stage::Opening) {
                    assert!(cx.executor().tick(), "the vault never opened");
                }
                // The last frame before the vault is open. It has less to show,
                // so the figure can have moved already.
                let drawn = lock.handle().update(cx, |_, window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                });
                drawn.expect("the window");
                let slept = lock.bounds(cx, "fp-ferris").expect("the figure");
                // A finger can still push against the end, and no frame has
                // put that right yet.
                let gone = lock.in_window(cx, |shell, _, _| {
                    let scroll = shell.lock_scroll();
                    let at = scroll.offset();
                    let further = gpui::px(if is_down { -30. } else { 30. });
                    scroll.set_offset(at + gpui::point(gpui::px(0.), further));
                    -at.y
                });
                cx.run_until_parked();
                assert!(lock.bounds(cx, "fp-wake-up").is_some());
                let wakes = lock.bounds(cx, "fp-ferris").expect("the figure");
                assert_eq!(wakes, slept, "{state:?}, {high}, {gone}");
                let is_cut = gone > gpui::px(1.);
                assert_eq!(covers_the_edge(&lock, cx), is_cut, "{state:?}, {high}");
                assert!(!covers_at_the_end(&lock, cx), "{state:?}, {high}");
                seen[usize::from(is_cut)] += 1;
                lock.view(cx).deactivate_window();
                cx.run_until_parked();
            }
        }
        assert!(seen.iter().all(|seen| *seen > 3), "{seen:?}");
    }

    /// Whether the fade over the upper edge hides all that is behind it.
    fn covers_the_edge(lock: &Lock, cx: &mut TestAppContext) -> bool {
        let quads = lock.in_window(cx, |_, window, _| window.painted_quads());
        let surface = cx.read(|cx| cx.ds().colors.bg_window.hsla);
        let whole = gpui::linear_gradient(
            180.,
            gpui::linear_color_stop(surface, 0.),
            gpui::linear_color_stop(surface.opacity(0.), 1.),
        );
        quads.iter().any(|quad| quad.background == whole)
    }

    /// The same for the last frame before the vault is all that is left.
    fn covers_at_the_end(lock: &Lock, cx: &mut TestAppContext) -> bool {
        let mut covers = None;
        for _ in 0..500 {
            cx.executor().advance_clock(Duration::from_millis(10));
            cx.run_until_parked();
            lock.in_window(cx, |_, window, _| window.refresh());
            cx.run_until_parked();
            if lock.bounds(cx, "fp-wake-up").is_none() {
                return covers.expect("a frame of the wake-up");
            }
            covers = Some(covers_the_edge(lock, cx));
        }
        panic!("the lock screen never went");
    }

    fn scroll_down(lock: &Lock, cx: &mut TestAppContext) {
        lock.in_window(cx, |shell, _, cx| {
            let scroll = shell.lock_scroll();
            let low = -scroll.max_offset().y;
            scroll.set_offset(gpui::point(gpui::px(0.), low));
            cx.notify();
        });
        cx.run_until_parked();
    }
}

/// The screen has one plain sentence for it. The status code goes to the
/// log, and nothing there names the vault.
#[gpui::test]
fn why_the_password_was_not_stored_is_written_down(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("why_the_password_was_not_stored_is_written_down") {
        return;
    }
    app(cx);
    let lock = lock(cx, TouchId::NotSetUp, true);
    lock.store
        .fail_next_enroll(BiometricError::Backend("Keychain OSStatus -34018".into()));
    cx.simulate_input(lock.handle(), "pw");
    lock.press(cx, &crate::tr!("lock.touch_id.enable"));
    crate::biometric::notes::take();
    lock.key(cx, "enter");
    assert!(lock.is_open(cx));
    assert_eq!(lock.store.entry_count(), 0);
    let notes = crate::biometric::notes::take();
    let [note] = &notes[..] else {
        panic!("one line: {notes:?}");
    };
    assert!(note.contains("-34018"), "{note}");
    for sentinel in ["nordhafen", ".kdbx", "/", "pw"] {
        assert!(!note.contains(sentinel), "{sentinel} in {note}");
    }
}

/// The way back to sleep: after a click on the lock button Ferris rides the
/// lid of the chest down, on top of a lock screen that is there already.
mod good_night {
    use super::*;
    use crate::ui::ds::components::ferris::drawings::{asleep, eyes_open};

    /// Runs the test `good_night::test` with a home of its own.
    fn own_home(test: &str) -> bool {
        in_a_home_of_its_own(&format!("good_night::{test}"))
    }

    /// An open vault, with a key pressed last.
    fn open(cx: &mut TestAppContext, touch_id: TouchId) -> Lock {
        let lock = lock(cx, touch_id, true);
        lock.send(cx, "pw", Input::Keyboard);
        assert!(lock.is_open(cx));
        drawings::take();
        lock
    }

    /// Locks an open vault with a click on the lock button.
    fn riding(cx: &mut TestAppContext, touch_id: TouchId) -> Lock {
        let lock = open(cx, touch_id);
        lock.click_the_lock(cx);
        cx.run_until_parked();
        assert!(eyes_open(), "{touch_id:?}: he rides");
        lock
    }

    fn point_somewhere(lock: &Lock, cx: &mut TestAppContext) {
        let somewhere = gpui::point(gpui::px(200.), gpui::px(200.));
        lock.view(cx)
            .simulate_mouse_move(somewhere, None, Modifiers::default());
        cx.run_until_parked();
    }

    fn unlocked(lock: &Lock, cx: &TestAppContext) -> bool {
        lock.state
            .read_with(cx, |state, _| state.has_any_unlocked())
    }

    fn waits(lock: &Lock, cx: &TestAppContext) -> bool {
        lock.state.read_with(cx, |state, _| {
            matches!(
                state.vault_status(),
                VaultStatus::AwaitingPassword { path, .. } if *path == lock.path
            )
        })
    }

    /// The vault is gone from memory, and only then something is drawn.
    #[gpui::test]
    fn the_vault_is_locked_before_ferris_rides(cx: &mut TestAppContext) {
        if !own_home("the_vault_is_locked_before_ferris_rides") {
            return;
        }
        app(cx);
        let lock = open(cx, TouchId::Ready);
        point_somewhere(&lock, cx);
        drawings::take();
        lock.in_window(cx, |shell, window, cx| {
            shell.click_lock_vault(&ClickEvent::Mouse(<_>::default()), window, cx);
            assert!(!shell.state.read(cx).has_any_unlocked());
            assert_eq!(drawings::take(), 0, "a frame before the vault is gone");
        });
        cx.run_until_parked();
        assert!(eyes_open(), "and then he rides");
        assert!(!unlocked(&lock, cx));
    }

    /// Return, Touch ID and the password field work in the first frame of
    /// the ride, and the first key ends it.
    #[gpui::test]
    fn the_lock_screen_never_waits_for_ferris(cx: &mut TestAppContext) {
        if !own_home("the_lock_screen_never_waits_for_ferris") {
            return;
        }
        app(cx);
        let lock = riding(cx, TouchId::Ready);
        assert!(waits(&lock, cx));
        assert_eq!(lock.ask(cx).password, None, "Touch ID is the way in");
        let asked = lock.store.retrieve_calls().len();
        assert_eq!(asked, 0, "a lock is no wish to unlock");
        lock.key(cx, "enter");
        assert_eq!(lock.store.retrieve_calls().len(), 1);
        assert!(lock.is_open(cx));
        lock.view(cx).deactivate_window();
        cx.run_until_parked();

        // With a click as well, and he is still on his way then.
        let lock = riding(cx, TouchId::Ready);
        lock.click(cx, "unlock-submit");
        cx.run_until_parked();
        assert_eq!(lock.store.retrieve_calls().len(), 1);
        assert!(lock.is_open(cx));
        lock.view(cx).deactivate_window();
        cx.run_until_parked();

        let lock = riding(cx, TouchId::NoSensor);
        assert!(lock.password_has_focus(cx));
        lock.type_and_return(cx, "pw");
        assert!(lock.is_open(cx));
    }

    /// He moves in every frame for 640 ms, then he sleeps and breathes, and
    /// nothing asks for frames any more.
    #[gpui::test]
    fn the_ride_ends_asleep(cx: &mut TestAppContext) {
        if !own_home("the_ride_ends_asleep") {
            return;
        }
        app(cx);
        let lock = riding(cx, TouchId::Ready);
        for _ in 0..63 {
            assert!(!asleep());
            assert!(lock.next_frame(cx, Duration::from_millis(10)) > 0);
        }
        lock.next_frame(cx, Duration::from_millis(10));
        assert!(asleep());
        lock.next_frame(cx, Duration::from_millis(1));
        assert_eq!(lock.next_frame(cx, Duration::from_millis(1)), 0);
        let drawn = drawn_in(cx, &lock, 5);
        assert!((40..=60).contains(&drawn), "{drawn} drawings in 5 s");
        assert!(!eyes_open());
    }

    /// After a key, after a lock that nobody asked for and with Reduce
    /// Motion he sleeps from the first frame on.
    #[gpui::test]
    fn without_a_click_ferris_is_asleep_at_once(cx: &mut TestAppContext) {
        if !own_home("without_a_click_ferris_is_asleep_at_once") {
            return;
        }
        type Lockup = fn(&Lock, &mut TestAppContext);
        let ways: [(&str, Lockup); 5] = [
            ("the shortcut", |lock, cx| {
                cx.simulate_keystrokes(lock.handle(), "cmd-l");
            }),
            ("the shortcut, the pointer just moved", |lock, cx| {
                point_somewhere(lock, cx);
                cx.dispatch_action(lock.handle(), LockVault);
            }),
            ("the idle clock or macOS", |lock, cx| {
                lock.click(cx, "fp-main-window");
                cx.update(|cx| lock_service::lock_all(LockReason::Idle, cx));
            }),
            ("a key on the button", |lock, cx| {
                point_somewhere(lock, cx);
                lock.in_window(cx, |shell, window, cx| {
                    let key = ClickEvent::Keyboard(<_>::default());
                    shell.click_lock_vault(&key, window, cx);
                });
            }),
            ("Reduce Motion", |lock, cx| {
                cx.update(|cx| cx.set_reduce_motion(true));
                lock.click_the_lock(cx);
            }),
        ];
        app(cx);
        for (way, lock_it) in ways {
            let lock = open(cx, TouchId::Ready);
            lock_it(&lock, cx);
            cx.run_until_parked();
            assert!(waits(&lock, cx), "{way}");
            assert!(drawings::take() > 0, "{way}");
            assert!(asleep(), "{way}: he rides");
            lock.next_frame(cx, Duration::from_millis(10));
            assert!(!eyes_open(), "{way}: he rides later");
            assert!(lock.store.retrieve_calls().is_empty(), "{way}: a prompt");
            lock.view(cx).deactivate_window();
            cx.run_until_parked();
        }
    }

    /// Whatever comes in between ends the ride with the sleeping picture,
    /// and it does not go on afterwards.
    #[gpui::test]
    fn whatever_comes_in_between_ends_the_ride(cx: &mut TestAppContext) {
        if !own_home("whatever_comes_in_between_ends_the_ride") {
            return;
        }
        type Between = fn(&Lock, &mut TestAppContext);
        let cases: [(&str, Between, Between); 4] = [
            (
                "a key",
                |lock, cx| cx.simulate_keystrokes(lock.handle(), "shift-a"),
                point_somewhere,
            ),
            (
                "another window in front",
                |lock, cx| lock.view(cx).deactivate_window(),
                |lock, cx| lock.activate(cx),
            ),
            (
                "a dialog",
                |lock, cx| {
                    lock.state.update(cx, |state, cx| {
                        state.open_overlay(Overlay::VaultSwitcher, cx)
                    });
                },
                |lock, cx| {
                    lock.state.update(cx, |state, cx| state.close_overlay(cx));
                },
            ),
            (
                "Reduce Motion",
                |_, cx| cx.update(|cx| cx.set_reduce_motion(true)),
                |_, cx| cx.update(|cx| cx.set_reduce_motion(false)),
            ),
        ];
        app(cx);
        for (what, comes, goes) in cases {
            let lock = riding(cx, TouchId::Ready);
            lock.next_frame(cx, Duration::from_millis(100));
            assert!(eyes_open(), "{what}: he is on his way");
            comes(&lock, cx);
            cx.run_until_parked();
            lock.next_frame(cx, Duration::from_millis(1));
            assert!(asleep(), "{what} leaves him on his way");
            goes(&lock, cx);
            cx.run_until_parked();
            lock.next_frame(cx, Duration::from_millis(1));
            assert!(!eyes_open(), "after {what} the ride goes on");
            lock.view(cx).deactivate_window();
            cx.run_until_parked();
        }
    }

    /// A lock that waits for a save says so first. When the lock screen
    /// follows, the click is over, and he sleeps.
    #[gpui::test]
    fn after_a_late_save_ferris_is_asleep(cx: &mut TestAppContext) {
        if !own_home("after_a_late_save_ferris_is_asleep") {
            return;
        }
        app(cx);
        let lock = open(cx, TouchId::Ready);
        point_somewhere(&lock, cx);
        lock.in_window(cx, |shell, window, cx| {
            shell.state.update(cx, |state, cx| {
                let root = state.document_for_test().snapshot().root.id.clone();
                state
                    .add_folder(&root, "Later", cx)
                    .expect("a new folder, which is saved");
            });
            shell.click_lock_vault(&ClickEvent::Mouse(<_>::default()), window, cx);
            let state = shell.state.read(cx);
            assert!(matches!(
                state.vault_status(),
                VaultStatus::LockedPendingSave
            ));
            assert!(!state.has_any_unlocked());
        });
        for _ in 0..200 {
            cx.run_until_parked();
            if waits(&lock, cx) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(waits(&lock, cx), "and then its lock screen");
        assert!(!eyes_open());
    }

    /// A dialog that opened with the lock stays, and the lock screen is there
    /// once it is closed.
    #[gpui::test]
    fn a_dialog_that_is_open_already_stays(cx: &mut TestAppContext) {
        if !own_home("a_dialog_that_is_open_already_stays") {
            return;
        }
        app(cx);
        let lock = open(cx, TouchId::Ready);
        lock.state.update(cx, |state, cx| {
            let _ = state.lock_vault(cx);
            state.open_overlay(news(), cx);
        });
        cx.run_until_parked();
        lock.state.update(cx, |state, cx| {
            assert_eq!(*state.overlay(), news());
            state.close_overlay(cx);
        });
        cx.run_until_parked();
        assert!(waits(&lock, cx));
        assert_eq!(lock.store.retrieve_calls().len(), 0, "Touch ID waits");
    }

    /// Escape offers the other vaults over the lock screen, and a lock there
    /// leaves it as it is.
    #[gpui::test]
    fn escape_leads_on_to_the_other_vaults(cx: &mut TestAppContext) {
        if !own_home("escape_leads_on_to_the_other_vaults") {
            return;
        }
        app(cx);
        let lock = riding(cx, TouchId::Ready);
        cx.simulate_keystrokes(lock.handle(), "cmd-l");
        cx.run_until_parked();
        assert!(waits(&lock, cx));
        lock.key(cx, "escape");
        assert!(lock.offers_the_others(cx));
        lock.key(cx, "cmd-l");
        assert!(waits(&lock, cx) && lock.stage(cx).is_some());
    }
}

/// What locks an app that is locked already: the person again, macOS, or the
/// window that closes. The lock screen stays, and what was typed goes.
mod locked_again {
    use super::*;
    use crate::app::services::activity;
    use crate::app::services::lock::fake_session_lock::FakeSessionLock;
    use crate::app::time::wall_clock_for_test::move_forward;
    use crate::ui::ds::components::ferris::drawings::{asleep, eyes_open};
    use std::time::SystemTime;

    /// Runs the test `locked_again::test` with a home of its own.
    fn own_home(test: &str) -> bool {
        in_a_home_of_its_own(&format!("locked_again::{test}"))
    }

    fn on_lock_screen(state: &Entity<AppState>, path: &std::path::Path, cx: &TestAppContext) {
        state.read_with(cx, |state, _| {
            assert!(!state.has_any_unlocked());
            let VaultStatus::AwaitingPassword { path: waits, .. } = state.vault_status() else {
                panic!("another screen than the lock screen");
            };
            assert_eq!(waits, path);
        });
    }

    fn password_is_protected(lock: &Lock, cx: &mut TestAppContext) -> bool {
        lock.password_has_focus(cx)
            && lock.in_window(cx, |shell, _, cx| {
                shell.secure_input.is_some() && secure_input::held(cx)
            })
    }

    type Again = fn(&Lock, &FakeSessionLock, &mut TestAppContext);

    const WAYS: [(&str, Again); 3] = [
        ("the shortcut", |lock, _, cx| {
            cx.simulate_keystrokes(lock.handle(), "cmd-l");
        }),
        ("macOS", |_, macos, _| macos.lock()),
        ("the window closes", |lock, _, cx| {
            // What `request_window_close` does, without hiding the app, which
            // the test platform cannot do. Then a click in the Dock.
            cx.update(|cx| lock_service::lock_all(LockReason::WindowClosed, cx));
            lock.view(cx).deactivate_window();
            cx.run_until_parked();
            lock.activate(cx);
        }),
    ];

    /// The lock screen in a window that listens to a macOS of its own.
    fn lock_and_macos(cx: &mut TestAppContext, touch_id: TouchId) -> (Lock, FakeSessionLock) {
        let macos = cx.update(FakeSessionLock::install);
        (lock(cx, touch_id, true), macos)
    }

    #[gpui::test]
    fn during_the_ride_the_lock_screen_stays(cx: &mut TestAppContext) {
        if !own_home("during_the_ride_the_lock_screen_stays") {
            return;
        }
        app(cx);
        for (way, again) in WAYS {
            let (lock, macos) = lock_and_macos(cx, TouchId::Ready);
            lock.send(cx, "pw", Input::Keyboard);
            lock.click_the_lock(cx);
            cx.run_until_parked();
            lock.next_frame(cx, Duration::from_millis(100));
            assert!(eyes_open(), "{way}: he is on his way");

            again(&lock, &macos, cx);
            cx.run_until_parked();
            on_lock_screen(&lock.state, &lock.path, cx);
            lock.next_frame(cx, Duration::from_millis(1));
            assert!(asleep(), "{way}: he goes on");
            assert!(lock.store.retrieve_calls().is_empty(), "{way}: a prompt");
            lock.view(cx).deactivate_window();
            cx.run_until_parked();
        }
    }

    /// The caret is back in the empty field, and secure input holds for what
    /// is typed next.
    #[gpui::test]
    fn what_was_typed_goes_and_the_field_stays_protected(cx: &mut TestAppContext) {
        if !own_home("what_was_typed_goes_and_the_field_stays_protected") {
            return;
        }
        app(cx);
        for (way, again) in WAYS {
            let (lock, macos) = lock_and_macos(cx, TouchId::NoSensor);
            cx.simulate_input(lock.handle(), "p");
            assert!(password_is_protected(&lock, cx), "{way}: before");

            again(&lock, &macos, cx);
            cx.run_until_parked();
            on_lock_screen(&lock.state, &lock.path, cx);
            assert_eq!(lock.typed(cx), 0, "{way}");
            assert!(password_is_protected(&lock, cx), "{way}: after");
            lock.type_and_return(cx, "pw");
            assert!(lock.is_open(cx), "{way}");
            lock.view(cx).deactivate_window();
            cx.run_until_parked();
        }
    }

    /// GPUI finds out about the caret by comparing frames, and a hidden
    /// window draws none. When the lock came meanwhile, the field is
    /// protected from the first key on all the same.
    #[gpui::test]
    fn a_window_that_was_hidden_protects_the_field(cx: &mut TestAppContext) {
        if !own_home("a_window_that_was_hidden_protects_the_field") {
            return;
        }
        app(cx);
        let (lock, macos) = lock_and_macos(cx, TouchId::NoSensor);
        assert!(password_is_protected(&lock, cx));
        lock.view(cx).deactivate_window();
        cx.skip_drawing();
        macos.lock();
        cx.run_until_parked();
        assert!(!cx.update(|cx| secure_input::held(cx)), "behind others");
        lock.activate(cx);
        assert!(password_is_protected(&lock, cx));
    }

    /// Nothing is left of the visit before the lock: Touch ID is the way in
    /// again, and no sentence speaks of a password that is gone.
    #[gpui::test]
    fn the_lock_screen_begins_anew(cx: &mut TestAppContext) {
        if !own_home("the_lock_screen_begins_anew") {
            return;
        }
        app(cx);
        for (way, again) in WAYS {
            let (lock, macos) = lock_and_macos(cx, TouchId::Ready);
            lock.send(cx, "wrong", Input::Keyboard);
            assert!(lock.ask(cx).password.expect("the field").wrong);

            again(&lock, &macos, cx);
            cx.run_until_parked();
            on_lock_screen(&lock.state, &lock.path, cx);
            let ask = lock.ask(cx);
            assert_eq!((ask.password, ask.error), (None, None), "{way}");
            assert_eq!(ask.way, Way::TouchId, "{way}");
            lock.view(cx).deactivate_window();
            cx.run_until_parked();
        }
    }

    /// The Mac wakes up a few seconds after the person is back, and there is
    /// nothing left to lock. What they typed since stays, and so does an
    /// unlock that is under way.
    #[gpui::test]
    fn the_mac_that_wakes_up_takes_nothing_away(cx: &mut TestAppContext) {
        if !own_home("the_mac_that_wakes_up_takes_nothing_away") {
            return;
        }
        app(cx);
        let (lock, macos) = lock_and_macos(cx, TouchId::NoSensor);
        lock.send(cx, "pw", Input::Keyboard);
        assert!(lock.is_open(cx));
        macos.lock();
        cx.run_until_parked();
        on_lock_screen(&lock.state, &lock.path, cx);
        move_forward(Duration::from_secs(3600));

        // However long it takes, as long as somebody types.
        for letters in 1..4 {
            cx.simulate_input(lock.handle(), "p");
            move_forward(Duration::from_secs(4));
            macos.wake();
            cx.run_until_parked();
            on_lock_screen(&lock.state, &lock.path, cx);
            assert_eq!(lock.typed(cx), letters, "the password is typed on");
            assert!(password_is_protected(&lock, cx));
        }
        // The caret that blinks in the field is nobody who types.
        move_forward(Duration::from_secs(3600));
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        macos.wake();
        cx.run_until_parked();
        assert_eq!(lock.typed(cx), 0, "it was there before the sleep");

        lock.state
            .update(cx, |state, cx| state.begin_open(lock.path.clone(), cx));
        macos.wake();
        cx.run_until_parked();
        lock.state.read_with(cx, |state, _| {
            assert!(matches!(state.vault_status(), VaultStatus::Opening { .. }));
        });
    }

    /// Nobody comes back to a password that was typed halfway. It goes after
    /// the idle time although no vault is open, and nothing comes up over the
    /// lock screen by itself.
    #[gpui::test]
    fn a_password_nobody_sends_does_not_stay(cx: &mut TestAppContext) {
        if !own_home("a_password_nobody_sends_does_not_stay") {
            return;
        }
        app(cx);
        for touch_id in [TouchId::NoSensor, TouchId::Ready] {
            let (lock, _macos) = lock_and_macos(cx, touch_id);
            assert!(!cx.update(|cx| lock_service::idle_check_runs(cx)));
            lock.in_window(cx, |shell, window, cx| {
                shell.show_password_field(window, cx)
            });
            cx.run_until_parked();
            cx.simulate_input(lock.handle(), "half");
            lock.in_window(cx, |shell, window, cx| {
                shell
                    .password_input
                    .update(cx, |input, cx| input.set_masked(false, window, cx));
            });
            assert_eq!(lock.typed(cx), 4);
            be_away(cx);
            assert_eq!(lock.typed(cx), 0, "{touch_id:?}");
            on_lock_screen(&lock.state, &lock.path, cx);
            assert_eq!(lock.store.retrieve_calls().len(), 0, "{touch_id:?}");
            lock.state.read_with(cx, |state, _| {
                assert!(!state.overlay().is_active(), "{touch_id:?}");
            });
            let is_masked = lock.in_window(cx, |shell, _, cx| {
                shell.password_input.read(cx).presentation().is_masked()
            });
            assert!(is_masked, "{touch_id:?}: it was shown before");
            assert!(!cx.update(|cx| lock_service::idle_check_runs(cx)));

            // It is gone with the window as well, and nothing is left to wait
            // for.
            lock.in_window(cx, |shell, window, cx| {
                shell.show_password_field(window, cx)
            });
            cx.run_until_parked();
            cx.simulate_input(lock.handle(), "half");
            assert!(cx.update(|cx| lock_service::idle_check_runs(cx)));
            let Lock {
                window,
                shell,
                state,
                ..
            } = lock;
            drop(shell);
            window
                .update(cx, |_, window, _| window.remove_window())
                .unwrap();
            cx.run_until_parked();
            assert!(!cx.update(|cx| lock_service::idle_check_runs(cx)));
            drop(state);
        }
    }

    /// The time is over just after somebody has sent the password. It is on
    /// its way, and the vault opens.
    #[gpui::test]
    fn an_unlock_under_way_does_not_end_with_the_time(cx: &mut TestAppContext) {
        if !own_home("an_unlock_under_way_does_not_end_with_the_time") {
            return;
        }
        app(cx);
        let (lock, _macos) = lock_and_macos(cx, TouchId::NoSensor);
        cx.simulate_input(lock.handle(), "pw");
        lock.in_window(cx, |shell, window, cx| shell.submit_password(window, cx));
        lock.state.read_with(cx, |state, _| {
            assert!(matches!(state.vault_status(), VaultStatus::Opening { .. }));
        });
        activity::reset(SystemTime::now() - Duration::from_secs(600));
        assert!(!cx.update(lock_service::lock_if_overdue));
        cx.run_until_parked();
        assert!(lock.is_open(cx));
    }

    /// Ten minutes without anybody.
    fn be_away(cx: &mut TestAppContext) {
        activity::reset(SystemTime::now() - Duration::from_secs(600));
        cx.executor()
            .advance_clock(Duration::from_secs(lock_service::IDLE_CHECK_SECS));
        cx.run_until_parked();
    }

    /// A lock in the middle of an unlock ends it, and the vault that opens
    /// too late stays shut.
    #[gpui::test]
    fn a_lock_during_an_unlock_leaves_the_vault_locked(cx: &mut TestAppContext) {
        if !own_home("a_lock_during_an_unlock_leaves_the_vault_locked") {
            return;
        }
        app(cx);
        for touch_id in [TouchId::NoSensor, TouchId::Ready] {
            let lock = lock(cx, touch_id, true);
            lock.in_window(cx, |shell, window, cx| {
                if touch_id == TouchId::Ready {
                    shell.submit_biometric_unlock(window, cx);
                } else {
                    shell
                        .password_input
                        .update(cx, |input, cx| input.set_value("pw", window, cx));
                    shell.submit_password(window, cx);
                }
                assert!(crate::app::unlock::touch_id::unlock_under_way(
                    shell.state.read(cx)
                ));
                lock_service::lock_all(LockReason::Key, cx);
            });
            cx.run_until_parked();
            on_lock_screen(&lock.state, &lock.path, cx);
            lock.view(cx).deactivate_window();
            cx.run_until_parked();
        }
    }

    /// While another vault waits for its password, the one that is still open
    /// behind it is locked too, and the screen stays as it is.
    #[gpui::test]
    fn the_vault_that_waits_stays_on_the_screen(cx: &mut TestAppContext) {
        if !own_home("the_vault_that_waits_stays_on_the_screen") {
            return;
        }
        app(cx);
        for (way, again) in WAYS {
            let (lock, macos) = lock_and_macos(cx, TouchId::NoSensor);
            lock.send(cx, "pw", Input::Keyboard);
            let other = lock.path.with_file_name("other.kdbx");
            write_vault(&other);
            lock.state
                .update(cx, |state, cx| state.request_password(other.clone(), cx));
            cx.run_until_parked();
            assert!(
                lock.state
                    .read_with(cx, |state, _| state.has_any_unlocked()),
                "{way}: the first vault is open behind it"
            );

            again(&lock, &macos, cx);
            cx.run_until_parked();
            on_lock_screen(&lock.state, &other, cx);
            lock.view(cx).deactivate_window();
            cx.run_until_parked();
        }
    }

    /// A vault can come to the front in the very update that locks. The lock
    /// screen is about that one, whoever locked, and its field is protected.
    #[gpui::test]
    fn the_vault_on_the_screen_is_noted_before_the_lock(cx: &mut TestAppContext) {
        if !own_home("the_vault_on_the_screen_is_noted_before_the_lock") {
            return;
        }
        app(cx);
        for reason in [
            LockReason::Click,
            LockReason::Key,
            LockReason::Menu,
            LockReason::WindowClosed,
            LockReason::Idle,
            LockReason::Session,
        ] {
            let lock = lock(cx, TouchId::NoSensor, true);
            lock.send(cx, "pw", Input::Keyboard);
            let other = lock.path.with_file_name("other.kdbx");
            write_vault(&other);
            let show_other = |cx: &mut App| {
                lock.state
                    .update(cx, |state, cx| state.request_password(other.clone(), cx));
            };
            match reason {
                LockReason::Click => lock.in_window(cx, |shell, window, cx| {
                    show_other(cx);
                    shell.click_lock_vault(&ClickEvent::default(), window, cx);
                }),
                LockReason::Key => lock.in_window(cx, |shell, window, cx| {
                    show_other(cx);
                    shell.on_action_lock_vault(&LockVault, window, cx);
                }),
                _ => cx.update(|cx| {
                    show_other(cx);
                    lock_service::lock_all(reason, cx);
                }),
            }
            cx.run_until_parked();
            on_lock_screen(&lock.state, &other, cx);
            assert!(password_is_protected(&lock, cx), "{reason:?}");
            lock.view(cx).deactivate_window();
            cx.run_until_parked();
        }
    }

    /// The caret stays in the field when another app comes to the front.
    /// Secure input does not come back there, whatever changes meanwhile.
    #[gpui::test]
    fn behind_another_app_nothing_is_held(cx: &mut TestAppContext) {
        app(cx);
        let lock = lock(cx, TouchId::NoSensor, true);
        assert!(password_is_protected(&lock, cx));
        lock.view(cx).deactivate_window();
        cx.run_until_parked();
        assert!(lock.password_has_focus(cx));
        lock.state.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert!(!cx.update(|cx| secure_input::held(cx)));
        lock.activate(cx);
        assert!(password_is_protected(&lock, cx));
    }

    /// The vault may lie on a share that is gone. The lock does not ask the
    /// disk for its key file, and the answer comes in later. A password that
    /// is sent before that opens the vault all the same.
    #[gpui::test]
    fn the_key_file_is_looked_for_after_the_lock(cx: &mut TestAppContext) {
        if !own_home("the_key_file_is_looked_for_after_the_lock") {
            return;
        }
        app(cx);
        let lock = lock(cx, TouchId::NoSensor, false);
        let key_file = lock.path.with_extension("key");
        std::fs::write(&key_file, [7u8; 32]).expect("write the key file");
        let database = Database::with_config(DatabaseConfig {
            kdf_config: KdfConfig::Aes { rounds: 1_000 },
            ..DatabaseConfig::default()
        });
        let key = DatabaseKey::new()
            .with_password("pw")
            .with_keyfile(&mut std::fs::File::open(&key_file).expect("open the key file"))
            .expect("a key");
        let mut file = std::fs::File::create(&lock.path).expect("create the vault file");
        database.save(&mut file, key).expect("write the vault file");
        lock.state.update(cx, |state, cx| {
            state.request_password(lock.path.clone(), cx);
        });
        cx.run_until_parked();
        let pending = |cx: &TestAppContext| {
            lock.state
                .read_with(cx, |state, _| state.pending_unlock_keyfile())
        };
        assert_eq!(pending(cx), Some(key_file.clone()));
        lock.send(cx, "pw", Input::Keyboard);
        assert!(lock.is_open(cx));

        // The screen is there at the end of the update, before any task had
        // its turn.
        let locks = |cx: &mut TestAppContext| {
            cx.update(|cx| lock_service::lock_all(LockReason::Key, cx));
            let prompt = lock.state.read_with(cx, |state, _| state.unlock_prompt());
            let key_file = prompt.expect("the lock screen").keyfile;
            assert_eq!(key_file, None, "the disk was asked");
        };
        locks(cx);
        cx.run_until_parked();
        assert_eq!(pending(cx), Some(key_file));
        assert_eq!(
            lock.ask(cx).password.expect("the way in").key_file,
            KeyFile::Field
        );
        lock.type_and_return(cx, "pw");
        assert!(lock.is_open(cx));

        locks(cx);
        lock.in_window(cx, |shell, window, cx| {
            shell
                .password_input
                .update(cx, |input, cx| input.set_value("pw", window, cx));
            shell.submit_password(window, cx);
        });
        cx.run_until_parked();
        assert!(lock.is_open(cx), "sent before the disk has answered");
    }
}

/// "Enable Touch ID" needs the password again once the vault is open, so it is
/// kept while the key is derived. A lock in between takes it at once and does
/// not wait for the key.
#[gpui::test]
fn a_lock_drops_the_password_kept_for_touch_id(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("a_lock_drops_the_password_kept_for_touch_id") {
        return;
    }
    app(cx);
    let lock = lock(cx, TouchId::NotSetUp, true);
    let kept = |cx: &mut TestAppContext| {
        lock.in_window(cx, |shell, _, _| shell.password_to_enroll.is_some())
    };
    for locked_meanwhile in [true, false] {
        lock.state.update(cx, |state, cx| {
            state.request_password(lock.path.clone(), cx);
            state.set_pending_biometric_enrollment(true, cx);
        });
        cx.run_until_parked();
        lock.in_window(cx, |shell, window, cx| {
            shell
                .password_input
                .update(cx, |input, cx| input.set_value("pw", window, cx));
            shell.submit_password(window, cx);
        });
        assert!(kept(cx), "the test needs the vault still opening");
        if locked_meanwhile {
            cx.update(|cx| lock_service::lock_all(LockReason::Session, cx));
            assert!(!kept(cx), "the password outlived the lock");
            // One that a later attempt keeps is not this one's to take.
            lock.in_window(cx, |shell, _, _| {
                shell.password_to_enroll = Some((u64::MAX, Zeroizing::new("pw".into())));
            });
        }
        cx.run_until_parked();
        assert_eq!(kept(cx), locked_meanwhile);
        assert_eq!(lock.is_open(cx), !locked_meanwhile);
        assert_eq!(lock.store.entry_count(), usize::from(!locked_meanwhile));
    }
}

/// Nothing is made up in a master password: one with a line break in the
/// middle is not taken, what stood there stays, and the screen says why, in
/// sight and for VoiceOver.
#[gpui::test]
fn a_pasted_password_of_two_lines_is_not_taken(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    let paste = |cx: &mut TestAppContext, text: &str| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.to_owned()));
        cx.simulate_keystrokes(lock.handle(), "cmd-v");
        cx.run_until_parked();
    };
    // The hint at the field, which VoiceOver reads out by itself.
    let hint = |cx: &mut TestAppContext| {
        let hint = lock.in_window(cx, |shell, _, cx| {
            SecretInput::turned_away(&shell.password_input, Secret::Password, cx)
        });
        announced::heard();
        heard::again(&mut lock.view(cx));
        let read_out = announced::heard();
        if let Some(hint) = &hint {
            assert!(read_out.iter().any(|(said, _)| **said == **hint));
        }
        hint
    };
    let lines = Some(crate::tr!("common.pasted.lines"));
    assert!(lock.password_has_focus(cx));
    cx.simulate_input(lock.handle(), "before");
    let height = |cx: &mut TestAppContext| lock.bounds(cx, "fp-capsule-field").map(|at| at.top());
    let stood = height(cx);
    paste(cx, "one\r\ntwo");
    assert_eq!(lock.typed(cx), "before".len());
    assert_eq!(hint(cx), lines);
    assert_eq!(height(cx), stood, "the field stays where it is");
    cx.simulate_input(lock.handle(), "x");
    assert_eq!(hint(cx), None);

    paste(cx, "one\ttwo");
    assert_eq!(lock.typed(cx), "beforex".len());
    assert_eq!(hint(cx), Some(crate::tr!("common.pasted.too_much")));
    cx.simulate_keystrokes(lock.handle(), "cmd-a");
    paste(cx, "pw\r\n");
    assert_eq!(lock.typed(cx), "pw".len());

    paste(cx, "one\ntwo");
    assert_eq!(hint(cx), lines);
    cx.update(|cx| lock_service::lock_all(LockReason::Session, cx));
    cx.run_until_parked();
    assert_eq!(lock.typed(cx), 0);
    assert_eq!(hint(cx), None);
}

/// Behind the lock screen is the window of the app, and a key that finds
/// nothing to do in the field does nothing there.
#[gpui::test]
fn a_key_with_nothing_to_do_in_the_password_does_nothing(cx: &mut TestAppContext) {
    app(cx);
    let lock = lock(cx, TouchId::NoSensor, true);
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("from elsewhere".into()));
    let before = lock.stage(cx);
    for key in ["cmd-c", "cmd-x", "cmd-z", "cmd-shift-z"] {
        cx.simulate_keystrokes(lock.handle(), key);
        cx.run_until_parked();
        let clipboard = cx.read_from_clipboard().and_then(|item| item.text());
        assert!(clipboard.as_deref() == Some("from elsewhere"), "{key}");
        assert!(lock.password_has_focus(cx), "{key}");
        assert_eq!(lock.stage(cx), before, "{key}");
    }
}
