//! The settings in a window of their own. It opens while the switch for the
//! new main window is on; without it the settings are the dialog of the old
//! one.
//!
//! ```text
//! SettingsView                       the window's root: which page, what is unfolded
//!   sidebar.rs                       the pages of the app, then one for each vault
//!   general.rs locking.rs quick.rs   the pages of the app
//!   vault.rs                         the page of a vault
//!   steps.rs                         what unfolds in a row, and the password fields
//!   new_password.rs                  the step for another master password
//! ```
//!
//! What a page says is worked out in `ui::vm::settings`, what it looks like in
//! `ui::ds::components::settings`. This module puts the two together and runs
//! what people do. The rules it keeps, which its tests hold:
//!
//! 1. There is one window. Asking for the settings again brings it to the
//!    front, on the page that was asked for.
//! 2. An option applies at once. Closing the window saves nothing, asks
//!    nothing and locks nothing.
//! 3. One thing is unfolded at a time, in the row it is about. Escape folds
//!    it and gives the focus back to what unfolded it, and never closes the
//!    window. Another page, a lock and the end of its row fold it as well. An
//!    answer counts only while that very question is asked.
//! 4. What is typed into a password field is taken once, when it is sent, and
//!    wiped when the field goes: also when the window is minimized and when
//!    somebody uses another row. Behind another window it is covered and
//!    stays, since that may be where somebody looks it up. While such a field
//!    has the keyboard, macOS keeps the keys from other programs, or the page
//!    says that it does not.
//! 5. The facts about a vault come from files, so they are read when
//!    something has changed and not for every frame.
//! 6. What goes on in the main window, such as unlocking or a sign-in, shows
//!    it first. An entry there that is not saved holds it up, as everywhere.
//! 7. Input here counts for the lock like input in the main window.
//! 8. A key that is held down acts once.

mod general;
mod locking;
mod new_password;
mod quick;
mod sidebar;
mod steps;
#[cfg(test)]
pub(crate) mod tests;
mod vault;

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyWindowHandle, App, AppContext as _, Context, ElementId, Entity, FocusHandle, Global,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Pixels,
    PlatformDisplay, Render, ScrollHandle, SharedString, Size, Styled as _, Subscription, Task,
    WeakEntity, Window, WindowBounds, WindowOptions, WindowVisibility, div, point, px, size,
};
use gpui_component::input::Enter;
use gpui_component::{ActiveTheme as _, Root};

use crate::app::actions::{LockVault, SETTINGS_CONTEXT, SettingsSelect};
use crate::app::services::lock::{self, LockWaits, Locked};
use crate::app::services::settings::{SettingsEvent, SettingsStore};
use crate::app::services::{menubar, shortcuts};
use crate::app::{AppState, RemovalRefused, VaultStatus};
use crate::platform::{minimized, on_display};
use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::components::main_window::WindowGround;
use crate::ui::ds::components::settings::{NoteSign, OptionPage, RowNote};
use crate::ui::ds::tokens::TEXT_SIZE_STANDARD;
use crate::ui::ds::typography::u;
use crate::ui::vm::settings::{self as vm, Choice, Note, Page, Tone, touch_id, vault as vault_vm};
use crate::ui::windows::main::{buttons_at, moves_the_window, new_main_window, titlebar};
use crate::ui::windows::{input, start};

use steps::{Fields, Step, Wrong};

/// How large the window is, and how wide its sidebar, in points.
const SIZE: (f32, f32) = (800., 660.);
const SIDEBAR: f32 = 208.;

/// The pauses before each look whether a window that went from the screen has
/// got to the Dock. It takes less than a second, and longer on a busy Mac.
const TO_THE_DOCK: [Duration; 4] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
    Duration::from_secs(8),
];

/// A page of the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    App(Page),
    /// The vault at a path.
    Vault(PathBuf),
}

/// The window while it is open.
struct SettingsWindow {
    handle: AnyWindowHandle,
    view: WeakEntity<SettingsView>,
}

impl Global for SettingsWindow {}

/// Opens the settings as a window, if the main window is the new one, and
/// returns whether it is. The old one shows its dialog.
pub fn open_beside_the_new_window(place: Option<Place>, cx: &mut App) -> bool {
    let new = new_main_window();
    if new {
        open(place, cx);
    }
    new
}

