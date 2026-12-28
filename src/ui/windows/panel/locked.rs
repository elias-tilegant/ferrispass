//! The quick access panel while the app is locked.
//!
//! What you type before the vault is unlocked goes into a [`TypedAhead`]
//! buffer, and the panel shows only how many characters there are, as dots.
//! The rules, which the tests in `locked/tests.rs` hold:
//!
//! 1. Secure event input is on as soon as the locked panel is the key
//!    window, before the first key, and never earlier: the buffer begins in
//!    the window's activation observer, on the change to active and only
//!    when `is_window_active` says so, never when the panel opens, although
//!    it opens with `focus: true` while another app is still in front. When
//!    a buffer is wiped while the panel stays key and locked, the next one
//!    begins at once, so the key panel never takes keys without secure
//!    input. When macOS refuses secure input, there is no buffer, and the
//!    panel sends you to the main window.
//! 2. Every tick, every key and a report that the Mac woke up wipe the buffer
//!    once 30 seconds have passed since its first key, sleep included. It is also wiped when the panel closes, when you
//!    click into another app, and on Escape.
//! 3. When the panel loses key status while its own Touch ID prompt is up,
//!    from Return or the button until macOS answers, the dialog has taken
//!    it: the panel stays open and lets go of secure input, and the buffer
//!    keeps its text and its clock. Losing key status any other way closes
//!    the panel and wipes the buffer, also while the vault still opens after
//!    the answer.
//! 4. The field is a plain element with the role of a text input and the
//!    name "Search". Its description is the title and the sentence under it,
//!    so that VoiceOver says with the focus what is locked. It
//!    never has a value: the dots are a text without an
//!    id, which assistive technology does not read, and `build` reads how
//!    many characters were typed only for them, and the sentence only
//!    whether there are any. Nothing typed reaches a node, a log line or a
//!    `Debug` output. Every element the window draws comes from
//!    [`PanelView::locked_parts`]; only `build` and `button` give one an
//!    id, a role, a name or a text, and `assemble` only puts them in place.
//!    The tests read the node of each part but the button, which only the
//!    design system turns into a node; the button they read by its name,
//!    and in the source, where `build` hands it on as `button` makes it.
//! 5. While locked, the panel shows nothing from a vault: no favorite, no
//!    recently used entry, no row, no title and no number of results. Nor
//!    does it name the vault, not one whose file is missing, not one that
//!    is being unlocked, and not in the reason of the Touch ID dialog: the
//!    panel opens over any app, for whoever stands in front of the Mac. The
//!    empty field has the open one's placeholder; every other text comes
//!    from `quick.locked.*`.
//! 6. Touch ID starts from the panel only in [`PanelView::on_return`] and
//!    in the unlock button's handler, each through `touch_id::confirm` and
//!    `touch_id::unlock_from_panel`. Opening, typing, becoming key again, a
//!    tick, an expired buffer and a prompt macOS withdrew start nothing, and
//!    neither does Return or the button while an unlock is under way.
//!    `TOUCH_ID_CALL_SITES` in `tests/architecture.rs` lists the calls.
//! 7. As soon as macOS has answered, the panel makes itself the key window
//!    again, focuses its field and takes secure input back, before the
//!    vault is opened and before any Return counts. Should the panel be key
//!    again before that, it takes secure input back then. The 30 seconds
//!    run on through the dialog.
//! 8. What was typed becomes the search only after the panel's own unlock
//!    opened the vault, and only through `take_query`: text that expired
//!    meanwhile gives an empty search, and several words without a single
//!    match are dropped, since they look like a password typed into the
//!    wrong window. The buffer is searched only there, so the rule runs
//!    there, on the text `take_query` gave. A vault opened any other way
//!    gets nothing of what was typed: the buffer is wiped as it opens, and
//!    secure input goes with it.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use gpui::{
    AnyElement, App, Context, ElementId, FocusHandle, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Role, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, Task, Text, Window, div, px,
};
use gpui_component::ActiveTheme as _;

use super::parts::page;
use super::view::{InApp, PanelView};
use crate::app::services::settings::SettingsStore;
use crate::app::time::wall_clock;
use crate::app::unlock::locked_panel::{self, Kind};
use crate::app::unlock::touch_id::{self, Answer, Confirmed, OnAnswered, OnDone, PanelTrigger};
use crate::app::unlock::typed_ahead::{self, TypedAhead};
use crate::app::{AppState, VaultStatus};
use crate::biometric::BiometricError;
use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::components::{
    Announced, BarNotice, BarStatus, Button, Ferris, FerrisMoment, page_notice, search_frame,
};
use crate::ui::ds::tokens::{ColorSet, dimension};
use crate::ui::ds::typography::{TextStyle, TextStyled as _, u};
use crate::ui::vm::lock::Figure;
use crate::ui::vm::panel::{BarModel, Hint};

