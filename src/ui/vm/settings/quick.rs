//! The page Quick Access: the shortcut that opens it, the icon in the menu
//! bar, and typing in with a shortcut.
//!
//! - The shortcut to open has an × and no switch. The one for typing in has a
//!   switch and no ×: typing in without a shortcut does nothing.
//! - Without a shortcut and without the icon, FerrisPass opens from the Dock.
//!   The row of the icon says so while that is the only way.
//! - The rows below "Type user name and password with a shortcut" are there
//!   while it is on. The one about the permission is there whenever it is
//!   missing: ⇧⌘T in the main window needs it as well. While the switch is off
//!   nothing is wrong, so the row says what the permission is good for.
//! - Nobody is asked to try the shortcut for typing in, or told that it
//!   worked, while the permission is missing or the order cannot be read.
//! - An order of one's own is stored once FerrisPass can read it and it types
//!   the user or the password. Until then the one before it applies. One that
//!   is in the settings already is typed if it can be read, and the row says
//!   what.

use gpui::{App, SharedString};

use super::{Choice, Note, Switch, Tone, change, choices};
use crate::app::services::hotkeys::{self, Shortcut};
use crate::app::services::settings::SettingsStore;
use crate::app::services::shortcuts::{self, Field, Refused};
use crate::app::services::system_state::SystemState;
use crate::app::shortcuts::{Combo, Modifier, Refusal, what_helps};
use crate::autotype::sequence::{self, Token};
use crate::tr;

/// Everything the page depends on.
#[derive(Clone, Debug)]
pub struct Facts {
    pub open: Field,
    pub type_in: Field,
    /// Whether macOS hands the shortcut to open to FerrisPass.
    pub open_works: bool,
    pub menu_bar_item: bool,
    pub typing: bool,
    pub may_type: bool,
    pub order: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Quick {
    pub open: ShortcutRow,
    pub menu_bar_item: Switch,
    pub typing: Switch,
    /// This and the order are there while typing in is on.
    pub type_in: Option<ShortcutRow>,
    pub permission: Option<Permission>,
    pub order: Option<Order>,
}

/// A field for a shortcut, with what stands around it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutRow {
    pub name: SharedString,
    pub shows: Shows,
    /// What VoiceOver calls the field.
    pub label: SharedString,
    /// The name of the × in the field, if it has one.
    pub remove: Option<SharedString>,
    /// Below the field, the most important first.
    pub notes: Vec<Note>,
}

/// What is in the field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shows {
    /// One key each, in the order macOS writes them.
    Keys(Vec<SharedString>),
    /// The same, for keys that were refused. The field listens.
    Refused(Vec<SharedString>),
    /// The field listens and says so.
    Listening(SharedString),
    /// There is no shortcut.
    Nothing(SharedString),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Permission {
    pub name: SharedString,
    pub about: SharedString,
    /// Calls `system_state::ask_for_typing`.
    pub button: SharedString,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    pub name: SharedString,
    pub change: SharedString,
    /// What is typed one after the other, one small key each.
    pub parts: Vec<SharedString>,
    pub choices: Vec<Choice<OrderChoice>>,
    /// What the field for one's own order starts with.
    pub text: SharedString,
    pub own_about: SharedString,
    /// The order in the settings cannot be read.
    pub broken: Option<Note>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrderChoice {
    Usual,
    UserOnly,
    Pause,
    NoReturn,
    Own,
}

impl OrderChoice {
    const ALL: [Self; 5] = [
        Self::Usual,
        Self::UserOnly,
        Self::Pause,
        Self::NoReturn,
        Self::Own,
    ];

    /// The four that come with FerrisPass, as the settings store them.
    pub fn order(self) -> Option<&'static str> {
        match self {
            Self::Usual => Some(sequence::DEFAULT_SEQUENCE),
            Self::UserOnly => Some("{USERNAME}{ENTER}"),
            Self::Pause => Some("{USERNAME}{TAB}{DELAY 250}{PASSWORD}{ENTER}"),
            Self::NoReturn => Some("{USERNAME}{TAB}{PASSWORD}"),
            Self::Own => None,
        }
    }

    fn of(order: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|choice| choice.order() == Some(order))
            .unwrap_or(Self::Own)
    }

    fn label(self) -> SharedString {
        match self {
            Self::Usual => tr!("app_settings.typing.usual"),
            Self::UserOnly => tr!("app_settings.typing.user_only"),
            Self::Pause => tr!("app_settings.typing.pause"),
            Self::NoReturn => tr!("app_settings.typing.no_return"),
            Self::Own => tr!("app_settings.typing.own"),
        }
    }
}

