//! The panel as the app opens it: the main window over a test vault, then the
//! panel as a second window, driven by its keys and actions.

mod action_list;
mod after_a_copy;
pub(crate) mod apps;
mod copying;
mod presses;
mod question;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use ::keepass::db::{Database, EntryId, EntryMut, GroupMut, fields};
use gpui::accesskit::Live;
use gpui::{
    AnyWindowHandle, Entity, RenderOnce, Role, SharedString, TestAppContext, WeakEntity,
    WindowBackgroundAppearance, WindowKind,
};

use super::parts::{action_bar, rows_of, search_group};
use super::*;
use crate::app::actions::{
    self, ClosePanel, MinimizeWindow, PanelMoveDown, PanelMoveUp, PanelSelect,
};
use crate::app::registry::CommandId;
use crate::app::services::activity;
use crate::app::services::clipboard::ClipboardService;
use crate::app::services::settings::{SettingsStore, change_in_memory};
use crate::app::settings::TextSize;
use crate::app::{LibrarySelection, VaultStatus};
use crate::clipboard::{AccessBehavior, fake::FakePasteboard};
use crate::keepass::repository::snapshot_from_database;
use crate::keepass::{FAVORITE_TAG, VaultDocument};
use crate::platform::key_repeat;
use crate::platform::minimized;
use crate::tr;
use crate::ui::ds::components::announced::heard;
use crate::ui::ds::components::fitted_text::tests::drawn_texts;
use crate::ui::ds::components::{
    BarNotice, BarStatus, CopyThread, SearchGroup, ThreadState, probe,
};
use crate::ui::vm::panel::{BarModel, BarNote, PanelVm, PressedBy};
use crate::ui::windows::main::tests::{unsaved, window_says};

/// The vault the tests open. Its folder does not exist, so nothing is ever
/// written there.
const VAULT: &str = "/nonexistent/ferrispass-panel-tests/team-beratung.kdbx";

thread_local! {
    static LAUNCHES: RefCell<Vec<(String, bool)>> = const { RefCell::new(Vec::new()) };
}

/// Called instead of starting SAP GUI, with the entry and whether a password
/// came along.
pub(super) fn note_launch(entry_id: String, with_password: bool) {
    LAUNCHES.with(|launches| launches.borrow_mut().push((entry_id, with_password)));
}

pub(crate) fn launches() -> Vec<(String, bool)> {
    LAUNCHES.with(|launches| launches.borrow().clone())
}

/// An entry of the test vault.
#[derive(Clone, Default)]
pub(crate) struct Fixture {
    title: &'static str,
    user: &'static str,
    password: &'static str,
    url: &'static str,
    folders: &'static [&'static str],
    starred: bool,
    fields: Vec<(&'static str, &'static str)>,
    notes: &'static str,
    protected: Vec<(&'static str, &'static str)>,
}

pub(crate) fn entry(title: &'static str) -> Fixture {
    Fixture {
        title,
        ..Fixture::default()
    }
}

impl Fixture {
    fn user(self, user: &'static str) -> Self {
        Self { user, ..self }
    }

    fn password(self, password: &'static str) -> Self {
        Self { password, ..self }
    }

    fn url(self, url: &'static str) -> Self {
        Self { url, ..self }
    }

    /// The folders the entry is in, the outermost first.
    fn in_folder(self, folders: &'static [&'static str]) -> Self {
        Self { folders, ..self }
    }

    pub(crate) fn starred(self) -> Self {
        Self {
            starred: true,
            ..self
        }
    }

    fn field(mut self, key: &'static str, value: &'static str) -> Self {
        self.fields.push((key, value));
        self
    }

    fn notes(self, notes: &'static str) -> Self {
        Self { notes, ..self }
    }

    fn protected(mut self, key: &'static str, value: &'static str) -> Self {
        self.protected.push((key, value));
        self
    }
}

fn document(entries: &[Fixture]) -> VaultDocument {
    let mut database = Database::new();
    {
        let mut root = database.root_mut();
        for fixture in entries {
            add(&mut root, fixture.folders, fixture);
        }
    }
    let snapshot = snapshot_from_database(&database);
    VaultDocument::new(database, snapshot, "pw".to_string(), None)
}

/// Adds the entry in `folders` under `group`.
fn add(group: &mut GroupMut<'_>, folders: &[&str], fixture: &Fixture) {
    if let [folder, inner @ ..] = folders {
        let mut group = group.add_group();
        group.name = (*folder).into();
        add(&mut group, inner, fixture);
        return;
    }
    let mut entry = group.add_entry();
    entry.set_unprotected(fields::TITLE, fixture.title);
    if !fixture.user.is_empty() {
        entry.set_unprotected(fields::USERNAME, fixture.user);
    }
    if !fixture.password.is_empty() {
        entry.set_protected(fields::PASSWORD, fixture.password);
    }
    if !fixture.url.is_empty() {
        entry.set_unprotected(fields::URL, fixture.url);
    }
    for (key, value) in &fixture.fields {
        entry.set_unprotected(*key, *value);
    }
    if !fixture.notes.is_empty() {
        entry.set_unprotected(fields::NOTES, fixture.notes);
    }
    for (key, value) in &fixture.protected {
        entry.set_protected(*key, *value);
    }
    if fixture.starred {
        entry.tags.push(FAVORITE_TAG.to_string());
    }
}

/// The app with its main window open on a vault holding `entries`.
pub(crate) struct Harness {
    pub(crate) state: Entity<AppState>,
    pub(crate) main: AnyWindowHandle,
    pasteboard: FakePasteboard,
}

pub(crate) fn open_app(cx: &mut TestAppContext, entries: &[Fixture]) -> Harness {
    open_app_at(cx, VAULT, entries)
}

/// The same, with the vault at `path`, whose folder must not exist.
fn open_app_at(cx: &mut TestAppContext, path: &str, entries: &[Fixture]) -> Harness {
    let (state, pasteboard) = start_app(cx, path, entries);
    cx.update(|cx| crate::app::open_main_window_for_test(cx, state.clone()));
    cx.run_until_parked();
    let main = cx
        .update(|cx| actions::main_window(cx))
        .expect("the main window");
    Harness {
        state,
        main,
        pasteboard,
    }
}

/// The app with an open vault and without a main window: none was opened.
pub(crate) fn open_app_without_a_window(
    cx: &mut TestAppContext,
    entries: &[Fixture],
) -> (Entity<AppState>, FakePasteboard) {
    let (state, pasteboard) = start_app(cx, VAULT, entries);
    cx.update(|cx| crate::app::share_state_for_test(cx, state.clone()));
    (state, pasteboard)
}

fn start_app(
    cx: &mut TestAppContext,
    path: &str,
    entries: &[Fixture],
) -> (Entity<AppState>, FakePasteboard) {
    crate::autotype::hotkey::fake::reset();
    crate::platform::activation::fake::reset();
    crate::platform::status_item::fake::reset();
    apps::reset();
    LAUNCHES.with(|launches| launches.borrow_mut().clear());
    let pasteboard = FakePasteboard::new(AccessBehavior::Default);
    cx.update(|cx| {
        gpui_component::init(cx);
        actions::init(cx);
        ClipboardService::install_for_test(cx, Box::new(pasteboard.clone()));
    });
    let state = cx.new(|_| {
        let mut state = AppState::default();
        state.open_for_test(PathBuf::from(path), document(entries));
        state
    });
    (state, pasteboard)
}

impl Harness {
    /// Whether the main window has a form open.
    pub(crate) fn is_editing(&self, cx: &mut TestAppContext) -> bool {
        unsaved::view(cx).read_with(cx, |view, _| view.is_editing())
    }

    /// The id of the entry titled `title`.
    pub(crate) fn id(&self, cx: &mut TestAppContext, title: &str) -> String {
        self.state.read_with(cx, |state, _| {
            state
                .open_vault()
                .expect("an open vault")
                .snapshot()
                .live_entries()
                .into_iter()
                .find(|entry| entry.title == title)
                .map(|entry| entry.id.clone())
                .unwrap_or_else(|| panic!("no entry titled {title}"))
        })
    }

    /// Opens the panel as the shortcut does and returns its window.
    pub(crate) fn open_panel(&self, cx: &mut TestAppContext) -> AnyWindowHandle {
        cx.update(open);
        cx.run_until_parked();
        panel_window(cx).expect("the panel opened")
    }

    /// Opens `entries` as the vault at `path` in the place of the open one.
    fn put(&self, cx: &mut TestAppContext, path: &str, entries: &[Fixture]) {
        self.put_document(cx, path, document(entries));
    }

    fn put_document(&self, cx: &mut TestAppContext, path: &str, document: VaultDocument) {
        self.state.update(cx, |state, cx| {
            state.open_for_test(PathBuf::from(path), document);
            cx.notify();
        });
        cx.run_until_parked();
    }

    /// Changes the entry titled `title` where it is, as a sync does: every
    /// entry keeps its id.
    fn change(&self, cx: &mut TestAppContext, title: &str, change: impl FnOnce(&mut EntryMut<'_>)) {
        let id = uuid::Uuid::parse_str(&self.id(cx, title)).expect("an entry's id");
        let mut database = self.database(cx);
        change(
            &mut database
                .entry_mut(EntryId::from_uuid(id))
                .expect("the entry"),
        );
        self.put_database(cx, VAULT, database);
    }

    /// What is in the open vault.
    fn database(&self, cx: &mut TestAppContext) -> Database {
        self.state.read_with(cx, |state, _| {
            let VaultStatus::Open { document, .. } = state.vault_status() else {
                panic!("an open vault");
            };
            document.database().clone()
        })
    }

    /// Opens a vault that was open before: its entries have the ids they had,
    /// while [`Self::put`] makes new ones.
    fn put_database(&self, cx: &mut TestAppContext, path: &str, database: Database) {
        let snapshot = snapshot_from_database(&database);
        let document = VaultDocument::new(database, snapshot, "pw".to_string(), None);
        self.put_document(cx, path, document);
    }

    fn vm(&self, cx: &mut TestAppContext) -> Entity<PanelVm> {
        cx.update(|cx| for_test(cx).1).expect("the panel's model")
    }

    fn query(&self, cx: &mut TestAppContext) -> String {
        self.vm(cx).read_with(cx, |vm, _| vm.query().to_string())
    }

    fn titles(&self, cx: &mut TestAppContext) -> Vec<String> {
        let ids: Vec<String> = self.vm(cx).read_with(cx, |vm, _| {
            vm.results()
                .iter()
                .map(|hit| hit.entry_id.clone())
                .collect()
        });
        self.state.read_with(cx, |state, _| {
            let vault = state.open_vault().expect("an open vault");
            ids.iter()
                .map(|id| {
                    vault
                        .snapshot()
                        .find_entry(id)
                        .map(|entry| entry.title.clone())
                        .unwrap_or_default()
                })
                .collect()
        })
    }

    fn selected_title(&self, cx: &mut TestAppContext) -> Option<String> {
        let index = self.vm(cx).read_with(cx, |vm, _| vm.selection().index())?;
        self.titles(cx).get(index).cloned()
    }

    /// What the clipboard service wrote, and how often.
    fn copied(&self) -> (usize, Option<String>) {
        let ledger = self.pasteboard.ledger();
        (ledger.writes, ledger.text.clone())
    }

    fn vault_is_open(&self, cx: &mut TestAppContext) -> bool {
        self.state.read_with(cx, |state, _| {
            matches!(state.vault_status(), VaultStatus::Open { .. })
        })
    }

    /// The entries the main window lists as recently used.
    fn recently_used(&self, cx: &mut TestAppContext) -> Vec<String> {
        self.state.read_with(cx, |state, _| {
            let vault = state.open_vault().expect("open");
            let used = vault.entries_in(&LibrarySelection::RecentlyUsed, "");
            used.iter().map(|entry| entry.title.clone()).collect()
        })
    }

    /// The entry on the page of the main window.
    fn main_shows(&self, cx: &mut TestAppContext) -> Option<String> {
        let title = unsaved::view(cx).read_with(cx, |view, _| view.shown_title());
        title.map(|title| title.to_string())
    }

    /// Shows an entry in the main window, as a click on its row does.
    fn show_in_main(&self, cx: &mut TestAppContext, title: &str) {
        let id = self.id(cx, title);
        self.state
            .update(cx, |state, cx| assert!(state.show_entry(&id, cx)));
        cx.run_until_parked();
        assert_eq!(self.main_shows(cx).as_deref(), Some(title));
    }
}

fn panel_window(cx: &mut TestAppContext) -> Option<AnyWindowHandle> {
    cx.update(|cx| for_test(cx).0)
}

pub(crate) fn panel_is_open(cx: &mut TestAppContext) -> bool {
    cx.update(|cx| is_open(cx))
}

/// Makes `window` the key window, as clicking it or opening it with focus
/// does on macOS.
fn activate(cx: &mut TestAppContext, window: AnyWindowHandle) {
    window
        .update(cx, |_, window, _| window.activate_window())
        .expect("a window to activate");
    cx.run_until_parked();
}

fn type_into(cx: &mut TestAppContext, panel: AnyWindowHandle, text: &str) {
    cx.simulate_input(panel, text);
    cx.run_until_parked();
}

/// The keys that count only once the selected row, or for Return the results,
/// have been on screen for a moment.
const KEYS_THAT_WAIT: [&str; 4] = ["enter", "cmd-c", "cmd-shift-c", "alt-cmd-c"];

/// Presses `keystrokes` in the panel, one after the other, as someone who
/// looks first: before Return and before a copy the clock moves on by the
/// moment these keys need. `keys_at_once` leaves that out.
pub(crate) fn keys(cx: &mut TestAppContext, panel: AnyWindowHandle, keystrokes: &str) {
    for keystroke in keystrokes.split(' ') {
        if KEYS_THAT_WAIT.contains(&keystroke) {
            look(cx, panel);
        }
        keys_at_once(cx, panel, keystroke);
    }
}

/// Lets that moment pass in a panel that has the keyboard, as it does for
/// someone who is about to press a key in it. Without the keyboard the panel
/// would close by itself after a second.
fn look(cx: &mut TestAppContext, panel: AnyWindowHandle) {
    activate(cx, panel);
    settle(cx);
}

/// Presses `keystrokes` in the panel without waiting for anything, and lets
/// go of each key before the next one.
fn keys_at_once(cx: &mut TestAppContext, panel: AnyWindowHandle, keystrokes: &str) {
    for keystroke in keystrokes.split(' ') {
        cx.simulate_keystrokes(panel, keystroke);
        let_go(cx, panel, keystroke);
    }
    cx.run_until_parked();
}

/// Empties the search for another one in the same panel. After a copy Escape
/// would close it.
fn empty_the_search(cx: &mut TestAppContext, panel: AnyWindowHandle) {
    keys_at_once(cx, panel, "cmd-a backspace");
}

/// Lets go of the key `keystroke`. A key that closed the panel goes up in
/// another window, as it does on the Mac.
pub(crate) fn let_go(cx: &mut TestAppContext, panel: AnyWindowHandle, keystroke: &str) {
    let keystroke =
        gpui::Keystroke::parse_with_os(keystroke, gpui::OperatingSystem::Mac).expect("a key");
    let up = gpui::PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke });
    let _ = panel.update(cx, |_, window, cx| window.dispatch_event(up, cx));
    cx.run_until_parked();
}

/// What macOS sends `times` over while the key `keystroke` stays down.
fn hold(cx: &mut TestAppContext, panel: AnyWindowHandle, keystroke: &str, times: usize) {
    let keystroke =
        gpui::Keystroke::parse_with_os(keystroke, gpui::OperatingSystem::Mac).expect("a key");
    key_repeat::fake::set_held(true);
    for _ in 0..times {
        cx.executor().advance_clock(Duration::from_millis(90));
        let repeat = gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: true,
            prefer_character_input: false,
        });
        let _ = panel.update(cx, |_, window, cx| window.dispatch_event(repeat, cx));
        cx.run_until_parked();
    }
    key_repeat::fake::set_held(false);
}

/// Lets the moment pass that a row has to be in view, written out rather
/// than read from the constant.
fn settle(cx: &mut TestAppContext) {
    cx.executor().advance_clock(Duration::from_millis(300));
    cx.run_until_parked();
}

