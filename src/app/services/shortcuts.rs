//! The two shortcut fields: what each of them shows, and what a key does
//! while one of them listens. The settings draw them, and the first start
//! uses the same for the shortcut it lets people try.
//!
//! The rules:
//!
//! 1. One field listens at a time, in one window. From then on every key of
//!    that window goes to the field, ⌘W and ⌘Q too, until Escape, a shortcut
//!    that is taken, another window in front, or a lock. The lock ends it by
//!    itself (`services::lock`), since the next keys are the master password.
//! 2. The shortcut from before keeps working and stays in the settings until
//!    a new one is registered (`hotkeys::change`). A refused one changes
//!    nothing but what the field says, and the field goes on listening.
//! 3. The shortcuts of FerrisPass are pressed like any other keys then. macOS
//!    reports them past the window, so they come in through [`arrived`] and
//!    are not carried out: whoever tries the one for typing in the wrong
//!    field must not have a password typed. They come in with a delay, so the
//!    ones still on their way when the field stops listening are dropped.
//! 4. macOS does not say whether another app is faster. A new shortcut is
//!    therefore [`Field::Fresh`] until it came through once, and
//!    [`Field::Worked`] from then on. FerrisPass never claims that one is free.
//! 5. A key held down after it was taken does nothing else.

use gpui::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, Global, KeystrokeEvent, Subscription,
    Window,
};

use super::hotkeys::{self, Shortcut};
use super::settings::SettingsStore;
use crate::app::shortcuts::{Combo, Refusal, check};
use crate::platform::keyboard::{self, KeyCode, Pressed};

/// What a field shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Field {
    /// There is no shortcut.
    Off,
    Set(Combo),
    /// New, and nobody has pressed it yet.
    Fresh(Combo),
    /// It came through since it was set or since somebody was asked to try.
    Worked(Combo),
    /// The settings have it and macOS did not register it.
    NotSetUp(Combo),
    /// The settings have it, and the other shortcut is the same and came
    /// first: typing in was switched on after its keys had gone to the other
    /// field.
    SameAsOther(Combo),
    Listening {
        /// The shortcut that applies until there is a new one.
        still: Option<Combo>,
        /// The keys pressed last, if they were refused.
        refused: Option<Refused>,
    },
}

impl Field {
    /// The shortcut that works now, while its switch is on. `None` for one
    /// that macOS did not register.
    pub fn in_force(&self) -> Option<Combo> {
        match self {
            Self::Set(combo) | Self::Fresh(combo) | Self::Worked(combo) => Some(*combo),
            Self::Listening { still, .. } => *still,
            Self::Off | Self::NotSetUp(_) | Self::SameAsOther(_) => None,
        }
    }

    /// Whether it came through since somebody was asked to try it.
    pub fn has_worked(&self) -> bool {
        matches!(self, Self::Worked(_))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    /// `None` for a key that cannot be part of a shortcut.
    pub combo: Option<Combo>,
    pub why: Refusal,
}

/// A shortcut somebody is asked to try.
#[derive(Clone, Copy, Debug)]
struct Trial {
    combo: Combo,
    worked: bool,
}

struct Listening {
    field: Shortcut,
    window: AnyWindowHandle,
    refused: Option<Refused>,
    _front: Subscription,
}

pub struct ShortcutFields {
    listening: Option<Listening>,
    quick_access: Option<Trial>,
    auto_type: Option<Trial>,
    /// The last page of the first start is there and asks somebody to try one.
    first_start_asks: bool,
    /// The key taken last, for rule 5.
    taken: Option<KeyCode>,
    _keys: Subscription,
}

struct Shared(Entity<ShortcutFields>);

impl Global for Shared {}

impl ShortcutFields {
    /// The one pair of fields. It notifies when one of them shows something
    /// else, except for a change of the settings themselves.
    pub fn handle(cx: &mut App) -> Entity<Self> {
        if let Some(shared) = cx.try_global::<Shared>() {
            return shared.0.clone();
        }
        // From here on they can be read without a change to the app.
        SettingsStore::handle(cx);
        let keys = cx.intercept_keystrokes(key_pressed);
        let fields = cx.new(|_| Self {
            listening: None,
            quick_access: None,
            auto_type: None,
            first_start_asks: false,
            taken: None,
            _keys: keys,
        });
        cx.set_global(Shared(fields.clone()));
        fields
    }

    fn trial(&mut self, field: Shortcut) -> &mut Option<Trial> {
        match field {
            Shortcut::QuickAccess => &mut self.quick_access,
            Shortcut::AutoType => &mut self.auto_type,
        }
    }

