//! What a key on the keyboard types, which shortcuts macOS keeps for itself,
//! and which key was just pressed. The shortcut fields of the settings need
//! all three (`crate::app::shortcuts`): macOS registers a global shortcut for
//! a key by its place on the keyboard, while people know the key by what is
//! printed on it, and that depends on the layout they use.
//!
//! - [`typed`] asks Carbon's `UCKeyTranslate` with the data of the layout in
//!   use. The layout comes from `TISCopyCurrentKeyboardLayoutInputSource`, so
//!   under an input method (Japanese, Chinese) it is the layout below it.
//!   A dead key is asked a second time with Space, which gives its accent.
//! - [`system_shortcuts`] reads `CopySymbolicHotKeys`, the shortcuts in System
//!   Settings that are switched on. Its modifier keys are Carbon's bits, not
//!   the ones AppKit uses and the settings file of macOS stores. Measured on
//!   macOS 27.2, next to `com.apple.symbolichotkeys`: ⌘Space is `0x100` (stored
//!   as `0x100000`), ⇧⌘3 `0x300` (`0x120000`), ⌥⌘D `0x900` (`0x180000`) and
//!   ⌃↑ `0x21000` (`0x40000`). The `0x20000` there is 🌐, which comes with F1
//!   to F20 and the arrows whether or not it is held; 🌐Q is `0x20000` too.
//! - [`pressed`] reads the event AppKit is handing out. GPUI tells the
//!   character of a key and not its place.
//!
//! Nothing here selects, changes or registers anything, and nothing listens:
//! each function reads once when it is asked. The first two exist only as C
//! functions and are the reason this file allows `unsafe_code`. HIToolbox ends
//! the process when it is asked off the main thread, so each function answers
//! "nothing" there.

#![allow(unsafe_code)]

/// The number macOS gives a key by its place, the same on every layout.
pub type KeyCode = u16;

/// The modifier keys that make a shortcut.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Held {
    pub control: bool,
    pub option: bool,
    pub shift: bool,
    pub command: bool,
}

/// A shortcut macOS handles itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemShortcut {
    pub code: KeyCode,
    pub held: Held,
}

/// The key of the event that is being handled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pressed {
    pub code: KeyCode,
    /// GPUI drops ⇧ from a keystroke where it changes the character.
    pub held: Held,
    /// The key is held down and this is one more of the same.
    pub repeats: bool,
}

/// What the key at `code` types on the layout in use while `held` is held.
/// Control is left out: it types no characters. `None` when it types nothing
/// or the layout cannot be read.
pub fn typed(code: KeyCode, held: Held) -> Option<String> {
    system::typed(code, held).filter(|text| !text.is_empty())
}

/// The shortcuts of macOS that are switched on. Empty when it does not say.
pub fn system_shortcuts() -> Vec<SystemShortcut> {
    system::system_shortcuts()
}

/// An entry of `CopySymbolicHotKeys`, see the top of this file. `None` for one
/// with 🌐, such as 🌐Q or 🌐⌃F: without 🌐 those keys are free.
#[cfg(any(test, target_os = "macos"))]
fn decode(code: i64, modifiers: i64) -> Option<SystemShortcut> {
    // `cmdKey` to `controlKey`, and `kEventKeyModifierFnMask`.
    const COMMAND: i64 = 1 << 8;
    const SHIFT: i64 = 1 << 9;
    const OPTION: i64 = 1 << 11;
    const CONTROL: i64 = 1 << 12;
    const GLOBE: i64 = 1 << 17;

    let code = KeyCode::try_from(code).ok()?;
    // The letters, the digits and the number pad end below 0x60, with F17 to
    // F20 between them.
    let comes_with_globe = code >= 0x60 || matches!(code, 0x40 | 0x4f | 0x50 | 0x5a);
    if modifiers & GLOBE != 0 && !comes_with_globe {
        return None;
    }
    Some(SystemShortcut {
        code,
        held: Held {
            control: modifiers & CONTROL != 0,
            option: modifiers & OPTION != 0,
            shift: modifiers & SHIFT != 0,
            command: modifiers & COMMAND != 0,
        },
    })
}