/// Open address for the selected entry, as its row in the action list runs it. Return
/// opens a website only where there is one, so the tests of a refused
/// address come this way.
fn open_address(cx: &mut TestAppContext, panel: AnyWindowHandle) {
    let view = cx.update(|cx| view_for_test(cx)).expect("the view");
    panel
        .update(cx, |_, window, cx| {
            view.update(cx, |view, cx| {
                view.run_row(CommandId::ENTRY_OPEN_URL, PressedBy::Return, window, cx);
            });
        })
        .expect("the panel");
    cx.run_until_parked();
}

/// A vault with two SAP systems, NHQ 100 and NHP 100, both signing in to
/// client 100 as N.WEISS through SAP GUI, a favorite web login, a remote
/// access entry and a web login of their own.
fn sample() -> Vec<Fixture> {
    vec![
        entry("NHQ 100")
            .user("N.WEISS")
            .password("sp-nhq")
            .field("SAP_HOST", "nhq.example")
            .field("SAP_INSTANCE", "00")
            .field("SAP_CLIENT", "100"),
        entry("NHP 100")
            .user("N.WEISS")
            .password("sp-nhp")
            .field("SAP_HOST", "nhp.example")
            .field("SAP_INSTANCE", "00")
            .field("SAP_CLIENT", "100"),
        entry("Salesforce")
            .user("nora@example.com")
            .password("sp-sales")
            .url("https://login.salesforce.com")
            .starred(),
        entry("Nordhafen VPN").user("nweiss").password("sp-vpn"),
        entry("Webmail")
            .user("nora")
            .password("sp-mail")
            .url("mail.example.com/login"),
    ]
}

/// What the bar says now, as the panel draws it.
fn bar(cx: &mut TestAppContext) -> BarModel {
    cx.update(|cx| match (view_for_test(cx), for_test(cx).0) {
        (Some(view), Some(panel)) => panel
            .update(cx, |_, window, cx| view.read(cx).bar_for_test(window, cx))
            .expect("the panel"),
        _ => {
            let vm = for_test(cx).1.expect("the model");
            vm.read(cx).bar(Default::default())
        }
    })
}

/// What the bar says Return does.
fn words(cx: &mut TestAppContext) -> Option<SharedString> {
    bar(cx).action.map(|(_, words)| words)
}

/// The bar's short state, without the seconds.
fn status(cx: &mut TestAppContext) -> Option<SharedString> {
    bar(cx).status.map(|status| match status {
        BarStatus::Done(text) | BarStatus::Note(text) | BarStatus::Mind(text) => text,
        BarStatus::Copied { copied, .. } => copied,
    })
}

/// What the bar asks before something is done to a production system, in the
/// place of what Return does, and what it asks about.
fn asked(cx: &mut TestAppContext) -> Option<(SharedString, SharedString)> {
    let bar = bar(cx);
    match bar.notice {
        Some(BarNotice::Asks {
            question, about, ..
        }) => {
            assert_eq!(bar.action, None, "the bar promises something else too");
            Some((question, about))
        }
        _ => None,
    }
}

/// The question alone.
fn question(cx: &mut TestAppContext) -> Option<SharedString> {
    asked(cx).map(|(question, _)| question)
}

/// The question before Return signs in.
fn sign_in_question() -> Option<SharedString> {
    Some(tr!("quick.question.sign_in", keys = "\u{23ce}"))
}

/// The command Return runs now.
fn main_action(cx: &mut TestAppContext) -> Option<CommandId> {
    let vm = cx.update(|cx| for_test(cx).1).expect("the model");
    vm.read_with(cx, |vm, _| vm.main_action())
}

/// The commands the action list would offer for what is selected.
fn offered(vm: &PanelVm) -> Vec<CommandId> {
    let mut vm = vm.clone();
    vm.close_actions();
    vm.toggle_actions();
    let rows = vm.actions().map(|actions| actions.rows().to_vec());
    let rows = rows.unwrap_or_default();
    rows.into_iter().map(|row| row.command).collect()
}

/// The search over the results of `model`, as the panel builds it with
/// nothing on the clipboard.
fn group_of(model: &PanelVm, window: &mut Window, cx: &mut App) -> SearchGroup {
    let input = cx.new(|cx| gpui_component::input::InputState::new(window, cx));
    let vault = model.vault_name().cloned().unwrap_or_default();
    search_group(
        model,
        &input,
        &vault,
        &model.bar(Default::default()),
        CopyThread::new("thread", ThreadState::Idle),
        &WeakEntity::new_invalid(),
        cx.ds().colors.bg_surface.hsla,
    )
}

// ------------------------------------------------------------- the window --

#[gpui::test]
fn the_panel_opens_as_a_popup_that_takes_focus(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    let options = cx.update(|cx| window_options(cx));
    assert_eq!(options.kind, WindowKind::PopUp, "a non-activating panel");
    assert!(options.focus, "it takes the keyboard");
    assert!(!options.show, "`activation::show_panel` shows it");
    assert!(!options.is_movable);
    assert!(!options.is_resizable);
    // Without these two macOS would not draw the window's corners, its
    // hairline and its shadow.
    assert!(options.titlebar.is_none());
    assert_eq!(
        options.window_background,
        WindowBackgroundAppearance::Opaque
    );
    let display = gpui::Bounds {
        origin: gpui::point(px(0.), px(0.)),
        size: size(px(1512.), px(982.)),
    };
    let panel = panel_size(TEXT_SIZE_STANDARD);
    assert_eq!(panel, size(px(720.), px(468.)));
    let bounds = panel_bounds(display, panel);
    assert_eq!(bounds.size, panel);
    assert_eq!(bounds.origin.x, px((1512. - 720.) / 2.));
    assert!(
        bounds.origin.y < px(982. / 3.),
        "the panel starts in the upper third"
    );
    let small = gpui::Bounds {
        origin: gpui::point(px(100.), px(50.)),
        size: size(px(600.), px(400.)),
    };
    let bounds = panel_bounds(small, panel);
    assert_eq!(bounds.size, size(px(600.), px(400.)), "never larger");
    assert_eq!(bounds.origin, gpui::point(px(100.), px(50.)));

    // The display without the menu bar and the Dock: the panel cannot be
    // moved out from behind them.
    let code = source_of("src/ui/windows/panel/mod.rs");
    let options = squeezed(function(&code, "fn window_options("));
    assert!(options.contains("panel_bounds(display.visible_bounds(),"));

    // Large text makes the panel larger by as much, and no display makes it
    // start between two points: AppKit would move it.
    let large = crate::ui::ds::text_size_points(TextSize::Large);
    let grown = large / TEXT_SIZE_STANDARD;
    assert!(grown > 1.1, "large text is larger");
    let panel = panel_size(large);
    assert!((f32::from(panel.width) - 720. * grown).abs() <= 0.5);
    assert!((f32::from(panel.height) - 468. * grown).abs() <= 0.5);
    for text_size in [TEXT_SIZE_STANDARD, large] {
        for (x, y, width, height) in [
            (0., 0., 1470., 956.),
            (-1920., 113., 1919., 1079.),
            (1512., -300., 1365., 767.),
            (0., 0., 1024.5, 640.25),
        ] {
            let display = gpui::Bounds {
                origin: gpui::point(px(x), px(y)),
                size: size(px(width), px(height)),
            };
            let bounds = panel_bounds(display, panel_size(text_size));
            assert_eq!(bounds.origin, bounds.origin.map(|at| at.floor()));
            assert!(bounds.origin.x >= display.origin.x && bounds.origin.y >= display.origin.y);
            assert!(bounds.right() <= display.right() && bounds.bottom() <= display.bottom());
        }
    }

    // Opened, the panel is a window of its own with the search field
    // focused, and the main window is the one it was.
    let panel = app.open_panel(cx);
    assert_ne!(panel, app.main);
    type_into(cx, panel, "nh");
    assert_eq!(app.query(cx), "nh", "what is typed reaches the search");
    assert_eq!(cx.update(|cx| actions::main_window(cx)), Some(app.main));
}

/// The window is one opaque surface up to its edges, whatever it shows:
/// macOS cuts its corners. So no file of the panel rounds anything itself;
/// the design system's parts bring their own corners.
#[test]
fn the_panel_fills_its_window_and_rounds_nothing() {
    let mut root = 0;
    let sources = panel_sources().into_iter();
    for (file, code) in sources.filter(|(file, _)| file.contains("windows/panel")) {
        for (at, line) in code.lines().enumerate() {
            assert!(!line.contains("rounded"), "{file}:{}: {line}", at + 1);
            assert!(!line.contains("unsafe"), "{file}:{}: {line}", at + 1);
            root += line.matches(".bg(colors.bg_surface.hsla)").count();
        }
    }
    assert_eq!(root, 1, "the surface of the window, in one place");
    assert_eq!(crate::ui::ds::tokens::LIGHT.bg_surface.hsla.a, 1.);
    assert_eq!(crate::ui::ds::tokens::DARK.bg_surface.hsla.a, 1.);
}

#[gpui::test]
fn the_quick_access_shortcut_toggles_the_panel(cx: &mut TestAppContext) {
    let _app = open_app(cx, &sample());
    cx.update(toggle);
    cx.run_until_parked();
    assert!(panel_is_open(cx));
    cx.update(toggle);
    cx.run_until_parked();
    assert!(!panel_is_open(cx));
    assert!(panel_window(cx).is_none());
}

#[gpui::test]
fn clicking_elsewhere_closes_the_panel(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    let panel = app.open_panel(cx);
    activate(cx, panel);
    assert!(panel_is_open(cx), "taking the keyboard keeps it open");
    activate(cx, app.main);
    assert!(!panel_is_open(cx), "losing the keyboard closes it");
    assert!(app.vault_is_open(cx));
}

// ------------------------------------------------------ search and list --

#[gpui::test]
fn typing_ranks_the_open_vault(cx: &mut TestAppContext) {
    let mut entries = sample();
    entries.push(entry("NHD 100 old").password("sp-old"));
    let app = open_app(cx, &entries);
    let nhp = app.id(cx, "NHP 100");
    app.state.update(cx, |state, _| state.mark_entry_used(&nhp));
    let panel = app.open_panel(cx);
    type_into(cx, panel, "nh");
    // The recently used NHP 100 first, then the other matches by their text.
    let titles = app.titles(cx);
    assert_eq!(titles.first().map(String::as_str), Some("NHP 100"));
    assert!(titles.contains(&"NHQ 100".to_string()));
    assert!(titles.contains(&"NHD 100 old".to_string()));
    assert!(!titles.contains(&"Salesforce".to_string()));
    let expected: Vec<String> = app.state.read_with(cx, |state, _| {
        state
            .ranked_for_panel("nh", 9)
            .into_iter()
            .map(|(entry, _)| entry.title.clone())
            .collect()
    });
    assert_eq!(titles, expected, "the order of the search everywhere else");

    // An exact identifier comes first, whatever was used.
    type_into(cx, panel, "q 100");
    assert_eq!(app.titles(cx).first().map(String::as_str), Some("NHQ 100"));
}

#[gpui::test]
fn the_panel_lists_at_most_nine_rows(cx: &mut TestAppContext) {
    let titles = [
        "Server 01",
        "Server 02",
        "Server 03",
        "Server 04",
        "Server 05",
        "Server 06",
        "Server 07",
        "Server 08",
        "Server 09",
        "Server 10",
        "Server 11",
    ];
    let entries: Vec<Fixture> = titles.iter().map(|title| entry(title)).collect();
    let app = open_app(cx, &entries);
    let panel = app.open_panel(cx);
    assert_eq!(app.titles(cx).len(), 9, "an empty search lists nine");
    type_into(cx, panel, "server");
    assert_eq!(app.titles(cx).len(), 9, "a search lists nine");
}