/// How wide Ferris is on the locked panel, in points at text size 13: a
/// little smaller than on the lock screen, so that the title and the button
/// under him keep their room.
const FERRIS_WIDTH: f32 = 104.0;

/// The caret of the field, which draws its own: as wide and as high as the
/// one the Kit draws in the open panel's search field, which is 1 pixel
/// and 0.85 of the line (`gpui-base` 1.1.0, `src/input/base`, `CURSOR_WIDTH`
/// in `blink_cursor.rs` and `cursor_height` in `element.rs`).
const CARET: (f32, f32) = (1.0, 0.85 * TextStyle::Search.line_height());

/// How often the locked panel looks at the clock.
pub const TICK: Duration = Duration::from_secs(1);

/// What the panel says about the last attempt or the typed text, until the
/// next key or the next attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Notice {
    /// Touch ID or the vault failed. Cancelling is no failure.
    Failed,
    /// The 30 seconds ran out over typed text.
    Expired,
}

/// What the locked panel holds. It lives with the window: the buffer is not
/// `Send`, and closing the window wipes it.
#[derive(Default)]
pub(super) struct Locked {
    buffer: Option<TypedAhead>,
    kind: Option<Kind>,
    /// The generation of the panel's own unlock attempt, while one runs.
    attempt: Option<u64>,
    /// The panel's own Touch ID prompt is up: from the start of the attempt
    /// until macOS answers. Losing key status then is the dialog taking it.
    prompt_up: bool,
    dots: usize,
    /// macOS refused secure event input for a buffer: this window takes no
    /// keys and sends you to the main window.
    refused: bool,
    /// macOS did not give secure input back for text that was typed, so the
    /// text is gone, and the opened panel says so.
    dropped: bool,
    notice: Option<Notice>,
}

impl Locked {
    /// The case the panel shows, read from `state`.
    fn read_kind(&mut self, state: &AppState, allow_device_passcode: bool) {
        let kind = locked_panel::kind(state, allow_device_passcode);
        self.kind = Some(match kind {
            Kind::TouchId { .. } | Kind::Unlocking if self.refused => Kind::NeedsMainWindow,
            kind => kind,
        });
    }

    fn kind(&self) -> Kind {
        self.kind.clone().unwrap_or(Kind::NeedsMainWindow)
    }

    pub(super) fn prompt_is_up(&self) -> bool {
        self.prompt_up
    }

    /// Overwrites what was typed and lets go of secure input.
    pub(super) fn wipe(&mut self) {
        if let Some(mut buffer) = self.buffer.take() {
            buffer.wipe();
        }
        self.dots = 0;
    }

    /// Wipes the buffer if its 30 seconds are up at `now`; says whether it
    /// did.
    fn expire(&mut self, now: SystemTime) -> bool {
        let expired = self
            .buffer
            .as_mut()
            .is_some_and(|buffer| buffer.expire_if_due(now));
        if expired {
            self.wipe();
            self.notice = Some(Notice::Expired);
        }
        expired
    }

    fn has_text(&self) -> bool {
        self.buffer
            .as_ref()
            .is_some_and(|buffer| !buffer.is_empty())
    }

    /// The Touch ID dialog has key status: secure input goes, the text and
    /// its clock stay.
    fn release(&mut self) {
        if let Some(buffer) = &mut self.buffer {
            buffer.release_secure_input();
        }
    }

    /// The panel is key again: a buffer that let go of secure input takes it
    /// back, with its text and its clock; one that holds it is left as it
    /// is. If macOS refuses, the text is wiped.
    fn rearm(&mut self, cx: &App) {
        if let Some(buffer) = &mut self.buffer
            && buffer.rearm_secure_input(cx).is_err()
        {
            // The buffer has wiped itself, the dots still say there was text.
            self.dropped = self.dots > 0;
            self.wipe();
        }
    }
}

/// The Mac woke up and the locked panel stays open: what was typed too long
/// ago goes now and not with the next tick, whose timer stood still while the
/// Mac slept.
pub(crate) fn look_at_the_clock(cx: &mut App) {
    let Some(panel) = cx.try_global::<super::PanelWindow>() else {
        return;
    };
    let (Some(handle), Some(view)) = (panel.handle, panel.view.clone()) else {
        return;
    };
    let _ = handle.update(cx, |_, window, cx| {
        view.update(cx, |view, cx| view.tick(window, cx))
    });
}