/// The same on the page of the vault in the main window.
pub fn open_for_the_vault_in_front(cx: &mut App) -> bool {
    let vault = crate::app::with_shared_state(cx, |state, _| match state.vault_status() {
        VaultStatus::Open { path, .. } => Some(Place::Vault(path.clone())),
        _ => None,
    });
    open_beside_the_new_window(vault.flatten(), cx)
}

/// Opens the window or brings it to the front, on `place` if there is one. It
/// happens a moment later: this is asked for from inside the main window, by
/// a key or in its menu, and that is not free then.
pub fn open(place: Option<Place>, cx: &mut App) {
    cx.defer(move |cx| {
        if let Some(open) = cx.try_global::<SettingsWindow>() {
            let (handle, view) = (open.handle, open.view.clone());
            let came = handle.update(cx, |_, window, cx| {
                if let Some(place) = &place {
                    let _ = view.update(cx, |view, cx| view.go_to(place.clone(), window, cx));
                }
                window.activate_window();
            });
            if came.is_ok() {
                cx.activate(true);
                return;
            }
        }
        let place = place.unwrap_or(Place::App(Page::General));
        let Some(state) = crate::app::with_shared_state(cx, |_, cx| cx.entity()) else {
            return;
        };
        let text_size = cx.ds().text_size;
        let size = size_for(text_size, room(cx.primary_display()));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(size, cx)),
            titlebar: Some(titlebar(title(), text_size)),
            is_resizable: false,
            ..WindowOptions::default()
        };
        let opened = cx.open_window(options, |window, cx| {
            // The red button. ⌘W comes through `close_in_front`.
            window.on_window_should_close(cx, |window, cx| {
                let_go(window, cx);
                true
            });
            let view = cx.new(|cx| SettingsView::new(state, place, window, cx));
            cx.set_global(SettingsWindow {
                handle: window.window_handle(),
                view: view.downgrade(),
            });
            cx.new(|cx| Root::new(view, window, cx).bg(cx.theme().background))
        });
        if let Ok(opened) = opened {
            let _ = opened.update(cx, |_, window, _| window.activate_window());
            cx.activate(true);
        }
    });
}

/// What the window is called, which macOS shows in the menu "Window".
fn title() -> SharedString {
    tr!("action.settings.label")
}

/// ⌘W: closes the window if it is the one in front, and returns whether it
/// was. Nothing is locked.
pub(crate) fn close_in_front(cx: &mut App) -> bool {
    in_front(cx, |window, cx| {
        let_go(window, cx);
        window.remove_window();
    })
}

/// ⌘M. The window goes to the Dock with a picture without the password.
pub(crate) fn minimize_in_front(cx: &mut App) -> bool {
    in_front(cx, |window, cx| {
        let view = cx.try_global::<SettingsWindow>();
        if let Some(view) = view.map(|open| open.view.clone()) {
            let _ = view.update(cx, |view, cx| view.put_passwords_away(window, cx));
        }
        minimized::minimize_after_the_next_picture(window);
    })
}

/// Runs `f` with the window if it is the one in front. Not from inside it.
fn in_front(cx: &mut App, f: impl FnOnce(&mut Window, &mut App)) -> bool {
    let Some(handle) = cx.try_global::<SettingsWindow>().map(|open| open.handle) else {
        return false;
    };
    let was = handle.update(cx, |_, window, cx| {
        let is_in_front = window.is_window_active();
        if is_in_front {
            f(window, cx);
        }
        is_in_front
    });
    was.unwrap_or(false)
}

/// The window is about to go: nothing that was typed stays, and no field
/// listens for a shortcut any more.
fn let_go(window: &mut Window, cx: &mut App) {
    if !cx.has_global::<SettingsWindow>() {
        return;
    }
    let open = cx.remove_global::<SettingsWindow>();
    let _ = open.view.update(cx, |view, cx| view.leave(window, cx));
}

/// The size of the window at `text_size`, on whole points. All in it is laid
/// out in the same proportion, so there is the same room for the words. It is
/// no larger than `room`, since nobody could make it smaller by hand; a page
/// that is higher scrolls.
fn size_for(text_size: f32, room: Option<Size<Pixels>>) -> Size<Pixels> {
    let scale = text_size / TEXT_SIZE_STANDARD;
    let whole = size(px((SIZE.0 * scale).ceil()), px((SIZE.1 * scale).ceil()));
    room.map_or(whole, |room| whole.min(&room))
}