#[gpui::test]
fn every_new_query_selects_the_first_row_and_late_results_do_not_move_it(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    let panel = app.open_panel(cx);
    type_into(cx, panel, "n");
    let first = app.titles(cx)[0].clone();
    assert_eq!(app.selected_title(cx), Some(first));
    keys(cx, panel, "down");
    let picked = app.selected_title(cx).expect("a selection");
    assert_eq!(picked, app.titles(cx)[1]);

    // Results that change under the same query, as after a sync: the
    // picked entry stays selected.
    let picked_id = app.id(cx, &picked);
    app.state.update(cx, |state, cx| {
        state.mark_entry_used(&picked_id);
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(app.selected_title(cx), Some(picked.clone()));
    assert!(app.vm(cx).read_with(cx, |vm, _| vm.is_explicit()));

    // A new query starts on its first row again, and nothing is picked.
    type_into(cx, panel, "h");
    assert_eq!(app.selected_title(cx), Some(app.titles(cx)[0].clone()));
    assert!(!app.vm(cx).read_with(cx, |vm, _| vm.is_explicit()));
}

#[gpui::test]
fn up_and_down_never_wrap_and_cmd_numbers_select(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    let panel = app.open_panel(cx);
    type_into(cx, panel, "nh");
    let count = app.titles(cx).len();
    assert!((2..9).contains(&count), "{count} rows");
    let last = count - 1;
    let index = |cx: &mut TestAppContext| app.vm(cx).read_with(cx, |vm, _| vm.selection().index());

    cx.dispatch_action(panel, PanelMoveUp);
    cx.run_until_parked();
    assert_eq!(index(cx), Some(0), "up on the first row stays there");
    for _ in 0..count + 2 {
        cx.dispatch_action(panel, PanelMoveDown);
    }
    cx.run_until_parked();
    assert_eq!(index(cx), Some(last), "down on the last row stays there");
    cx.dispatch_action(panel, PanelSelect { number: 1 });
    cx.run_until_parked();
    assert_eq!(index(cx), Some(0));
    cx.dispatch_action(panel, PanelSelect { number: 2 });
    cx.run_until_parked();
    assert_eq!(index(cx), Some(1));
    cx.dispatch_action(panel, PanelSelect { number: 9 });
    cx.run_until_parked();
    assert_eq!(index(cx), Some(1), "a number past the list changes nothing");
    cx.dispatch_action(panel, PanelMoveUp);
    cx.dispatch_action(panel, PanelMoveUp);
    cx.run_until_parked();
    assert_eq!(index(cx), Some(0), "up on the first row stays there");
}

/// The GPUI Kit's search field keeps the arrow keys and Cmd+C to itself
/// unless the panel binds them in `Panel > Input`. The field has the focus,
/// as it always does in the panel.
#[gpui::test]
fn arrow_keys_and_cmd_c_reach_the_panel_while_the_search_field_is_focused(cx: &mut TestAppContext) {
    let app = open_app(
        cx,
        &[
            entry("NHQ 100").user("first").password("sp-1"),
            entry("NHQ 200").user("second").password("sp-2"),
        ],
    );
    let panel = app.open_panel(cx);
    type_into(cx, panel, "nh");
    let titles = app.titles(cx);
    assert_eq!(app.selected_title(cx), Some(titles[0].clone()));

    keys(cx, panel, "down");
    assert_eq!(
        app.selected_title(cx),
        Some(titles[1].clone()),
        "down moved"
    );
    keys(cx, panel, "up");
    assert_eq!(app.selected_title(cx), Some(titles[0].clone()), "up moved");
    keys(cx, panel, "cmd-2");
    assert_eq!(
        app.selected_title(cx),
        Some(titles[1].clone()),
        "cmd-2 picked"
    );

    let (user, password) = match titles[1].as_str() {
        "NHQ 100" => ("first", "sp-1"),
        _ => ("second", "sp-2"),
    };
    keys(cx, panel, "cmd-c");
    assert_eq!(
        app.copied(),
        (1, Some(user.to_string())),
        "cmd-c copied the selected entry's user name, once"
    );
    keys(cx, panel, "cmd-shift-c");
    assert_eq!(
        app.copied(),
        (2, Some(password.to_string())),
        "shift-cmd-c copied its password"
    );
    assert_eq!(app.query(cx), "nh", "the search is untouched");
}

#[gpui::test]
fn panel_actions_use_the_panel_selection_not_the_main_windows(cx: &mut TestAppContext) {
    let app = open_app(
        cx,
        &[
            entry("Alpha").user("main-user").password("sp-main-A"),
            entry("Bravo").user("panel-user").password("sp-panel-B"),
        ],
    );
    app.show_in_main(cx, "Alpha");

    let panel = app.open_panel(cx);
    type_into(cx, panel, "bravo");
    assert_eq!(app.selected_title(cx).as_deref(), Some("Bravo"));
    keys(cx, panel, "cmd-shift-c");
    assert_eq!(app.copied(), (1, Some("sp-panel-B".to_string())));
    assert_eq!(
        app.main_shows(cx).as_deref(),
        Some("Alpha"),
        "the main window's selection moved"
    );
    assert_eq!(app.recently_used(cx), ["Bravo"], "Bravo counts as used");

    keys(cx, panel, "cmd-c");
    assert_eq!(app.copied(), (2, Some("panel-user".to_string())));

    keys(cx, panel, "cmd-o");
    assert!(!panel_is_open(cx), "show in FerrisPass closes the panel");
    assert_eq!(
        app.main_shows(cx).as_deref(),
        Some("Bravo"),
        "the main window shows the panel's entry"
    );
    assert_eq!(app.recently_used(cx), ["Bravo"], "Alpha was not touched");
}

/// The key counts for the entry that was in the panel when it was pressed. If
/// that one is gone by then, or the vault is locked, the main window comes as
/// it is, and nothing is shown later that somebody asked for now.
#[gpui::test]
fn an_entry_that_is_gone_or_locked_away_is_not_shown(cx: &mut TestAppContext) {
    let entries = [
        entry("Alpha").user("nora").password("sp-main-A"),
        entry("Bravo").user("nora").password("sp-panel-B"),
    ];
    let app = open_app(cx, &entries);
    type Change<'a> = &'a dyn Fn(&mut AppState, &mut gpui::Context<AppState>);
    let show_after = |cx: &mut TestAppContext, change: Change| {
        app.show_in_main(cx, "Alpha");
        let panel = app.open_panel(cx);
        type_into(cx, panel, "bravo");
        assert_eq!(app.selected_title(cx).as_deref(), Some("Bravo"));
        // Both in one go: the panel has not heard of the change yet.
        cx.update(|cx| {
            app.state.update(cx, |state, cx| change(state, cx));
            let key =
                gpui::Keystroke::parse_with_os("cmd-o", gpui::OperatingSystem::Mac).expect("a key");
            let taken = panel.update(cx, |_, window, cx| window.dispatch_keystroke(key, cx));
            assert!(taken.expect("the panel"));
        });
        cx.run_until_parked();
        assert!(!panel_is_open(cx));
    };

    show_after(cx, &|state, cx| {
        state.lock_for_test();
        cx.notify();
    });
    assert!(!app.vault_is_open(cx));
    app.state.update(cx, |state, cx| {
        state.open_for_test(PathBuf::from(VAULT), document(&entries));
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(app.main_shows(cx), None, "that was before the lock");

    let bravo = app.id(cx, "Bravo");
    show_after(cx, &|state, cx| {
        state.delete_entry_permanent(&bravo, cx).expect("deleted");
    });
    assert_eq!(app.main_shows(cx).as_deref(), Some("Alpha"));
}

// ---------------------------------------------------------- names and bar --

/// The row's name has the role in words, and at its end the row shows the
/// role as one word. The letters of a role stand in neither.
#[gpui::test]
fn a_row_is_named_after_the_pattern_and_never_by_the_letters_prd(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    let panel = app.open_panel(cx);
    type_into(cx, panel, "nhp 100");
    let vm = app.vm(cx);
    let hit = vm.read_with(cx, |vm, _| vm.results()[0].clone());
    assert!(hit.production);
    let name = hit.parts.accessible_name();
    let production = tr!("glossary.role.production_system");
    assert!(
        name.contains(production.as_ref()),
        "the role in words: {name}"
    );
    assert!(!name.contains("PRD"), "letters for the role: {name}");
    assert_eq!(
        name.to_string(),
        format!(
            "{} NHP 100, {production}, {} 100, N.WEISS, team-beratung",
            tr!("glossary.type.sap_system"),
            tr!("glossary.sap_client")
        )
    );
    assert_eq!(hit.role, Some(tr!("glossary.role_in_a_list.production")));
    assert!(
        apps::drawn(cx, panel, "fp-row-role"),
        "the row shows the word"
    );

    // The row's node takes that name.
    let model = vm.read_with(cx, |vm, _| vm.clone());
    let label = probe::in_frame(cx, move |window, cx| {
        let row = rows_of(&model).into_iter().next().expect("a row");
        let (_, node) = probe::node(RenderOnce::render(row, window, cx));
        node.label().map(str::to_string)
    });
    assert_eq!(label.as_deref(), Some(name.as_ref()));
}

#[gpui::test]
fn the_selected_row_carries_the_bars_text_and_the_empty_group_says_what_is_missing(
    cx: &mut TestAppContext,
) {
    let app = open_app(cx, &sample());
    let panel = app.open_panel(cx);
    type_into(cx, panel, "n");
    keys(cx, panel, "cmd-2");
    let vm = app.vm(cx);
    let model = vm.read_with(cx, |vm, _| vm.clone());
    let descriptions: Vec<Option<String>> = probe::in_frame(cx, move |window, cx| {
        rows_of(&model)
            .into_iter()
            .map(|row| {
                let (_, node) = probe::node(RenderOnce::render(row, window, cx));
                node.description().map(str::to_string)
            })
            .collect()
    });
    let text = action_bar(&bar(cx)).description_text();
    assert!(!text.is_empty());
    assert!(descriptions.len() >= 2);
    for (index, description) in descriptions.iter().enumerate() {
        if index == 1 {
            assert_eq!(
                description.as_deref(),
                Some(text.as_ref()),
                "the selected row"
            );
        } else {
            assert_eq!(description, &None, "row {index} is not selected");
        }
    }

    // No row: the group says what stands in the place of the rows.
    type_into(cx, panel, "zzz");
    vm.update(cx, |vm, _| vm.assume_parked_vaults(1));
    assert!(app.titles(cx).is_empty());
    let described = |cx: &mut TestAppContext| {
        let model = vm.read_with(cx, |vm, _| vm.clone());
        probe::in_frame(cx, move |window, cx| {
            let make = RefCell::new(vec![
                group_of(&model, window, cx),
                group_of(&model, window, cx),
            ]);
            let parts = SearchGroup::parts(
                || make.borrow_mut().pop().expect("a group for each read"),
                window,
                cx,
            );
            let group = parts
                .into_iter()
                .find(|part| part.name == "group")
                .expect("the group");
            group.node.description().map(str::to_string)
        })
    };
    let expected = format!(
        "{}. {}",
        tr!("quick.no_match.text", vault = "team-beratung"),
        tr!("quick.no_match.open_vault_only")
    );
    assert_eq!(described(cx).as_deref(), Some(expected.as_ref()));

    // What the bar says besides is not lost with the rows.
    vm.update(cx, |vm, _| vm.note(BarNote::CopiedText));
    let copied = tr!("quick.footer.copied.text");
    assert_eq!(described(cx), Some(format!("{expected} {copied}")));
}

/// A title, a user or a folder nobody can read says nothing: the row, the
/// preview and the bar have the words for an entry without a title and leave
/// the rest out. What of a name can turn the direction is not shown either.
#[gpui::test]
fn a_name_nobody_can_read_is_none(cx: &mut TestAppContext) {
    const UNSEEN: &str = "\u{202e}\u{200b}";
    let system = |title: &'static str, user: &'static str| {
        entry(title)
            .user(user)
            .password("pw")
            .field("SAP_SID", "NHQ")
            .field("SAP_CLIENT", "100")
            .field("SAP_HOST", "nhq.example")
            .field("SAP_INSTANCE", "00")
    };
    let app = open_app(
        cx,
        &[
            entry(UNSEEN)
                .user(UNSEEN)
                .password("pw")
                .url("https://alone.example")
                .in_folder(&[UNSEEN]),
            entry("")
                .user("nora")
                .url("https://pair.example")
                .in_folder(&[UNSEEN]),
            entry(UNSEEN)
                .user("nora")
                .url("https://pair.example")
                .in_folder(&["Work"]),
            system("Radio\u{202e}", "N.\u{202e}WEISS"),
        ],
    );
    let panel = app.open_panel(cx);
    let hits = |cx: &mut TestAppContext| -> Vec<(String, String, Option<SharedString>)> {
        app.vm(cx).read_with(cx, |vm, _| {
            let hits = vm.results().iter();
            hits.map(|hit| {
                let name = hit.parts.accessible_name().to_string();
                (hit.title.to_string(), name, vm.preview().expect("one").user)
            })
            .collect()
        })
    };
    let vault = app
        .vm(cx)
        .read_with(cx, |vm, _| vm.vault_name().cloned())
        .expect("a vault");

    type_into(cx, panel, "alone");
    let [(title, name, user)] = &hits(cx)[..] else {
        panic!("one row");
    };
    assert_eq!((title.as_str(), user), ("Untitled", &None));
    assert_eq!(*name, format!("Login Untitled, {vault}"));

    keys(cx, panel, "escape");
    type_into(cx, panel, "pair");
    let mut names: Vec<_> = hits(cx).into_iter().map(|(_, name, _)| name).collect();
    names.sort();
    // Only a folder that can be read tells one from the other.
    let one = format!("Login Untitled, Work, nora, {vault}");
    assert_eq!(names, [one, format!("Login Untitled, nora, {vault}")]);

    // The row shows another user than the one SAP GUI would get, so the bar
    // does not name one.
    keys(cx, panel, "escape");
    type_into(cx, panel, "radio");
    let [(title, name, user)] = &hits(cx)[..] else {
        panic!("one row");
    };
    assert_eq!(title, "Radio");
    assert_eq!(user.as_deref(), Some("N.WEISS"));
    assert!(name.contains("N.WEISS"));
    let says = words(cx).expect("the bar says what Return does");
    assert!(!says.contains("WEISS"));
    assert!(!says.contains('\u{202e}'));
}

/// SAP GUI gets `SAP_USER` as soon as anything is in it. A row names nobody
/// else as the one who signs in, and the bar names somebody only where all of
/// the name can be seen.
#[gpui::test]
fn a_row_names_nobody_else_as_the_one_who_signs_in(cx: &mut TestAppContext) {
    let system = |title: &'static str| {
        entry(title)
            .user("OTTO")
            .password("pw")
            .field("SAP_CLIENT", "100")
            .field("SAP_HOST", "host.example")
            .field("SAP_INSTANCE", "00")
    };
    let app = open_app(
        cx,
        &[
            system("NHA 100"),
            system("NHB 100").field("SAP_USER", " \t"),
            system("NHC 100").field("SAP_USER", "N.WEISS"),
            system("NHE 100").field("SAP_USER", "\u{200b}"),
            system("NHF 100").protected("SAP_USER", "ADMIN"),
            system("NHG 100").field("SAP_USER", "N.\u{200b}WEISS"),
            system("NHH 100").field("SAP_USER", "N.WEISS\u{fe0f}"),
            system("NHI 100").field("SAP_USER", "\u{200b}N.WEISS"),
        ],
    );
    let panel = app.open_panel(cx);
    for (title, row, bar) in [
        ("NHA 100", Some("OTTO"), true),
        ("NHB 100", Some("OTTO"), true),
        ("NHC 100", Some("N.WEISS"), true),
        ("NHE 100", None, false),
        ("NHF 100", None, false),
        ("NHG 100", Some("WEISS"), false),
        ("NHH 100", Some("WEISS"), false),
        ("NHI 100", Some("WEISS"), false),
    ] {
        type_into(cx, panel, title);
        let name = app.vm(cx).read_with(cx, |vm, _| {
            let [hit] = vm.results() else {
                panic!("one row");
            };
            hit.parts.accessible_name()
        });
        let says = words(cx).expect("the bar says what Return does");
        for user in ["OTTO", "WEISS", "ADMIN"] {
            let is_it = row.is_some_and(|row| row.contains(user));
            assert_eq!(name.contains(user), is_it, "the row of {title}");
            assert_eq!(says.contains(user), is_it && bar, "the bar for {title}");
        }
        keys(cx, panel, "escape");
    }
}

/// Rows look the same also where a sign nobody sees makes the difference. In a
/// folder it tells nothing apart, so there the host does.
#[gpui::test]
fn rows_that_look_the_same_say_their_folder(cx: &mut TestAppContext) {
    let app = open_app(
        cx,
        &[
            entry("Radio").user("nora").in_folder(&["Home"]),
            entry("Ra\u{200b}dio").user("nora").in_folder(&["Work"]),
            entry("Fax")
                .user("emil")
                .url("https://one.example")
                .in_folder(&["Work"]),
            entry("Fax")
                .user("emil")
                .url("https://two.example")
                .in_folder(&["Wo\u{200b}rk"]),
        ],
    );
    let panel = app.open_panel(cx);
    for (user, told_by) in [
        ("nora", ["Home", "Work"]),
        ("emil", ["one.example", "two.example"]),
    ] {
        type_into(cx, panel, user);
        let names: Vec<_> = app.vm(cx).read_with(cx, |vm, _| {
            let hits = vm.results().iter();
            hits.map(|hit| hit.parts.accessible_name()).collect()
        });
        assert_eq!(names.len(), 2);
        for word in told_by {
            assert!(names.iter().any(|name| name.contains(word)), "{word}");
        }
        keys(cx, panel, "escape");
    }
}

/// Return always has an answer. On a production system it asks first, the
/// bar says what it asks about, and Return again signs in: from an empty
/// search and after a search, whether or not somebody picked the row.
#[gpui::test]
fn return_asks_before_it_signs_in_to_a_production_system(cx: &mut TestAppContext) {
    let mut entries = sample();
    // A starred production system is the first row of an empty search.
    entries[1].starred = true;
    entries[2].starred = false;
    let app = open_app(cx, &entries);
    let nhp = app.id(cx, "NHP 100");
    let about = tr!("quick.question.about", target = "NHP 100", user = "N.WEISS");
    for (at, way) in ["", "cmd-1", "down up", "nhp"].into_iter().enumerate() {
        let panel = app.open_panel(cx);
        look(cx, panel);
        match way {
            "" => {}
            "nhp" => type_into(cx, panel, way),
            way => keys(cx, panel, way),
        }
        assert_eq!(app.selected_title(cx).as_deref(), Some("NHP 100"), "{way}");
        assert_eq!(asked(cx), None, "{way}: nobody pressed anything yet");
        assert_eq!(main_action(cx), Some(CommandId::ENTRY_SAP_LOGIN), "{way}");
        assert!(words(cx).is_some(), "{way}: the bar says what Return does");

        keys(cx, panel, "enter");
        assert_eq!(launches().len(), at, "{way}: Return signed in unasked");
        assert!(panel_is_open(cx), "{way}");
        assert_eq!(
            asked(cx),
            Some((sign_in_question().unwrap(), about.clone())),
            "{way}"
        );
        assert_eq!(status(cx), None, "{way}: the question stands alone");

        keys(cx, panel, "enter");
        assert_eq!(launches().len(), at + 1, "{way}: the answer");
        assert_eq!(launches()[at], (nhp.clone(), true), "{way}");
        assert!(!panel_is_open(cx), "{way}");
        // As after a lock, so that the next way is asked too.
        app.vm(cx).update(cx, |vm, _| vm.forget());
        app.state
            .read_with(cx, |state, _| state.confirmed().forget());
    }
}

/// The first ↓ goes to the second row, whatever the first one is.
#[gpui::test]
fn the_first_down_moves_on(cx: &mut TestAppContext, production: &mut TestAppContext) {
    for (cx, production_first) in [(cx, false), (production, true)] {
        let mut entries = sample();
        entries[1].starred = production_first;
        entries[2].starred = !production_first;
        let app = open_app(cx, &entries);
        let panel = app.open_panel(cx);
        let titles = app.titles(cx);
        assert_eq!(titles[0] == "NHP 100", production_first);
        keys(cx, panel, "down");
        assert_eq!(app.selected_title(cx), Some(titles[1].clone()));
    }
}

/// Return in the open panel counts only for results that were on screen:
/// none before they are drawn, none within 300 ms of that, and none while a
/// vault is still being unlocked. One exact match in a vault that was open
/// before the search takes Return at once. A production system named exactly
/// is asked about at once, and signs in after that.
#[gpui::test]
fn return_in_the_open_panel_goes_through_the_gate(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    let panel = app.open_panel(cx);
    let vm = app.vm(cx);
    // Return as the keyboard sends it, without the moment `keys` waits.
    let enter = |cx: &mut TestAppContext, panel: AnyWindowHandle| {
        keys_at_once(cx, panel, "enter");
        cx.run_until_parked();
    };
    let redraw = |cx: &mut TestAppContext| {
        vm.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
    };

    type_into(cx, panel, "webm");
    vm.read_with(cx, |vm, _| vm.drawn().clear());
    enter(cx, panel);
    assert_eq!(
        cx.opened_url(),
        None,
        "Return before the results were drawn"
    );
    redraw(cx);
    assert!(vm.read_with(cx, |vm, _| vm.drawn().at().is_some()));
    cx.executor().advance_clock(Duration::from_millis(299));
    enter(cx, panel);
    assert_eq!(cx.opened_url(), None, "Return 299 ms after drawing");
    cx.executor().advance_clock(Duration::from_millis(1));
    enter(cx, panel);
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://mail.example.com/login"),
        "Return 300 ms after drawing"
    );

    // An unlock under way holds Return back, however long the results show.
    // Each part starts from an empty search, not the one kept from before.
    vm.update(cx, |vm, _| vm.forget());
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, "webm");
    cx.executor().advance_clock(Duration::from_secs(1));
    let now = cx.executor().now();
    let (held, free) = vm.read_with(cx, |vm, _| {
        (
            crate::app::unlock::locked_panel::return_accepted(&vm.return_gate(true), now),
            crate::app::unlock::locked_panel::return_accepted(&vm.return_gate(false), now),
        )
    });
    assert!(!held, "Return while a vault is being unlocked");
    assert!(free);
    cx.update(close);
    cx.run_until_parked();

    // One exact match: the whole title takes Return at once.
    vm.update(cx, |vm, _| vm.forget());
    let panel = app.open_panel(cx);
    type_into(cx, panel, "salesforce");
    enter(cx, panel);
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://login.salesforce.com/"),
        "one exact match waited"
    );

    // A production system named exactly is asked about, at once.
    vm.update(cx, |vm, _| vm.forget());
    let panel = app.open_panel(cx);
    type_into(cx, panel, "nhp 100");
    assert!(vm.read_with(cx, |vm, _| {
        vm.selected().is_some_and(|hit| hit.exact && hit.production)
    }));
    enter(cx, panel);
    assert_eq!(question(cx), sign_in_question());
    enter(cx, panel);
    cx.executor().advance_clock(Duration::from_millis(299));
    enter(cx, panel);
    assert!(
        launches().is_empty(),
        "Return signed in to a production system at once"
    );
    assert_eq!(question(cx), sign_in_question(), "it still asks");
    cx.executor().advance_clock(Duration::from_millis(1));
    enter(cx, panel);
    assert_eq!(launches().len(), 1, "Return 300 ms later signs in");
}