/// Makes the panel the key window again, after the Touch ID dialog took
/// that from it. It brings the panel forward, not the app: the panel is a
/// non-activating window. The one place the panel asks for key status.
fn take_key(window: &Window) {
    #[cfg(test)]
    tests::note_key_taken();
    window.activate_window();
}

/// Whether the settings let macOS ask for the Mac password when no Touch ID
/// sensor is in reach.
pub(super) fn allow_device_passcode(cx: &mut App) -> bool {
    SettingsStore::handle(cx)
        .read(cx)
        .get()
        .biometric_allow_passcode_fallback
}

/// What the locked panel shows: the case and the number of dots. No vault is
/// in here but the path in [`Kind::FileMissing`], which nothing says, so
/// none can be named.
#[derive(Clone)]
pub(super) struct Look {
    pub(super) kind: Kind,
    pub(super) dots: usize,
    /// The dialog from macOS that asks for Touch ID or the Mac password is
    /// up and has the keyboard.
    pub(super) asks: bool,
    /// The header of an enrolled vault is still being read. Touch ID may
    /// follow, so Return waits.
    pub(super) reads: bool,
    pub(super) notice: Option<Notice>,
    pub(super) hint: Option<Hint>,
    /// Another vault is unlocked, so FerrisPass is not locked.
    pub(super) another_is_open: bool,
    pub(super) figure: Figure,
}

impl Look {
    /// Whether the panel takes keys in this case, which is when it shows a
    /// field.
    fn collects(&self) -> bool {
        matches!(self.kind, Kind::TouchId { .. } | Kind::Unlocking)
    }
}

/// Every element the locked panel draws, as [`PanelView::locked_parts`]
/// hands them to `assemble`. The tests read the node of each of them but
/// the button, which only the design system turns into a node; the button
/// they read by its name, [`button_name`]. The bar is a model, drawn by the
/// view as the open panel's is.
pub(super) struct Built {
    pub(super) field: Stateful<gpui::Div>,
    /// What the empty field says.
    pub(super) placeholder: Option<Text>,
    /// One dot per character typed, which `assemble` puts into the field.
    pub(super) dots: Text,
    pub(super) title: Text,
    pub(super) sentence: Sentence,
    pub(super) button: Option<Button>,
    pub(super) bar: BarModel,
}

/// What stands under the title: the sentence of the case, or what the panel
/// has to say about the last attempt, in the look and with the role a notice
/// has in the bar.
pub(super) enum Sentence {
    Plain(Text),
    Notice(Box<Announced>),
}

/// The title for `look`: that FerrisPass is locked, or only the vault in the
/// main window, that a vault is being unlocked, or that there is none yet. Where
/// its file is missing, that is the title: nobody can unlock it.
pub(super) fn title(look: &Look) -> SharedString {
    match &look.kind {
        Kind::NotSetUp => tr!("quick.locked.not_set_up"),
        Kind::Unlocking => tr!("quick.locked.unlocking"),
        Kind::FileMissing(_) => tr!("quick.locked.file_missing_title"),
        Kind::TouchId { .. } | Kind::NeedsMainWindow => {
            if look.another_is_open {
                tr!("quick.locked.title_of_one")
            } else {
                tr!("quick.locked.title")
            }
        }
    }
}

/// The sentence for `look`. While the panel offers Touch ID, it says what
/// went wrong last, or else whether there is a search waiting. While an
/// unlock is under way the title says so, and the sentence says what else
/// there is to know.
pub(super) fn sentence(look: &Look) -> SharedString {
    match &look.kind {
        Kind::TouchId { .. } => match look.notice {
            Some(Notice::Failed) => tr!("quick.locked.failed"),
            Some(Notice::Expired) => tr!("quick.locked.expired"),
            None if look.dots > 0 => tr!("quick.locked.search_waits"),
            None => tr!("quick.locked.typed_ahead"),
        },
        // The title has named the main window then.
        Kind::NeedsMainWindow if look.another_is_open => tr!("quick.locked.unlock_there"),
        Kind::NeedsMainWindow => tr!("quick.locked.needs_main_window"),
        Kind::NotSetUp => tr!("quick.locked.set_up_first"),
        Kind::FileMissing(_) => tr!("quick.locked.file_missing"),
        Kind::Unlocking if look.dots > 0 => tr!("quick.locked.search_waits"),
        Kind::Unlocking if look.asks => tr!("quick.locked.confirm"),
        Kind::Unlocking => tr!("quick.locked.typed_ahead"),
    }
}