/// What `display` has beside the menu bar and the Dock.
fn room(display: Option<Rc<dyn PlatformDisplay>>) -> Option<Size<Pixels>> {
    display.map(|display| display.visible_bounds().size)
}

/// The settings.
pub struct SettingsView {
    state: Entity<AppState>,
    place: Place,

    /// The window itself, so that its keys work wherever the focus is.
    focus: FocusHandle,
    places_focus: FocusHandle,
    places_scroll: ScrollHandle,
    /// Of the page that is shown.
    scroll: ScrollHandle,

    step: Option<Step>,
    /// The question or the choices that are unfolded.
    asks: FocusHandle,
    /// What can unfold something, to give the focus back to it.
    stops: Vec<(Stop, FocusHandle)>,
    /// Had the focus when it went. "Sync now" is not there while the vault
    /// syncs, and has the focus again when it is back.
    away: Option<Stop>,
    fields: Fields,
    wrong: Option<Wrong>,
    /// How many times something was wrong with a password.
    errors: usize,
    /// Why the last press did not do what it says, under its row.
    refused: Option<Refused>,
    /// The settings did not reach the disk.
    not_saved: bool,
    /// Somebody wants the emergency sheet on paper, and the dialog is open or
    /// about to come up.
    prints: bool,

    /// Rule 5. `None` when they have to be read again.
    vault: Option<Rc<vault_vm::Facts>>,
    touch_id: Option<Rc<touch_id::Facts>>,

    /// Looks whether the window has got to the Dock, until it has or shows
    /// again.
    to_the_dock: Option<Task<()>>,

    /// The size of the text the window has its size from.
    fits: f32,
    _subscriptions: Vec<Subscription>,
}

/// A control that the focus comes back to.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Stop {
    /// The switch for Touch ID of a vault.
    TouchId(PathBuf),
    Act(vault_vm::Act),
    Order,
}

/// Why the last press did not do what it says. It is said for as long as it is
/// so.
enum Refused {
    /// The password for the vault is still in the keychain.
    TouchIdOff(PathBuf),
    /// Another vault is being connected.
    Disconnect(PathBuf),
    Remove(PathBuf, RemovalRefused),
}

impl Refused {
    /// What was pressed.
    fn stop(&self) -> Stop {
        match self {
            Self::TouchIdOff(vault) => Stop::TouchId(vault.clone()),
            Self::Disconnect(_) => Stop::Act(vault_vm::Act::Disconnect),
            Self::Remove(..) => Stop::Act(vault_vm::Act::Remove),
        }
    }

    fn words(&self) -> SharedString {
        match self {
            Self::TouchIdOff(_) => touch_id::not_turned_off(),
            Self::Disconnect(_) => vault_vm::another_connects(),
            Self::Remove(_, why) => vault_vm::not_removed(*why),
        }
    }

    fn is_still_so(&self, state: &AppState, cx: &App) -> bool {
        match self {
            Self::TouchIdOff(vault) | Self::Remove(vault, RemovalRefused::TouchIdStays) => {
                state.uses_touch_id(vault)
            }
            Self::Disconnect(vault) => state.connects_another(vault),
            Self::Remove(vault, why) => state.what_holds_up_removal(vault, cx) == Some(*why),
        }
    }
}