/// Before Return is pressed, the bar says what it does on a production
/// system in the same words as on any other.
#[gpui::test]
fn the_bar_names_the_system_the_client_and_the_user(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    let panel = app.open_panel(cx);
    type_into(cx, panel, "nhp");
    assert_eq!(main_action(cx), Some(CommandId::ENTRY_SAP_LOGIN));
    assert_eq!(
        words(cx),
        Some(tr!(
            "quick.footer.sap_login",
            target = tr!("quick.footer.sap_system", sid = "NHP", client = "100"),
            user = "N.WEISS"
        ))
    );
}

/// An entry is a production system in the panel when the fields the row
/// shows make it one, or when the whole entry, protected fields included,
/// does. NHX 100 has a SID without a production letter, so the fields the
/// row shows give it no role, and the role PRD in a protected field: in
/// the panel it is a production system: Return asks first, from an empty
/// search and for the one exact match.
#[gpui::test]
fn a_production_role_in_a_protected_field_counts_in_the_panel(cx: &mut TestAppContext) {
    let app = open_app(
        cx,
        &[entry("NHX 100")
            .user("N.WEISS")
            .password("sp-nhx")
            .field("SAP_HOST", "nhx.example")
            .field("SAP_INSTANCE", "00")
            .field("SAP_CLIENT", "100")
            .protected("SAP_ROLE", "PRD")
            .starred()],
    );
    let panel = app.open_panel(cx);
    let vm = app.vm(cx);
    assert_eq!(app.selected_title(cx).as_deref(), Some("NHX 100"));
    keys(cx, panel, "enter");
    assert_eq!(question(cx), sign_in_question());

    // Typed in full, the one exact match does not take Return at once.
    type_into(cx, panel, "nhx 100");
    assert_eq!(question(cx), None, "a new search took the question back");
    assert!(vm.read_with(cx, |vm, _| vm.selected().is_some_and(|hit| hit.exact)));
    keys(cx, panel, "enter");
    assert!(launches().is_empty(), "Return signed in unasked");
    assert_eq!(question(cx), sign_in_question());
    let hit = vm.read_with(cx, |vm, _| vm.results()[0].clone());
    keys(cx, panel, "enter");
    assert_eq!(launches(), [(app.id(cx, "NHX 100"), true)]);

    // The row says so as a production system's row does, and that is all
    // it takes from the protected field.
    assert!(hit.production);
    assert_eq!(hit.role, Some(tr!("glossary.role_in_a_list.production")));
    let name = hit.parts.accessible_name();
    assert!(
        name.contains(tr!("glossary.role.production_system").as_ref()),
        "the role in words: {name}"
    );
}

/// A protected field can make an entry a production system in the panel,
/// but never make a production system an ordinary one. NHP 100 has the
/// production letter in its SID and plain `SAP_HOST`, `SAP_INSTANCE` and
/// `SAP_CLIENT`, so the fields the row shows make it a production system
/// and the row says so. Its protected `SAP_ROLE` of QAS would make it a
/// quality system, were the whole entry the only answer: then a row that
/// says "Production" would sign in unasked. It stays a production system, and
/// Return asks first.
#[gpui::test]
fn a_protected_role_never_takes_production_away_in_the_panel(cx: &mut TestAppContext) {
    let app = open_app(
        cx,
        &[entry("NHP 100")
            .user("N.WEISS")
            .password("sp-nhp")
            .field("SAP_HOST", "nhp.example")
            .field("SAP_INSTANCE", "00")
            .field("SAP_CLIENT", "100")
            .protected("SAP_ROLE", "QAS")
            .starred()],
    );
    let panel = app.open_panel(cx);
    let vm = app.vm(cx);
    assert_eq!(app.selected_title(cx).as_deref(), Some("NHP 100"));
    let hit = vm.read_with(cx, |vm, _| vm.results()[0].clone());
    assert_eq!(hit.role, Some(tr!("glossary.role_in_a_list.production")));

    keys(cx, panel, "enter");
    assert_eq!(question(cx), sign_in_question());

    // Typed in full, the one exact match does not take Return at once.
    type_into(cx, panel, "nhp 100");
    assert_eq!(question(cx), None, "a new search took the question back");
    assert!(vm.read_with(cx, |vm, _| vm.selected().is_some_and(|hit| hit.exact)));
    keys(cx, panel, "enter");
    assert!(launches().is_empty(), "Return signed in unasked");
    assert_eq!(question(cx), sign_in_question());
    assert!(vm.read_with(cx, |vm, _| vm.results()[0].production));
    keys(cx, panel, "enter");
    assert_eq!(launches(), [(app.id(cx, "NHP 100"), true)]);
}

/// An entry whose SID is protected, under a title that names no system, is
/// a web login as the panel shows it, and a production system read over
/// the whole entry, its protected `SAP_SID` of NHP included. From an empty
/// search Return asks before it opens the website, as for any production
/// system nobody picked. A search picks it, and signs in to nothing: Return
/// opens the website then, but not at once for the one exact match, only
/// 300 ms after the results are drawn.
#[gpui::test]
fn a_production_system_the_panel_shows_as_a_web_login_asks_too(cx: &mut TestAppContext) {
    let app = open_app(
        cx,
        &[entry("Nordhafen ERP")
            .user("N.WEISS")
            .password("sp-erp")
            .url("https://erp.example.com")
            .protected("SAP_SID", "NHP")
            .starred()],
    );
    let panel = app.open_panel(cx);
    let vm = app.vm(cx);
    let hit = vm.read_with(cx, |vm, _| vm.results()[0].clone());
    assert_eq!(
        hit.selected_kind(),
        crate::app::registry::SelectedKind::Web,
        "the test needs a row the panel shows as a web login"
    );
    keys(cx, panel, "enter");
    assert_eq!(
        cx.opened_url(),
        None,
        "Return acted on a production system from an empty search"
    );
    assert_eq!(
        asked(cx),
        Some((
            tr!("quick.question.open", keys = "\u{23ce}"),
            "Nordhafen ERP".into()
        ))
    );

    type_into(cx, panel, "nordhafen erp");
    assert!(vm.read_with(cx, |vm, _| vm.selected().is_some_and(|hit| hit.exact)));
    keys_at_once(cx, panel, "enter");
    cx.run_until_parked();
    assert_eq!(
        cx.opened_url(),
        None,
        "Return acted on a production system at once"
    );
    cx.executor()
        .advance_clock(crate::app::unlock::locked_panel::RETURN_SETTLE);
    keys_at_once(cx, panel, "enter");
    cx.run_until_parked();
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://erp.example.com/"),
        "Return 300 ms later opens the website"
    );
}

/// The bar names the client and the user only when signing in puts
/// exactly these into SAP GUI's launch file, which reads every field, the
/// protected ones too. NHP 100 signs in to a protected client as a
/// protected user, so the bar says only "Sign in", and no protected
/// value reaches a row, the bar or a node. NHQ 100 signs in to the
/// client and as the user its row shows, and the bar names them. NHD
/// 100 has its client in the title only, which the launch file does not
/// get, so the bar names neither.
#[gpui::test]
fn the_bar_names_client_and_user_only_as_signing_in_uses_them(cx: &mut TestAppContext) {
    const HOST: &str = "sp-host-5Tz.example";
    let app = open_app(
        cx,
        &[
            entry("NHP 100")
                .user("N.WEISS")
                .password("sp-nhp")
                .protected("SAP_HOST", HOST)
                .protected("SAP_INSTANCE", "00")
                .protected("SAP_USER", "ADMIN")
                .protected("SAP_CLIENT", "000"),
            entry("NHQ 100")
                .user("N.WEISS")
                .password("sp-nhq")
                .field("SAP_HOST", "nhq.example")
                .field("SAP_INSTANCE", "00")
                .field("SAP_CLIENT", "100"),
            entry("NHD 100")
                .user("N.WEISS")
                .password("sp-nhd")
                .field("SAP_HOST", "nhd.example")
                .field("SAP_INSTANCE", "00"),
        ],
    );
    let panel = app.open_panel(cx);
    let vm = app.vm(cx);
    let words = |cx: &mut TestAppContext| words(cx).unwrap_or_default();
    let sign_in = tr!("action.sap_login.label");

    type_into(cx, panel, "nhp");
    assert_eq!(app.selected_title(cx).as_deref(), Some("NHP 100"));
    assert_eq!(
        words(cx),
        sign_in,
        "the bar names a client and a user the launch file does not get"
    );
    let model = vm.read_with(cx, |vm, _| vm.clone());
    let text = action_bar(&bar(cx)).description_text().to_string();
    for shown in ["N.WEISS", "100"] {
        assert!(!text.contains(shown), "the bar names {shown}: {text}");
    }
    let mut seen = vec![text];
    for hit in model.results() {
        seen.push(hit.parts.accessible_name().to_string());
    }
    let nodes: Vec<String> = probe::in_frame(cx, move |window, cx| {
        rows_of(&model)
            .into_iter()
            .map(|row| {
                let (_, node) = probe::node(RenderOnce::render(row, window, cx));
                format!(
                    "{:?} {:?} {:?}",
                    node.label(),
                    node.description(),
                    node.value()
                )
            })
            .collect()
    });
    seen.extend(nodes);
    for text in &seen {
        for sentinel in ["ADMIN", "000", HOST] {
            assert!(
                !text.contains(sentinel),
                "{sentinel} reached the panel: {text}"
            );
        }
    }
    let debug = vm.read_with(cx, |vm, _| format!("{vm:?}"));
    for sentinel in ["ADMIN", HOST] {
        assert!(!debug.contains(sentinel), "{sentinel} in {debug}");
    }

    keys(cx, panel, "escape");
    type_into(cx, panel, "nhq");
    assert_eq!(app.selected_title(cx).as_deref(), Some("NHQ 100"));
    assert_eq!(
        words(cx),
        tr!(
            "quick.footer.sap_login",
            target = tr!("quick.footer.sap_system", sid = "NHQ", client = "100"),
            user = "N.WEISS"
        ),
        "signing in uses what the row shows, and the bar names it"
    );

    keys(cx, panel, "escape");
    type_into(cx, panel, "nhd");
    assert_eq!(app.selected_title(cx).as_deref(), Some("NHD 100"));
    assert_eq!(
        words(cx),
        sign_in,
        "the bar names a client the launch file does not get"
    );
}

/// The search field's name says where it searches, "Search in
/// team-beratung". The model has the vault's name, and in the source
/// `render` hands that name to `render_open` and that to `search_group`,
/// which names the field with it: the test platform
/// builds no accessibility tree, and the field's node is the Kit input's,
/// which only the design system reads.
#[gpui::test]
fn the_field_names_the_vault_and_the_bar_mentions_parked_vaults(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    let _panel = app.open_panel(cx);
    let vm = app.vm(cx);
    assert_eq!(
        vm.read_with(cx, |vm, _| vm.vault_name().cloned()),
        Some("team-beratung".into())
    );
    let header = tr!("quick.header.searching_vault", vault = "team-beratung");
    assert!(header.contains("team-beratung"));
    let parts = squeezed(&source_of("src/ui/windows/panel/parts.rs"));
    let group = function(&parts, "fnsearch_group(");
    assert!(
        group.contains(
            r#"SearchLine::new("panel-search",search,tr!("quick.header.searching_vault",vault=vault),)"#
        ),
        "the search field is not named after the vault it searches: {group}"
    );
    let view = squeezed(&source_of("src/ui/windows/panel/view.rs"));
    let render = function(&view, "fnrender(");
    let open = function(&view, "fnrender_open(");
    assert!(
        render.contains("letopen=self.vm.read(cx).vault_name().cloned();")
            && render.contains("Some(vault)=>self.render_open(&vault,window,cx)")
            && open.contains("search_group(vm,&self.search,vault,"),
        "render hands search_group another name than the model's: {render}"
    );
    assert_eq!(status(cx), None, "no other vault, no note");
    vm.update(cx, |vm, _| vm.assume_parked_vaults(2));
    assert_eq!(status(cx), Some(tr!("quick.footer.other_vaults")));
}

/// The code of `file` without its comments.
fn source_of(file: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(file);
    probe::code_only(&std::fs::read_to_string(&path).expect("read the source"))
}

/// `code` without any whitespace, so a check does not depend on how the
/// code is formatted.
fn squeezed(code: &str) -> String {
    code.chars().filter(|c| !c.is_whitespace()).collect()
}

/// The body of the function whose signature starts with `start` in
/// `code`, braces included.
fn function<'a>(code: &'a str, start: &str) -> &'a str {
    let at = code
        .find(start)
        .unwrap_or_else(|| panic!("{start} in the source"));
    let open = at + code[at..].find('{').expect("a body");
    probe::braced(&code[open..])
}

/// The vault's name comes from its file name, which whatever put the file
/// on the disk chose. The open panel shows it as the locked panel does:
/// without control characters and the twelve marks that turn the writing
/// direction, U+202E and the Arabic letter mark U+061C among them, cut
/// after sixty characters. Read in the model and in every row's name, off
/// the row's node; all twelve marks are read through `vault_name`.
#[gpui::test]
fn the_open_panel_cleans_the_vault_name_as_the_locked_panel_does(cx: &mut TestAppContext) {
    let app = open_app_at(
        cx,
        "/nonexistent/ferrispass-panel-tests/team-\u{202E}bera\u{061C}tung\u{0007}.kdbx",
        &sample(),
    );
    let _panel = app.open_panel(cx);
    let vm = app.vm(cx);
    assert_eq!(
        vm.read_with(cx, |vm, _| vm.vault_name().cloned()),
        Some("team-beratung".into()),
        "the model did not clean the vault's name of control characters and direction marks"
    );
    let model = vm.read_with(cx, |vm, _| vm.clone());
    assert_eq!(model.results().len(), 5, "the test needs every row listed");
    let labels: Vec<Option<String>> = probe::in_frame(cx, move |window, cx| {
        rows_of(&model)
            .into_iter()
            .map(|row| {
                let (_, node) = probe::node(RenderOnce::render(row, window, cx));
                node.label().map(str::to_string)
            })
            .collect()
    });
    for label in &labels {
        let label = label.as_deref().expect("every row has a name");
        assert!(
            label.ends_with(", team-beratung"),
            "a row names the vault without cleaning its name of control characters and direction marks: {label:?}"
        );
    }

    let long = format!("/tmp/{}.kdbx", "a".repeat(80));
    let shown = crate::ui::vm::panel::vault_name(Path::new(&long));
    assert_eq!(shown.chars().count(), crate::ui::vm::panel::NAME_MAX + 1);
    assert!(shown.ends_with('\u{2026}'));

    let marks = [
        '\u{061C}', '\u{200E}', '\u{200F}', '\u{202A}', '\u{202B}', '\u{202C}', '\u{202D}',
        '\u{202E}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}',
    ];
    for mark in marks {
        let marked = format!("/tmp/te{mark}am.kdbx");
        assert_eq!(
            crate::ui::vm::panel::vault_name(Path::new(&marked)).as_ref(),
            "team",
            "the vault's name keeps the direction mark U+{:04X}",
            u32::from(mark)
        );
    }
}

