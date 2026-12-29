//! The main window as the app shows it: the shell with a test vault and the
//! view in it, driven by keys and by the mouse.

mod a_sync;
mod add_vault;
mod after_an_update;
mod asked;
mod asks_on_the_page;
mod at_once;
pub(super) mod blank_names;
mod code;
mod commands;
mod damaged;
mod decide;
mod decide_keys;
mod decided;
mod differences;
mod differences_elsewhere;
mod differences_list;
mod drag;
mod drawing;
mod files;
mod first_frame;
mod first_star;
mod folders;
mod follows;
mod foot;
mod held_file;
mod into_the_form;
mod keys_in_the_sidebar;
mod many;
mod menu_bar;
mod menus;
mod much;
mod no_entry;
mod not_synced;
mod one_thing;
mod other_commands;
mod pages;
mod presses;
mod questions;
mod quick_access;
mod row_menu;
mod secrets;
mod security;
mod security_by_hand;
mod signed_out;
mod switcher;
mod the_match;
mod to_the_questions;
mod trash;
pub(crate) mod unsaved;
mod unseen;
mod update_hint;
mod versions;
mod way_back;
mod whats_new;

use std::path::PathBuf;
use std::time::Duration;

use ::keepass::db::{Database, EntryMut, GroupMut, fields};
use gpui::{
    AnyWindowHandle, AppContext as _, Bounds, ClickEvent, Context, Entity, Focusable as _,
    KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, Pixels, Point, ScrollDelta, ScrollEvent,
    TestAppContext, VisualTestContext, Window, WindowVisibility, point,
};

use super::*;
use crate::app::actions;
use crate::app::services::lock::{LockReason, lock_all};
use crate::app::{OpenVaultId, Overlay, VaultStatus};
use crate::clipboard::{AccessBehavior, fake::FakePasteboard};
use crate::keepass::repository::snapshot_from_database;
use crate::keepass::{FAVORITE_TAG, VaultDocument};
use crate::platform::{key_repeat, last_picture};
use crate::ui::vm::main::{EndDoes, FieldId};
use crate::ui::vm::question::QUESTION_RESTS;
use crate::ui::windows::panel::tests::{apps, launches};

/// The folder does not exist, so nothing is ever written there.
const FOLDER: &str = "/nonexistent/ferrispass-main-window-tests";

/// An entry of a test vault.
#[derive(Clone, Default)]
pub(super) struct New {
    title: String,
    user: String,
    password: String,
    url: String,
    notes: String,
    code: bool,
    starred: bool,
    tags: Vec<String>,
    /// In UTC, as the file has it.
    expires: Option<chrono::NaiveDateTime>,
    fields: Vec<(String, String, bool)>,
    files: Vec<String>,
}

pub(super) fn new(title: &str) -> New {
    New {
        title: title.into(),
        ..New::default()
    }
}

impl New {
    pub fn login(mut self, user: &str, password: &str) -> Self {
        (self.user, self.password) = (user.into(), password.into());
        self
    }

    pub fn url(mut self, url: &str) -> Self {
        self.url = url.into();
        self
    }

    pub fn notes(mut self, notes: &str) -> Self {
        self.notes = notes.into();
        self
    }

    pub fn code(mut self) -> Self {
        self.code = true;
        self
    }

    pub fn starred(mut self) -> Self {
        self.starred = true;
        self
    }

    pub fn tag(mut self, tag: &str) -> Self {
        self.tags.push(tag.into());
        self
    }

    pub fn tags(mut self, tags: &[&str]) -> Self {
        self.tags = tags.iter().map(|tag| tag.to_string()).collect();
        self
    }

    pub fn expires(mut self, at: Option<chrono::NaiveDateTime>) -> Self {
        self.expires = at;
        self
    }

    pub fn field(mut self, key: &str, value: &str) -> Self {
        self.fields.push((key.into(), value.into(), false));
        self
    }

    pub fn secret(mut self, key: &str, value: &str) -> Self {
        self.fields.push((key.into(), value.into(), true));
        self
    }

    /// A file of this name.
    pub fn file(mut self, name: &str) -> Self {
        self.files.push(name.into());
        self
    }

    /// What SAP GUI needs to sign in.
    pub fn system(self, host: &str, client: &str) -> Self {
        self.field("SAP_HOST", host)
            .field("SAP_INSTANCE", "00")
            .field("SAP_CLIENT", client)
    }

