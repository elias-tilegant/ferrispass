//! A global shortcut as the person who sets it sees it: the keys, their
//! names, and whether a shortcut is a good idea.
//!
//! macOS registers a shortcut for a key by its place, and that is what the
//! settings file holds ([`Combo::to_setting`]). What the key is called comes
//! from the layout in use, so the same setting reads ⌃⌥⌘Y on a German
//! keyboard and ⌃⌥⌘Z on a US one.
//!
//! macOS hands a global shortcut to FerrisPass before any other app sees it,
//! and it does not say whether another app wanted it. [`check`] therefore
//! refuses what people need elsewhere:
//!
//! 1. Two of ⌘, ⌥ and ⌃ and one more key are fine, and so is ⇧ with ⌘ or ⌃,
//!    unless the shortcut does the same thing in most apps ([`Refusal::ManyApps`]).
//! 2. ⌥ with a key, with or without ⇧, types a character on most layouts.
//!    Nobody could write an @ in Germany if ⌥L opened FerrisPass.
//! 3. F1 to F19 need one of ⌘, ⌥ and ⌃.
//! 4. The other shortcut of FerrisPass and those of macOS are taken.
//!
//! A shortcut from the settings file is not checked: whoever had ⌥⇧V before
//! keeps it.

use gpui::SharedString;

use crate::autotype::hotkey::{self, parse_combo};
use crate::platform::keyboard::{self, Held, KeyCode};
use crate::tr;
use global_hotkey::hotkey::{Code, HotKey, Modifiers};

/// The name of the key ⇧. Control, Option and Command are the same in German.
pub fn shift_key() -> SharedString {
    tr!("app_settings.shortcut.shift")
}

/// The shortcut that opens Quick Access until somebody picks another, ⌃⌥⌘P.
pub const QUICK_ACCESS_DEFAULT: &str = "ctrl+alt+super+KeyP";
/// The same for typing in, ⌃⌥⌘V.
pub const AUTO_TYPE_DEFAULT: &str = hotkey::DEFAULT_HOTKEY;

/// The keys held down and the key pressed with them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Combo(HotKey);

/// One of the three keys that make a shortcut more than a letter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modifier {
    Command,
    Option,
    Control,
}

impl Modifier {
    /// In the order the sentences name them.
    pub const ALL: [Self; 3] = [Self::Command, Self::Option, Self::Control];

    pub fn glyph(self) -> &'static str {
        match self {
            Self::Command => "⌘",
            Self::Option => "⌥",
            Self::Control => "⌃",
        }
    }

    fn is_held(self, held: Held) -> bool {
        match self {
            Self::Command => held.command,
            Self::Option => held.option,
            Self::Control => held.control,
        }
    }

    fn added_to(self, mut held: Held) -> Held {
        match self {
            Self::Command => held.command = true,
            Self::Option => held.option = true,
            Self::Control => held.control = true,
        }
        held
    }
}