#[gpui::test]
fn search_and_selection_are_forgotten_after_two_minutes(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    let panel = app.open_panel(cx);
    type_into(cx, panel, "nh");
    keys(cx, panel, "down");
    let picked = app.selected_title(cx);
    cx.update(close);
    cx.run_until_parked();

    // Two minutes, written out: the rule, not whatever the constant says.
    cx.executor().advance_clock(Duration::from_secs(119));
    let _panel = app.open_panel(cx);
    assert_eq!(app.query(cx), "nh", "kept for two minutes");
    assert_eq!(app.selected_title(cx), picked);
    cx.update(close);
    cx.run_until_parked();

    cx.executor().advance_clock(Duration::from_secs(120));
    let _panel = app.open_panel(cx);
    assert_eq!(app.query(cx), "", "forgotten after two minutes");
    assert!(!app.vm(cx).read_with(cx, |vm, _| vm.is_explicit()));
}

#[gpui::test]
fn locking_closes_the_panel_and_empties_the_model(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    let panel = app.open_panel(cx);
    type_into(cx, panel, "nh");
    app.state.update(cx, |state, cx| {
        let _ = state.lock_vault(cx);
    });
    cx.run_until_parked();
    assert!(!panel_is_open(cx), "locking closed the panel");
    let vm = app.vm(cx);
    vm.read_with(cx, |vm, _| {
        assert_eq!(vm.query(), "");
        assert!(vm.results().is_empty());
        assert_eq!(vm.vault_name(), None);
    });

    // Opened while locked, the model runs nothing and its bar offers
    // nothing: what the locked panel says comes from `locked.rs`.
    let _panel = app.open_panel(cx);
    assert_eq!(main_action(cx), None);
    assert!(vm.read_with(cx, |vm, _| vm.bar(Default::default())
        == BarModel::default()));
}

/// GPUI opens the window in a task of its own. What closes the panel before
/// that has run keeps it from coming up at all.
#[gpui::test]
fn a_panel_closed_while_it_opens_does_not_come_up(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    let windows = cx.windows().len();
    for by_a_lock in [false, true] {
        cx.update(|cx| {
            toggle(cx);
            assert!(is_open(cx), "asked for");
            assert!(cx.global::<PanelWindow>().handle.is_none(), "not there yet");
            if !by_a_lock {
                toggle(cx);
            }
        });
        if by_a_lock {
            app.state.update(cx, |state, cx| {
                let _ = state.lock_vault(cx);
            });
        }
        cx.run_until_parked();
        assert!(!panel_is_open(cx), "by a lock: {by_a_lock}");
        assert_eq!(cx.windows().len(), windows, "by a lock: {by_a_lock}");
    }
}

/// What the panel listed goes when it closes. The search and the entry that
/// was selected are found again within two minutes, and nothing else is
/// kept; after that the search goes too, without the panel having to open.
#[gpui::test]
fn a_closed_panel_keeps_the_search_and_no_entry(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    for close_with in ["cmd-w", "shortcut", "sign in"] {
        let panel = app.open_panel(cx);
        let vm = app.vm(cx);
        type_into(cx, panel, "nh");
        keys(cx, panel, "down");
        let picked = app.selected_title(cx);
        assert_eq!(picked.as_deref(), Some("NHQ 100"));
        match close_with {
            "shortcut" => cx.update(toggle),
            "sign in" => keys(cx, panel, "enter"),
            key => keys(cx, panel, key),
        }
        cx.run_until_parked();
        assert!(!panel_is_open(cx), "{close_with}");
        vm.read_with(cx, |vm, _| {
            assert!(vm.results().is_empty(), "{close_with}: entries are left");
            assert!(vm.preview().is_none(), "{close_with}");
            assert_eq!(vm.query(), "nh", "{close_with}");
        });
        cx.executor().advance_clock(Duration::from_secs(119));
        let panel = app.open_panel(cx);
        assert_eq!(app.selected_title(cx), picked, "{close_with}: found again");
        assert!(!vm.read_with(cx, |vm, _| vm.is_explicit()), "{close_with}");
        keys(cx, panel, "cmd-w");
        cx.executor().advance_clock(Duration::from_secs(119));
        cx.run_until_parked();
        assert_eq!(app.query(cx), "nh", "{close_with}: 119 s");
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        assert_eq!(app.query(cx), "", "{close_with}: 120 s");
    }
}

/// The panel is about one vault. When that one locks while another one is
/// unlocked, or the main window opens another one, the panel closes and
/// nothing of the first is in the next one, not even the search. With the
/// panel closed the search goes in the same way.
#[gpui::test]
fn another_vault_in_its_place_closes_the_panel(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    let other = "/nonexistent/ferrispass-panel-tests/kunde-nord.kdbx";
    let mut places = [other, VAULT].into_iter().cycle();
    for open in [true, false] {
        let panel = app.open_panel(cx);
        type_into(cx, panel, "nh");
        if !open {
            cx.update(close);
            cx.run_until_parked();
        }
        // The same entries, with ids of their own.
        app.put(cx, places.next().expect("a place"), &sample());
        assert!(!panel_is_open(cx), "open: {open}");
        let vm = app.vm(cx);
        vm.read_with(cx, |vm, _| {
            assert_eq!(vm.query(), "", "open: {open}");
            assert!(vm.results().is_empty(), "open: {open}");
            assert_eq!(vm.vault_name(), None, "open: {open}");
        });
    }
}

/// Nothing reaches a panel that has closed: its window is gone by the end of
/// the update that closed it, whether that came from inside or outside, so
/// there is nowhere left for a key or a click to go.
#[gpui::test]
fn a_closed_panel_hears_nothing(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    for from_inside in [true, false] {
        let panel = app.open_panel(cx);
        activate(cx, panel);
        if from_inside {
            type_into(cx, panel, "nh");
        }
        let selected = app.selected_title(cx);
        if from_inside {
            panel
                .update(cx, |_, window, cx| close_from(window, cx))
                .expect("the panel");
        } else {
            cx.update(close);
        }
        // Before anything else has run.
        for key in ["down", "cmd-n", "cmd-k", "cmd-shift-c", "enter"] {
            let keystroke =
                gpui::Keystroke::parse_with_os(key, gpui::OperatingSystem::Mac).expect("a key");
            let heard = panel.update(cx, |_, window, cx| {
                window.dispatch_keystroke(keystroke, cx);
            });
            assert!(heard.is_err(), "{key}, from inside: {from_inside}");
        }
        cx.run_until_parked();
        assert!(!panel_is_open(cx), "from inside: {from_inside}");
        assert_eq!(app.copied().0, 0);
        assert!(launches().is_empty());
        let overlay = app.state.read_with(cx, |state, _| state.overlay().clone());
        assert_eq!(overlay, crate::app::Overlay::None);
        let vm = app.vm(cx);
        vm.read_with(cx, |vm, _| {
            assert!(!vm.is_explicit(), "from inside: {from_inside}");
            assert!(vm.actions().is_none(), "from inside: {from_inside}");
            assert_eq!(vm.query(), "nh", "from inside: {from_inside}");
        });
        app.open_panel(cx);
        assert_eq!(app.selected_title(cx), selected);
        cx.update(close);
        cx.run_until_parked();
    }
}

// ---------------------------------------------------------------- closing --

#[gpui::test]
fn cmd_w_and_escape_close_only_the_panel(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());

    // Cmd+W in the panel. Hiding the app would panic on the test platform.
    let panel = app.open_panel(cx);
    activate(cx, panel);
    keys(cx, panel, "cmd-w");
    assert!(!panel_is_open(cx));
    assert!(app.vault_is_open(cx), "Cmd+W in the panel locked the vault");
    assert!(
        app.main.update(cx, |_, _, _| ()).is_ok(),
        "the main window lives"
    );

    // Escape with an empty search.
    let panel = app.open_panel(cx);
    activate(cx, panel);
    keys(cx, panel, "escape");
    assert!(!panel_is_open(cx));
    assert!(app.vault_is_open(cx));

    // Cmd+M with the panel in front minimizes nothing. Minimize from the
    // Window menu does nothing either.
    minimized::fake::take();
    let panel = app.open_panel(cx);
    activate(cx, panel);
    keys(cx, panel, "cmd-m");
    cx.dispatch_action(panel, MinimizeWindow);
    cx.run_until_parked();
    cx.update(actions::minimize_main_window);
    cx.run_until_parked();
    assert_eq!(minimized::fake::take(), (0, 0));
    assert!(panel_is_open(cx));
    assert!(app.vault_is_open(cx));

    // Close Window, from the menu or from Cmd+W while the field has no
    // focus, closes the panel in front and leaves the main window alone.
    cx.update(actions::close_main_window);
    cx.run_until_parked();
    assert!(!panel_is_open(cx));
    assert!(
        app.vault_is_open(cx),
        "Close Window from the panel locked the vault"
    );

    // The locked panel shows no search field; Cmd+W and Escape close it
    // all the same.
    app.state.update(cx, |state, cx| {
        let _ = state.lock_vault(cx);
    });
    cx.run_until_parked();
    for keystroke in ["cmd-w", "escape"] {
        let panel = app.open_panel(cx);
        activate(cx, panel);
        keys(cx, panel, keystroke);
        assert!(!panel_is_open(cx), "{keystroke} left the locked panel open");
    }
}

#[gpui::test]
fn escape_clears_the_search_before_it_closes(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    let panel = app.open_panel(cx);
    type_into(cx, panel, "nh");
    keys(cx, panel, "escape");
    assert!(panel_is_open(cx), "the first Escape only clears");
    assert_eq!(app.query(cx), "");
    keys(cx, panel, "escape");
    assert!(!panel_is_open(cx), "the second Escape closes");

    // Cmd+W closes at once, search or not.
    let panel = app.open_panel(cx);
    type_into(cx, panel, "x");
    cx.dispatch_action(
        panel,
        ClosePanel {
            clear_search_first: false,
        },
    );
    cx.run_until_parked();
    assert!(!panel_is_open(cx));
}

#[gpui::test]
fn quit_from_the_panel_goes_to_the_main_window(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    cx.update(|cx| {
        crate::platform::secure_input::fake::install(
            cx,
            crate::platform::secure_input::fake::FakeApi::new(),
        )
    });

    // An unsaved entry in the main window holds Quit back with a question.
    unsaved::begin(cx, app.main);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    actions::stored_geometry::take();

    cx.update(actions::quit_from_anywhere);
    cx.run_until_parked();
    assert_eq!(
        actions::stored_geometry::take(),
        [app.main],
        "Quit from the panel stored the main window's geometry, and only that"
    );
    assert!(unsaved::is_asked_about(cx));
    let is_in_front = |cx: &mut TestAppContext, window: AnyWindowHandle| {
        window.update(cx, |_, window, _| window.is_window_active())
    };
    assert_eq!(is_in_front(cx, app.main).ok(), Some(true));
    assert!(!panel_is_open(cx), "it covers the question");

    // Without a main window nothing happens to it, and nothing panics.
    app.open_panel(cx);
    cx.update(|cx| cx.remove_global::<actions::MainWindow>());
    cx.update(actions::minimize_main_window);
    cx.run_until_parked();
    assert!(actions::stored_geometry::take().is_empty());
    assert!(panel_is_open(cx));
    // Close Window still closes the panel in front.
    cx.update(actions::close_main_window);
    cx.run_until_parked();
    assert!(!panel_is_open(cx));
}

/// Cmd+W and Cmd+Q pressed in the main window reach the main window. GPUI
/// runs the app's handlers while the window the keys came from is busy
/// dispatching them. An unsaved entry holds both back with a question, so the
/// app is neither hidden nor quit.
#[gpui::test]
fn close_window_and_quit_reach_the_main_window_from_inside_it(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    unsaved::begin(cx, app.main);
    activate(cx, app.main);
    actions::stored_geometry::take();

    cx.simulate_keystrokes(app.main, "cmd-w");
    cx.run_until_parked();
    assert!(unsaved::is_asked_about(cx), "Cmd+W did not reach it");
    assert!(app.vault_is_open(cx));
    unsaved::keep(cx, app.main);

    cx.simulate_keystrokes(app.main, "cmd-q");
    cx.run_until_parked();
    assert_eq!(
        actions::stored_geometry::take(),
        [app.main],
        "Cmd+Q in the main window did not store its geometry"
    );
    assert!(unsaved::is_asked_about(cx), "Cmd+Q did not reach it");
}

/// Cmd+M pressed in the main window reaches the main window, which goes to the
/// Dock with a new picture.
#[gpui::test]
fn minimize_reaches_the_main_window_from_inside_it(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    activate(cx, app.main);
    minimized::fake::take();
    cx.simulate_keystrokes(app.main, "cmd-m");
    cx.run_until_parked();
    assert_eq!(minimized::fake::take(), (1, 0));
}

#[test]
fn no_handler_reads_the_active_window() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for dir in ["src/app", "src/ui/legacy/shell"] {
        probe::rust_files(&root.join(dir), &mut files);
    }
    assert!(
        files
            .iter()
            .any(|file| file.ends_with("src/app/actions.rs"))
    );
    assert!(
        files
            .iter()
            .any(|file| file.ends_with("src/ui/legacy/shell/secrets.rs"))
    );
    let found: Vec<String> = files
        .iter()
        .filter_map(|file| {
            let code = probe::code_only(&std::fs::read_to_string(file).expect("read source"));
            code.contains("active_window(")
                .then(|| file.display().to_string())
        })
        .collect();
    assert!(
        found.is_empty(),
        "these read the key window, which can be the quick access panel; use \
         actions::main_window: {found:?}"
    );
}

// ------------------------------------------------- activity, ids and logs --

#[gpui::test]
fn keys_and_clicks_in_the_panel_count_as_activity(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    let panel = app.open_panel(cx);
    assert!(app.vault_is_open(cx));
    let ten_minutes = Duration::from_secs(600);
    let idle = || activity::idle_for(SystemTime::now());

    activity::reset(SystemTime::now() - ten_minutes);
    keys(cx, panel, "down");
    assert!(idle() < Duration::from_secs(1), "a key in the panel");

    activity::reset(SystemTime::now() - ten_minutes);
    let mut window = gpui::VisualTestContext::from_window(panel, cx);
    window.simulate_click(gpui::point(px(40.), px(40.)), gpui::Modifiers::none());
    assert!(idle() < Duration::from_secs(1), "a click in the panel");

    // Without input nothing counts, the panel's open window included.
    activity::reset(SystemTime::now() - ten_minutes);
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    assert!(idle() >= ten_minutes, "something counted on its own");
}

#[gpui::test]
fn panel_ids_carry_no_title_user_or_host(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    let _panel = app.open_panel(cx);
    let vm = app.vm(cx);
    assert!(panel_is_open(cx));
    let model = vm.read_with(cx, |vm, _| vm.clone());
    let ids: Vec<Option<String>> = probe::in_frame(cx, move |window, cx| {
        rows_of(&model)
            .into_iter()
            .map(|row| {
                let (_, node) = probe::node(RenderOnce::render(row, window, cx));
                node.author_id().map(str::to_string)
            })
            .collect()
    });
    assert_eq!(ids.len(), 5);
    let sentinels = [
        "NHQ",
        "NHP",
        "Salesforce",
        "Nordhafen",
        "Webmail",
        "N.WEISS",
        "nora",
        "nweiss",
        "salesforce.com",
        "mail.example",
        "nhp.example",
    ];
    for (index, id) in ids.iter().enumerate() {
        let id = id.as_deref().expect("every row has an id");
        assert_eq!(id, format!("fp.panel.row.{index}"));
        for sentinel in sentinels {
            assert!(!id.contains(sentinel), "{id} names {sentinel}");
        }
    }
}