    pub fn add(self, group: &mut GroupMut<'_>) -> String {
        let mut entry = group.add_entry();
        entry.set_unprotected(fields::TITLE, self.title);
        for (key, value) in [
            (fields::USERNAME, self.user),
            (fields::URL, self.url),
            (fields::NOTES, self.notes),
        ] {
            if !value.is_empty() {
                entry.set_unprotected(key, value);
            }
        }
        if !self.password.is_empty() {
            entry.set_protected(fields::PASSWORD, self.password);
        }
        if self.code {
            let seed = "otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&issuer=x";
            entry.set_protected(fields::OTP, seed);
        }
        for (key, value, protected) in self.fields {
            if protected {
                entry.set_protected(key, value);
            } else {
                entry.set_unprotected(key, value);
            }
        }
        for name in self.files {
            entry.add_attachment(name, keepass::db::Value::unprotected(b"a plan".to_vec()));
        }
        entry.tags.extend(self.tags);
        if self.expires.is_some() {
            (entry.times.expires, entry.times.expiry) = (Some(true), self.expires);
        }
        if self.starred {
            entry.tags.push(FAVORITE_TAG.into());
        }
        entry.id().to_string()
    }
}

pub(super) fn vault(fill: impl FnOnce(&mut GroupMut<'_>)) -> VaultDocument {
    let mut database = Database::new();
    fill(&mut database.root_mut());
    let snapshot = snapshot_from_database(&database);
    VaultDocument::new(database, snapshot, "pw".to_string(), None)
}

pub(super) fn folder(
    group: &mut GroupMut<'_>,
    name: &str,
    fill: impl FnOnce(&mut GroupMut<'_>),
) -> String {
    let mut folder = group.add_group();
    folder.name = name.into();
    folder.is_expanded = true;
    fill(&mut folder);
    folder.id().to_string()
}

/// What a sync does to the folder with this name.
#[track_caller]
pub(super) fn change_folder(
    database: &mut Database,
    name: &str,
    change: impl FnOnce(GroupMut<'_>),
) {
    let id = database
        .iter_all_groups()
        .find(|group| group.name == name)
        .map(|group| group.id())
        .expect("a folder of this name");
    change(database.group_mut(id).expect("the folder"));
}

/// What a sync does to the entry with this title.
#[track_caller]
pub(super) fn change_entry(
    database: &mut Database,
    title: &str,
    change: impl FnOnce(EntryMut<'_>),
) {
    let id = database
        .iter_all_entries()
        .find(|entry| entry.get_title() == Some(title))
        .map(|entry| entry.id())
        .expect("an entry with this title");
    change(database.entry_mut(id).expect("the entry"));
}

/// Three systems of a customer and what goes with them. Every value is said
/// once in the whole vault, so that a copy tells which entry it came from.
pub(crate) fn consultant() -> VaultDocument {
    vault(|root| {
        new("Mailbox")
            .login("nora@example.org", "pw-mail")
            .url("https://mail.example.org")
            .add(root);
        folder(root, "Nordhafen AG", |customer| {
            new("NHD 200")
                .login("NWEISS_DEV", "pw-nhd")
                .system("nhd.nordhafen.example", "200")
                .add(customer);
            new("NHP 100")
                .login("N.WEISS", "pw-nhp")
                .system("nhp.nordhafen.example", "100")
                .url("https://nhp.nordhafen.example/start")
                .code()
                .add(customer);
            new("NHQ 100")
                .login("NWEISS_TEST", "pw-nhq")
                .system("nhq.nordhafen.example", "100")
                .url("https://nhq.nordhafen.example/start")
                .code()
                .add(customer);
            new("Ticket portal")
                .login("n.weiss", "pw-tickets")
                .url("https://tickets.nordhafen.example")
                .code()
                .starred()
                .add(customer);
        });
    })
}

/// One entry that can be typed, a note, and one that KeePass was told not to
/// type.
pub(crate) fn some_cannot_be_typed() -> VaultDocument {
    vault(|root| {
        new("Mailbox")
            .login("nora@example.org", "pw-mail")
            .add(root);
        new("Door").notes("It sticks.").add(root);
        let mut router = root.add_entry();
        router.set_unprotected(fields::TITLE, "Router");
        router.set_protected(fields::PASSWORD, "pw-router");
        router.autotype = Some(keepass::db::AutoType {
            enabled: false,
            ..Default::default()
        });
    })
}

/// The app with its main window.
pub(crate) struct App {
    pub state: Entity<AppState>,
    pub view: Entity<MainView>,
    pub window: AnyWindowHandle,
    pub pasteboard: FakePasteboard,
}

pub(super) fn path(name: &str) -> PathBuf {
    format!("{FOLDER}/{name}.kdbx").into()
}

pub(crate) fn open(cx: &mut TestAppContext, document: VaultDocument) -> App {
    let app = open_locked(cx);
    app.unlock(cx, "Work", document);
    app
}

/// What the main window answers, wherever it has room for that, and what the
/// notice of the app says.
pub(crate) fn window_says(cx: &mut TestAppContext) -> [Option<SharedString>; 2] {
    cx.update(|cx| {
        let answer = crate::app::with_shared_shell(cx, |shell, cx| {
            let view = shell.main_view_for_test();
            let view = view.read(cx);
            let news = view.news.clone();
            news.or_else(|| view.host.notices.read(cx).answer())
                .or_else(|| shell.answer_on_the_lock_screen())
        });
        let notice = crate::app::with_shared_state(cx, |state, _| {
            state.notice().map(|(notice, _)| notice.text.clone())
        });
        [answer.flatten(), notice.flatten()]
    })
}

/// The window before a vault is open.
pub(crate) fn open_locked(cx: &mut TestAppContext) -> App {
    crate::autotype::hotkey::fake::reset();
    crate::autotype::typer::fake::take_typed();
    crate::platform::activation::fake::reset();
    crate::platform::status_item::fake::reset();
    apps::reset();
    let pasteboard = FakePasteboard::new(AccessBehavior::Default);
    cx.update(|cx| {
        gpui_component::init(cx);
        actions::init(cx);
        ClipboardService::install_for_test(cx, Box::new(pasteboard.clone()));
    });
    let state = cx.new(|_| AppState::default());
    cx.update(|cx| crate::app::open_main_window_for_test(cx, state.clone()));
    cx.run_until_parked();
    let window = cx
        .update(|cx| actions::main_window(cx))
        .expect("the main window");
    let view = window
        .update(cx, |_, window, cx| {
            window.activate_window();
            crate::app::with_shared_shell(cx, |shell, _| shell.main_view_for_test())
        })
        .expect("the window")
        .expect("its view");
    cx.run_until_parked();
    App {
        state,
        view,
        window,
        pasteboard,
    }
}

impl App {
    pub fn unlock(&self, cx: &mut TestAppContext, name: &str, document: VaultDocument) {
        self.state.update(cx, |state, cx| {
            state.open_for_test(path(name), document);
            cx.notify();
        });
        cx.run_until_parked();
    }

    /// The lock screen fades over a vault that was just unlocked, and no
    /// entry can be used through it.
    pub fn lock_screen_is_gone(&self, cx: &mut TestAppContext) {
        self.wait(cx, Duration::from_millis(400));
    }

    /// A sync changes the vault that is open. It is not drawn yet.
    pub fn the_sync_brings(&self, cx: &mut TestAppContext, change: impl FnOnce(&mut Database)) {
        self.state.update(cx, |state, cx| {
            state.document_for_test().synced_for_test(change);
            cx.notify();
        });
    }

    /// The same, and the window shows it.
    pub fn the_sync_does(&self, cx: &mut TestAppContext, change: impl FnOnce(&mut Database)) {
        self.the_sync_brings(cx, change);
        cx.run_until_parked();
    }

    /// Changes an entry as the editor does, and saves.
    pub fn edit(
        &self,
        cx: &mut TestAppContext,
        key: &EntryKey,
        change: impl FnOnce(&mut crate::keepass::EntryDraft),
    ) {
        self.state.update(cx, |state, cx| {
            state.edit_for_test(key.as_str(), change, cx)
        });
        cx.run_until_parked();
    }

    pub fn see(&self, cx: &mut TestAppContext) -> VisualTestContext {
        VisualTestContext::from_window(self.window, cx)
    }

    /// Runs `f` in the view, as a handler of one of its elements does.
    pub fn with<R>(
        &self,
        cx: &mut TestAppContext,
        f: impl FnOnce(&mut MainView, &mut Window, &mut Context<MainView>) -> R,
    ) -> R {
        let result = self
            .window
            .update(cx, |_, window, cx| {
                self.view.update(cx, |view, cx| f(view, window, cx))
            })
            .expect("the window");
        cx.run_until_parked();
        result
    }

    pub fn keys(&self, cx: &mut TestAppContext, keys: &str) {
        cx.simulate_keystrokes(self.window, keys);
        cx.run_until_parked();
    }

    fn key_down(&self, cx: &mut TestAppContext, key: &str, is_held: bool) {
        // GPUI says it on the event, and AppKit to whoever asks.
        key_repeat::fake::set_held(is_held);
        self.see(cx).simulate_event(KeyDownEvent {
            keystroke: Keystroke::parse_with_os(key, gpui::OperatingSystem::Mac).expect("a key"),
            is_held,
            prefer_character_input: false,
        });
        cx.run_until_parked();
        key_repeat::fake::set_held(false);
    }

    /// A key goes down.
    pub fn down(&self, cx: &mut TestAppContext, key: &str) {
        self.key_down(cx, key, false);
    }

    /// It is still down, and macOS sends it again: after 500 ms, and from
    /// then on every 83 ms.
    pub fn repeat(&self, cx: &mut TestAppContext, key: &str, times: usize) {
        self.wait(cx, Duration::from_millis(417));
        for _ in 0..times {
            self.wait(cx, Duration::from_millis(83));
            self.key_down(cx, key, true);
        }
    }

    /// It comes up again, which is when a button that has the focus is
    /// pressed.
    pub fn up(&self, cx: &mut TestAppContext, key: &str) {
        let keystroke = Keystroke::parse_with_os(key, gpui::OperatingSystem::Mac).expect("a key");
        self.see(cx).simulate_event(KeyUpEvent { keystroke });
        cx.run_until_parked();
    }

    pub fn tap(&self, cx: &mut TestAppContext, key: &str) {
        self.down(cx, key);
        self.up(cx, key);
    }

    pub fn hold(&self, cx: &mut TestAppContext, key: &str, repeats: usize) {
        self.down(cx, key);
        self.repeat(cx, key, repeats);
        self.up(cx, key);
    }

    /// Scrolls the page of the entry down by `by`, or up with less than 0.
    pub fn scroll_page(&self, cx: &mut TestAppContext, by: f32) {
        let page = self.at(cx, "fp-sheet-entry").expect("the page");
        self.see(cx).simulate_event(ScrollEvent {
            position: page.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-by))),
            ..ScrollEvent::default()
        });
        cx.run_until_parked();
    }

    /// Puts the keyboard on the line of `field`, as Tab does.
    pub fn focus_line(&self, cx: &mut TestAppContext, field: FieldId) {
        // A key first, so that the focus comes from the keyboard.
        self.keys(cx, "tab");
        self.with(cx, |view, window, cx| {
            let pane = view.page_pane.read(cx);
            let line = pane.line_focus(&field).expect("the line").clone();
            window.focus(&line, cx);
        });
    }

    pub fn open_dialog(&self, cx: &mut TestAppContext) {
        self.state.update(cx, |state, cx| {
            state.open_overlay(Overlay::VaultSwitcher, cx)
        });
        cx.run_until_parked();
    }

    pub fn close_dialog(&self, cx: &mut TestAppContext) {
        self.state.update(cx, |state, cx| {
            state.close_overlay(cx);
        });
        cx.run_until_parked();
    }

    /// Whether the page asks about a production system.
    pub fn asks(&self, cx: &mut TestAppContext) -> bool {
        self.view.read_with(cx, |view, _| view.vm.asks())
    }

    pub fn dispatch(&self, cx: &mut TestAppContext, action: &dyn gpui::Action) {
        self.window
            .update(cx, |_, window, cx| {
                window.dispatch_action(action.boxed_clone(), cx);
            })
            .expect("the window");
        cx.run_until_parked();
    }

    pub fn wait(&self, cx: &mut TestAppContext, time: Duration) {
        cx.executor().advance_clock(time);
        cx.run_until_parked();
    }

    #[track_caller]
    pub fn id(&self, cx: &mut TestAppContext, title: &str) -> EntryKey {
        let key = self.state.read_with(cx, |state, _| {
            let vault = state.open_vault().expect("an open vault");
            let live = vault.snapshot().live_entries();
            let entry = live.into_iter().find(|entry| entry.title == title)?;
            Some(EntryKey::new(vault.id().session(), &entry.id))
        });
        key.expect("an entry with this title")
    }

    #[track_caller]
    pub fn pick(&self, cx: &mut TestAppContext, title: &str) -> EntryKey {
        let key = self.id(cx, title);
        self.with(cx, |view, window, cx| view.pick(&key, window, cx));
        assert_eq!(self.shown(cx).as_ref(), Some(&key), "it is shown");
        key
    }

    pub fn shown(&self, cx: &mut TestAppContext) -> Option<EntryKey> {
        self.view.read_with(cx, |view, _| view.shown().cloned())
    }

    pub fn copied(&self) -> Option<String> {
        self.pasteboard.ledger().text.clone()
    }

    pub fn in_trash(&self, cx: &mut TestAppContext, key: &EntryKey) -> Option<bool> {
        self.state.read_with(cx, |state, _| {
            let vault = state.open_vault().expect("an open vault");
            let entry = vault.snapshot().find_entry(key.as_str())?;
            Some(entry.in_recycle_bin)
        })
    }

    pub fn is_editing(&self, cx: &mut TestAppContext) -> bool {
        self.view.read_with(cx, |view, _| view.is_editing())
    }

    /// Closes the editor, whatever is in it.
    pub fn leave_the_editor(&self, cx: &mut TestAppContext) {
        // What the bar asks has to have been there for a moment.
        self.wait(cx, QUESTION_RESTS);
        self.with(cx, |view, window, cx| {
            view.answer(edit::Answer::Discard, None, window, cx);
        });
        assert!(!self.is_editing(cx));
        self.wait(cx, QUESTION_RESTS);
    }

    /// Whether the keyboard is on something in the window that is drawn. A
    /// button or a field that went takes it along, and no key does anything
    /// until somebody clicks.
    pub fn keyboard_is_on_something(&self, cx: &mut TestAppContext) -> bool {
        self.with(cx, |view, window, cx| {
            let focused = window.focused(cx);
            focused.is_some_and(|focused| view.host.focus.contains(&focused, window))
        })
    }

    pub fn overlay(&self, cx: &mut TestAppContext) -> Overlay {
        self.state.read_with(cx, |state, _| state.overlay().clone())
    }

    /// The entry in the form, once it is in the vault.
    pub fn edited(&self, cx: &mut TestAppContext) -> Option<EntryKey> {
        self.view.read_with(cx, |view, _| view.edited())
    }

    /// The bounds of what carries `selector`, in the last frame.
    pub fn at(&self, cx: &mut TestAppContext, selector: &'static str) -> Option<Bounds<Pixels>> {
        self.see(cx).debug_bounds(selector)
    }

    pub fn click(&self, cx: &mut TestAppContext, at: Point<Pixels>) {
        self.see(cx).simulate_click(at, Modifiers::default());
        cx.run_until_parked();
    }

    pub fn click_on(&self, cx: &mut TestAppContext, selector: &'static str) {
        let bounds = self
            .at(cx, selector)
            .unwrap_or_else(|| panic!("no {selector} on the screen"));
        self.click(cx, bounds.center());
    }

    /// Opens "When someone leaves" for the vault that is shown.
    pub fn open_leaving(&self, cx: &mut TestAppContext) {
        let vault = self.vault_id(cx);
        self.with(cx, |view, window, cx| {
            view.press_end(
                EndDoes::SomeoneLeaves(vault),
                &ClickEvent::default(),
                window,
                cx,
            );
        });
    }

    /// The vault that is shown.
    pub fn vault_id(&self, cx: &mut TestAppContext) -> OpenVaultId {
        self.view.read_with(cx, |view, _| {
            let shown = view.session.expect("an open vault");
            OpenVaultId::of(shown.session()).expect("an open vault")
        })
    }

    pub fn lock(&self, cx: &mut TestAppContext) {
        cx.update(|cx| lock_all(LockReason::Menu, cx));
        cx.run_until_parked();
    }

    /// From here on nobody can see the window, though it is still the active
    /// one, as when somebody goes to a Space with nothing on it.
    pub fn goes_out_of_sight(&self, cx: &mut TestAppContext) {
        self.see(cx)
            .simulate_visibility_change(WindowVisibility::Hidden);
        self.wait(cx, last_picture::ALL_LOOKS);
        last_picture::fake::take();
    }

    /// Whether the window was asked for a picture since the last call, and
    /// not left with the one macOS has of it.
    pub fn has_a_new_picture(&self, cx: &mut TestAppContext) -> bool {
        self.wait(cx, last_picture::ALL_LOOKS);
        last_picture::fake::take().contains(&self.window)
    }

    pub fn is_open(&self, cx: &mut TestAppContext) -> bool {
        self.state.read_with(cx, |state, _| {
            matches!(state.vault_status(), VaultStatus::Open { .. })
        })
    }
}