impl Facts {
    pub fn read(cx: &mut App) -> Self {
        let system = SystemState::handle(cx);
        let settings = SettingsStore::handle(cx);
        let open = shortcuts::field(Shortcut::QuickAccess, cx);
        let type_in = shortcuts::field(Shortcut::AutoType, cx);
        let open_works = hotkeys::quick_access(cx).is_some();
        let settings = settings.read(cx).get();
        Self {
            open,
            type_in,
            open_works,
            menu_bar_item: settings.menu_bar_item,
            typing: settings.auto_type_enabled,
            may_type: system.read(cx).may_type(),
            order: settings.auto_type_sequence.clone(),
        }
    }

    pub fn page(&self) -> Quick {
        let way_back = !self.menu_bar_item && !self.open_works;
        Quick {
            open: shortcut(Shortcut::QuickAccess, &self.open),
            menu_bar_item: Switch {
                name: tr!("app_settings.menu_bar.name"),
                about: Note::plain(if way_back {
                    tr!("app_settings.menu_bar.way_back")
                } else {
                    tr!("app_settings.menu_bar.about")
                }),
                on: self.menu_bar_item,
            },
            typing: Switch {
                name: tr!("app_settings.typing.name"),
                about: Note::plain(tr!("app_settings.typing.about")),
                on: self.typing,
            },
            type_in: self.typing.then(|| self.type_in()),
            permission: (!self.may_type).then(|| permission(self.typing)),
            order: self.typing.then(|| order(&self.order)),
        }
    }

    fn type_in(&self) -> ShortcutRow {
        let mut row = shortcut(Shortcut::AutoType, &self.type_in);
        if self.may_type && types_something(&self.order) {
            return row;
        }
        // Pressing it leads to nothing yet, so nobody is told to.
        let instead = match self.type_in {
            Field::Off => tr!("app_settings.shortcut.type_in_first"),
            Field::Set(_) | Field::Fresh(_) | Field::Worked(_) => {
                tr!("app_settings.shortcut.type_in_later")
            }
            _ => return row,
        };
        row.notes = vec![Note::plain(instead)];
        row
    }
}

/// The row for the permission that macOS has not given. `wanted`: typing in is
/// on, and does nothing without it.
fn permission(wanted: bool) -> Permission {
    let (name, about) = if wanted {
        (
            tr!("app_settings.typing.permission"),
            tr!("app_settings.typing.permission_about"),
        )
    } else {
        (
            tr!("app_settings.typing.permission_offer"),
            tr!("app_settings.typing.permission_offer_about"),
        )
    };
    Permission {
        name,
        about,
        button: tr!("app_settings.system_settings"),
    }
}

/// The row of a shortcut.
pub fn shortcut(which: Shortcut, field: &Field) -> ShortcutRow {
    let (name, about) = match which {
        Shortcut::QuickAccess => (
            tr!("app_settings.shortcut.open"),
            tr!("app_settings.shortcut.open_about"),
        ),
        Shortcut::AutoType => (
            tr!("app_settings.shortcut.type_in"),
            if *field == Field::Off {
                both(
                    &tr!("app_settings.shortcut.type_in_first"),
                    &tr!("app_settings.shortcut.type_in_then"),
                )
            } else {
                tr!("app_settings.shortcut.type_in_about")
            },
        ),
    };
    let about = Note::plain(about);
    let (combo, notes) = match field {
        Field::Off => (None, vec![about]),
        Field::Listening { still, refused } => {
            return listening(which, name, *still, refused.as_ref());
        }
        Field::Set(combo) => (Some(*combo), vec![about]),
        Field::Fresh(combo) => {
            let applies = Note {
                tone: Tone::Try,
                text: tr!("app_settings.shortcut.fresh", keys = combo.text()),
            };
            let or_else = Note::plain(tr!("app_settings.shortcut.fresh_else"));
            (Some(*combo), vec![applies, or_else])
        }
        Field::Worked(combo) => {
            let worked = Note {
                tone: Tone::Good,
                text: tr!("app_settings.shortcut.worked", keys = combo.text()),
            };
            (Some(*combo), vec![about, worked])
        }
        Field::NotSetUp(combo) => {
            let text = tr!("app_settings.shortcut.not_set_up", keys = combo.text());
            (Some(*combo), vec![Note::bad(text)])
        }
        Field::SameAsOther(combo) => (Some(*combo), vec![Note::bad(other_has_it(which))]),
    };
    let label = match combo {
        Some(combo) => tr!("app_settings.shortcut.change", keys = combo.spoken()),
        None => tr!("app_settings.shortcut.choose"),
    };
    ShortcutRow {
        name,
        shows: combo.map_or_else(
            || Shows::Nothing(tr!("app_settings.shortcut.none")),
            |combo| Shows::Keys(combo.keys()),
        ),
        label,
        remove: (which == Shortcut::QuickAccess && combo.is_some())
            .then(|| tr!("app_settings.shortcut.remove")),
        notes,
    }
}