/// How a key is named.
#[derive(Clone, Copy)]
enum Name {
    /// By what it types. The character is the one on a US keyboard, for when
    /// the layout cannot be read.
    Typed(&'static str),
    /// The same on every keyboard.
    Fixed(&'static str),
    Space,
}

/// The keys a shortcut can have: the place, the name in the settings file and
/// the name on the screen. `global-hotkey` keeps the first two to itself.
const KEYS: &[(KeyCode, Code, Name)] = &[
    (0x00, Code::KeyA, Name::Typed("A")),
    (0x0b, Code::KeyB, Name::Typed("B")),
    (0x08, Code::KeyC, Name::Typed("C")),
    (0x02, Code::KeyD, Name::Typed("D")),
    (0x0e, Code::KeyE, Name::Typed("E")),
    (0x03, Code::KeyF, Name::Typed("F")),
    (0x05, Code::KeyG, Name::Typed("G")),
    (0x04, Code::KeyH, Name::Typed("H")),
    (0x22, Code::KeyI, Name::Typed("I")),
    (0x26, Code::KeyJ, Name::Typed("J")),
    (0x28, Code::KeyK, Name::Typed("K")),
    (0x25, Code::KeyL, Name::Typed("L")),
    (0x2e, Code::KeyM, Name::Typed("M")),
    (0x2d, Code::KeyN, Name::Typed("N")),
    (0x1f, Code::KeyO, Name::Typed("O")),
    (0x23, Code::KeyP, Name::Typed("P")),
    (0x0c, Code::KeyQ, Name::Typed("Q")),
    (0x0f, Code::KeyR, Name::Typed("R")),
    (0x01, Code::KeyS, Name::Typed("S")),
    (0x11, Code::KeyT, Name::Typed("T")),
    (0x20, Code::KeyU, Name::Typed("U")),
    (0x09, Code::KeyV, Name::Typed("V")),
    (0x0d, Code::KeyW, Name::Typed("W")),
    (0x07, Code::KeyX, Name::Typed("X")),
    (0x10, Code::KeyY, Name::Typed("Y")),
    (0x06, Code::KeyZ, Name::Typed("Z")),
    (0x1d, Code::Digit0, Name::Typed("0")),
    (0x12, Code::Digit1, Name::Typed("1")),
    (0x13, Code::Digit2, Name::Typed("2")),
    (0x14, Code::Digit3, Name::Typed("3")),
    (0x15, Code::Digit4, Name::Typed("4")),
    (0x17, Code::Digit5, Name::Typed("5")),
    (0x16, Code::Digit6, Name::Typed("6")),
    (0x1a, Code::Digit7, Name::Typed("7")),
    (0x1c, Code::Digit8, Name::Typed("8")),
    (0x19, Code::Digit9, Name::Typed("9")),
    (0x1b, Code::Minus, Name::Typed("-")),
    (0x18, Code::Equal, Name::Typed("=")),
    (0x21, Code::BracketLeft, Name::Typed("[")),
    (0x1e, Code::BracketRight, Name::Typed("]")),
    (0x2a, Code::Backslash, Name::Typed("\\")),
    (0x29, Code::Semicolon, Name::Typed(";")),
    (0x27, Code::Quote, Name::Typed("'")),
    (0x32, Code::Backquote, Name::Typed("`")),
    (0x2b, Code::Comma, Name::Typed(",")),
    (0x2f, Code::Period, Name::Typed(".")),
    (0x2c, Code::Slash, Name::Typed("/")),
    (0x31, Code::Space, Name::Space),
    (0x24, Code::Enter, Name::Fixed("↩")),
    (0x30, Code::Tab, Name::Fixed("⇥")),
    (0x33, Code::Backspace, Name::Fixed("⌫")),
    (0x75, Code::Delete, Name::Fixed("⌦")),
    (0x35, Code::Escape, Name::Fixed("Esc")),
    (0x7b, Code::ArrowLeft, Name::Fixed("←")),
    (0x7c, Code::ArrowRight, Name::Fixed("→")),
    (0x7d, Code::ArrowDown, Name::Fixed("↓")),
    (0x7e, Code::ArrowUp, Name::Fixed("↑")),
    (0x73, Code::Home, Name::Fixed("↖")),
    (0x77, Code::End, Name::Fixed("↘")),
    (0x74, Code::PageUp, Name::Fixed("⇞")),
    (0x79, Code::PageDown, Name::Fixed("⇟")),
    (0x7a, Code::F1, Name::Fixed("F1")),
    (0x78, Code::F2, Name::Fixed("F2")),
    (0x63, Code::F3, Name::Fixed("F3")),
    (0x76, Code::F4, Name::Fixed("F4")),
    (0x60, Code::F5, Name::Fixed("F5")),
    (0x61, Code::F6, Name::Fixed("F6")),
    (0x62, Code::F7, Name::Fixed("F7")),
    (0x64, Code::F8, Name::Fixed("F8")),
    (0x65, Code::F9, Name::Fixed("F9")),
    (0x6d, Code::F10, Name::Fixed("F10")),
    (0x67, Code::F11, Name::Fixed("F11")),
    (0x6f, Code::F12, Name::Fixed("F12")),
    (0x69, Code::F13, Name::Fixed("F13")),
    (0x6b, Code::F14, Name::Fixed("F14")),
    (0x71, Code::F15, Name::Fixed("F15")),
    (0x6a, Code::F16, Name::Fixed("F16")),
    (0x40, Code::F17, Name::Fixed("F17")),
    (0x4f, Code::F18, Name::Fixed("F18")),
    (0x50, Code::F19, Name::Fixed("F19")),
    (0x52, Code::Numpad0, Name::Fixed("Num 0")),
    (0x53, Code::Numpad1, Name::Fixed("Num 1")),
    (0x54, Code::Numpad2, Name::Fixed("Num 2")),
    (0x55, Code::Numpad3, Name::Fixed("Num 3")),
    (0x56, Code::Numpad4, Name::Fixed("Num 4")),
    (0x57, Code::Numpad5, Name::Fixed("Num 5")),
    (0x58, Code::Numpad6, Name::Fixed("Num 6")),
    (0x59, Code::Numpad7, Name::Fixed("Num 7")),
    (0x5b, Code::Numpad8, Name::Fixed("Num 8")),
    (0x5c, Code::Numpad9, Name::Fixed("Num 9")),
    (0x43, Code::NumpadMultiply, Name::Fixed("Num *")),
    (0x45, Code::NumpadAdd, Name::Fixed("Num +")),
    (0x4e, Code::NumpadSubtract, Name::Fixed("Num -")),
    (0x4b, Code::NumpadDivide, Name::Fixed("Num /")),
    (0x51, Code::NumpadEqual, Name::Fixed("Num =")),
    (0x4c, Code::NumpadEnter, Name::Fixed("Num ↩")),
];

impl Combo {
    /// The key at `code` with `held`. `None` for a key no shortcut can have,
    /// such as the one left of Y on a German keyboard, which macOS knows and
    /// `global-hotkey` does not.
    pub fn new(held: Held, code: KeyCode) -> Option<Self> {
        let (_, key, _) = KEYS.iter().find(|(place, ..)| *place == code)?;
        let modifiers = [
            (held.control, Modifiers::CONTROL),
            (held.option, Modifiers::ALT),
            (held.shift, Modifiers::SHIFT),
            (held.command, Modifiers::SUPER),
        ]
        .into_iter()
        .filter(|(is_held, _)| *is_held)
        .fold(Modifiers::empty(), |all, (_, one)| all | one);
        Some(Self(HotKey::new(Some(modifiers), *key)))
    }

    /// Reads a shortcut from the settings file. `None` when nothing could
    /// register it.
    pub fn from_setting(text: &str) -> Option<Self> {
        parse_combo(text).ok().map(Self)
    }

    /// The text for the settings file, in the spelling of the shortcuts that
    /// FerrisPass came with, which older versions compare as text.
    pub fn to_setting(self) -> String {
        let held = self.held();
        let mut text = String::new();
        for (is_held, name) in [
            (held.control, "ctrl+"),
            (held.option, "alt+"),
            (held.shift, "shift+"),
            (held.command, "super+"),
        ] {
            if is_held {
                text.push_str(name);
            }
        }
        text + &self.0.key.to_string()
    }

    /// The place of its key.
    #[cfg(test)]
    pub(crate) fn code(self) -> Option<KeyCode> {
        self.row().map(|(code, ..)| *code)
    }

    /// The number its presses carry.
    pub fn id(self) -> u32 {
        self.0.id()
    }

    pub fn held(self) -> Held {
        Held {
            control: self.0.mods.contains(Modifiers::CONTROL),
            option: self.0.mods.contains(Modifiers::ALT),
            shift: self.0.mods.contains(Modifiers::SHIFT),
            command: self.0.mods.contains(Modifiers::SUPER),
        }
    }

    /// One text for each keycap, in the order macOS writes them.
    pub fn keys(self) -> Vec<SharedString> {
        let held = self.held();
        [
            (held.control, "⌃"),
            (held.option, "⌥"),
            (held.shift, "⇧"),
            (held.command, "⌘"),
        ]
        .into_iter()
        .filter(|(is_held, _)| *is_held)
        .map(|(_, glyph)| glyph.into())
        .chain([self.key_name()])
        .collect()
    }

    /// The shortcut in a sentence, such as "⌃⌥⌘P".
    pub fn text(self) -> SharedString {
        self.keys().concat().into()
    }

    /// The names of the keys to hold, in the order macOS writes them.
    pub fn held_names(self) -> Vec<String> {
        let held = self.held();
        [
            (held.control, "Control".into()),
            (held.option, "Option".into()),
            (held.shift, shift_key()),
            (held.command, "Command".into()),
        ]
        .into_iter()
        .filter(|(is_held, _)| *is_held)
        .map(|(_, name)| name.to_string())
        .collect()
    }

    /// The shortcut as VoiceOver reads it, such as "Control Option Command P".
    pub fn spoken(self) -> SharedString {
        let mut words = self.held_names();
        words.push(self.key_name().to_string());
        words.join(" ").into()
    }

    fn row(self) -> Option<&'static (KeyCode, Code, Name)> {
        KEYS.iter().find(|(_, key, _)| *key == self.0.key)
    }

    /// The name of the last key, such as "P" or "Space".
    pub fn key_name(self) -> SharedString {
        let Some((code, _, name)) = self.row() else {
            // Only a file somebody edited has such a key.
            return self.0.key.to_string().into();
        };
        match name {
            Name::Space => tr!("app_settings.shortcut.space"),
            Name::Fixed(name) => (*name).into(),
            Name::Typed(us) => character(*code, Held::default())
                .map_or_else(|| (*us).into(), |typed| capital(&typed).into()),
        }
    }

    /// The letter that decides what the shortcut does in other apps, which go
    /// by letters and not by places. With ⌘ some layouts type others.
    fn letter(self) -> Option<char> {
        let (code, _, name) = self.row()?;
        let Name::Typed(us) = name else { return None };
        let command = Held {
            command: true,
            ..Held::default()
        };
        character(*code, command)
            .unwrap_or_else(|| (*us).to_string())
            .chars()
            .next()
            .map(|letter| letter.to_ascii_uppercase())
    }

    fn with(self, modifier: Modifier) -> Self {
        let held = modifier.added_to(self.held());
        self.row()
            .and_then(|(code, ..)| Self::new(held, *code))
            .unwrap_or(self)
    }
}

/// What the key types, if it can be seen.
fn character(code: KeyCode, held: Held) -> Option<String> {
    keyboard::typed(code, held).filter(|text| {
        text.chars()
            .all(|c| !c.is_whitespace() && !c.is_control() && c != '\u{a0}')
    })
}

/// The name of a key is a capital, except where the capital is another text,
/// as with ß.
fn capital(typed: &str) -> String {
    let capital = typed.to_uppercase();
    if capital.chars().count() == typed.chars().count() {
        capital
    } else {
        typed.to_string()
    }
}

/// Why FerrisPass does not take a shortcut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// macOS has no way to register this key.
    NoSuchKey,
    /// Only ⇧ or nothing at all is held. `one_is_enough` for F1 to F19.
    TooFew { one_is_enough: bool },
    /// ⌘C: it copies in every app.
    Copies,
    /// Most apps do the same thing with it.
    ManyApps,
    /// It types this character.
    Types(String),
    /// FerrisPass uses it in its own window.
    InFerrisPass,
    /// The other shortcut of FerrisPass is the same.
    Other,
    /// macOS uses it.
    MacOs,
    /// Nothing speaks against it, and macOS did not register it.
    NotRegistered,
}