/// The key AppKit reports right now, inside the handling of a key press.
pub fn pressed() -> Option<Pressed> {
    system::pressed()
}

#[cfg(all(target_os = "macos", not(test)))]
mod system {
    use std::ffi::c_void;

    use core_foundation::array::{CFArray, CFArrayRef};
    use core_foundation::base::{CFType, CFTypeRef, TCFType};
    use core_foundation::boolean::CFBoolean;
    use core_foundation::data::{CFData, CFDataRef};
    use core_foundation::dictionary::CFDictionary;
    use core_foundation::number::CFNumber;
    use core_foundation::string::{CFString, CFStringRef};
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSEventModifierFlags, NSEventType};

    use super::{Held, KeyCode, Pressed, SystemShortcut, decode};

    #[link(name = "Carbon", kind = "framework")]
    unsafe extern "C" {
        static kTISPropertyUnicodeKeyLayoutData: CFStringRef;
        fn TISCopyCurrentKeyboardLayoutInputSource() -> CFTypeRef;
        fn TISGetInputSourceProperty(source: CFTypeRef, key: CFStringRef) -> CFTypeRef;
        fn UCKeyTranslate(
            layout: *const c_void,
            code: u16,
            action: u16,
            modifiers: u32,
            keyboard_type: u32,
            options: u32,
            dead_key_state: *mut u32,
            room: usize,
            length: *mut usize,
            text: *mut u16,
        ) -> i32;
        fn LMGetKbdType() -> u8;
        fn CopySymbolicHotKeys(shortcuts: *mut CFArrayRef) -> i32;
    }

    const SPACE: KeyCode = 49;

    /// The `uchr` table of the layout in use.
    fn layout() -> Option<CFData> {
        // SAFETY: called on the main thread only (see `typed`), which is what
        // HIToolbox asks for. The function takes nothing and returns null or
        // an object this code owns, which the wrapper releases.
        let source = unsafe {
            let source = TISCopyCurrentKeyboardLayoutInputSource();
            if source.is_null() {
                return None;
            }
            CFType::wrap_under_create_rule(source)
        };
        // SAFETY: `source` is alive, the key is a constant of the framework.
        // The property is null or a `CFData` that belongs to the source, so
        // the wrapper takes a reference of its own.
        unsafe {
            let data =
                TISGetInputSourceProperty(source.as_CFTypeRef(), kTISPropertyUnicodeKeyLayoutData)
                    as CFDataRef;
            (!data.is_null()).then(|| CFData::wrap_under_get_rule(data))
        }
    }

    pub(super) fn typed(code: KeyCode, held: Held) -> Option<String> {
        MainThreadMarker::new()?;
        let layout = layout()?;
        let modifiers =
            u32::from(held.command) | u32::from(held.shift) << 1 | u32::from(held.option) << 3;
        let mut dead = 0u32;
        let text = translate(&layout, code, modifiers, &mut dead)?;
        if dead == 0 {
            return Some(text);
        }
        translate(&layout, SPACE, 0, &mut dead)
    }

    fn translate(layout: &CFData, code: KeyCode, modifiers: u32, dead: &mut u32) -> Option<String> {
        let mut text = [0u16; 8];
        let mut length = 0usize;
        // SAFETY: `layout` holds a whole `uchr` table and outlives the call.
        // The three out pointers are to live variables, and `room` is the
        // length of `text`. The action is `kUCKeyActionDown`, no options.
        let status = unsafe {
            UCKeyTranslate(
                layout.bytes().as_ptr().cast(),
                code,
                0,
                modifiers,
                u32::from(LMGetKbdType()),
                0,
                dead,
                text.len(),
                &mut length,
                text.as_mut_ptr(),
            )
        };
        (status == 0).then(|| String::from_utf16_lossy(text.get(..length).unwrap_or_default()))
    }

    pub(super) fn system_shortcuts() -> Vec<SystemShortcut> {
        if MainThreadMarker::new().is_none() {
            return Vec::new();
        }
        let mut list: CFArrayRef = std::ptr::null();
        // SAFETY: the function fills `list` with an array this code owns, or
        // leaves it null and returns an error. The wrapper releases it.
        let list: CFArray<CFDictionary<CFString, CFType>> = unsafe {
            if CopySymbolicHotKeys(&mut list) != 0 || list.is_null() {
                return Vec::new();
            }
            CFArray::wrap_under_create_rule(list)
        };
        list.iter().filter_map(|shortcut| read(&shortcut)).collect()
    }

    /// One entry of the list. The three names are `CFSTR` macros in
    /// `CarbonEvents.h`, so they are written out here.
    fn read(shortcut: &CFDictionary<CFString, CFType>) -> Option<SystemShortcut> {
        let number = |name: &'static str| {
            shortcut
                .find(CFString::from_static_string(name))
                .and_then(|value| value.downcast::<CFNumber>())
                .and_then(|value| value.to_i64())
        };
        let on = shortcut
            .find(CFString::from_static_string("kHISymbolicHotKeyEnabled"))
            .and_then(|value| value.downcast::<CFBoolean>())
            .is_some_and(bool::from);
        if !on {
            return None;
        }
        decode(
            number("kHISymbolicHotKeyCode")?,
            number("kHISymbolicHotKeyModifiers")?,
        )
    }

    pub(super) fn pressed() -> Option<Pressed> {
        let event = NSApplication::sharedApplication(MainThreadMarker::new()?).currentEvent()?;
        if event.r#type() != NSEventType::KeyDown {
            return None;
        }
        let flags = event.modifierFlags();
        Some(Pressed {
            code: event.keyCode(),
            held: Held {
                control: flags.contains(NSEventModifierFlags::Control),
                option: flags.contains(NSEventModifierFlags::Option),
                shift: flags.contains(NSEventModifierFlags::Shift),
                command: flags.contains(NSEventModifierFlags::Command),
            },
            repeats: event.isARepeat(),
        })
    }
}

