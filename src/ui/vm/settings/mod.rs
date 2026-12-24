//! What the settings show: the pages General, Locking and copying and Quick
//! Access in [`general`], [`locking`] and [`quick`], the page of each vault in
//! [`vault`] and [`new_password`], and Touch ID, which stands on top of
//! Locking and copying, in [`touch_id`].
//!
//! Each page has `Facts`, which [`read`](general::Facts::read) takes from the
//! app, and `Facts::page`, which makes the rows of them: names, sentences,
//! choices, and what is on. Nothing here draws. The functions that change
//! something stand next to the rows they belong to. The rules for all pages:
//!
//! - An option applies at once, so a row shows what holds, not what was
//!   clicked.
//! - A sentence that would not be true is not shown. "There is nothing newer"
//!   stands only after a look that came through, "Quick Access is there right
//!   away" only while something opens it.
//! - A value that is no longer on offer is on the list for as long as it is
//!   set, and only then.
//! - No text of macOS, GitHub or a library reaches the page.
//!
//! The first start has sentences of its own for the shortcut and for opening
//! at login. It asks the same services, `services::shortcuts` and
//! `services::system_state`.

pub mod general;
pub mod locking;
pub mod new_password;
pub mod quick;
pub mod touch_id;
pub mod vault;

use gpui::{App, Context, Entity, SharedString, Subscription, Window};

use crate::app::AppState;
use crate::app::services::settings::SettingsStore;
use crate::app::services::shortcuts::ShortcutFields;
use crate::app::services::system_state::{self, SystemState};
use crate::app::services::terminal_command::CommandService;
use crate::app::settings::AppSettings;
use crate::{tp, tr};

/// The pages, in the order of the sidebar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    General,
    Locking,
    Quick,
}

impl Page {
    pub const ALL: [Self; 3] = [Self::General, Self::Locking, Self::Quick];

    pub fn title(self) -> SharedString {
        match self {
            Self::General => tr!("app_settings.page.general"),
            Self::Locking => tr!("app_settings.page.locking"),
            Self::Quick => tr!("app_settings.page.quick"),
        }
    }
}

/// The groups of options on the pages, for the head above each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Look,
    Start,
    Updates,
    Terminal,
    Lock,
    Copying,
    SapGui,
    Open,
    Typing,
}

impl Group {
    pub fn head(self) -> SharedString {
        match self {
            Self::Look => tr!("app_settings.group.look"),
            Self::Start => tr!("app_settings.group.start"),
            Self::Updates => tr!("app_settings.group.updates"),
            Self::Terminal => tr!("app_settings.group.terminal"),
            Self::Lock => tr!("app_settings.group.lock"),
            Self::Copying => tr!("app_settings.group.copying"),
            Self::SapGui => tr!("app_settings.group.sap_gui"),
            Self::Open => tr!("app_settings.group.open"),
            Self::Typing => tr!("app_settings.group.typing"),
        }
    }
}

/// A sentence below an option. The option's description for VoiceOver.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub tone: Tone,
    pub text: SharedString,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Plain,
    /// Something is to be tried.
    Try,
    Good,
    /// It worked, and something is left to do.
    Attention,
    Bad,
}

impl Note {
    fn plain(text: SharedString) -> Self {
        Self::of(Tone::Plain, text)
    }

    fn bad(text: SharedString) -> Self {
        Self::of(Tone::Bad, text)
    }

    fn of(tone: Tone, text: SharedString) -> Self {
        Self { tone, text }
    }
}

/// An option that is on or off.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Switch {
    pub name: SharedString,
    pub about: Note,
    pub on: bool,
}

/// One of a few values, on a segment, in a menu or in a row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice<T> {
    pub value: T,
    pub label: SharedString,
    /// Whether this is the one that holds.
    pub chosen: bool,
}

/// An option with a few values that all stand there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options<T> {
    pub name: SharedString,
    pub about: Option<SharedString>,
    pub choices: Vec<Choice<T>>,
}

fn choices<T: Copy + PartialEq>(
    values: impl IntoIterator<Item = T>,
    current: T,
    label: impl Fn(T) -> SharedString,
) -> Vec<Choice<T>> {
    values
        .into_iter()
        .map(|value| Choice {
            value,
            label: label(value),
            chosen: value == current,
        })
        .collect()
}