/// What VoiceOver says of the field besides its name: what the page says.
fn described(look: &Look) -> SharedString {
    [title(look).as_ref(), ". ", sentence(look).as_ref()]
        .concat()
        .into()
}

/// The name of the button for `kind`: unlocking for Touch ID, with the Mac
/// password when no sensor is in reach, and setting up when there is
/// nothing yet, and opening the app where only the main window helps. None
/// while an unlock is under way.
pub(super) fn button_name(kind: &Kind) -> Option<SharedString> {
    match kind {
        Kind::TouchId {
            device_password: false,
        } => Some(tr!("quick.locked.unlock_touch_id")),
        Kind::TouchId {
            device_password: true,
        } => Some(tr!("quick.locked.unlock_mac_password")),
        Kind::NotSetUp => Some(tr!("quick.locked.set_up")),
        Kind::NeedsMainWindow | Kind::FileMissing(_) => Some(tr!("quick.locked.open_app")),
        Kind::Unlocking => None,
    }
}

/// The button for `kind`, named by [`button_name`]. Return presses it, and it
/// shows the key, but not while Return still waits for the vault's header,
/// which is what `reads` says.
fn button(kind: &Kind, reads: bool) -> Option<Button> {
    let name = button_name(kind)?;
    let id = match kind {
        Kind::NotSetUp => "panel-set-up",
        Kind::NeedsMainWindow | Kind::FileMissing(_) => "panel-open-app",
        Kind::TouchId { .. } | Kind::Unlocking => "panel-unlock",
    };
    let button = Button::large(id, name);
    let waits = reads && *kind == Kind::NeedsMainWindow;
    Some(if waits {
        button
    } else {
        button.default_button()
    })
}

/// The bar. What Return does stands on the button above it, with the key, and
/// that a search is waiting stands in the sentence, so the bar repeats
/// neither. Next to Touch ID it offers the other way in, the main window;
/// where the button leads there itself, the bar is empty. There is no action
/// list while locked, and no copy of ours to clear: locking has cleared it.
fn bar(look: &Look) -> BarModel {
    let hint = look.hint.filter(|_| look.dots == 0);
    BarModel {
        status: hint.map(Hint::text).map(BarStatus::Note),
        shows_hint: hint.is_some(),
        open_app: matches!(look.kind, Kind::TouchId { .. }),
        ..BarModel::default()
    }
}

/// The dots for `count` characters.
fn dots(count: usize) -> SharedString {
    "\u{2022}".repeat(count).into()
}

/// What the field shows while nothing is typed.
fn placeholder(look: &Look) -> Option<Text> {
    (look.collects() && look.dots == 0)
        .then(|| Text::new_inaccessible(tr!("quick.search.placeholder")))
}

/// Builds every element of the locked panel for `look`, with every id,
/// role, name and text they carry, each on its own: `assemble` puts the
/// dots into the field. The field tracks `focus`;
/// [`PanelView::locked_parts`] adds the handlers and the text style.
pub(super) fn build(look: &Look, focus: &FocusHandle, colors: &ColorSet) -> Built {
    let field = div()
        .id("panel-locked-field")
        .track_focus(focus)
        // Without a field on the screen it only keeps the panel's keyboard.
        .role(if look.collects() {
            Role::TextInput
        } else {
            Role::Group
        })
        .aria_label(if look.collects() {
            tr!("a11y.search")
        } else {
            tr!("a11y.quick_access")
        })
        .aria_description(described(look));
    Built {
        field,
        placeholder: placeholder(look),
        dots: Text::new_inaccessible(dots(look.dots)),
        title: Text::new(ElementId::Name("panel-locked-title".into()), title(look)),
        sentence: {
            let id = ElementId::Name("panel-locked-sentence".into());
            let text = sentence(look);
            // What failed is carmine, and typed text that is gone is
            // something to mind. VoiceOver reads out either.
            let notice = match (&look.kind, look.notice) {
                (Kind::TouchId { .. }, Some(Notice::Failed)) => {
                    Some(BarNotice::Failed(text.clone()))
                }
                (Kind::TouchId { .. }, Some(Notice::Expired)) => {
                    Some(BarNotice::Waits(text.clone()))
                }
                _ => None,
            };
            match notice {
                Some(notice) => Sentence::Notice(Box::new(page_notice(id, &notice, colors))),
                None => Sentence::Plain(Text::new(id, text)),
            }
        },
        button: button(&look.kind, look.reads),
        bar: bar(look),
    }
}

/// What the placeholder is written in: the color the Kit gives the one of the
/// search field, so that it does not change when the panel opens.
fn placeholder_in_its_color(cx: &App) -> gpui::Div {
    div()
        .debug_selector(|| "fp-locked-placeholder".into())
        .text_color(cx.theme().muted_foreground)
}