fn listening(
    which: Shortcut,
    name: SharedString,
    still: Option<Combo>,
    refused: Option<&Refused>,
) -> ShortcutRow {
    let press = tr!("app_settings.shortcut.press");
    let (shows, notes) = match refused {
        None => (
            Shows::Listening(press.clone()),
            vec![Note::plain(tr!("app_settings.shortcut.press_about"))],
        ),
        Some(refused) => {
            let shows = refused.combo.map_or_else(
                || Shows::Listening(press.clone()),
                |combo| Shows::Refused(combo.keys()),
            );
            let still = still.map_or_else(
                || tr!("app_settings.shortcut.still_none"),
                |combo| tr!("app_settings.shortcut.still", keys = combo.text()),
            );
            (
                shows,
                vec![Note::bad(why(which, refused)), Note::plain(still)],
            )
        }
    };
    ShortcutRow {
        name,
        shows,
        label: press,
        remove: None,
        notes,
    }
}

/// The shortcut of `which` is the one the other field has.
fn other_has_it(which: Shortcut) -> SharedString {
    match which {
        Shortcut::QuickAccess => tr!("app_settings.shortcut.refused.type_in_has_it"),
        Shortcut::AutoType => tr!("app_settings.shortcut.refused.open_has_it"),
    }
}

/// Why the keys were refused, and what to add where that helps.
fn why(which: Shortcut, refused: &Refused) -> SharedString {
    let no_such_key = || tr!("app_settings.shortcut.refused.no_such_key");
    let Some(combo) = refused.combo else {
        return no_such_key();
    };
    let keys = combo.text();
    let helps = what_helps(combo);
    let add = || one_of(&helps);
    match &refused.why {
        Refusal::NoSuchKey => no_such_key(),
        // With ⇧ held already, one more is enough.
        Refusal::TooFew {
            one_is_enough: false,
        } if !helps.is_empty() => {
            tr!("app_settings.shortcut.refused.one_more", add = add())
        }
        Refusal::TooFew {
            one_is_enough: false,
        } => tr!("app_settings.shortcut.refused.too_few"),
        Refusal::TooFew {
            one_is_enough: true,
        } => tr!("app_settings.shortcut.refused.too_few_function"),
        Refusal::Copies => tr!(
            "app_settings.shortcut.refused.copies",
            keys = keys,
            add = add()
        ),
        Refusal::ManyApps => tr!(
            "app_settings.shortcut.refused.many_apps",
            keys = keys,
            add = add()
        ),
        Refusal::Types(character) => tr!(
            "app_settings.shortcut.refused.types",
            character = character,
            add = add()
        ),
        Refusal::InFerrisPass => {
            tr!("app_settings.shortcut.refused.in_ferrispass", keys = keys)
        }
        Refusal::Other => other_has_it(which),
        Refusal::MacOs => tr!("app_settings.shortcut.refused.macos"),
        Refusal::NotRegistered => {
            tr!("app_settings.shortcut.refused.not_registered", keys = keys)
        }
    }
}

/// "⌥ or ⌃". One or two keys help wherever a sentence names them
/// (`what_helps` has the test).
fn one_of(modifiers: &[Modifier]) -> SharedString {
    match modifiers {
        [first, second, ..] => tr!(
            "app_settings.shortcut.either",
            first = first.glyph(),
            second = second.glyph()
        ),
        [only] => only.glyph().into(),
        [] => SharedString::default(),
    }
}