impl SettingsView {
    fn new(
        state: Entity<AppState>,
        place: Place,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = SettingsStore::handle(cx);
        let (fields, typing) = Fields::new(window, cx);
        let lock = lock::install(&state, cx);
        let mut subscriptions = vm::watch(&state, Self::look_again, window, cx);
        subscriptions.extend(typing);
        subscriptions.extend([
            // What was typed goes with the vault it was for. A dialog that has
            // not come up yet has to hear of it.
            cx.subscribe(&lock, |view, _, _: &Locked, _| view.prints = false),
            // The vault stays unlocked for as long as the main window asks.
            cx.subscribe_in(&lock, window, |view, _, _: &LockWaits, window, cx| {
                view.prints = false;
                view.put_passwords_away(window, cx);
            }),
            cx.subscribe_in(&settings, window, |view, _, event, window, cx| {
                view.not_saved = matches!(event, SettingsEvent::NotSaved { .. });
                if let SettingsEvent::Changed { before } = event {
                    view.follow_the_order(&before.auto_type_sequence, window, cx);
                }
                view.look_again(window, cx);
            }),
            cx.observe_window_activation(window, |view, window, cx| {
                view.guard_the_keys(window, cx);
                if window.is_window_active() {
                    view.look_again(window, cx);
                } else {
                    view.fields.cover(window, cx);
                }
            }),
            // The yellow button. ⌘M comes through `minimize_in_front`.
            cx.observe_window_visibility(window, |view, visibility, window, cx| {
                view.to_the_dock = None;
                if visibility == WindowVisibility::Hidden && !view.is_in_the_dock(window, cx) {
                    // Only once it has got there may macOS say so.
                    view.to_the_dock = Some(cx.spawn_in(window, async move |view, cx| {
                        for pause in TO_THE_DOCK {
                            cx.background_executor().timer(pause).await;
                            let is_there = view
                                .update_in(cx, |view, window, cx| view.is_in_the_dock(window, cx));
                            if !matches!(is_there, Ok(false)) {
                                return;
                            }
                        }
                    }));
                }
            }),
            // A button can go while it has the keyboard. The keys of the
            // window would have nobody then.
            cx.on_focus_lost(window, |view, window, cx| window.focus(&view.focus, cx)),
            input::count_key_presses(window, cx),
        ]);
        let view = Self {
            state,
            place,
            focus: cx.focus_handle(),
            places_focus: cx.focus_handle(),
            places_scroll: ScrollHandle::new(),
            scroll: ScrollHandle::new(),
            step: None,
            asks: cx.focus_handle(),
            stops: Vec::new(),
            away: None,
            fields,
            wrong: None,
            errors: 0,
            refused: None,
            not_saved: false,
            prints: false,
            vault: None,
            touch_id: None,
            to_the_dock: None,
            fits: cx.ds().text_size,
            _subscriptions: subscriptions,
        };
        window.focus(&view.places_focus, cx);
        view
    }

    /// Whether the window is in the Dock. If it is, the passwords go.
    fn is_in_the_dock(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let is_there = minimized::is_minimized(&title());
        if is_there {
            self.put_passwords_away(window, cx);
        }
        is_there
    }