/// Puts the parts of the locked panel in place: the dots in the field, the
/// field in the frame of the open panel's search line, and the page with
/// Ferris, the title, the sentence and the button where the results stand. A
/// panel that takes no keys keeps the room of the line but shows none; its
/// field still holds the keyboard. The caret stands after what was typed, as
/// in any field, while the keyboard is here. It adds nothing to the parts
/// that assistive technology reads.
fn assemble(
    built: Built,
    ferris: gpui::Div,
    (takes_keys, has_keys): (bool, bool),
    cx: &App,
) -> (AnyElement, BarModel) {
    let colors = cx.ds().colors;
    let Built {
        field,
        placeholder,
        dots,
        title,
        sentence,
        button,
        bar,
    } = built;
    let (width, height) = CARET;
    // It takes no room, as in the search field, whose text begins where the
    // caret stands.
    let caret = has_keys.then(|| {
        div().relative().flex_none().w(px(0.)).h(u(height)).child(
            div()
                .debug_selector(|| "fp-locked-caret".into())
                .absolute()
                .left_0()
                .top_0()
                .w(px(width))
                .h_full()
                .bg(cx.theme().caret),
        )
    });
    let field = field
        .child(dots)
        .children(caret)
        .children(placeholder.map(|text| placeholder_in_its_color(cx).child(text)));
    let line = if takes_keys {
        search_frame(field, None, cx).into_any_element()
    } else {
        div()
            .flex_none()
            .h(u(dimension::HEIGHT_PANEL_SEARCH))
            .child(div().h_0().overflow_hidden().child(field))
            .into_any_element()
    };
    let body = div()
        .size_full()
        .flex()
        .flex_col()
        .child(line)
        .child(div().flex_1().min_h(px(0.)).child(page(
            Some(ferris.into_any_element()),
            title,
            match sentence {
                Sentence::Plain(text) => text.into_any_element(),
                Sentence::Notice(notice) => notice.into_any_element(),
            },
            button.into_iter().collect(),
            colors,
        )))
        .into_any_element();
    (body, bar)
}

/// What Ferris does above the title, by the rules of the lock screen. Nobody
/// types a password here, so there is none that he could say no to, and what
/// Touch ID did not recognize wakes nobody. `can_be_lost`: a vault waits behind
/// the lock with changes that are in no file, whichever one the panel would
/// open, or somebody was told that an entry is lost.
fn figure(kind: &Kind, can_be_lost: bool) -> Figure {
    Figure::at_rest(can_be_lost, matches!(kind, Kind::FileMissing(_)))
}

/// He, in a place that is as large for every picture.
fn ferris(look: &Look) -> gpui::Div {
    let place = div()
        .debug_selector(|| "fp-locked-figure".into())
        .w(u(FERRIS_WIDTH))
        .h(u(FERRIS_WIDTH * 0.8));
    match look.figure {
        Figure::Asleep | Figure::SaysNo => place.child(Ferris::asleep().width(FERRIS_WIDTH)),
        Figure::Beside(snag) => {
            // What somebody set off here does not go on for another file.
            let file: Arc<Path> = match &look.kind {
                Kind::FileMissing(path) => path.as_path().into(),
                _ => Path::new("panel-ferris").into(),
            };
            place.child(FerrisMoment::beside(file, snag).width(FERRIS_WIDTH))
        }
        Figure::Away => place,
    }
}

impl PanelView {
    /// Whether no vault is open, which is when the panel is locked.
    pub(super) fn is_locked(&self, cx: &App) -> bool {
        !matches!(self.state.read(cx).vault_status(), VaultStatus::Open { .. })
    }

    /// What the locked panel shows now.
    pub(super) fn look(&self, cx: &App) -> Look {
        let state = self.state.read(cx);
        let can_be_lost = state.changes_wait_behind_the_lock() || state.speaks_of_a_lost_draft();
        let kind = self.locked.kind();
        Look {
            figure: figure(&kind, can_be_lost),
            kind,
            dots: self.locked.dots,
            asks: self.locked.prompt_up,
            reads: self.waits_for_the_header(cx),
            notice: self.locked.notice,
            hint: self.vm.read(cx).hint,
            another_is_open: self.state.read(cx).has_any_unlocked(),
        }
    }

    /// Reads the case again from the state.
    pub(super) fn read_kind(&mut self, cx: &mut Context<Self>) {
        let allow = allow_device_passcode(cx);
        self.locked.read_kind(self.state.read(cx), allow);
    }