fn order(text: &str) -> Order {
    let current = OrderChoice::of(text);
    Order {
        name: tr!("app_settings.typing.order"),
        change: tr!("app_settings.typing.change"),
        parts: order_parts(text),
        choices: choices(OrderChoice::ALL, current, OrderChoice::label),
        text: text.to_owned().into(),
        own_about: tr!(
            "app_settings.typing.own_about",
            parts = "{USERNAME}, {PASSWORD}, {TAB}, {ENTER}",
            pause = "{DELAY 250}"
        ),
        broken: (!types_something(text)).then(|| Note::bad(tr!("app_settings.typing.own_broken"))),
    }
}

/// One sentence after the other.
fn both(first: &str, then: &str) -> SharedString {
    format!("{first} {then}").into()
}

/// Whether Auto-Type types anything with `text`: it can read it, and there is
/// more in it than pauses.
fn types_something(text: &str) -> bool {
    sequence::parse(text)
        .is_ok_and(|tokens| tokens.iter().any(|token| !matches!(token, Token::Delay(_))))
}

/// Why `text` is not stored: FerrisPass cannot read it, or it types nothing of
/// an entry.
fn what_is_wrong(text: &str) -> Option<SharedString> {
    let of_an_entry = |token: &Token| matches!(token, Token::Username | Token::Password);
    match sequence::parse(text) {
        Err(_) => Some(tr!("app_settings.typing.own_not_understood")),
        Ok(tokens) if tokens.iter().any(of_an_entry) => None,
        Ok(_) => Some(tr!(
            "app_settings.typing.own_needs_entry",
            user = "{USERNAME}",
            password = "{PASSWORD}"
        )),
    }
}

/// Whether `order` is none of the four that come with FerrisPass.
pub fn is_own(order: &str) -> bool {
    OrderChoice::of(order) == OrderChoice::Own
}

/// What is typed one after the other, also for the field while somebody
/// writes in it. Empty when FerrisPass cannot read it.
pub fn order_parts(text: &str) -> Vec<SharedString> {
    let tokens = sequence::parse(text).unwrap_or_default();
    let shown = tokens.into_iter().map(|token| match token {
        Token::Username => tr!("app_settings.typing.user"),
        Token::Password => tr!("app_settings.typing.password"),
        Token::Tab => "⇥".into(),
        Token::Return => "⏎".into(),
        Token::Delay(_) => tr!("app_settings.typing.wait"),
        Token::Literal(text) => text.into(),
    });
    shown.collect()
}

/// Stores one of the four orders. Choosing [`OrderChoice::Own`] only opens the
/// field, so it changes nothing.
pub fn choose_order(choice: OrderChoice, cx: &mut App) {
    if let Some(order) = choice.order() {
        change(cx, |settings| settings.auto_type_sequence = order.into());
    }
}

/// Stores what somebody writes into the field, if FerrisPass can read it and
/// it types something of an entry.
/// Otherwise the order from before applies, and this is what to say.
pub fn write_order(text: &str, cx: &mut App) -> Option<Note> {
    let text = text.trim();
    if let Some(wrong) = what_is_wrong(text) {
        let settings = SettingsStore::handle(cx);
        let before = &settings.read(cx).get().auto_type_sequence;
        let meanwhile = if types_something(before) {
            tr!("app_settings.typing.own_before")
        } else {
            tr!("app_settings.typing.own_until_then")
        };
        return Some(Note::bad(both(&wrong, &meanwhile)));
    }
    change(cx, |settings| settings.auto_type_sequence = text.into());
    None
}

pub fn switch_menu_bar_item(on: bool, cx: &mut App) {
    change(cx, |settings| settings.menu_bar_item = on);
}