#[cfg(all(not(target_os = "macos"), not(test)))]
mod system {
    use super::{Held, KeyCode, Pressed, SystemShortcut};

    pub(super) fn typed(_: KeyCode, _: Held) -> Option<String> {
        None
    }

    pub(super) fn system_shortcuts() -> Vec<SystemShortcut> {
        Vec::new()
    }

    pub(super) fn pressed() -> Option<Pressed> {
        None
    }
}

#[cfg(test)]
use fake as system;

/// The keyboard of a test: a layout, the shortcuts of macOS and the key that
/// is down. For each thread its own, and a US keyboard to begin with.
#[cfg(test)]
pub(crate) mod fake {
    use std::cell::{Cell, RefCell};

    use super::{Held, KeyCode, Pressed, SystemShortcut};

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(crate) enum Layout {
        #[default]
        Us,
        German,
        /// macOS does not say what the keys type.
        Unreadable,
    }

    thread_local! {
        static LAYOUT: Cell<Layout> = const { Cell::new(Layout::Us) };
        static SHORTCUTS: RefCell<Vec<SystemShortcut>> = const { RefCell::new(Vec::new()) };
        static PRESSED: Cell<Option<Pressed>> = const { Cell::new(None) };
    }

    pub(crate) fn reset() {
        use_layout(Layout::Us);
        take_for_macos(Vec::new());
        PRESSED.with(|pressed| pressed.set(None));
    }

    pub(crate) fn use_layout(layout: Layout) {
        LAYOUT.with(|now| now.set(layout));
    }

    pub(crate) fn take_for_macos(shortcuts: Vec<SystemShortcut>) {
        SHORTCUTS.with(|now| *now.borrow_mut() = shortcuts);
    }