    /// Something in the app has changed. What is unfolded in a row that is
    /// gone goes with it, and so does the page of a vault that is.
    fn look_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.vault = None;
        self.touch_id = None;
        let state = self.state.read(cx);
        self.refused
            .take_if(|refused| !refused.is_still_so(state, cx));
        cx.notify();
        if !self.places(cx).contains(&self.place) {
            self.go_to(Place::App(Page::General), window, cx);
            return;
        }
        if let Some(step) = self.step.clone()
            && !self.can_unfold(&step, cx)
        {
            self.fold(window, cx);
            window.focus(&self.places_focus, cx);
        }
        let mut stops = self.stops.iter();
        let focused = stops.find(|(_, focus)| focus.is_focused(window));
        if let Some((stop, _)) = focused.cloned() {
            if !self.is_there(&stop, cx) {
                self.away = Some(stop);
                window.focus(&self.focus, cx);
            }
        } else if !self.focus.is_focused(window) {
            self.away = None;
        } else if let Some(stop) = self.away.clone()
            && self.is_there(&stop, cx)
        {
            self.away = None;
            let focus = self.stop(stop, cx);
            window.focus(&focus, cx);
        }
    }

    fn go_to(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        if place == self.place {
            return;
        }
        self.leave(window, cx);
        self.place = place;
        self.vault = None;
        self.touch_id = None;
        self.scroll.set_offset(point(px(0.), px(0.)));
        // What had it may be on the page that went.
        window.focus(&self.places_focus, cx);
        cx.notify();
    }

    /// ⌘L, as in the main window.
    fn on_lock(&mut self, _: &LockVault, _: &mut Window, cx: &mut Context<Self>) {
        cx.defer(|cx| {
            menubar::lock_all(cx);
        });
    }

    /// The page that is shown goes, and with it what was typed and said on
    /// it.
    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.write_order(cx);
        self.fold(window, cx);
        self.prints = false;
        self.refused = None;
        self.away = None;
        match &self.place {
            Place::App(Page::Quick) => shortcuts::page_closed(cx),
            Place::App(_) => {}
            Place::Vault(path) => self
                .state
                .update(cx, |state, cx| state.dismiss_password_change(path, cx)),
        }
    }

    /// The facts about the vault whose page this is.
    fn vault(&mut self, cx: &mut Context<Self>) -> Option<Rc<vault_vm::Facts>> {
        let Place::Vault(path) = &self.place else {
            return None;
        };
        if self.vault.is_none() {
            let facts = vault_vm::Facts::read(path, &self.state, cx);
            self.vault = Some(Rc::new(facts));
        }
        self.vault.clone()
    }

    fn touch_id(&mut self, cx: &mut Context<Self>) -> Rc<touch_id::Facts> {
        let state = &self.state;
        let facts = self
            .touch_id
            .get_or_insert_with(|| Rc::new(touch_id::Facts::read(state, cx)));
        facts.clone()
    }

    fn stop(&mut self, stop: Stop, cx: &mut Context<Self>) -> FocusHandle {
        if let Some((_, focus)) = self.stops.iter().find(|(known, _)| *known == stop) {
            return focus.clone();
        }
        let focus = cx.focus_handle();
        self.stops.push((stop, focus.clone()));
        focus
    }

    /// What went wrong with the last press of `stop`.
    fn refusal(&self, stop: &Stop) -> Option<RowNote> {
        let refused = self.refused.as_ref()?;
        (refused.stop() == *stop).then(|| RowNote::new("refused", NoteSign::Bad, refused.words()))
    }

    /// The window takes the size of a new text size, and the buttons of macOS
    /// the place they have in it. It stays on its display.
    fn fit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text_size = cx.ds().text_size;
        if std::mem::replace(&mut self.fits, text_size) == text_size {
            return;
        }
        window.defer(cx, move |window, cx| {
            window.resize(size_for(text_size, room(window.display(cx))));
            window.set_traffic_light_position(buttons_at(true, text_size));
            // GPUI hands the size to macOS a moment later, in the order in
            // which such things were asked for.
            cx.spawn(async |_| on_display::keep_on_display(&title()))
                .detach();
        });
    }

    /// The start of a page.
    fn page(&self, title: impl Into<SharedString>) -> OptionPage {
        let not_saved = self
            .not_saved
            .then(|| RowNote::new("not-saved", NoteSign::Bad, tr!("app_settings.not_saved")));
        // A press that begins on one page does not end on another.
        let id = match &self.place {
            Place::App(page) => ("page", *page as usize).into(),
            Place::Vault(vault) => ElementId::from(Arc::<Path>::from(vault.as_path())),
        };
        OptionPage::new(id, title, &self.scroll).note(not_saved)
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.fit(window, cx);
        let page = match self.place {
            Place::App(Page::General) => self.general(cx),
            Place::App(Page::Locking) => self.locking(window, cx),
            Place::App(Page::Quick) => self.quick(window, cx),
            Place::Vault(_) => self.vault_page(window, cx),
        };
        let sidebar = u(SIDEBAR).to_pixels(window.rem_size());
        let strip = moves_the_window("settings-strip", window, cx);
        div()
            .id("settings")
            .debug_selector(|| "fp-settings-window".into())
            .key_context(SETTINGS_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|view, page: &SettingsSelect, window, cx| {
                let at = usize::from(page.number).saturating_sub(1);
                if let Some(place) = view.places(cx).into_iter().nth(at) {
                    view.go_to(place, window, cx);
                }
            }))
            .on_action(cx.listener(Self::on_lock))
            // A field has used up its Return. Passed on, it would count as typed
            // and take away what the field has just said about it.
            .on_action(|_: &Enter, _, _| {})
            // A Return that has been answered may have moved the focus. Held,
            // it would press what has it now (rule 8).
            .capture_key_down(|press, _, cx| {
                if press.is_held && press.keystroke.key == "enter" {
                    cx.stop_propagation();
                }
            })
            .on_key_down(cx.listener(|view, press: &KeyDownEvent, window, cx| {
                let key = &press.keystroke;
                if key.key == "escape" && !key.modifiers.modified() && view.step.is_some() {
                    cx.stop_propagation();
                    if press.is_held {
                        return;
                    }
                    match view.step {
                        Some(Step::Order { .. }) => view.leave_order(window, cx),
                        _ => view.back(window, cx),
                    }
                }
            }))
            .relative()
            .size_full()
            .child(input::pointer_activity())
            .child(strip.absolute().top_0().left_0())
            .child(WindowGround::new(page).sidebar(sidebar, self.sidebar(cx)))
    }
}