/// The panel shows an entry without its notes and its protected custom
/// fields. An SAP system with a note, a protected SAP user and a protected
/// token of its own: neither the model, its `Debug` output included, nor a
/// row's node nor the bar holds any of them. Neither names the user of the
/// entry instead, since signing in uses the protected one. What the panel
/// takes from protected fields, whether the entry is a production system and
/// whether signing in uses the login the row shows, is a yes or no each, held
/// by
/// `a_production_role_in_a_protected_field_counts_in_the_panel` and
/// `the_bar_names_client_and_user_only_as_signing_in_uses_them`.
#[gpui::test]
fn the_panel_shows_no_notes_and_no_protected_fields(cx: &mut TestAppContext) {
    const NOTE: &str = "sp-note-4Kd";
    const USER: &str = "SP-PROT-9WZ";
    const TOKEN: &str = "sp-token-2Hm";
    let app = open_app(
        cx,
        &[entry("NHQ 100")
            .user("N.WEISS")
            .password("sp-nhq")
            .field("SAP_HOST", "nhq.example")
            .field("SAP_INSTANCE", "00")
            .notes(NOTE)
            .protected("SAP_USER", USER)
            .protected("Token", TOKEN)],
    );
    let panel = app.open_panel(cx);
    type_into(cx, panel, "nhq");
    let model = app.vm(cx).read_with(cx, |vm, _| vm.clone());
    assert_eq!(model.results().len(), 1, "the test needs the entry listed");
    let hit = &model.results()[0];
    let mut seen = vec![
        format!("{model:?}"),
        format!("{:?}", hit.kind),
        hit.parts.accessible_name().to_string(),
        action_bar(&bar(cx)).description_text().to_string(),
    ];
    let row_model = model.clone();
    let nodes: Vec<String> = probe::in_frame(cx, move |window, cx| {
        rows_of(&row_model)
            .into_iter()
            .map(|row| {
                let (_, node) = probe::node(RenderOnce::render(row, window, cx));
                format!(
                    "{:?} {:?} {:?}",
                    node.label(),
                    node.description(),
                    node.value()
                )
            })
            .collect()
    });
    seen.extend(nodes);
    for text in &seen {
        for sentinel in [NOTE, USER, TOKEN] {
            assert!(
                !text.contains(sentinel),
                "{sentinel} reached the panel: {text}"
            );
        }
    }
    assert!(
        !hit.parts.accessible_name().contains("N.WEISS"),
        "the row names a user signing in does not use"
    );
    assert_eq!(
        words(cx),
        Some(tr!("action.sap_login.label")),
        "the bar names a user signing in does not use"
    );
}

#[gpui::test]
fn the_panel_model_debug_names_no_entry(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    let panel = app.open_panel(cx);
    type_into(cx, panel, "nhp");
    let debug = app.vm(cx).read_with(cx, |vm, _| format!("{vm:?}"));
    for sentinel in ["nhp", "NHP", "N.WEISS", "nhp.example", "team-beratung"] {
        assert!(!debug.contains(sentinel), "{sentinel} in {debug}");
    }
}

#[test]
fn nothing_in_the_panel_logs_a_title() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for dir in ["src/ui/windows", "src/ui/vm"] {
        probe::rust_files(&root.join(dir), &mut files);
    }
    assert!(files.len() >= 4, "the scan found {files:?}");
    let mut found = Vec::new();
    // The tests' own file names the patterns it looks for.
    for file in files.iter().filter(|file| !is_test_source(file)) {
        let code = probe::code_only(&std::fs::read_to_string(file).expect("read source"));
        for pattern in [
            "log::",
            "eprintln!",
            "println!",
            "dbg!",
            "eprint!",
            "print!(",
        ] {
            if code.contains(pattern) {
                found.push(format!("{}: {pattern}", file.display()));
            }
        }
    }
    assert!(found.is_empty(), "the panel writes to a log: {found:?}");
}

// ------------------------------------------------------- Return and copies --

/// Whether `file` holds tests: a `tests.rs`, or a file in a `tests` folder.
pub(crate) fn is_test_source(file: &Path) -> bool {
    file.ends_with("tests.rs") || file.parent().is_some_and(|dir| dir.ends_with("tests"))
}

/// The panel's own files, without the tests, which name what they look
/// for.
fn panel_sources() -> Vec<(String, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for dir in ["src/ui/windows", "src/ui/vm"] {
        probe::rust_files(&root.join(dir), &mut files);
    }
    let sources: Vec<(String, String)> = files
        .into_iter()
        .filter(|file| !is_test_source(file))
        .map(|file| {
            let code = probe::code_only(&std::fs::read_to_string(&file).expect("read source"));
            (file.display().to_string(), code)
        })
        .collect();
    assert!(
        sources
            .iter()
            .any(|(file, _)| file.ends_with("panel/view.rs")),
        "the scan reads the panel's view"
    );
    sources
}

#[gpui::test]
fn return_runs_the_main_action_of_the_kind(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());

    // An SAP system: SAP GUI signs in with the entry the panel selected, and
    // the panel closes.
    let panel = app.open_panel(cx);
    type_into(cx, panel, "nhq");
    keys(cx, panel, "enter");
    assert_eq!(launches(), [(app.id(cx, "NHQ 100"), true)]);
    assert!(!panel_is_open(cx), "the panel closes after signing in");
    assert_eq!(app.recently_used(cx), ["NHQ 100"]);
    assert_eq!(app.copied().0, 0, "signing in copies nothing");

    // A web login: its website opens, an address without a scheme as https,
    // and the panel closes.
    let panel = app.open_panel(cx);
    keys(cx, panel, "escape");
    type_into(cx, panel, "webmail");
    keys(cx, panel, "enter");
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://mail.example.com/login")
    );
    assert!(
        !panel_is_open(cx),
        "the panel closes after opening the website"
    );

    // Remote access: Return copies the password, and the panel stays open.
    let panel = app.open_panel(cx);
    keys(cx, panel, "escape");
    type_into(cx, panel, "vpn");
    keys(cx, panel, "enter");
    assert_eq!(app.copied(), (1, Some("sp-vpn".to_string())));
    assert!(panel_is_open(cx));
    assert_eq!(launches().len(), 1, "nothing else was started");
}

/// The bar, the action list and Return agree on the main action, and it is one
/// the entry can do. Without an http or https address a web login opens
/// nothing, and without a host, an instance or a password an SAP system
/// signs in to nothing: Return copies the password then, or shows the entry
/// in FerrisPass when there is none. Copy password is offered only with a
/// password.
#[gpui::test]
fn return_promises_only_what_the_entry_has(cx: &mut TestAppContext) {
    let app = open_app(
        cx,
        &[
            entry("Jumphost").url("rdp://jump.example").password("sp-1"),
            entry("Safe code").password("sp-2"),
            entry("Meeting room").user("nora"),
            entry("Old portal").url("ftp://files.example"),
            entry("Portal").url("https://portal.example"),
            entry("NHQ 100").user("N.WEISS").password("sp-3"),
            entry("NHR 100")
                .password("sp-4")
                .field("SAP_HOST", "nhr.example"),
            entry("NHS 100")
                .password("sp-5")
                .field("SAP_INSTANCE", "00"),
            entry("NHT 100")
                .field("SAP_HOST", "nht.example")
                .field("SAP_INSTANCE", "00"),
            entry("Nordhafen VPN").user("nweiss"),
        ],
    );
    let copy = (
        CommandId::ENTRY_COPY_PASSWORD,
        tr!("quick.footer.copy_password"),
    );
    let show = (
        CommandId::ENTRY_SHOW_IN_APP,
        tr!("action.show_in_app.label"),
    );
    let open = (
        CommandId::ENTRY_OPEN_WEBSITE,
        tr!("quick.footer.open_website"),
    );
    for (title, (command, words), password) in [
        ("Jumphost", copy.clone(), Some("sp-1")),
        ("Safe code", copy.clone(), Some("sp-2")),
        ("Meeting room", show.clone(), None),
        ("Old portal", show.clone(), None),
        ("Portal", open, None),
        ("NHQ 100", copy.clone(), Some("sp-3")),
        ("NHR 100", copy.clone(), Some("sp-4")),
        ("NHS 100", copy, Some("sp-5")),
        ("NHT 100", show.clone(), None),
        ("Nordhafen VPN", show, None),
    ] {
        let panel = app.open_panel(cx);
        let vm = app.vm(cx);
        type_into(cx, panel, title);
        assert_eq!(app.selected_title(cx).as_deref(), Some(title));
        assert_eq!(main_action(cx), Some(command), "{title}: Return");
        assert_eq!(bar(cx).action, Some(("enter", words)), "{title}: the bar");
        let list = vm.read_with(cx, |vm, _| offered(vm));
        assert_eq!(list.first(), Some(&command), "{title}: the action list");
        assert_eq!(
            list.contains(&CommandId::ENTRY_COPY_PASSWORD),
            password.is_some(),
            "{title}: copy password in {list:?}"
        );
        let shows = list
            .iter()
            .filter(|command| **command == CommandId::ENTRY_SHOW_IN_APP);
        assert_eq!(shows.count(), 1, "{title}: {list:?}");

        let before = app.copied().0;
        keys(cx, panel, "enter");
        assert!(launches().is_empty(), "{title}: SAP GUI started");
        match password {
            Some(password) => {
                assert_eq!(app.copied(), (before + 1, Some(password.to_string())));
                assert!(panel_is_open(cx), "{title}: a copy keeps the panel open");
                assert_eq!(vm.read_with(cx, |vm, _| vm.error()), None, "{title}");
                cx.update(close);
            }
            None => {
                assert_eq!(app.copied().0, before, "{title}: something was copied");
                assert!(!panel_is_open(cx), "{title}: the panel hands over");
            }
        }
        if command == CommandId::ENTRY_SHOW_IN_APP {
            assert_eq!(app.main_shows(cx).as_deref(), Some(title), "main window");
        }
        vm.update(cx, |vm, _| vm.forget());
        cx.run_until_parked();
    }
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://portal.example/"),
        "the one website"
    );
}

/// From an empty search Return asks before it does anything with a production
/// system nobody picked, whatever its main action is: the sign-in, the
/// website, the password it copies when neither would work, and the main
/// window too, since the panel must not tell the two apart by its silence.
/// Return again does it. The bar says which of these it is, and names the
/// entry.
#[gpui::test]
fn every_main_action_on_an_unpicked_production_system_asks_first(cx: &mut TestAppContext) {
    let app = open_app(cx, &[]);
    for (title, fixture, picked) in [
        (
            "NHP 100",
            entry("NHP 100").user("N.WEISS").password("sp-prd"),
            CommandId::ENTRY_COPY_PASSWORD,
        ),
        (
            "Nordhafen ERP",
            entry("Nordhafen ERP")
                .password("sp-prd")
                .protected("SAP_SID", "NHP"),
            CommandId::ENTRY_COPY_PASSWORD,
        ),
        (
            "Nordhafen VPN",
            entry("Nordhafen VPN")
                .password("sp-prd")
                .protected("SAP_SID", "NHP"),
            CommandId::ENTRY_COPY_PASSWORD,
        ),
        (
            "NHX 100",
            entry("NHX 100")
                .password("sp-prd")
                .protected("SAP_ROLE", "PRD"),
            CommandId::ENTRY_COPY_PASSWORD,
        ),
        (
            "NHP 200",
            entry("NHP 200")
                .password("sp-prd")
                .field("SAP_HOST", "nhp.example")
                .field("SAP_INSTANCE", "00"),
            CommandId::ENTRY_SAP_LOGIN,
        ),
        (
            "NHP 300",
            entry("NHP 300").user("N.WEISS"),
            CommandId::ENTRY_SHOW_IN_APP,
        ),
        (
            "Nordhafen portal",
            entry("Nordhafen portal")
                .password("sp-prd")
                .url("https://portal.example")
                .protected("SAP_SID", "NHP"),
            CommandId::ENTRY_OPEN_WEBSITE,
        ),
    ] {
        app.state.update(cx, |state, cx| {
            state.open_for_test(PathBuf::from(VAULT), document(&[fixture.starred()]));
            cx.notify();
        });
        cx.run_until_parked();
        let panel = app.open_panel(cx);
        activate(cx, panel);
        let vm = app.vm(cx);
        assert_eq!(app.selected_title(cx).as_deref(), Some(title));
        let writes = app.copied().0;
        let sign_ins = launches().len();
        assert_eq!(main_action(cx), Some(picked), "{title}");
        assert!(
            words(cx).is_some(),
            "{title}: the bar says what Return does"
        );
        let words = match picked {
            CommandId::ENTRY_SAP_LOGIN => tr!("quick.question.sign_in", keys = "\u{23ce}"),
            CommandId::ENTRY_COPY_PASSWORD => tr!("quick.question.copy", keys = "\u{23ce}"),
            _ => tr!("quick.question.open", keys = "\u{23ce}"),
        };
        keys(cx, panel, "enter");
        assert_eq!(question(cx), Some(words.clone()), "{title}");
        let (_, about) = asked(cx).expect("a question");
        assert!(!about.is_empty(), "{title}: about what");
        // Return on its row in the action list asks the same.
        keys(cx, panel, "cmd-k");
        assert_eq!(question(cx), None, "{title}: the list took it back");
        keys(cx, panel, "enter");
        assert_eq!(question(cx), Some(words), "{title}: in the list");
        assert_eq!(app.copied().0, writes, "{title}: Return copied");
        assert_eq!(launches().len(), sign_ins, "{title}: Return signed in");
        assert!(panel_is_open(cx), "{title}: Return handed over");

        keys(cx, panel, "enter");
        let copies = picked == CommandId::ENTRY_COPY_PASSWORD;
        assert_eq!(panel_is_open(cx), copies, "{title}: the answer");
        assert_eq!(app.copied().0, writes + usize::from(copies), "{title}");
        let signs_in = picked == CommandId::ENTRY_SAP_LOGIN;
        assert_eq!(launches().len(), sign_ins + usize::from(signs_in));
        cx.update(close);
        vm.update(cx, |vm, _| vm.forget());
        cx.run_until_parked();
    }
}

#[gpui::test]
fn copies_go_through_the_clipboard_service_and_keep_the_panel_open(cx: &mut TestAppContext) {
    let mut entries = sample();
    entries.push(
        entry("Two factor")
            .password("sp-2fa")
            .field("otp", "otpauth://totp/X?secret=JBSWY3DPEHPK3PXP"),
    );
    let app = open_app(cx, &entries);
    let panel = app.open_panel(cx);
    let note = status;

    type_into(cx, panel, "salesforce");
    keys(cx, panel, "cmd-shift-c");
    assert_eq!(app.copied(), (1, Some("sp-sales".to_string())));
    assert!(
        cx.update(|cx| ClipboardService::handle(cx).read(cx).deadline())
            .is_some(),
        "the copy has a clear timer"
    );
    assert!(panel_is_open(cx), "a copy keeps the panel open");
    assert_eq!(note(cx), Some(tr!("quick.footer.copied.password")));

    keys(cx, panel, "cmd-c");
    assert_eq!(app.copied(), (2, Some("nora@example.com".to_string())));
    assert_eq!(note(cx), Some(tr!("quick.footer.copied.user")));

    empty_the_search(cx, panel);
    type_into(cx, panel, "two factor");
    keys(cx, panel, "alt-cmd-c");
    let (writes, code) = app.copied();
    assert_eq!(writes, 3);
    let code = code.expect("a code");
    assert!(
        code.len() == 6 && code.chars().all(|c| c.is_ascii_digit()),
        "the code, without the space the display puts in: {code:?}"
    );
    assert_eq!(note(cx), Some(tr!("quick.footer.copied.one_time_code")));
    assert!(panel_is_open(cx));

    // Moving the selection takes the note away.
    empty_the_search(cx, panel);
    keys(cx, panel, "down");
    assert_eq!(note(cx), None);
}

/// See [`run_in_own_home`]. A test that saves the settings runs in a child,
/// so no other test reads the file it writes.
fn in_a_home_of_its_own(test: &str) -> bool {
    run_in_own_home(module_path!(), test)
}