/// A part of a sentence in which some words are buttons that open the choices.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part<W> {
    /// Without the space next to a button.
    Text(SharedString),
    Button(W, SharedString),
}

/// Takes a sentence apart. `sentence` gets a mark for each of `words` to put
/// where the word stands, so every language decides about the order.
fn parts<W: Copy>(
    words: &[(W, SharedString)],
    sentence: impl FnOnce(&[char]) -> SharedString,
) -> Vec<Part<W>> {
    // From a block of Unicode that no text uses.
    let marks: Vec<char> = ('\u{e000}'..).take(words.len()).collect();
    let mut parts = Vec::new();
    let mut text = String::new();
    let end = |text: &mut String, parts: &mut Vec<Part<W>>| {
        let done = std::mem::take(text);
        if !done.trim().is_empty() {
            parts.push(Part::Text(done.trim().to_owned().into()));
        }
    };
    for letter in sentence(&marks).chars() {
        if let Some(at) = marks.iter().position(|mark| *mark == letter) {
            end(&mut text, &mut parts);
            let (word, shown) = &words[at];
            parts.push(Part::Button(*word, shown.clone()));
        } else {
            text.push(letter);
        }
    }
    end(&mut text, &mut parts);
    parts
}

/// The offered times and the one that is set, shortest first and "Never" last.
fn with_current(offered: &[Option<u64>], current: Option<u64>) -> Vec<Option<u64>> {
    let mut times = offered.to_vec();
    if !times.contains(&current) {
        times.push(current);
        times.sort_by_key(|time| time.unwrap_or(u64::MAX));
    }
    times
}

fn seconds(secs: u64) -> SharedString {
    tp!(
        "app_settings.seconds",
        usize::try_from(secs).unwrap_or(usize::MAX)
    )
}

/// Whole minutes as minutes, anything else as seconds.
fn minutes(secs: u64) -> SharedString {
    if secs == 0 || !secs.is_multiple_of(60) {
        return seconds(secs);
    }
    tp!(
        "app_settings.minutes",
        usize::try_from(secs / 60).unwrap_or(usize::MAX)
    )
}

fn never() -> SharedString {
    tr!("app_settings.never")
}

/// Sentences one after the other, for one text below a row.
fn say(sentences: impl IntoIterator<Item = SharedString>) -> SharedString {
    let sentences: Vec<String> = sentences.into_iter().map(Into::into).collect();
    sentences.join(" ").into()
}

/// The same for a text that is not there without a sentence.
fn say_if_any(sentences: impl IntoIterator<Item = SharedString>) -> Option<SharedString> {
    let said = say(sentences);
    (!said.is_empty()).then_some(said)
}

/// Changes a setting of the app and writes it to disk.
fn change(cx: &mut App, change: impl FnOnce(&mut AppSettings)) {
    SettingsStore::handle(cx).update(cx, |settings, cx| settings.update(change, cx));
}

/// Runs `look` whenever a page could show something else, and asks macOS
/// again when `window` comes back to the front. For as long as the
/// subscriptions live.
pub fn watch<V: 'static>(
    state: &Entity<AppState>,
    look: fn(&mut V, &mut Window, &mut Context<V>),
    window: &mut Window,
    cx: &mut Context<V>,
) -> Vec<Subscription> {
    let following = system_state::follow(window, cx);
    let system = SystemState::handle(cx);
    let command = CommandService::handle(cx);
    let fields = ShortcutFields::handle(cx);
    let settings = SettingsStore::handle(cx);
    vec![
        following,
        cx.observe_in(state, window, move |view, _, window, cx| {
            look(view, window, cx)
        }),
        cx.observe_in(&system, window, move |view, _, window, cx| {
            look(view, window, cx)
        }),
        cx.observe_in(&command, window, move |view, _, window, cx| {
            look(view, window, cx)
        }),
        cx.observe_in(&fields, window, move |view, _, window, cx| {
            look(view, window, cx)
        }),
        cx.observe_in(&settings, window, move |view, _, window, cx| {
            look(view, window, cx)
        }),
    ]
}