    /// One that worked is an ordinary shortcut from here on; one that nobody
    /// tried still asks for it next time.
    fn forget_what_worked(&mut self, cx: &mut Context<Self>) {
        for field in [Shortcut::QuickAccess, Shortcut::AutoType] {
            let trial = self.trial(field);
            *trial = trial.filter(|trial| !trial.worked);
        }
        cx.notify();
    }

    /// The one way listening ends.
    fn stop(&mut self, cx: &mut Context<Self>) {
        if self.listening.take().is_some() {
            hotkeys::drop_waiting_presses();
            cx.notify();
        }
    }
}

/// The keys `field` has in the settings, whether or not they are switched on.
/// `None` for a text that is no shortcut, which only an edited file has.
fn in_settings(field: Shortcut, cx: &App) -> Option<Combo> {
    let settings = SettingsStore::shared(cx)?;
    Combo::from_setting(match field {
        Shortcut::QuickAccess => &settings.quick_access_hotkey,
        Shortcut::AutoType => &settings.auto_type_hotkey,
    })
}

/// The shortcut `field` shows. The one for typing in is only ever switched
/// off together with its field.
fn shown(field: Shortcut, cx: &App) -> Option<Combo> {
    match field {
        Shortcut::QuickAccess => switched_on(field, cx),
        Shortcut::AutoType => in_settings(field, cx),
    }
}

/// The shortcut `field` has, unless it is switched off.
fn switched_on(field: Shortcut, cx: &App) -> Option<Combo> {
    let settings = SettingsStore::shared(cx)?;
    let on = match field {
        Shortcut::QuickAccess => settings.quick_access_hotkey_enabled,
        Shortcut::AutoType => settings.auto_type_enabled,
    };
    in_settings(field, cx).filter(|_| on)
}

fn other_than(field: Shortcut) -> Shortcut {
    match field {
        Shortcut::QuickAccess => Shortcut::AutoType,
        Shortcut::AutoType => Shortcut::QuickAccess,
    }
}

/// What `field` shows now. Whoever draws it observes
/// [`ShortcutFields::handle`].
pub fn field(field: Shortcut, cx: &App) -> Field {
    let still = shown(field, cx);
    let other = switched_on(other_than(field), cx);
    let failed = hotkeys::error(field, cx).is_some();
    let fields = cx.try_global::<Shared>().map(|shared| shared.0.read(cx));
    if let Some(listening) = fields.and_then(|fields| fields.listening.as_ref())
        && listening.field == field
    {
        return Field::Listening {
            // One that macOS did not register does not still apply.
            still: still.filter(|_| !failed),
            refused: listening.refused.clone(),
        };
    }
    let Some(combo) = still else {
        return Field::Off;
    };
    if failed {
        return if other == Some(combo) {
            Field::SameAsOther(combo)
        } else {
            Field::NotSetUp(combo)
        };
    }
    let trial = fields.and_then(|fields| match field {
        Shortcut::QuickAccess => fields.quick_access,
        Shortcut::AutoType => fields.auto_type,
    });
    match trial.filter(|trial| trial.combo == combo) {
        Some(Trial { worked: true, .. }) => Field::Worked(combo),
        Some(_) => Field::Fresh(combo),
        None => Field::Set(combo),
    }
}

/// Makes `field` listen to the keys pressed in `window`.
pub fn listen(field: Shortcut, window: &mut Window, cx: &mut App) {
    let handle = window.window_handle();
    ShortcutFields::handle(cx).update(cx, |fields, cx| {
        let front = cx.observe_window_activation(window, |fields, window, cx| {
            if !window.is_window_active() {
                fields.stop(cx);
            }
        });
        fields.listening = Some(Listening {
            field,
            window: handle,
            refused: None,
            _front: front,
        });
        cx.notify();
    });
}

/// Whether one of the two fields listens.
pub(crate) fn is_listening(cx: &App) -> bool {
    cx.try_global::<Shared>()
        .is_some_and(|shared| shared.0.read(cx).listening.is_some())
}

/// Ends listening. The shortcut from before was never gone.
pub fn cancel(cx: &mut App) {
    if let Some(shared) = cx.try_global::<Shared>() {
        let fields = shared.0.clone();
        fields.update(cx, |fields, cx| fields.stop(cx));
    }
}

/// The × in the field of the quick access shortcut.
pub fn remove_quick_access(cx: &mut App) {
    cancel(cx);
    hotkeys::switch_quick_access_off(cx);
    ShortcutFields::handle(cx).update(cx, |fields, cx| {
        fields.quick_access = None;
        cx.notify();
    });
}

/// Asks for the shortcut `field` has to be tried, as if it were new. The first
/// start does this with the one FerrisPass comes with, until [`asks_no_more`].
pub fn ask_to_try(field: Shortcut, cx: &mut App) {
    let fields = ShortcutFields::handle(cx);
    let combo = shown(field, cx);
    fields.update(cx, |fields, cx| {
        fields.first_start_asks = true;
        *fields.trial(field) = combo.map(|combo| Trial {
            combo,
            worked: false,
        });
        cx.notify();
    });
}

/// The last page of the first start is gone. Nothing listened there, so a
/// field in the settings goes on.
pub fn asks_no_more(cx: &mut App) {
    ShortcutFields::handle(cx).update(cx, |fields, cx| {
        fields.first_start_asks = false;
        fields.forget_what_worked(cx);
    });
}

/// The page with the fields is gone. The first start can still be there, and
/// goes on saying that the shortcut worked.
pub fn page_closed(cx: &mut App) {
    ShortcutFields::handle(cx).update(cx, |fields, cx| {
        fields.stop(cx);
        if !fields.first_start_asks {
            fields.forget_what_worked(cx);
        }
    });
}

/// `field`'s shortcut was pressed in whatever app. Returns whether the press
/// went to a listening field and is not to be carried out.
pub(crate) fn arrived(field: Shortcut, cx: &mut App) -> bool {
    let fields = ShortcutFields::handle(cx);
    let Some(combo) = in_settings(field, cx) else {
        return false;
    };
    if fields.read(cx).listening.is_some() {
        take(Some(combo), false, cx);
        return true;
    }
    fields.update(cx, |fields, cx| {
        if let Some(trial) = fields.trial(field)
            && trial.combo == combo
            && !trial.worked
        {
            trial.worked = true;
            cx.notify();
        }
    });
    false
}

/// A key in one of our windows, before anything else has seen it.
fn key_pressed(event: &KeystrokeEvent, window: &mut Window, cx: &mut App) {
    let fields = ShortcutFields::handle(cx);
    let pressed = keyboard::pressed();
    let (listens, taken) = {
        let fields = fields.read(cx);
        let here = Some(window.window_handle());
        (
            fields.listening.as_ref().map(|listening| listening.window) == here,
            fields.taken,
        )
    };
    let repeats = pressed.is_some_and(|pressed| pressed.repeats);
    if repeats && taken.is_some() && taken == pressed.map(|pressed| pressed.code) {
        cx.stop_propagation();
        return;
    }
    fields.update(cx, |fields, _| fields.taken = None);
    if !listens {
        return;
    }
    cx.stop_propagation();
    if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
        fields.update(cx, |fields, cx| {
            fields.taken = pressed.map(|pressed| pressed.code);
            fields.stop(cx);
        });
        return;
    }
    let Some(Pressed { code, held, .. }) = pressed else {
        return;
    };
    fields.update(cx, |fields, _| fields.taken = Some(code));
    let bindings = cx.all_bindings_for_input(std::slice::from_ref(&event.keystroke));
    let in_use = !bindings.is_empty();
    take(Combo::new(held, code), in_use, cx);
}