    /// From here on this key is the one the event in hand is about.
    pub(crate) fn press(pressed: Pressed) {
        PRESSED.with(|now| now.set(Some(pressed)));
    }

    pub(super) fn system_shortcuts() -> Vec<SystemShortcut> {
        SHORTCUTS.with(|now| now.borrow().clone())
    }

    pub(super) fn pressed() -> Option<Pressed> {
        PRESSED.with(Cell::get)
    }

    /// Letters, digits and Space in the order of a US keyboard, with what
    /// Option types where a test asks for it.
    pub(super) fn typed(code: KeyCode, held: Held) -> Option<String> {
        let layout = LAYOUT.with(Cell::get);
        let us = match code {
            0x00 => 'a',
            0x01 => 's',
            0x02 => 'd',
            0x03 => 'f',
            0x04 => 'h',
            0x05 => 'g',
            0x06 => 'z',
            0x07 => 'x',
            0x08 => 'c',
            0x09 => 'v',
            0x0b => 'b',
            0x0c => 'q',
            0x0d => 'w',
            0x0e => 'e',
            0x0f => 'r',
            0x10 => 'y',
            0x11 => 't',
            0x12 => '1',
            0x13 => '2',
            0x1b => '-',
            0x1f => 'o',
            0x20 => 'u',
            0x22 => 'i',
            0x23 => 'p',
            0x25 => 'l',
            0x26 => 'j',
            0x28 => 'k',
            0x2d => 'n',
            0x2e => 'm',
            0x31 => ' ',
            _ => return None,
        };
        let plain = match layout {
            Layout::Us => us,
            Layout::German => match us {
                'z' => 'y',
                'y' => 'z',
                '-' => 'ß',
                other => other,
            },
            Layout::Unreadable => return None,
        };
        if held.option {
            return Some(
                match (layout, plain) {
                    (Layout::German, 'l') => "@",
                    (Layout::German, 'e') => "€",
                    (_, 'v') => "√",
                    (_, ' ') => "\u{a0}",
                    _ => "·",
                }
                .to_string(),
            );
        }
        Some(if held.shift {
            plain.to_uppercase().to_string()
        } else {
            plain.to_string()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Entries as macOS 27.2 gave them, all of them switched on.
    #[test]
    fn the_shortcuts_of_macos_are_read_with_carbons_bits() {
        let read = |code, modifiers| {
            decode(code, modifiers).map(|SystemShortcut { code, held }| {
                let held = [held.control, held.option, held.shift, held.command];
                let glyphs = ["⌃", "⌥", "⇧", "⌘"].into_iter().zip(held);
                let text: String = glyphs
                    .filter(|(_, on)| *on)
                    .map(|(glyph, _)| glyph)
                    .collect();
                (code, text)
            })
        };
        for (code, modifiers, held) in [
            (0x31, 0x100, "⌘"),    // ⌘Space, Spotlight
            (0x31, 0x900, "⌥⌘"),   // ⌥⌘Space
            (0x14, 0x300, "⇧⌘"),   // ⇧⌘3, a picture of the screen
            (0x14, 0x1300, "⌃⇧⌘"), // the same to the clipboard
            (0x31, 0x1100, "⌃⌘"),  // ⌃⌘Space, emoji
            (0x7e, 0x21000, "⌃"),  // ⌃↑, Mission Control
            (0x7b, 0x21200, "⌃⇧"), // ⌃⇧←
            (0x67, 0x20000, ""),   // F11, the desktop
        ] {
            assert_eq!(read(code, modifiers), Some((code as KeyCode, held.into())));
        }
        for (code, modifiers) in [
            (0x0c, 0x20000), // 🌐Q, a quick note
            (0x03, 0x20000), // 🌐F, full screen
            (0x03, 0x21000), // 🌐⌃F, the window fills the screen
            (0x00, 0x20200), // 🌐⇧A
        ] {
            assert_eq!(read(code, modifiers), None, "{code:#x} {modifiers:#x}");
        }
    }
}