/// Whether `combo` can be a shortcut. `other` is the second shortcut of
/// FerrisPass, if it has one.
pub fn check(combo: Combo, other: Option<Combo>) -> Result<(), Refusal> {
    if other.is_some_and(|other| other.id() == combo.id()) {
        return Err(Refusal::Other);
    }
    let taken = combo.row().is_some_and(|(code, ..)| {
        keyboard::system_shortcuts()
            .iter()
            .any(|system| system.code == *code && system.held == combo.held())
    });
    if taken {
        return Err(Refusal::MacOs);
    }
    check_shape(combo)
}

/// What the keys themselves say, whatever else uses them.
fn check_shape(combo: Combo) -> Result<(), Refusal> {
    let Some((code, key, _)) = combo.row() else {
        return Err(Refusal::NoSuchKey);
    };
    let held = combo.held();
    let count = Modifier::ALL
        .iter()
        .filter(|modifier| modifier.is_held(held))
        .count();
    let one_is_enough = is_function_key(*key);
    if count == 0 {
        return Err(Refusal::TooFew { one_is_enough });
    }
    if one_is_enough {
        return Ok(());
    }
    if count == 1 && held.option {
        return Err(character(*code, held).map_or(Refusal::ManyApps, Refusal::Types));
    }
    let letter = combo.letter();
    if count == 1 && !held.shift {
        let copies = held.command && letter == Some('C');
        return Err(if copies {
            Refusal::Copies
        } else {
            Refusal::ManyApps
        });
    }
    let used = |letters: &str| letter.is_some_and(|letter| letters.contains(letter));
    let many_apps = if count == 1 {
        held.command && used("ZSNTVWQ")
    } else if held.shift || count == 3 {
        false
    } else if held.command && held.option {
        used("HWMV")
    } else if held.command && held.control {
        used("QF") || *key == Code::Space
    } else {
        false
    };
    if many_apps {
        return Err(Refusal::ManyApps);
    }
    Ok(())
}