/// Runs the test called `test` in `module` again in a child process whose
/// home and temporary folder are a new, empty directory, and returns `false`
/// once that run has passed. In the child it returns `true`, and the test
/// goes on there.
pub(crate) fn run_in_own_home(module: &str, test: &str) -> bool {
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
    let module = module.split_once("::").map_or(module, |(_, rest)| rest);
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

/// A copy from the panel is cleared after the time the settings give, as a
/// copy from the main window is. The test saves 17 seconds, which no preset
/// offers, so the time can only come from the settings; saving them is why
/// it runs in a home of its own.
#[gpui::test]
fn a_copy_is_cleared_after_the_time_the_settings_give(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("a_copy_is_cleared_after_the_time_the_settings_give") {
        return;
    }
    let app = open_app(cx, &sample());
    cx.update(|cx| {
        crate::app::with_shared_shell(cx, |shell, cx| {
            shell.update_settings(|settings| settings.clipboard_clear_secs = Some(17), cx);
        })
    })
    .expect("the main window's shell");
    cx.run_until_parked();
    let panel = app.open_panel(cx);
    type_into(cx, panel, "salesforce");
    keys(cx, panel, "cmd-shift-c");
    assert_eq!(app.copied(), (1, Some("sp-sales".to_string())));
    let left = cx
        .update(|cx| ClipboardService::handle(cx).read(cx).deadline())
        .expect("the copy has a clear timer")
        .saturating_duration_since(cx.executor().now());
    assert!(
        left > Duration::from_secs(10) && left <= Duration::from_secs(17),
        "the copy is cleared in {left:?}, the settings say 17 s"
    );

    cx.executor().advance_clock(Duration::from_secs(16));
    cx.run_until_parked();
    assert_eq!(
        app.copied().1.as_deref(),
        Some("sp-sales"),
        "cleared before the 17 s were up"
    );
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(app.copied().1, None, "still on the pasteboard after 17 s");
    assert!(!cx.update(|cx| ClipboardService::handle(cx).read(cx).has_pending()));
}

/// The time a copy stays and whether the Mac password may unlock are the
/// user's own also when there is no main window. Both used to come from the
/// main window's shell, and without one the panel went by the defaults.
#[gpui::test]
fn the_panel_goes_by_the_settings_without_a_main_window(cx: &mut TestAppContext) {
    let (_state, pasteboard) = open_app_without_a_window(cx, &sample());
    assert!(
        cx.update(|cx| crate::app::with_shared_shell(cx, |_, _| ()))
            .is_none()
    );
    cx.update(|cx| {
        change_in_memory(cx, |settings| {
            settings.clipboard_clear_secs = Some(17);
            settings.biometric_allow_passcode_fallback = false;
        })
    });
    assert!(!cx.update(super::locked::allow_device_passcode));

    cx.update(open);
    cx.run_until_parked();
    let panel = panel_window(cx).expect("the panel opens without a main window");
    type_into(cx, panel, "salesforce");
    keys(cx, panel, "cmd-shift-c");
    assert_eq!(pasteboard.ledger().text.as_deref(), Some("sp-sales"));
    cx.executor().advance_clock(Duration::from_secs(16));
    cx.run_until_parked();
    assert_eq!(
        pasteboard.ledger().text.as_deref(),
        Some("sp-sales"),
        "cleared before the 17 s were up"
    );
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(pasteboard.ledger().text, None, "still there after 17 s");
}

/// The roles that make VoiceOver read a node out as soon as it changes.
fn announces(role: Option<Role>) -> bool {
    matches!(
        role,
        Some(Role::Alert | Role::Status | Role::Log | Role::Marquee | Role::Timer)
    )
}

/// What the panel has to say goes into its bar, what failed too, where
/// VoiceOver reads it out, and nowhere else: no copy, failed copy, refused website or sign-in puts up a
/// notification, in the panel or in
/// the main window, and neither a row nor the group around the list is a
/// live region or has a role that announces itself.
#[gpui::test]
fn what_the_panel_says_stays_in_its_bar(cx: &mut TestAppContext) {
    let mut entries = sample();
    entries.push(entry("Locker").user("nobody"));
    entries.push(entry("Script portal").url("javascript:alert(1)"));
    let app = open_app(cx, &entries);
    let panel = app.open_panel(cx);
    let vm = app.vm(cx);
    for (query, keystrokes, said, failed) in [
        (
            "salesforce",
            "cmd-shift-c",
            Some(tr!("quick.footer.copied.password")),
            None,
        ),
        (
            "salesforce",
            "cmd-c",
            Some(tr!("quick.footer.copied.user")),
            None,
        ),
        (
            "locker",
            "cmd-shift-c",
            None,
            Some(crate::ui::vm::panel::PanelError::NothingToCopy(
                crate::ui::vm::panel::Value::Password,
            )),
        ),
        (
            "script portal",
            "",
            None,
            Some(crate::ui::vm::panel::PanelError::WebsiteFailed),
        ),
    ] {
        if !app.query(cx).is_empty() {
            empty_the_search(cx, panel);
        }
        type_into(cx, panel, query);
        heard();
        if keystrokes.is_empty() {
            open_address(cx, panel);
        } else {
            keys(cx, panel, keystrokes);
        }
        let step = format!("{query}, {keystrokes}");
        assert_eq!(status(cx), said, "{step}: the bar says it");
        let aloud = match (&said, failed) {
            (Some(said), _) => Some((said.to_string(), Live::Polite)),
            (None, Some(error)) => Some((error.text().to_string(), Live::Assertive)),
            (None, None) => None,
        };
        assert_eq!(heard().pop(), aloud, "{step}: VoiceOver reads it out");
        assert_eq!(
            bar(cx).notice,
            failed.map(|error| BarNotice::Failed(error.text())),
            "{step}: the bar says what failed"
        );
        assert_eq!(window_says(cx), [None, None], "{step}: the main window");

        // The rows and the group, drawn with that sentence in the bar.
        let model = vm.read_with(cx, |vm, _| vm.clone());
        let nodes: Vec<(String, Option<Role>, bool)> = probe::in_frame(cx, move |window, cx| {
            let mut nodes = Vec::new();
            for (index, row) in rows_of(&model).into_iter().enumerate() {
                let (role, node) = probe::node(RenderOnce::render(row, window, cx));
                nodes.push((format!("row {index}"), role, node.live().is_some()));
            }
            let groups = RefCell::new(vec![
                group_of(&model, window, cx),
                group_of(&model, window, cx),
            ]);
            let make = || groups.borrow_mut().pop().expect("a group for each read");
            for part in SearchGroup::parts(make, window, cx) {
                nodes.push((part.name.to_string(), part.role, part.node.live().is_some()));
            }
            nodes
        });
        assert!(nodes.iter().any(|(name, _, _)| name == "row 0"), "{step}");
        for (name, role, live) in nodes {
            assert!(!announces(role), "{step}: the {name} is {role:?}");
            assert!(!live, "{step}: the {name} is live");
        }
    }

    // Signing in hands over to SAP GUI and closes the panel, quietly too.
    keys(cx, panel, "escape");
    type_into(cx, panel, "nhq");
    keys(cx, panel, "enter");
    assert!(!panel_is_open(cx));
    let says = window_says(cx);
    assert_eq!(says, [None, None], "signing in from the panel");
}

/// No notification and no live region in the panel's code either, so a
/// path the tests above do not drive is held too. What failed is read out,
/// and that is the bar's work (`action_bar.rs`), so the panel's own files
/// have nothing of the kind.
#[test]
fn the_panel_builds_no_notification_and_no_live_region() {
    let mut found = Vec::new();
    for (file, code) in panel_sources() {
        for (at, line) in code.lines().enumerate() {
            for forbidden in [
                "notification",
                "Notification",
                "Role::Alert",
                "Role::Status",
                "Role::Log",
                "Role::Marquee",
                "Role::Timer",
                "set_live(",
                "Live::",
            ] {
                if line.contains(forbidden) {
                    found.push(format!("{file}:{}: {}", at + 1, line.trim()));
                }
            }
        }
    }
    assert!(
        found.is_empty(),
        "the panel announces something itself: {found:#?}"
    );
}

/// Two rows can stand for the same system, the same SID and client at two
/// customers. While such a row is selected, the bar says how many rows
/// do; while it asks about a production system, it says that instead. A row without a twin gets no such sentence.
#[gpui::test]
fn rows_for_the_same_system_are_counted_in_the_bar(cx: &mut TestAppContext) {
    let app = open_app(
        cx,
        &[
            entry("NHP 100")
                .user("N.WEISS")
                .password("sp-nhp-north")
                .field("SAP_HOST", "nhp-north.example")
                .field("SAP_INSTANCE", "00")
                .starred(),
            entry("NHP 100")
                .user("K.BRAUN")
                .password("sp-nhp-south")
                .field("SAP_HOST", "nhp-south.example")
                .field("SAP_INSTANCE", "00")
                .starred(),
            entry("NHQ 100")
                .user("N.WEISS")
                .password("sp-nhq")
                .field("SAP_HOST", "nhq.example")
                .field("SAP_INSTANCE", "00"),
        ],
    );
    let panel = app.open_panel(cx);
    let two = Some(crate::tp!("quick.results.same_matches", 2));

    // While the bar asks about a production system it does not count.
    assert_eq!(app.selected_title(cx).as_deref(), Some("NHP 100"));
    assert_eq!(status(cx), two, "the first row has a twin");
    keys(cx, panel, "enter");
    assert_eq!(question(cx), sign_in_question());
    assert_eq!(status(cx), None);
    keys(cx, panel, "escape");
    assert_eq!(status(cx), two, "the question is taken back");
    assert_eq!(
        main_action(cx),
        Some(CommandId::ENTRY_SAP_LOGIN),
        "Return signs in"
    );

    // Typed, both NHP 100 rows come first; each has the other as its twin.
    type_into(cx, panel, "nhp 100");
    assert_eq!(status(cx), two);
    let text = action_bar(&bar(cx)).description_text();
    let words = crate::tp!("quick.results.same_matches", 2);
    assert!(
        text.contains(words.as_ref()),
        "the selected row's description says it: {text}"
    );
    keys(cx, panel, "down");
    assert_eq!(app.selected_title(cx).as_deref(), Some("NHP 100"));
    assert_eq!(status(cx), two, "the second NHP 100");

    // NHQ 100 has no twin, also in a list whose first row has one.
    keys(cx, panel, "escape");
    type_into(cx, panel, "100");
    assert_eq!(status(cx), two);
    keys(cx, panel, "cmd-3");
    assert_eq!(app.selected_title(cx).as_deref(), Some("NHQ 100"));
    assert_eq!(status(cx), None);
}

/// Two customers' systems with the same SID and client, told apart only by
/// their titles: the bar names the title of the selected one with its
/// user, and counts the rows. In the bar a title too long for the line loses
/// its middle behind the system and the client, so those, its end, the user
/// and the count stay. A row with the same title as the only other one gains
/// nothing from naming it and keeps the sentence with the system. A protected
/// SID or client pairs with nothing.
#[gpui::test]
fn the_bar_names_the_title_when_two_customers_share_a_system(cx: &mut TestAppContext) {
    const LONG: &str = "P02 100 Lindenau Beteiligungsgesellschaft für Hafenlogistik mbH, Werk Nord";
    let system = |title: &'static str| {
        entry(title)
            .user("N.WEISS")
            .password("sp-p01")
            .field("SAP_HOST", "p01.example")
            .field("SAP_INSTANCE", "00")
            .field("SAP_CLIENT", "100")
    };
    let with_sid = |title, sid| system(title).field("SAP_SID", sid);
    let app = open_app(
        cx,
        &[
            system("P01 100 Falkenried"),
            system("P01 100 Lindenau"),
            system("P02 100 Falkenried"),
            system(LONG),
            system("P03 100"),
            system("P03 100"),
            system("P04 100"),
            // Titles that do not begin with the system. An empty one is
            // "Untitled". The search finds them by their address.
            with_sid("Finance", "P05").url("https://p05.example"),
            with_sid("Payroll", "P05").url("https://p05.example"),
            with_sid("", "P06").url("https://p06.example"),
            system("P06 100 Backup"),
            entry("Hidden twin")
                .user("N.WEISS")
                .password("sp-hidden")
                .protected("SAP_SID", "P04")
                .protected("SAP_CLIENT", "100")
                .notes("P04 100"),
        ],
    );
    let panel = app.open_panel(cx);
    let said = |cx: &mut TestAppContext| (words(cx).unwrap_or_default(), status(cx));
    let two = Some(crate::tp!("quick.results.same_matches", 2));

    type_into(cx, panel, "p01");
    for title in ["P01 100 Falkenried", "P01 100 Lindenau"] {
        assert_eq!(app.selected_title(cx).as_deref(), Some(title));
        assert_eq!(
            said(cx),
            (
                tr!("quick.footer.sap_login", target = title, user = "N.WEISS"),
                two.clone()
            )
        );
        keys(cx, panel, "down");
    }

    keys(cx, panel, "escape");
    type_into(cx, panel, "p02 lindenau");
    // Only listed rows count: alone in the list, it needs no title.
    assert_eq!(said(cx).1, None);
    keys(cx, panel, "escape");
    type_into(cx, panel, "p02");
    drawn_texts();
    keys(cx, panel, "down");
    let shown = drawn_texts();
    assert_eq!(app.selected_title(cx).as_deref(), Some(LONG));
    let (words, count) = said(cx);
    assert_eq!(count, two);
    assert!(words.contains(LONG), "VoiceOver reads all of it: {words}");
    let count = apps::bounds(cx, panel, "fp-action-bar-said");
    let status = apps::bounds(cx, panel, "fp-action-bar-status");
    let shown = shown.last().expect("the sentence is drawn last");
    assert!(!shown.contains(LONG), "{shown}");
    for kept in ["P02 100 ", "Nord", "N.WEISS"] {
        assert!(shown.contains(kept), "{kept} is cut from {shown}");
    }
    assert_eq!(count.top(), status.top(), "the count is pushed out");
    assert!(count.right() <= status.right(), "the count is cut");

    keys(cx, panel, "escape");
    type_into(cx, panel, "p03");
    let by_system = |sid: &'static str| {
        tr!(
            "quick.footer.sap_login",
            target = tr!("quick.footer.sap_system", sid = sid, client = "100"),
            user = "N.WEISS"
        )
    };
    assert_eq!(said(cx), (by_system("P03"), two));

    // The system and its client stand in the sentence whatever the title is.
    for (search, title, target) in [
        ("p05", "Finance", "P05 100 Finance"),
        ("p05", "Payroll", "P05 100 Payroll"),
        ("p06", "P06 100 Backup", "P06 100 Backup"),
        ("p06", "Untitled", "P06 100 Untitled"),
    ] {
        keys(cx, panel, "escape");
        type_into(cx, panel, search);
        let titles = app.titles(cx);
        assert_eq!(titles.len(), 2, "{titles:?}");
        let at = titles.iter().position(|listed| listed == title);
        let at = at.unwrap_or_else(|| panic!("{title:?} in {titles:?}"));
        keys(cx, panel, &format!("cmd-{}", at + 1));
        let login = tr!("quick.footer.sap_login", target = target, user = "N.WEISS");
        assert_eq!(said(cx).0, login, "{title:?}");
    }

    // An empty search lists the hidden one next to P04 100 too.
    keys(cx, panel, "escape");
    let at = app
        .titles(cx)
        .iter()
        .position(|title| title == "P04 100")
        .expect("listed");
    assert!(app.titles(cx).contains(&"Hidden twin".to_string()));
    keys(cx, panel, &format!("cmd-{}", at + 1));
    assert_eq!(said(cx), (by_system("P04"), None));
}

/// The search field's own Cut does nothing in the panel, from a key or a
/// menu. Its Copy means what Cmd+C means: with text selected, that text, the
/// ordinary way; with none, the user name, through the clipboard service.
#[gpui::test]
fn the_search_fields_own_copy_and_cut_go_by_the_panels_rules(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    let panel = app.open_panel(cx);
    type_into(cx, panel, "nhq");
    keys(cx, panel, "cmd-a cmd-x");
    assert_eq!(cx.read_from_clipboard(), None, "Cut wrote the search");
    assert_eq!(app.query(cx), "nhq", "Cut took the search away");

    // As the menus send them.
    cx.dispatch_action(panel, gpui_component::input::Cut);
    cx.run_until_parked();
    assert_eq!(cx.read_from_clipboard(), None, "Cut wrote the search");
    assert_eq!(app.query(cx), "nhq", "Cut took the search away");
    keys(cx, panel, "right");
    look(cx, panel);
    cx.dispatch_action(panel, gpui_component::input::Copy);
    cx.run_until_parked();
    assert_eq!(cx.read_from_clipboard(), None, "Copy wrote the search");
    assert_eq!(
        app.copied(),
        (1, Some("N.WEISS".to_string())),
        "Copy copies the user name, through the clipboard service"
    );
    assert_eq!(app.query(cx), "nhq");
}