    /// The window's activation changed. Key: the buffer takes secure input
    /// back, or a buffer begins. Not key while the panel's own prompt is up:
    /// the Touch ID dialog has the keyboard, so secure input goes and the
    /// panel stays. Not key otherwise, a click into another app: the panel
    /// closes and the buffer is wiped.
    pub(super) fn on_activation(
        &mut self,
        active: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if active {
            self.locked.rearm(cx);
            self.ensure_buffer(window, cx);
            return;
        }
        if self.is_locked(cx) && self.locked.prompt_up {
            self.locked.release();
            cx.notify();
            return;
        }
        self.close(window, cx);
    }

    /// Begins a buffer when the panel is the key window, locked, offers
    /// Touch ID or is unlocking, and has none. Secure input is on from here,
    /// before any key. Unlocking counts, so that keys typed while the vault
    /// opens after Touch ID are shielded too, also when the buffer before
    /// was wiped meanwhile. If macOS refuses secure input, there is no
    /// buffer and the panel sends you to the main window.
    pub(super) fn ensure_buffer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !window.is_window_active() || !self.is_locked(cx) || self.locked.refused {
            return;
        }
        self.read_kind(cx);
        let collects = matches!(
            self.locked.kind,
            Some(Kind::TouchId { .. } | Kind::Unlocking)
        );
        if !collects {
            // No field on the screen, so nothing may go on taking keys. While
            // a header is read, the field is back in a moment.
            if !self.header_is_being_read(cx) {
                self.locked.wipe();
                self.locked.notice = None;
            }
            return;
        }
        if self.locked.buffer.is_some() {
            return;
        }
        match TypedAhead::begin(cx) {
            Ok(buffer) => self.locked.buffer = Some(buffer),
            Err(_) => {
                self.locked.refused = true;
                self.locked.kind = Some(Kind::NeedsMainWindow);
            }
        }
        cx.notify();
    }

    /// A key in the locked field: a character goes into the buffer, Backspace
    /// takes the last one. Return and Escape reach the panel as actions. Keys
    /// with Command, Control or Fn are left to the bindings. While the
    /// panel's own prompt is up, a key is meant for the dialog, which asks
    /// for the Mac password when no Touch ID sensor is in reach. macOS can
    /// show it and leave the keyboard here. Such a key goes nowhere: in the
    /// buffer it would become the search, in clear.
    fn on_locked_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let expired = self.locked.expire(wall_clock());
        if expired {
            self.ensure_buffer(window, cx);
        }
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        if modifiers.platform || modifiers.control || modifiers.function {
            return;
        }
        if self.locked.prompt_up {
            cx.stop_propagation();
            return;
        }
        let before = self.locked.dots;
        if let Some(buffer) = &mut self.locked.buffer {
            if keystroke.key == "backspace" {
                buffer.backspace();
            } else if let Some(typed) = &keystroke.key_char {
                for c in typed.chars().filter(|c| !c.is_control()) {
                    buffer.push(c);
                }
            }
            self.locked.dots = buffer.len();
            // A key that changes nothing leaves the sentence to be read, and
            // so does the one that found the text expired.
            if self.locked.dots != before && !expired {
                self.locked.notice = None;
                self.locked.dropped = false;
            }
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// Whether Return and the unlock button may start Touch ID now: the
    /// panel offers it and no unlock is under way.
    fn offers_touch_id(&mut self, cx: &mut Context<Self>) -> bool {
        self.read_kind(cx);
        matches!(self.locked.kind, Some(Kind::TouchId { .. }))
    }

    /// Whether the header of an enrolled vault is still being read, after
    /// which the panel may offer Touch ID.
    fn header_is_being_read(&self, cx: &App) -> bool {
        let state = self.state.read(cx);
        !state.kdf_check_settled_for_pending()
            && state
                .pending_unlock_path()
                .is_some_and(|path| state.biometric_registry().get(&path).is_some())
    }

    /// The same where the panel can still offer Touch ID, which it does not
    /// once macOS has refused secure input.
    fn waits_for_the_header(&self, cx: &App) -> bool {
        !self.locked.refused && self.header_is_being_read(cx)
    }

    /// Return in the locked panel: one of the two ways to Touch ID, or the
    /// way to the main window where only that helps. While the header of an
    /// enrolled vault is being read, Touch ID may still follow, so Return
    /// waits.
    pub(super) fn on_return(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.offers_touch_id(cx) {
            let opens_app = match self.locked.kind() {
                Kind::NeedsMainWindow => !self.waits_for_the_header(cx),
                Kind::NotSetUp | Kind::FileMissing(_) => true,
                Kind::TouchId { .. } | Kind::Unlocking => false,
            };
            if opens_app {
                self.show_in_app(InApp::AsItIs, window, cx);
            }
            return;
        }
        if let Some(token) = touch_id::confirm(PanelTrigger::ReturnKey) {
            self.start_unlock(token, window, cx);
        }
    }

    /// A click on the unlock button: the other way to Touch ID.
    fn on_unlock_click(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.offers_touch_id(cx) {
            return;
        }
        if let Some(token) = touch_id::confirm(PanelTrigger::UnlockButtonClick) {
            self.start_unlock(token, window, cx);
        }
    }

    /// Hands the confirmation to the shared Touch ID flow. When it starts
    /// nothing (a cost question, the header not read, an unlock under way),
    /// the case says why. The field keeps the keyboard, so a click on the
    /// button leaves the next key in the buffer.
    fn start_unlock(&mut self, token: Confirmed, window: &mut Window, cx: &mut Context<Self>) {
        let handle = window.window_handle();
        let answered = cx.entity().downgrade();
        let done = answered.clone();
        let on_answered: OnAnswered = Box::new(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = answered.update(cx, |view, cx| view.on_answered(window, cx));
            });
        });
        let on_done: OnDone = Box::new(move |answer, cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = done.update(cx, |view, cx| view.on_done(answer, window, cx));
            });
        });
        self.locked.notice = None;
        let allow = allow_device_passcode(cx);
        self.locked.attempt =
            touch_id::unlock_from_panel(token, self.state.clone(), allow, on_answered, on_done, cx);
        self.locked.prompt_up = self.locked.attempt.is_some();
        window.focus(&self.focus, cx);
        self.read_kind(cx);
        cx.notify();
    }

    /// macOS has answered, and the vault is not opened yet. The Touch ID
    /// dialog took key status and macOS does not give it back: the panel
    /// takes it, focuses its field and takes secure input again, so keys
    /// typed while the vault opens stay here and shielded. A buffer that
    /// cannot take it again is wiped, and the next one begins as soon as the
    /// panel is key, while the vault still opens.
    fn on_answered(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.locked.prompt_up = false;
        take_key(window);
        self.close_unless_key(window, cx);
        window.focus(&self.focus, cx);
        self.locked.rearm(cx);
        self.ensure_buffer(window, cx);
        cx.notify();
    }

    /// The answer is applied. With the vault open, what was typed becomes
    /// the search, unless it expired or looks like a password. After a
    /// failed or withdrawn prompt, or a vault that did not open, the buffer
    /// stays with its clock and the panel offers what the state allows; the
    /// next attempt needs Return or the button again. A stale answer says
    /// nothing, and the panel goes back to what the state allows.
    fn on_done(&mut self, answer: Answer, window: &mut Window, cx: &mut Context<Self>) {
        self.locked.attempt = None;
        self.locked.prompt_up = false;
        match answer {
            Answer::Opened(_) => self.hand_over(window, cx),
            Answer::NotOpened | Answer::Failed(_) | Answer::Interrupted => {
                let cancelled = matches!(
                    answer,
                    Answer::Interrupted | Answer::Failed(BiometricError::UserCancelled)
                );
                // After a cancelled prompt, text that ran out meanwhile is
                // still worth a word.
                if !cancelled {
                    self.locked.notice = Some(Notice::Failed);
                }
                // Someone answered the dialog, so the press of Return that
                // asked for it is over, though its end went to the dialog. A
                // prompt that macOS took away nobody answered, and once the
                // vault is open a Return that is still held would run the
                // first result.
                if answer != Answer::Interrupted {
                    self.press_is_over();
                }
                self.read_kind(cx);
                self.ensure_buffer(window, cx);
            }
            Answer::Stale => {
                self.read_kind(cx);
                self.ensure_buffer(window, cx);
            }
        }
        cx.notify();
    }

    /// The vault is open: the buffer gives its text, and with it goes secure
    /// input. Several words without a single match are dropped there and
    /// then; anything else becomes the panel's search.
    fn hand_over(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The tick may have dropped the text while the dialog was up, and so
        // may macOS, when it did not give secure input back.
        let expired = self.locked.notice.take() == Some(Notice::Expired);
        let expired = std::mem::take(&mut self.locked.dropped) || expired;
        let Some(buffer) = self.locked.buffer.take() else {
            if expired {
                self.note_typed_dropped(cx);
            }
            return;
        };
        let typed = std::mem::take(&mut self.locked.dots) > 0;
        let query = buffer.take_query(wall_clock());
        if query.is_empty() {
            if typed || expired {
                self.note_typed_dropped(cx);
            }
            return;
        }
        let hits = self
            .state
            .read(cx)
            .ranked_for_panel(&query, crate::ui::vm::panel::MAX_HITS)
            .len();
        if typed_ahead::is_password_like(&query, hits) {
            drop(query);
            self.note_typed_dropped(cx);
            return;
        }
        let state = self.state.clone();
        self.search
            .update(cx, |input, cx| input.set_value(query.as_str(), window, cx));
        self.vm.update(cx, |vm, cx| {
            vm.set_query(query.as_str(), state.read(cx));
            vm.note_unlocked_for_query();
            cx.notify();
        });
    }

    /// Escape in the locked panel: what was typed is wiped first, and the
    /// next buffer begins at once; with nothing typed, the panel closes.
    /// Says whether Escape is done.
    pub(super) fn escape_locked(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.locked.has_text() {
            return false;
        }
        self.locked.wipe();
        self.ensure_buffer(window, cx);
        cx.notify();
        true
    }

    /// The state changed while the panel is open. A vault opened some other
    /// way than the panel's own unlock takes nothing of what was typed: the
    /// buffer is wiped, and secure input goes with it.
    pub(super) fn locked_state_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_locked(cx) {
            self.locked.wipe();
            // The panel's own attempt still needs it for the bar.
            if self.locked.attempt.is_none() {
                self.locked.notice = None;
            }
            return;
        }
        self.read_kind(cx);
        self.ensure_buffer(window, cx);
        cx.notify();
    }

    /// One tick: the buffer expires 30 seconds after its first key, also
    /// while the Touch ID dialog is up, and a panel still key and locked
    /// begins the next one. Says whether the panel is still locked.
    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.is_locked(cx) {
            return false;
        }
        if self.locked.expire(wall_clock()) {
            self.ensure_buffer(window, cx);
            cx.notify();
        }
        true
    }

    /// Ticks every [`TICK`] for as long as the panel is locked.
    pub(super) fn start_tick(window: &mut Window, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn_in(window, async move |view, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let locked = view
                    .update_in(cx, |view, window, cx| view.tick(window, cx))
                    .unwrap_or(false);
                if !locked {
                    break;
                }
            }
        })
    }

    /// Every element of the locked panel as the window draws it: the parts
    /// `build` makes for what the panel shows now, with the field's key
    /// handler and text style and the button's click handler. On the way to
    /// the window they are only put in place.
    pub(super) fn locked_parts(&self, cx: &mut Context<Self>) -> Built {
        let look = self.look(cx);
        let text = cx.ds().colors.text_primary.hsla;
        let Built {
            field,
            placeholder,
            dots,
            title,
            sentence,
            button,
            bar,
        } = build(&look, &self.focus, cx.ds().colors);
        let field = field
            .on_key_down(cx.listener(Self::on_locked_key_down))
            .flex()
            .items_center()
            // As high as the line, like the open panel's field.
            .h(u(dimension::HEIGHT_PANEL_SEARCH))
            .overflow_hidden()
            .whitespace_nowrap()
            .text_style(TextStyle::Search)
            .text_color(text);
        let button = button.map(|button| match look.kind {
            Kind::NotSetUp | Kind::NeedsMainWindow | Kind::FileMissing(_) => {
                button.on_click(cx.listener(|view, _, window, cx| {
                    view.show_in_app(InApp::AsItIs, window, cx);
                }))
            }
            _ => button.on_click(cx.listener(|view, _, window, cx| {
                view.on_unlock_click(window, cx);
            })),
        });
        Built {
            field,
            placeholder,
            dots,
            title,
            sentence,
            button,
            bar,
        }
    }

    /// The locked panel: the field with its dots, the page for the case, and
    /// what the bar says.
    pub(super) fn render_locked(&mut self, cx: &mut Context<Self>) -> (AnyElement, BarModel) {
        let look = self.look(cx);
        // The Touch ID dialog has the keyboard while it is up.
        let has_keys = !self.locked.prompt_up;
        let keys = (look.collects(), has_keys);
        assemble(self.locked_parts(cx), ferris(&look), keys, cx)
    }
}

/// What the locked panel holds, for the tests.
#[cfg(test)]
impl Locked {
    pub(super) fn dots_for_test(&self) -> usize {
        self.dots
    }

    pub(super) fn has_buffer(&self) -> bool {
        self.buffer.is_some()
    }

    pub(super) fn kind_for_test(&self) -> Kind {
        self.kind()
    }

    pub(super) fn attempt_for_test(&self) -> Option<u64> {
        self.attempt
    }
}

#[cfg(test)]
pub(crate) mod tests;