fn is_function_key(key: Code) -> bool {
    use Code::*;
    matches!(
        key,
        F1 | F2
            | F3
            | F4
            | F5
            | F6
            | F7
            | F8
            | F9
            | F10
            | F11
            | F12
            | F13
            | F14
            | F15
            | F16
            | F17
            | F18
            | F19
    )
}

/// The keys that make a refused shortcut a good one when they are held too.
/// Each of them alone is enough, and none is named that leads to the next
/// refusal: ⌥ does not help ⌘V, since ⌥⌘V is used as well.
pub fn what_helps(combo: Combo) -> Vec<Modifier> {
    let held = combo.held();
    Modifier::ALL
        .into_iter()
        .filter(|modifier| !modifier.is_held(held))
        .filter(|modifier| check_shape(combo.with(*modifier)).is_ok())
        .collect()
}

#[cfg(test)]
pub(crate) use tests::combo;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Language, shown_in};
    use crate::platform::keyboard::SystemShortcut;
    use crate::platform::keyboard::fake::{self, Layout};

    /// Reads "⇧⌘K" by the names of a US keyboard.
    pub(crate) fn combo(text: &str) -> Combo {
        let mut held = Held::default();
        let mut rest = text;
        while let Some(first) = rest.chars().next() {
            match first {
                '⌃' => held.control = true,
                '⌥' => held.option = true,
                '⇧' => held.shift = true,
                '⌘' => held.command = true,
                _ => break,
            }
            rest = &rest[first.len_utf8()..];
        }
        let (code, ..) = KEYS
            .iter()
            .find(|(_, _, name)| match name {
                Name::Typed(name) | Name::Fixed(name) => *name == rest,
                Name::Space => rest == "Space",
            })
            .unwrap_or_else(|| panic!("no key called {rest}"));
        Combo::new(held, *code).expect("a key of the table")
    }

    fn refused(text: &str) -> Option<Refusal> {
        check(combo(text), None).err()
    }

    #[test]
    fn two_modifiers_or_shift_with_one_are_enough() {
        fake::reset();
        for text in [
            "⌃⌥⌘P",
            "⌥⌘K",
            "⌃⌘K",
            "⌃⌥K",
            "⇧⌘K",
            "⌃⇧K",
            "⇧⌘Space",
            "⌃⌥Space",
            "⌘F5",
            "⌥F5",
            "⌃F1",
            "⌥⇧⌘V",
            "⌃⌥⌘Q",
            "⌃⇧Q",
            "⌥⌘←",
        ] {
            assert_eq!(refused(text), None, "{text}");
        }
    }

    #[test]
    fn a_shortcut_that_other_apps_need_is_refused() {
        fake::reset();
        assert_eq!(refused("⌘C"), Some(Refusal::Copies));
        for text in [
            "⌘K",
            "⌘1",
            "⌘Space",
            "⌃A",
            "⌃Space",
            "⇧⌘Z",
            "⇧⌘S",
            "⇧⌘N",
            "⇧⌘T",
            "⇧⌘V",
            "⇧⌘W",
            "⇧⌘Q",
            "⌥⌘H",
            "⌥⌘W",
            "⌥⌘M",
            "⌥⌘V",
            "⌃⌘Q",
            "⌃⌘F",
            "⌃⌘Space",
            "⌥←",
            "⌥Space",
        ] {
            assert_eq!(refused(text), Some(Refusal::ManyApps), "{text}");
        }
    }

    #[test]
    fn a_shortcut_without_the_big_three_is_refused() {
        fake::reset();
        for (text, one_is_enough) in [
            ("K", false),
            ("⇧K", false),
            ("Space", false),
            ("F5", true),
            ("⇧F5", true),
        ] {
            assert_eq!(
                refused(text),
                Some(Refusal::TooFew { one_is_enough }),
                "{text}"
            );
        }
    }

    /// The same two keys, asked on two keyboards: the refusal names what the
    /// person would no longer be able to type.
    #[test]
    fn option_with_a_key_names_what_the_layout_types() {
        fake::reset();
        assert_eq!(refused("⌥V"), Some(Refusal::Types("√".into())));
        assert_eq!(refused("⌥L"), Some(Refusal::Types("·".into())));
        fake::use_layout(Layout::German);
        assert_eq!(refused("⌥L"), Some(Refusal::Types("@".into())));
        assert_eq!(refused("⌥⇧L"), Some(Refusal::Types("@".into())));
        assert_eq!(refused("⌥E"), Some(Refusal::Types("€".into())));
        assert_eq!(refused("⌥⌘L"), None, "with ⌘ it types nothing");
        // Without a layout it is still no good idea.
        fake::use_layout(Layout::Unreadable);
        assert_eq!(refused("⌥L"), Some(Refusal::ManyApps));
        fake::reset();
    }

    /// Other apps go by the letter. The key that types Z is another one in
    /// Germany.
    #[test]
    fn the_list_goes_by_the_letter_and_not_by_the_place() {
        fake::reset();
        assert_eq!(refused("⇧⌘Z"), Some(Refusal::ManyApps));
        assert_eq!(refused("⇧⌘Y"), None);
        fake::use_layout(Layout::German);
        assert_eq!(refused("⇧⌘Z"), None, "this key types y");
        assert_eq!(refused("⇧⌘Y"), Some(Refusal::ManyApps), "this key types z");
        fake::use_layout(Layout::Unreadable);
        assert_eq!(refused("⇧⌘Z"), Some(Refusal::ManyApps));
        fake::reset();
    }

    #[test]
    fn what_is_taken_is_refused_before_anything_else() {
        fake::reset();
        let other = combo("⌃⌥⌘V");
        assert_eq!(check(other, Some(other)), Err(Refusal::Other));
        assert_eq!(check(combo("⌃⌥⌘P"), Some(other)), Ok(()));
        // An old file can have a shortcut that would be refused today.
        assert_eq!(check(combo("⌥⇧V"), Some(combo("⌥⇧V"))), Err(Refusal::Other));

        fake::take_for_macos(vec![SystemShortcut {
            code: 0x31,
            held: Held {
                command: true,
                option: true,
                ..Held::default()
            },
        }]);
        assert_eq!(refused("⌥⌘Space"), Some(Refusal::MacOs));
        assert_eq!(refused("⌃⌥⌘Space"), None);
        fake::reset();
    }

    /// Whoever follows the advice gets a shortcut that is taken, unless macOS
    /// or FerrisPass itself has it.
    #[test]
    fn the_advice_never_leads_to_the_next_refusal() {
        for layout in [Layout::Us, Layout::German, Layout::Unreadable] {
            fake::reset();
            fake::use_layout(layout);
            for (code, ..) in KEYS {
                for bits in 0..16u8 {
                    let held = Held {
                        control: bits & 1 != 0,
                        option: bits & 2 != 0,
                        shift: bits & 4 != 0,
                        command: bits & 8 != 0,
                    };
                    let combo = Combo::new(held, *code).unwrap();
                    let helps = what_helps(combo);
                    for modifier in &helps {
                        assert_eq!(check(combo.with(*modifier), None), Ok(()), "{combo:?}");
                    }
                    match check(combo, None) {
                        Ok(()) | Err(Refusal::TooFew { .. }) => {}
                        Err(refusal) => {
                            assert!(
                                !helps.is_empty(),
                                "{refusal:?} without a way out: {combo:?}"
                            );
                        }
                    }
                }
            }
        }
        fake::reset();
        assert_eq!(
            what_helps(combo("⌘C")),
            [Modifier::Option, Modifier::Control]
        );
        assert_eq!(what_helps(combo("⌘V")), [Modifier::Control]);
        assert_eq!(what_helps(combo("⌘Q")), [Modifier::Option]);
        assert_eq!(what_helps(combo("⌥V")), [Modifier::Control]);
    }

    /// Every key goes through the settings file and back, and each place and
    /// each name stands for one key.
    #[test]
    fn every_key_survives_the_settings_file() {
        fake::reset();
        for (at, (code, key, _)) in KEYS.iter().enumerate() {
            assert!(
                KEYS[..at]
                    .iter()
                    .all(|(other, name, _)| other != code && name != key),
                "{key:?} is in the table twice"
            );
            for bits in 0..16u8 {
                let held = Held {
                    control: bits & 1 != 0,
                    option: bits & 2 != 0,
                    shift: bits & 4 != 0,
                    command: bits & 8 != 0,
                };
                let combo = Combo::new(held, *code).unwrap();
                assert_eq!(combo.held(), held);
                let read = Combo::from_setting(&combo.to_setting());
                assert_eq!(read, Some(combo), "{}", combo.to_setting());
                assert_eq!(read.unwrap().id(), combo.id());
            }
        }
        assert_eq!(Combo::new(Held::default(), 0x0a), None);
        assert_eq!(Combo::from_setting("not a shortcut"), None);
    }

    /// The spelling is the one of the shortcuts the old settings offer.
    #[test]
    fn the_shortcuts_ferrispass_came_with_are_written_as_before() {
        for text in [
            QUICK_ACCESS_DEFAULT,
            AUTO_TYPE_DEFAULT,
            "alt+shift+KeyV",
            "ctrl+shift+KeyV",
        ] {
            assert_eq!(Combo::from_setting(text).unwrap().to_setting(), text);
        }
    }

    #[test]
    fn the_name_of_a_key_comes_from_the_layout() {
        fake::reset();
        let z = combo("⌃⌥⌘Z");
        let minus = combo("⌃⌥⌘-");
        assert_eq!(z.text(), "⌃⌥⌘Z");
        assert_eq!(z.spoken(), "Control Option Command Z");
        assert_eq!(minus.text(), "⌃⌥⌘-");
        fake::use_layout(Layout::German);
        assert_eq!(z.text(), "⌃⌥⌘Y");
        assert_eq!(minus.text(), "⌃⌥⌘ß");
        fake::use_layout(Layout::Unreadable);
        assert_eq!(z.text(), "⌃⌥⌘Z");
        fake::reset();
        let with_shift = combo("⌥⇧⌘K");
        assert_eq!(with_shift.keys(), ["⌥", "⇧", "⌘", "K"]);
        assert_eq!(with_shift.spoken(), "Option Shift Command K");
        shown_in::with(Language::German, || {
            assert_eq!(with_shift.spoken(), "Option Umschalt Command K");
            assert_eq!(combo("⇧⌘Space").text(), "⇧⌘Leertaste");
        });
        shown_in::with(Language::English, || {
            assert_eq!(combo("⇧⌘Space").text(), "⇧⌘Space");
        });
    }
}