#[gpui::test]
fn a_copy_marks_the_entry_as_recently_used(cx: &mut TestAppContext) {
    let app = open_app(cx, &sample());
    let panel = app.open_panel(cx);
    type_into(cx, panel, "webmail");
    keys(cx, panel, "cmd-shift-c");
    assert_eq!(app.recently_used(cx), ["Webmail"]);
    empty_the_search(cx, panel);
    type_into(cx, panel, "vpn");
    keys(cx, panel, "cmd-c");
    assert_eq!(app.recently_used(cx), ["Nordhafen VPN", "Webmail"]);
}

/// No window writes to the pasteboard itself. The panel and the main window
/// each have one place that hands a value to the clipboard service.
#[test]
fn the_panel_never_touches_the_pasteboard() {
    let import = "use crate::app::services::clipboard::ClipboardService;";
    // Empty, so that nothing gets into a field for words from memory.
    let no_paste =
        "fn paste(&mut self, _: gpui::ClipboardItem, _: &mut Window, _: &mut Context<Self>) {}";
    let mut found = Vec::new();
    let mut secret_writes = Vec::new();
    for (file, code) in panel_sources() {
        for (at, line) in code.lines().enumerate() {
            let line = line.trim();
            for forbidden in [
                "write_to_clipboard",
                "read_from_clipboard",
                "ClipboardItem",
                "Pasteboard",
                "write_text",
                "set_clipboard",
            ] {
                if line.contains(forbidden) && line != no_paste {
                    found.push(format!("{file}:{}: {line}", at + 1));
                }
            }
            // The one way in is the clipboard service's import. The setting
            // for the clear timer is the only other name with the word.
            // The main window also hears from the service, for the countdown
            // it shows.
            let rest = line.replace("clipboard_clear_secs", "");
            let follows = file.ends_with("windows/main/mod.rs");
            if rest.contains("clipboard") && line != import && !follows {
                found.push(format!("{file}:{}: {line}", at + 1));
            }
            if line.contains("write_secret(") {
                secret_writes.push(
                    file.rsplit_once("/windows/")
                        .map(|(_, file)| file.to_string()),
                );
            }
        }
    }
    assert!(
        found.is_empty(),
        "a window reaches the pasteboard: {found:#?}"
    );
    secret_writes.sort();
    assert_eq!(
        secret_writes.iter().flatten().collect::<Vec<_>>(),
        ["main/copy.rs", "panel/view.rs"],
        "every copy goes through one write_secret of its window"
    );
}

#[gpui::test]
fn only_http_and_https_open(cx: &mut TestAppContext) {
    let app = open_app(
        cx,
        &[
            entry("Script portal").url("javascript:alert(1)"),
            entry("Local file").url("file:///etc/passwd"),
            entry("Plain portal").url("https://portal.example/login"),
        ],
    );
    for title in ["Script portal", "Local file"] {
        let panel = app.open_panel(cx);
        if !app.query(cx).is_empty() {
            keys(cx, panel, "escape");
        }
        type_into(cx, panel, title);
        assert_eq!(app.selected_title(cx).as_deref(), Some(title));
        assert_eq!(
            main_action(cx),
            Some(CommandId::ENTRY_SHOW_IN_APP),
            "{title}: Return offers no website"
        );
        open_address(cx, panel);
        assert_eq!(cx.opened_url(), None, "{title} opened");
        assert!(panel_is_open(cx), "{title}: the panel stays open");
        let error = app.vm(cx).read_with(cx, |vm, _| vm.error());
        assert_eq!(
            error.map(crate::ui::vm::panel::PanelError::text),
            Some(tr!("quick.error.website_failed"))
        );
        cx.update(close);
        cx.run_until_parked();
    }
    let panel = app.open_panel(cx);
    keys(cx, panel, "escape");
    type_into(cx, panel, "plain portal");
    keys(cx, panel, "enter");
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://portal.example/login")
    );
}

/// The panel never activates the app. It makes its own window key in one
/// place, after the Touch ID dialog took that from it (`take_key` in
/// `locked.rs`); that brings the panel forward, not the app.
#[test]
fn the_panel_never_activates_the_app() {
    let mut found = Vec::new();
    let mut shown = 0;
    let mut key_again = 0;
    // The settings, the first start, "About FerrisPass" and the one that connects
    // a vault are windows of the app: they come to the front with it, they close,
    // and the first start makes room for the main window.
    let own = [
        "windows/start/window.rs",
        "windows/about.rs",
        "windows/connect/window.rs",
    ];
    let panel = panel_sources().into_iter().filter(|(file, _)| {
        !file.contains("/windows/settings/") && !own.iter().any(|own| file.ends_with(own))
    });
    for (file, code) in panel {
        let answered = code.find("fn take_key(").map(|start| {
            let body = probe::braced(&code[start..]);
            let at = body.as_ptr() as usize - code.as_ptr() as usize;
            at..at + body.len()
        });
        let mut offset = 0;
        for (at, line) in code.lines().enumerate() {
            let range = offset..offset + line.len();
            offset += line.len() + 1;
            for forbidden in [
                "activate(",
                "activate_window(",
                "request_window_close",
                "cx.hide(",
            ] {
                if !line.contains(forbidden) {
                    continue;
                }
                let in_answered = answered
                    .as_ref()
                    .is_some_and(|body| body.start <= range.start && range.end <= body.end);
                if forbidden == "activate_window(" && in_answered && file.ends_with("locked.rs") {
                    key_again += line.matches(forbidden).count();
                    continue;
                }
                found.push(format!("{file}:{}: {}", at + 1, line.trim()));
            }
        }
        let calls = code.matches("show_main_window").count();
        if calls > 0 {
            let start = code
                .find("fn show_in_app(")
                .unwrap_or_else(|| panic!("{file} shows the main window outside show_in_app"));
            let body = probe::braced(&code[start..]);
            assert_eq!(
                body.matches("show_main_window").count(),
                calls,
                "{file} shows the main window outside show_in_app"
            );
            shown += calls;
        }
    }
    assert!(found.is_empty(), "the panel activates the app: {found:#?}");
    assert_eq!(shown, 1, "Cmd+O is the one way to the main window");
    assert_eq!(
        key_again, 1,
        "the panel takes key status back once, after Touch ID"
    );
}

use crate::app::services::menubar;
use crate::platform::status_item::fake as item;

thread_local! {
    static PAINT: RefCell<Option<BarStatus>> = const { RefCell::new(None) };
}

// Observe the flag in the paint callback itself. By the time the test
// executor parks, opening, painting and the deferred write have all run.
pub(super) fn check_before_first_paint(cx: &mut gpui::App) {
    let settings = SettingsStore::handle(cx).read(cx).get();
    assert!(!settings.notch_hint_shown, "marked before the first paint");
}

pub(super) fn record_hint(status: BarStatus) {
    PAINT.replace(Some(status));
}

pub(super) fn clear_painted_hint() {
    PAINT.take();
}

pub(super) fn painted_hint() -> Option<gpui::SharedString> {
    PAINT.with_borrow(|painted| match painted {
        Some(BarStatus::Note(text)) => Some(text.clone()),
        Some(other) => panic!("the hint is no plain note: {other:?}"),
        None => None,
    })
}

pub(super) fn install_item(cx: &mut TestAppContext, state: Entity<AppState>) {
    assert!(std::env::var_os("FERRISPASS_TEST_OWN_HOME").is_some());
    PAINT.take();
    item::enable();
    item::set_item_screen_has_notch(true);
    cx.update(|cx| menubar::install(state, cx));
    cx.run_until_parked();
}

pub(super) fn quick_key(cx: &mut TestAppContext) {
    use crate::autotype::hotkey::{fake, parse_combo};
    PAINT.take();
    fake::send(global_hotkey::GlobalHotKeyEvent {
        id: parse_combo(crate::app::shortcuts::QUICK_ACCESS_DEFAULT)
            .unwrap()
            .id(),
        state: global_hotkey::HotKeyState::Pressed,
    });
    cx.executor().advance_clock(Duration::from_millis(40));
    cx.run_until_parked();
}

pub(super) fn open_with_overflow_hint(
    cx: &mut TestAppContext,
    state: Entity<AppState>,
) -> AnyWindowHandle {
    install_item(cx, state);
    quick_key(cx);
    assert_eq!(
        painted_hint(),
        Some(tr!("menubar.notch.maybe_hidden", shortcut = "⌃⌥⌘P"))
    );
    panel_window(cx).expect("opened from the shortcut")
}

fn shown(cx: &mut TestAppContext) -> bool {
    cx.update(|cx| SettingsStore::handle(cx).read(cx).get().notch_hint_shown)
}

#[gpui::test]
fn the_hint_shows_once_and_never_again(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("the_hint_shows_once_and_never_again") {
        return;
    }
    let app = open_app(cx, &sample());
    open_with_overflow_hint(cx, app.state);
    assert!(shown(cx));
    assert!(crate::app::settings::load().notch_hint_shown);
    quick_key(cx);
    assert!(!panel_is_open(cx));
    assert!(cx.update(|cx| for_test(cx).1.unwrap().read(cx).hint.is_none()));
    quick_key(cx);
    assert!(panel_is_open(cx));
    assert!(painted_hint().is_none());
    assert_eq!(item::visibility_reads(), 1);
}

#[gpui::test]
fn the_hint_is_marked_shown_only_after_it_was_drawn(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("the_hint_is_marked_shown_only_after_it_was_drawn") {
        return;
    }
    let app = open_app(cx, &sample());
    install_item(cx, app.state);
    assert!(cx.update(menubar::notch_hint_due));
    cx.run_until_parked();
    assert!(!panel_is_open(cx));
    assert!(!shown(cx));
    assert!(!crate::app::settings::load().notch_hint_shown);
    quick_key(cx);
    assert!(painted_hint().is_some());
    assert!(shown(cx));
}

#[gpui::test]
fn a_click_on_the_item_never_shows_the_hint(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("a_click_on_the_item_never_shows_the_hint") {
        return;
    }
    let app = open_app(cx, &sample());
    install_item(cx, app.state);
    item::click();
    cx.run_until_parked();
    assert!(panel_is_open(cx));
    assert!(painted_hint().is_none());
    assert!(!shown(cx));
    assert_eq!(item::visibility_reads(), 0);
    quick_key(cx);
    assert!(!panel_is_open(cx));
    assert_eq!(item::visibility_reads(), 0);
    quick_key(cx);
    assert!(painted_hint().is_some());
}

#[gpui::test]
fn the_hint_waits_while_the_shortcut_is_off(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("the_hint_waits_while_the_shortcut_is_off") {
        return;
    }
    let app = open_app(cx, &sample());
    install_item(cx, app.state);
    cx.update(|cx| {
        crate::app::with_shared_shell(cx, |shell, cx| {
            shell.update_settings(|s| s.quick_access_hotkey_enabled = false, cx);
        });
    });
    cx.run_until_parked();
    assert!(!cx.update(menubar::notch_hint_due));
    assert!(!shown(cx));
    assert_eq!(item::visibility_reads(), 0);
    crate::autotype::hotkey::fake::refuse(crate::app::shortcuts::QUICK_ACCESS_DEFAULT);
    cx.update(|cx| {
        crate::app::with_shared_shell(cx, |shell, cx| {
            shell.update_settings(|s| s.quick_access_hotkey_enabled = true, cx);
        });
    });
    cx.run_until_parked();
    assert!(!cx.update(menubar::notch_hint_due));
    assert!(!shown(cx));
    assert_eq!(item::visibility_reads(), 0);
}

#[gpui::test]
fn the_notch_is_read_only_when_the_shortcut_opens_the_panel(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("the_notch_is_read_only_when_the_shortcut_opens_the_panel") {
        return;
    }
    let app = open_app(cx, &sample());
    install_item(cx, app.state);
    item::set_item_screen_has_notch(false);
    for _ in 0..10 {
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
    }
    assert_eq!(item::visibility_reads(), 0);
    quick_key(cx);
    assert!(panel_is_open(cx));
    assert!(painted_hint().is_none());
    assert_eq!(item::visibility_reads(), 1);
    quick_key(cx);
    assert_eq!(item::visibility_reads(), 1);
    item::set_item_screen_has_notch(true);
    quick_key(cx);
    assert!(painted_hint().is_some());
    assert_eq!(item::visibility_reads(), 2);
    quick_key(cx);
    quick_key(cx);
    assert!(painted_hint().is_none());
    assert_eq!(item::visibility_reads(), 2);
}

#[gpui::test]
fn the_hint_carries_the_shortcut_and_nothing_from_the_vault(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("the_hint_carries_the_shortcut_and_nothing_from_the_vault") {
        return;
    }
    let app = open_app_at(
        cx,
        "/nonexistent/ferrispass-panel-tests/SENTINEL-VAULT-7Qx.kdbx",
        &[entry("SENTINEL-TITLE-7Qx")
            .user("SENTINEL-USER-7Qx")
            .url("https://sentinel-7qx.invalid")],
    );
    install_item(cx, app.state.clone());
    let expected = tr!("menubar.notch.maybe_hidden", shortcut = "⌃⌥⌘P");
    quick_key(cx);
    assert_eq!(painted_hint(), Some(expected.clone()));
    quick_key(cx);
    app.state.update(cx, |state, cx| {
        let _ = state.lock_vault(cx);
    });
    cx.run_until_parked();
    assert!(!app.state.read_with(cx, |s, _| s.has_any_unlocked()));
    // Simulate a first opening with the same vault locked.
    cx.update(|cx| {
        crate::app::with_shared_shell(cx, |shell, cx| {
            shell.update_settings(|s| s.notch_hint_shown = false, cx);
        });
    });
    cx.run_until_parked();
    quick_key(cx);
    assert_eq!(painted_hint(), Some(expected));
}

#[gpui::test]
fn the_hint_stays_dismissed_when_the_settings_write_fails(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("the_hint_stays_dismissed_when_the_settings_write_fails") {
        return;
    }
    let app = open_app(cx, &sample());
    let dir = crate::sync::config::app_support_dir().unwrap();
    assert!(dir.starts_with(std::env::var_os("HOME").unwrap()));
    std::fs::create_dir_all(dir.join("settings.json.tmp")).unwrap();
    let slip = |cx: &mut TestAppContext| {
        let [_, slip] = window_says(cx);
        slip
    };
    open_with_overflow_hint(cx, app.state);
    assert_eq!(slip(cx), None, "the implicit save should stay quiet");
    assert!(shown(cx));
    assert!(!crate::app::settings::load().notch_hint_shown);
    quick_key(cx);
    quick_key(cx);
    assert!(panel_is_open(cx));
    assert!(painted_hint().is_none());
    assert_eq!(item::visibility_reads(), 1);

    // With the same broken path a deliberate change must still report
    // the failure, even when the reminder was already dismissed.
    quick_key(cx);
    cx.update(|cx| {
        crate::app::with_shared_shell(cx, |shell, cx| {
            shell.update_settings(|settings| settings.quick_access_hotkey_enabled = false, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(slip(cx), Some(tr!("notice.settings_not_saved")));
    assert!(shown(cx));
}

#[gpui::test]
fn the_hint_only_changes_its_own_setting(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("the_hint_only_changes_its_own_setting") {
        return;
    }
    use crate::app::settings::{self, AppSettings};
    let app = open_app(cx, &sample());
    let path = crate::sync::config::app_support_dir()
        .unwrap()
        .join("settings.json");
    // A newer save reached disk before the reminder did.
    let mut disk = serde_json::to_value(AppSettings {
        auto_lock_secs: Some(73),
        ..Default::default()
    })
    .unwrap();
    disk["future_setting"] = true.into();
    std::fs::write(&path, disk.to_string()).unwrap();
    open_with_overflow_hint(cx, app.state);
    disk["notch_hint_shown"] = true.into();
    let actual: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(actual["auto_lock_secs"], disk["auto_lock_secs"]);
    assert_eq!(actual, disk);
    assert!(settings::load().notch_hint_shown);
}

#[gpui::test]
fn the_hint_is_not_replayed_after_restart(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("the_hint_is_not_replayed_after_restart") {
        return;
    }
    use crate::app::settings::{self, AppSettings};
    settings::save(&AppSettings {
        notch_hint_shown: true,
        ..Default::default()
    })
    .unwrap();
    let app = open_app(cx, &sample());
    install_item(cx, app.state);
    assert!(shown(cx));
    quick_key(cx);
    assert!(panel_is_open(cx));
    assert!(painted_hint().is_none());
    assert_eq!(item::visibility_reads(), 0);
}