/// The listening field gets these keys. `in_use` says that they do something
/// in the windows of FerrisPass.
fn take(combo: Option<Combo>, in_use: bool, cx: &mut App) {
    let fields = ShortcutFields::handle(cx);
    let Some(field) = fields.read(cx).listening.as_ref().map(|now| now.field) else {
        return;
    };
    let before = shown(field, cx);
    let other = switched_on(other_than(field), cx);
    let outcome = match combo {
        None => Err(Refusal::NoSuchKey),
        // The shortcut the field already has, however it got there.
        Some(combo) if before == Some(combo) && hotkeys::error(field, cx).is_none() => Ok(None),
        Some(combo) => check(combo, other)
            .and(if in_use {
                Err(Refusal::InFerrisPass)
            } else {
                Ok(())
            })
            .and_then(|()| {
                if hotkeys::change(field, combo, cx) {
                    Ok(Some(combo))
                } else {
                    Err(Refusal::NotRegistered)
                }
            }),
    };
    let on_air = hotkeys::registered(cx).holds(field);
    fields.update(cx, |fields, cx| {
        match outcome {
            Ok(new) => {
                if let Some(combo) = new {
                    // One that is only written down for later cannot come
                    // through.
                    *fields.trial(field) = on_air.then_some(Trial {
                        combo,
                        worked: false,
                    });
                }
                fields.stop(cx);
            }
            Err(why) => {
                if let Some(listening) = &mut fields.listening {
                    listening.refused = Some(Refused { combo, why });
                }
            }
        }
        cx.notify();
    });
}

#[cfg(test)]
mod tests;