/// Shows the main window and runs `then`, which puts a dialog over it. The
/// editor of the old window would be gone then, so an entry in there that is
/// not saved holds it up. The one of the new window stays under the dialog. It
/// opens beside the first start, whose window shows no vault. Not from inside a
/// window, so a moment later.
fn show_over_the_main_window(cx: &mut App, then: impl FnOnce(&mut App) + 'static) {
    cx.defer(move |cx| {
        start::with_the_main_window(cx, move |cx| {
            let held_up =
                crate::app::with_shared_shell(cx, |shell, cx| shell.entry_draft_blocks_close(cx));
            if held_up != Some(true) {
                then(cx);
            }
        });
    });
}

/// Shows the main window and runs `then`, which can show another vault there.
/// An entry that is not saved holds it up, and the main window asks what to do
/// with it. `then` runs once that has its answer (rule 6).
fn show_in_the_main_window(cx: &mut App, then: impl FnOnce(&mut App) + 'static) {
    cx.defer(move |cx| {
        start::with_the_main_window(cx, move |cx| {
            // Whichever of the two runs it: the editor after its answer, or this.
            let then = Rc::new(Cell::new(Some(then)));
            let later = then.clone();
            let runs_it = move |cx: &mut App| {
                if let Some(then) = later.take() {
                    then(cx);
                }
            };
            let held_up = crate::app::with_shared_shell(cx, |shell, cx| {
                shell.draft_keeps_the_vault(runs_it, cx)
            });
            if held_up != Some(true)
                && let Some(then) = then.take()
            {
                then(cx);
            }
        });
    });
}

/// The same with the vault at `path` in it, and `then` if it is unlocked. A
/// locked one shows its lock screen, and that is all: it can have been locked
/// since somebody pressed the button.
fn with_the_vault_shown(path: &Path, cx: &mut App, then: impl FnOnce(&mut App) + 'static) {
    let path = path.to_path_buf();
    show_in_the_main_window(cx, move |cx| {
        let is_open = crate::app::with_shared_state(cx, |state, cx| {
            state.request_password(path.clone(), cx);
            matches!(state.vault_status(), VaultStatus::Open { path: open, .. } if *open == path)
        });
        if is_open == Some(true) {
            then(cx);
        }
    });
}

// ------------------------------------------ what the models hand over --

/// The words of `choices`, and which of them holds.
fn words<T>(choices: &[Choice<T>]) -> (Vec<SharedString>, usize) {
    let holds = choices.iter().position(|choice| choice.chosen);
    let words = choices.iter().map(|choice| choice.label.clone());
    (words.collect(), holds.unwrap_or_default())
}

/// Runs `choose` with the value of the choice that somebody takes.
fn takes<T: Copy + 'static>(
    choices: &[Choice<T>],
    choose: impl Fn(T, &mut App) + 'static,
) -> impl Fn(usize, &mut Window, &mut App) + 'static {
    let values: Vec<T> = choices.iter().map(|choice| choice.value).collect();
    move |at, _, cx| {
        if let Some(value) = values.get(at) {
            choose(*value, cx);
        }
    }
}

/// The sentence that belongs to the option itself, and the ones with a sign
/// under it. A plain one after a sign goes on from it.
fn sorted(id: &'static str, notes: &[Note]) -> (SharedString, Vec<RowNote>) {
    let mut about = SharedString::default();
    let mut signed: Vec<RowNote> = Vec::new();
    for (at, note) in notes.iter().enumerate() {
        let sign = match note.tone {
            Tone::Plain => match signed.pop() {
                Some(before) => {
                    signed.push(before.then(note.text.clone()));
                    continue;
                }
                None => {
                    about = note.text.clone();
                    continue;
                }
            },
            Tone::Try => NoteSign::Try,
            Tone::Good => NoteSign::Good,
            Tone::Attention => NoteSign::Attention,
            Tone::Bad => NoteSign::Bad,
        };
        signed.push(RowNote::new((id, at), sign, note.text.clone()));
    }
    (about, signed)
}