/// Registers the shortcut for typing in, or gives it back to macOS.
pub fn switch_typing(on: bool, cx: &mut App) {
    if !on {
        // Its field goes away and must not go on listening.
        shortcuts::cancel(cx);
    }
    change(cx, |settings| settings.auto_type_enabled = on);
    hotkeys::follow_the_settings(cx);
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;
    use crate::app::services::settings::{change_in_memory, keep_in_memory};
    use crate::app::services::system_state::fake as accessibility;
    use crate::app::shortcuts::{check, combo};
    use crate::i18n::{Language, shown_in};
    use crate::platform::keyboard::fake as keyboard;

    fn german<R>(read: impl FnOnce() -> R) -> R {
        shown_in::with(Language::German, read)
    }

    fn open(field: Field) -> ShortcutRow {
        shortcut(Shortcut::QuickAccess, &field)
    }

    fn texts(row: &ShortcutRow) -> Vec<(Tone, String)> {
        row.notes
            .iter()
            .map(|note| (note.tone, note.text.to_string()))
            .collect()
    }

    fn keys(all: &[&str]) -> Vec<SharedString> {
        all.iter().map(|key| SharedString::from(*key)).collect()
    }

    /// Listening after `pressed` was refused, with ⌃⌥⌘P still in force.
    fn refused(pressed: &str) -> ShortcutRow {
        let other = combo("⌃⌥⌘V");
        let combo = combo(pressed);
        open(Field::Listening {
            still: Some(self::combo("⌃⌥⌘P")),
            refused: Some(Refused {
                combo: Some(combo),
                why: check(combo, Some(other)).expect_err("a refused shortcut"),
            }),
        })
    }

    #[test]
    fn a_shortcut_goes_from_set_to_worked() {
        keyboard::reset();
        let new = combo("⇧⌘Space");
        let set = open(Field::Set(combo("⌃⌥⌘P")));
        assert_eq!(set.shows, Shows::Keys(keys(&["⌃", "⌥", "⌘", "P"])));
        assert!(set.remove.is_some());
        assert_eq!(set.notes.len(), 1);

        let fresh = open(Field::Fresh(new));
        assert_eq!(
            texts(&fresh),
            [
                (Tone::Try, "⇧⌘Space is set. Try it right away.".into()),
                (
                    Tone::Plain,
                    "If nothing happens, choose another one.".into()
                ),
            ]
        );
        german(|| {
            let worked = open(Field::Worked(new));
            assert_eq!(
                texts(&worked)[1],
                (Tone::Good, "⇧⌘Leertaste hat funktioniert.".into())
            );
            assert_eq!(worked.shows, Shows::Keys(keys(&["⇧", "⌘", "Leertaste"])));
        });
        let failed = open(Field::NotSetUp(new));
        assert_eq!(failed.notes[0].tone, Tone::Bad);
        assert_eq!(failed.notes.len(), 1);
        assert!(failed.remove.is_some());

        let off = open(Field::Off);
        assert_eq!(off.shows, Shows::Nothing("No shortcut".into()));
        assert_eq!(
            (off.remove, off.label.as_ref()),
            (None, "Choose a shortcut")
        );
    }

    #[test]
    fn only_the_shortcut_to_open_can_be_removed() {
        keyboard::reset();
        let row = shortcut(Shortcut::AutoType, &Field::Set(combo("⌃⌥⌘V")));
        assert_eq!(row.remove, None);
        let same = shortcut(Shortcut::AutoType, &Field::SameAsOther(combo("⌃⌥⌘P")));
        assert_eq!(
            texts(&same),
            [(
                Tone::Bad,
                "This shortcut already opens Quick Access.".to_owned()
            )]
        );
    }

    #[test]
    fn a_refusal_says_why_what_helps_and_what_still_applies() {
        keyboard::reset();
        for (pressed, english, in_german) in [
            (
                "⌘C",
                "⌘C copies in every app. Add ⌥ or ⌃.",
                "⌘C kopiert in jedem Programm. Nimm noch ⌥ oder ⌃ dazu.",
            ),
            (
                "⇧⌘S",
                "Many apps use ⇧⌘S themselves. Add ⌥ or ⌃.",
                "⇧⌘S benutzen viele Programme selbst. Nimm noch ⌥ oder ⌃ dazu.",
            ),
            // ⌥⌘V is used as well, so only one of the two helps.
            (
                "⌘V",
                "Many apps use ⌘V themselves. Add ⌃.",
                "⌘V benutzen viele Programme selbst. Nimm noch ⌃ dazu.",
            ),
            (
                "K",
                "Add two of ⌘, ⌥ and ⌃.",
                "Nimm zwei von ⌘, ⌥ und ⌃ dazu.",
            ),
            // ⇧ counts already, so one more is enough.
            ("⇧K", "Add ⌘ or ⌃.", "Nimm noch ⌘ oder ⌃ dazu."),
            ("⇧S", "Add ⌃.", "Nimm noch ⌃ dazu."),
            ("F5", "Add ⌘, ⌥ or ⌃.", "Nimm ⌘, ⌥ oder ⌃ dazu."),
            (
                "⌃⌥⌘V",
                "This is already your shortcut for typing.",
                "Das ist schon dein Kürzel zum Eintippen.",
            ),
        ] {
            let row = refused(pressed);
            assert_eq!(texts(&row)[0], (Tone::Bad, english.to_owned()));
            assert_eq!(
                texts(&row)[1],
                (
                    Tone::Plain,
                    "⌃⌥⌘P is still your shortcut. Esc cancels.".to_owned()
                )
            );
            assert!(matches!(row.shows, Shows::Refused(_)));
            assert_eq!(row.remove, None);
            german(|| {
                assert_eq!(texts(&refused(pressed))[0].1, in_german);
            });
        }
    }

    #[test]
    fn every_refusal_has_a_sentence() {
        keyboard::reset();
        for language in [Language::English, Language::German] {
            shown_in::with(language, || {
                for (combo, why) in [
                    (Some(combo("⌥L")), Refusal::Types("@".into())),
                    (Some(combo("⌘L")), Refusal::InFerrisPass),
                    (Some(combo("⌘Space")), Refusal::MacOs),
                    (Some(combo("⌃⌥K")), Refusal::NotRegistered),
                    (Some(combo("⌃⌥K")), Refusal::NoSuchKey),
                    (None, Refusal::NoSuchKey),
                ] {
                    let row = open(Field::Listening {
                        still: None,
                        refused: Some(Refused { combo, why }),
                    });
                    assert_eq!(row.notes.len(), 2);
                    assert!(row.notes.iter().all(|note| !note.text.is_empty()));
                    assert_eq!(row.notes[1].text, tr!("app_settings.shortcut.still_none"));
                    assert_eq!(combo.is_none(), matches!(row.shows, Shows::Listening(_)));
                }
            });
        }
        let types = open(Field::Listening {
            still: None,
            refused: Some(Refused {
                combo: Some(combo("⌥L")),
                why: Refusal::Types("@".into()),
            }),
        });
        assert_eq!(types.notes[0].text, "You need this to type @. Add ⌘ or ⌃.");
    }

    fn facts() -> Facts {
        Facts {
            open: Field::Set(combo("⌃⌥⌘P")),
            type_in: Field::Set(combo("⌃⌥⌘V")),
            open_works: true,
            menu_bar_item: true,
            typing: true,
            may_type: true,
            order: sequence::DEFAULT_SEQUENCE.into(),
        }
    }

    #[test]
    fn the_way_back_is_named_only_when_it_is_the_last_one() {
        keyboard::reset();
        let way_back = tr!("app_settings.menu_bar.way_back");
        for (open_works, menu_bar_item, named) in [
            (true, true, false),
            (true, false, false),
            (false, true, false),
            (false, false, true),
        ] {
            let page = Facts {
                open_works,
                menu_bar_item,
                ..facts()
            }
            .page();
            assert_eq!(page.menu_bar_item.about.text == way_back, named);
        }
    }

    #[test]
    fn typing_in_brings_its_rows_along() {
        keyboard::reset();
        let off = Facts {
            typing: false,
            may_type: false,
            ..facts()
        }
        .page();
        assert!(off.type_in.is_none() && off.order.is_none());
        let on = facts().page();
        assert!(on.type_in.is_some() && on.permission.is_none() && on.order.is_some());
        let missing = Facts {
            may_type: false,
            ..facts()
        }
        .page();
        assert!(missing.permission.is_some());
    }

    /// ⇧⌘T needs the permission with the switch off too, and says that it is
    /// given here. Nothing is wrong then: the row says what it is good for, and
    /// goes once macOS has given it.
    #[test]
    fn the_permission_is_offered_while_typing_in_is_off() {
        keyboard::reset();
        let page = |typing, may_type| {
            let facts = Facts {
                typing,
                may_type,
                ..facts()
            };
            facts.page().permission
        };
        assert_eq!(page(false, true), None);
        assert_eq!(page(true, true), None);
        let offer = || page(false, false).expect("the offer");
        let missing = page(true, false).expect("what is missing");
        assert_eq!(missing.name, tr!("app_settings.typing.permission"));
        assert_ne!(offer().name, missing.name, "nothing is wrong yet");
        assert_eq!(offer().button, missing.button);
        for (says, list) in [
            (offer().about, "Accessibility"),
            (german(offer).about, "Bedienungshilfen"),
        ] {
            assert!(says.contains("⇧⌘T") && says.contains(list), "{says}");
        }
        // No shortcut stands above while typing in is off, only its switch.
        for (says, switch) in [
            (offer().about, "you can turn on above"),
            (german(offer).about, "das du darüber einschalten kannst"),
        ] {
            assert!(says.contains(switch), "{says}");
        }
    }

    /// The row names the keys, which are fixed in the main window.
    #[gpui::test]
    fn typing_in_says_what_to_do_in_a_browser(cx: &mut TestAppContext) {
        keyboard::reset();
        crate::ui::windows::panel::tests::open_app_without_a_window(cx, &[]);
        let keys = gpui::Keystroke::parse_with_os("shift-cmd-t", gpui::OperatingSystem::Mac)
            .expect("a keystroke");
        let does = cx.update(|cx| {
            cx.all_bindings_for_input(&[keys])
                .iter()
                .map(|binding| binding.action().name().to_owned())
                .collect::<Vec<_>>()
        });
        assert_eq!(does, ["ferrispass::PerformAutoTypeForSelected"]);
        let says = || facts().page().typing.about.text;
        assert!(says().ends_with("select the entry in FerrisPass and press ⇧⌘T."));
        german(|| {
            let end = "wählst du den Eintrag in FerrisPass aus und drückst ⇧⌘T.";
            assert!(says().ends_with(end), "{}", says());
        });
    }

    #[test]
    fn an_order_shows_what_it_types() {
        let usual = order(sequence::DEFAULT_SEQUENCE);
        assert_eq!(usual.parts, keys(&["User name", "⇥", "Password", "⏎"]));
        assert_eq!(usual.broken, None);
        let chosen = |text: &str| {
            let chosen: Vec<_> = order(text)
                .choices
                .into_iter()
                .filter(|one| one.chosen)
                .map(|one| one.value)
                .collect();
            assert_eq!(chosen.len(), 1);
            chosen[0]
        };
        for choice in OrderChoice::ALL {
            if let Some(text) = choice.order() {
                assert_eq!(chosen(text), choice);
                assert_eq!(what_is_wrong(text), None, "{text}");
            }
        }
        assert_eq!(chosen("{PASSWORD}{ENTER}"), OrderChoice::Own);
        german(|| {
            assert_eq!(
                order_parts("{USERNAME}@example.org{DELAY 250}{PASSWORD}"),
                keys(&["Benutzer", "@example.org", "Pause", "Passwort"])
            );
        });
        let broken = order("{USERNAME}{NOPE}");
        assert!(broken.parts.is_empty() && broken.broken.is_some());
        assert!(broken.own_about.contains("{DELAY 250}"));
    }

    /// Auto-Type types whatever it can read, also what nobody could store
    /// today.
    #[test]
    fn the_row_calls_an_order_broken_only_when_nothing_is_typed() {
        for text in ["{ENTER}", "admin{TAB}{ENTER}", "hello", "{USERNAME}"] {
            let row = order(text);
            assert_eq!(row.broken, None, "{text}");
            assert!(!row.parts.is_empty(), "{text}");
        }
        for text in ["{US", "{NOPE}{PASSWORD}", "{DELAY soon}", "", "{DELAY 250}"] {
            assert!(order(text).broken.is_some(), "{text}");
        }
    }

    #[test]
    fn nobody_is_sent_to_try_what_cannot_work() {
        keyboard::reset();
        let keys = combo("⌃⌥⌘V");
        let notes = |type_in: Field, may_type: bool, order: &str| {
            let page = Facts {
                type_in,
                may_type,
                order: order.into(),
                ..facts()
            }
            .page();
            texts(&page.type_in.expect("typing in is on"))
        };
        let good = sequence::DEFAULT_SEQUENCE;
        let later = vec![(
            Tone::Plain,
            "FerrisPass can’t type yet. The reason is shown below.".to_owned(),
        )];
        for field in [Field::Set(keys), Field::Fresh(keys), Field::Worked(keys)] {
            assert_eq!(notes(field.clone(), false, good), later);
            assert_eq!(notes(field.clone(), true, "{NOPE}"), later);
            assert_eq!(notes(field.clone(), true, ""), later);
            assert_ne!(notes(field, true, good), later);
        }
        // These say what is wrong with the keys themselves.
        for field in [Field::NotSetUp(keys), Field::SameAsOther(keys)] {
            assert_eq!(notes(field, false, good)[0].0, Tone::Bad);
        }
        let none = |may_type, order| {
            let notes = notes(Field::Off, may_type, order);
            assert_eq!(notes.len(), 1);
            notes[0].1.clone()
        };
        assert_eq!(
            none(true, good),
            "Choose one first. Then press it while the sign-in window is in front."
        );
        assert_eq!(none(false, good), "Choose one first.");
        assert_eq!(none(true, "{NOPE}"), "Choose one first.");
    }

    #[gpui::test]
    fn an_order_is_stored_only_when_it_can_be_read(cx: &mut TestAppContext) {
        cx.update(keep_in_memory);
        cx.update(|cx| {
            let stored = |cx: &mut App| {
                let settings = SettingsStore::handle(cx);
                settings.read(cx).get().auto_type_sequence.clone()
            };
            choose_order(OrderChoice::NoReturn, cx);
            choose_order(OrderChoice::Own, cx);
            assert_eq!(stored(cx), "{USERNAME}{TAB}{PASSWORD}");
            let unread = "FerrisPass does not understand this yet.";
            let lacks = "It needs {USERNAME} or {PASSWORD}.";
            let refused = [
                ("{USERNAME", unread),
                ("{NOPE}", unread),
                ("", lacks),
                ("hello", lacks),
                ("{TAB}{ENTER}", lacks),
            ];
            for (text, why) in refused {
                let note = write_order(text, cx).expect("it types nothing of an entry");
                let says = format!("{why} The previous order is still used.");
                assert_eq!(note.text, says, "{text}");
                assert_eq!(stored(cx), "{USERNAME}{TAB}{PASSWORD}");
            }
            assert_eq!(write_order(" {PASSWORD}{ENTER} ", cx), None);
            assert_eq!(stored(cx), "{PASSWORD}{ENTER}");

            // An older version stored whatever was in the field.
            for before in ["{US", "", "{DELAY 250}"] {
                change_in_memory(cx, |settings| settings.auto_type_sequence = before.into());
                for (text, why) in refused {
                    let note = write_order(text, cx).expect("neither types anything");
                    let says = format!("{why} Until then nothing is typed.");
                    assert_eq!(note.text, says, "{text} after {before}");
                }
            }
        });
    }

    #[gpui::test]
    fn a_field_that_goes_away_stops_listening(cx: &mut TestAppContext) {
        keyboard::reset();
        crate::ui::windows::panel::tests::open_app_without_a_window(cx, &[]);
        cx.update(keep_in_memory);
        let cx = cx.add_empty_window();
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        cx.update(|window, cx| {
            switch_typing(true, cx);
            shortcuts::listen(Shortcut::AutoType, window, cx);
            let listens = |cx: &App| {
                matches!(
                    shortcuts::field(Shortcut::AutoType, cx),
                    Field::Listening { .. }
                )
            };
            assert!(listens(cx));
            switch_typing(false, cx);
            assert!(!listens(cx));
        });
    }

    #[gpui::test]
    fn the_page_follows_the_settings_and_macos(cx: &mut TestAppContext) {
        keyboard::reset();
        accessibility::reset();
        crate::ui::windows::panel::tests::open_app_without_a_window(cx, &[]);
        cx.update(keep_in_memory);
        cx.update(hotkeys::follow_the_settings);
        let page = |cx: &mut TestAppContext| cx.update(|cx| Facts::read(cx).page());
        assert!(page(cx).type_in.is_none());
        assert!(page(cx).permission.is_some());

        cx.update(|cx| {
            switch_typing(true, cx);
            assert!(hotkeys::registered(cx).holds(Shortcut::AutoType));
        });
        assert!(page(cx).permission.is_some());
        accessibility::trust(true);
        cx.update(crate::app::services::system_state::look_again);
        assert!(page(cx).permission.is_none());
        cx.update(|cx| switch_typing(false, cx));
        assert!(page(cx).permission.is_none());
        cx.update(|cx| switch_typing(true, cx));

        cx.update(|cx| switch_menu_bar_item(false, cx));
        let about = |cx: &mut TestAppContext| page(cx).menu_bar_item.about.text;
        assert_eq!(about(cx), tr!("app_settings.menu_bar.about"));
        cx.update(shortcuts::remove_quick_access);
        assert_eq!(about(cx), tr!("app_settings.menu_bar.way_back"));
        assert!(matches!(page(cx).open.shows, Shows::Nothing(_)));

        cx.update(|cx| {
            switch_typing(false, cx);
            assert!(!hotkeys::registered(cx).holds(Shortcut::AutoType));
        });
    }
}
