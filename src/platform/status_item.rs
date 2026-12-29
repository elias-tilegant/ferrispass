//! The menu bar item, its click target and its menu.
//!
//! There are exactly 7 unsafe sites. Three attributes declare an NSObject
//! subclass and its two action methods. One block initializes the object.
//! Two more blocks set the target and action on the button and on menu rows.
//! AppKit cannot check that a target answers its selector. The main thread
//! keeps the target with the item and both actions send plain data only.
//! The last block gives the button its accessibility value, which AppKit
//! takes as an object of any class. No window or pointer comes from GPUI.
//!
//! The item never has a title. What it says to assistive technology are a
//! name, which comes with the image, and a value. The module is given both
//! as text and knows nothing about vaults or the clipboard.

#![allow(unsafe_code)]

use crate::app::services::menubar::compose::TemplateImage;
use async_channel::Receiver;
use std::rc::Rc;
use std::time::SystemTime;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Click(SystemTime),
    MenuOpened(SystemTime),
    MenuChoice(u32),
    /// Follows the optional choice once AppKit has finished tracking.
    MenuClosed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuRow {
    /// Stable across changes to the rows while the menu is open.
    pub id: u32,
    pub label: String,
    pub key: Option<char>,
    /// A row that is not enabled is grey and cannot be picked.
    pub enabled: bool,
    /// Why the row is not enabled, for the pointer resting on it.
    pub hint: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Menu {
    /// Lines on top that say how things are. Nobody can pick them.
    pub status: Vec<String>,
    /// The commands. A separator stands above each group.
    pub groups: Vec<Vec<MenuRow>>,
}

/// Builds the menu at the moment it opens, so a text can hold a time. It
/// runs inside an AppKit callback and has to work from what it brought.
type BuildMenu = Rc<dyn Fn() -> Menu>;

pub fn install() -> Option<Receiver<Event>> {
    system::install()
}

/// `name` is what assistive technology calls the item.
pub fn set_image(image: &TemplateImage, name: &str) {
    system::set_image(image, name);
}

/// What assistive technology reads after the name when the item gets its
/// focus. AppKit announces no change of it.
pub fn set_value(value: Option<&str>) {
    system::set_value(value);
}

pub fn set_menu(build: impl Fn() -> Menu + 'static) {
    system::set_menu(Rc::new(build));
}

/// Takes the item off the menu bar and puts it back. macOS remembers it for
/// the name the item has, also after FerrisPass has quit, so whoever installs
/// the item says which it is.
pub fn set_visible(visible: bool) {
    system::set_visible(visible);
}

/// Only the display holding our button matters. A missing window or
/// screen gives us no reason to show a hint.
pub fn item_screen_has_a_notch() -> bool {
    system::item_screen_has_a_notch()
}

#[cfg(any(test, target_os = "macos"))]
mod notch {
    pub(super) fn has_cutout(safe_top: Option<f64>) -> bool {
        safe_top.is_some_and(|top| top > 0.0)
    }
}

#[cfg(all(target_os = "macos", not(test)))]
mod system {
    use super::*;
    use async_channel::Sender;
    use objc2::{
        AnyThread, MainThreadMarker, MainThreadOnly, define_class, msg_send,
        rc::Retained,
        runtime::{AnyObject, NSObject},
        sel,
    };
    use objc2_app_kit::{
        NSAccessibility, NSApplication, NSBitmapImageRep, NSEvent, NSEventMask,
        NSEventModifierFlags, NSEventType, NSImage, NSMenu, NSMenuItem, NSSquareStatusItemLength,
        NSStatusBar, NSStatusItem,
    };
    use objc2_foundation::{NSData, NSPoint, NSSize, NSString};
    use std::cell::{OnceCell, RefCell};
    use std::mem::ManuallyDrop;

    struct Installed {
        item: Retained<NSStatusItem>,
        target: Retained<ClickTarget>,
        events: Sender<Event>,
        menu: RefCell<BuildMenu>,
        // The popup runs a nested event loop. Keep actions on its rows
        // available, but ignore reentrant presses on the button.
        tracking: RefCell<()>,
    }

    thread_local! {
        // AppKit can retain the status item past Rust thread-local teardown.
        // Keep this one item and its action target for the process lifetime.
        static INSTALLED: OnceCell<ManuallyDrop<Installed>> = const { OnceCell::new() };
    }

    define_class!(
        // SAFETY: NSObject has no subclassing requirements. This main-thread
        // class has no ivars or destructor.
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "FerrisPassStatusClickTarget"]
        struct ClickTarget;

        impl ClickTarget {
            // SAFETY: NSControl actions take one object and return nothing.
            #[unsafe(method(clicked:))]
            fn clicked(&self, _sender: Option<&AnyObject>) {
                let Some(mtm) = MainThreadMarker::new() else { return };
                let pressed = NSApplication::sharedApplication(mtm).currentEvent();
                let menu = pressed.as_ref().is_some_and(|event| {
                    let control_click = event.r#type() == NSEventType::LeftMouseDown
                        && event.modifierFlags().contains(NSEventModifierFlags::Control);
                    event.r#type() == NSEventType::RightMouseDown || control_click
                });
                INSTALLED.with(|slot| {
                    let Some(installed) = slot.get() else { return };
                    let Ok(_tracking) = installed.tracking.try_borrow_mut() else { return };
                    // Capture the input before AppKit enters its menu loop.
                    let at = SystemTime::now();
                    if menu {
                        if installed.events.try_send(Event::MenuOpened(at)).is_ok() {
                            show_menu(installed);
                            release_button(pressed.as_deref());
                            let _ = installed.events.try_send(Event::MenuClosed);
                        }
                    } else {
                        let _ = installed.events.try_send(Event::Click(at));
                    }
                });
            }

            // SAFETY: NSMenuItem sends itself as the sole object argument.
            #[unsafe(method(chosen:))]
            fn chosen(&self, sender: Option<&AnyObject>) {
                let Some(row) = sender.and_then(|s| s.downcast_ref::<NSMenuItem>()) else { return };
                let Ok(id) = u32::try_from(row.tag()) else { return };
                INSTALLED.with(|slot| {
                    if let Some(installed) = slot.get() {
                        let _ = installed.events.try_send(Event::MenuChoice(id));
                    }
                });
            }
        }
    );

    impl ClickTarget {
        #[expect(
            clippy::question_mark,
            reason = "keep the main-thread guard explicit for the source test"
        )]
        fn new() -> Option<Retained<Self>> {
            let Some(mtm) = MainThreadMarker::new() else {
                return None;
            };
            let this = Self::alloc(mtm).set_ivars(());
            // SAFETY: On the main thread, NSObject's init takes the freshly
            // allocated subclass, no other arguments and returns the object.
            unsafe { msg_send![super(this), init] }
        }
    }

    #[expect(
        clippy::question_mark,
        reason = "keep the main-thread guard explicit for the source test"
    )]
    pub(super) fn install() -> Option<Receiver<Event>> {
        let Some(mtm) = MainThreadMarker::new() else {
            return None;
        };
        INSTALLED.with(|slot| {
            if slot.get().is_some() {
                return None;
            }
            let target = ClickTarget::new()?;
            let bar = NSStatusBar::systemStatusBar();
            let item = bar.statusItemWithLength(NSSquareStatusItemLength);
            let Some(button) = item.button(mtm) else {
                bar.removeStatusItem(&item);
                return None;
            };
            let (events, receiver) = async_channel::unbounded();
            let value = Installed {
                item,
                target,
                events,
                menu: RefCell::new(Rc::new(Menu::default)),
                tracking: RefCell::default(),
            };
            if let Err(unused) = slot.set(ManuallyDrop::new(value)) {
                let unused = ManuallyDrop::into_inner(unused);
                bar.removeStatusItem(&unused.item);
                return None;
            }
            let installed = slot.get()?;
            installed
                .item
                .setAutosaveName(Some(&NSString::from_str("FerrisPass")));
            button.setTitle(&NSString::from_str(""));
            // The panel can resign key on press. Start tracking a menu
            // then too, before a long hold can trigger a deferred hide.
            button.sendActionOn(NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown);
            // SAFETY: On the main thread the stored target lives with the
            // item and implements clicked: with the NSControl signature.
            unsafe {
                button.setTarget(Some(&installed.target));
                button.setAction(Some(sel!(clicked:)));
            }
            Some(receiver)
        })
    }

    /// The button tracks the mouse until its release, and the menu has taken
    /// that release. Without another one the button goes on waiting after
    /// the menu has closed, and AppKit handles no activation or unhide until
    /// the next click: the main window shows while macOS lists the app as
    /// hidden. So the release is queued again, for this process only, and
    /// first, so the button takes no other one from the queue. With
    /// no tracking left it does nothing: the button acts on press.
    fn release_button(pressed: Option<&NSEvent>) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let Some(pressed) = pressed else {
            return;
        };
        let release = if pressed.r#type() == NSEventType::RightMouseDown {
            NSEventType::RightMouseUp
        } else {
            NSEventType::LeftMouseUp
        };
        let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            release,
            pressed.locationInWindow(),
            pressed.modifierFlags(),
            pressed.timestamp(),
            pressed.windowNumber(),
            None,
            pressed.eventNumber(),
            1,
            0.0,
        );
        if let Some(event) = event {
            NSApplication::sharedApplication(mtm).postEvent_atStart(&event, true);
        }
    }

    fn show_menu(installed: &Installed) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let Some(button) = installed.item.button(mtm) else {
            return;
        };
        let menu = NSMenu::new(mtm);
        menu.setAutoenablesItems(false);
        // AppKit runs a nested event loop. Finish borrowing the slot before
        // entering it so a vault lock can configure the next menu.
        let build = installed.menu.borrow().clone();
        let Menu { status, groups } = build();
        for line in status {
            let entry = NSMenuItem::new(mtm);
            entry.setTitle(&NSString::from_str(&line));
            entry.setEnabled(false);
            menu.addItem(&entry);
        }
        for group in groups.iter().filter(|group| !group.is_empty()) {
            if menu.numberOfItems() > 0 {
                menu.addItem(&NSMenuItem::separatorItem(mtm));
            }
            for row in group {
                let entry = NSMenuItem::new(mtm);
                entry.setTitle(&NSString::from_str(&row.label));
                entry.setTag(row.id as isize);
                entry.setEnabled(row.enabled);
                if let Some(hint) = &row.hint {
                    entry.setToolTip(Some(&NSString::from_str(hint)));
                }
                if let Some(key) = row.key {
                    entry.setKeyEquivalent(&NSString::from_str(&key.to_string()));
                    entry.setKeyEquivalentModifierMask(NSEventModifierFlags::Command);
                }
                // SAFETY: On the main thread the stored target outlives this
                // menu and implements chosen: with the menu action signature.
                unsafe {
                    entry.setTarget(Some(&installed.target));
                    entry.setAction(Some(sel!(chosen:)));
                }
                menu.addItem(&entry);
            }
        }
        let bottom = if button.isFlipped() {
            button.bounds().size.height
        } else {
            0.0
        };
        menu.popUpMenuPositioningItem_atLocation_inView(
            None,
            NSPoint::new(0.0, bottom),
            Some(&button),
        );
    }

    pub(super) fn set_image(template: &TemplateImage, name: &str) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        INSTALLED.with(|slot| {
            let Some(button) = slot.get().and_then(|i| i.item.button(mtm)) else {
                return;
            };
            let size = NSSize::new(18.0, 18.0);
            let image = NSImage::initWithSize(NSImage::alloc(), size);
            for png in [&template.png_1x, &template.png_2x] {
                let Some(rep) = NSBitmapImageRep::imageRepWithData(&NSData::with_bytes(png)) else {
                    return;
                };
                rep.setSize(size);
                image.addRepresentation(&rep);
            }
            image.setTemplate(true);
            image.setAccessibilityDescription(Some(&NSString::from_str(name)));
            button.setImage(Some(&image));
        });
    }

    pub(super) fn set_value(value: Option<&str>) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        INSTALLED.with(|slot| {
            let Some(button) = slot.get().and_then(|i| i.item.button(mtm)) else {
                return;
            };
            let value = value.map(NSString::from_str);
            // SAFETY: The value may be an object of any class; the one asking
            // checks which it got. This one is a string or nothing, the
            // button retains it, and all of it is on the main thread.
            unsafe { button.setAccessibilityValue(value.as_deref().map(|text| text.as_ref())) };
        });
    }

    pub(super) fn set_menu(build: BuildMenu) {
        INSTALLED.with(|slot| {
            if let Some(installed) = slot.get() {
                *installed.menu.borrow_mut() = build;
            }
        });
    }

    pub(super) fn set_visible(visible: bool) {
        if MainThreadMarker::new().is_none() {
            return;
        }
        INSTALLED.with(|slot| {
            if let Some(installed) = slot.get() {
                installed.item.setVisible(visible);
            }
        });
    }

    pub(super) fn item_screen_has_a_notch() -> bool {
        let inset = INSTALLED.with(|slot| {
            let mtm = MainThreadMarker::new()?;
            let screen = slot.get()?.item.button(mtm)?.window()?.screen()?;
            Some(screen.safeAreaInsets().top)
        });
        notch::has_cutout(inset)
    }
}

#[cfg(all(not(target_os = "macos"), not(test)))]
mod system {
    use super::*;
    pub(super) fn install() -> Option<Receiver<Event>> {
        None
    }
    pub(super) fn set_image(_: &TemplateImage, _: &str) {}
    pub(super) fn set_value(_: Option<&str>) {}
    pub(super) fn set_menu(_: BuildMenu) {}
    pub(super) fn set_visible(_: bool) {}
    pub(super) fn item_screen_has_a_notch() -> bool {
        false
    }
}

#[cfg(test)]
use fake as system;

#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use crate::app::services::menubar::compose::{LEVELS, MenubarState, compose};
    use std::cell::RefCell;

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(crate) enum Step {
        Install,
        SetImage {
            locked: bool,
            fill: u8,
        },
        SetValue(Option<String>),
        /// With the menu as it would open right then.
        SetMenu(Menu),
        ShowMenu,
    }

    #[derive(Default)]
    struct State {
        enabled: bool,
        events: Option<async_channel::Sender<Event>>,
        configured: Option<BuildMenu>,
        shown: Option<Menu>,
        steps: Vec<Step>,
        labels: Vec<String>,
        misuse: bool,
        safe_top: Option<f64>,
        visibility_reads: usize,
        hidden: bool,
    }

    thread_local! {
        static STATE: RefCell<State> = RefCell::default();
    }

    pub(crate) fn set_item_screen_has_notch(has_notch: bool) {
        STATE.with_borrow_mut(|state| state.safe_top = Some(if has_notch { 32. } else { 0. }));
    }

    pub(crate) fn visibility_reads() -> usize {
        STATE.with_borrow(|state| state.visibility_reads)
    }

    pub(super) fn item_screen_has_a_notch() -> bool {
        STATE.with_borrow_mut(|state| {
            state.visibility_reads += 1;
            state.events.is_some() && notch::has_cutout(state.safe_top)
        })
    }

    pub(crate) fn reset() {
        STATE.set(State::default());
    }

    pub(crate) fn enable() {
        STATE.set(State {
            enabled: true,
            ..State::default()
        });
    }

    pub(super) fn install() -> Option<Receiver<Event>> {
        STATE.with_borrow_mut(|state| {
            if !state.enabled || state.events.is_some() {
                return None;
            }
            let (events, receiver) = async_channel::unbounded();
            state.events = Some(events);
            state.steps.push(Step::Install);
            Some(receiver)
        })
    }

    pub(super) fn set_image(image: &TemplateImage, label: &str) {
        STATE.with_borrow_mut(|state| {
            if state.events.is_none() {
                state.misuse = true;
                return;
            }
            let (locked, fill) = std::iter::once((true, 0))
                .chain((0..=LEVELS).map(|fill| (false, fill)))
                .find(|&(locked, fill)| {
                    let state = MenubarState {
                        locked,
                        fill,
                        ..Default::default()
                    };
                    image.rgba_2x == compose(state).rgba_2x
                })
                .expect("one of the composed images");
            state.steps.push(Step::SetImage { locked, fill });
            state.labels.push(label.into());
        });
    }

    pub(super) fn set_value(value: Option<&str>) {
        STATE.with_borrow_mut(|state| {
            if state.events.is_none() {
                state.misuse = true;
                return;
            }
            state.steps.push(Step::SetValue(value.map(Into::into)));
        });
    }

    pub(super) fn set_menu(build: BuildMenu) {
        let menu = build();
        STATE.with_borrow_mut(|state| {
            if state.events.is_none() {
                state.misuse = true;
                return;
            }
            state.configured = Some(build);
            state.steps.push(Step::SetMenu(menu));
        });
    }

    pub(super) fn set_visible(visible: bool) {
        STATE.with_borrow_mut(|state| {
            state.misuse |= state.events.is_none();
            state.hidden = !visible;
        });
    }

    /// Whether the item is on the menu bar.
    pub(crate) fn is_visible() -> bool {
        STATE.with_borrow(|state| state.events.is_some() && !state.hidden)
    }

    /// Hidden by an earlier run, which macOS remembers.
    pub(crate) fn hide_as_macos_remembers() {
        STATE.with_borrow_mut(|state| state.hidden = true);
    }

    pub(crate) fn click() {
        STATE.with_borrow(|state| {
            if state.shown.is_none()
                && !state.hidden
                && let Some(sender) = &state.events
            {
                let _ = sender.try_send(Event::Click(SystemTime::now()));
            }
        });
    }

    pub(crate) fn right_click() {
        right_click_at(SystemTime::now());
    }

    pub(crate) fn right_click_at(at: SystemTime) {
        STATE.with_borrow_mut(|state| {
            if state.shown.is_none()
                && let Some(sender) = &state.events
                && sender.try_send(Event::MenuOpened(at)).is_ok()
            {
                state.shown = Some(
                    state
                        .configured
                        .as_ref()
                        .map_or_else(Menu::default, |b| b()),
                );
                state.steps.push(Step::ShowMenu);
            }
        });
    }

    /// Picks a command by its place among the commands. A status line has no
    /// place, and a grey row does not answer.
    pub(crate) fn choose(index: usize) {
        STATE.with_borrow(|state| {
            if let Some(row) = state.shown.iter().flat_map(commands).nth(index)
                && row.enabled
                && let Some(sender) = &state.events
            {
                let _ = sender.try_send(Event::MenuChoice(row.id));
            }
        });
        dismiss_menu();
    }

    pub(crate) fn dismiss_menu() {
        STATE.with_borrow_mut(|state| {
            if state.shown.take().is_some()
                && let Some(sender) = &state.events
            {
                let _ = sender.try_send(Event::MenuClosed);
            }
        });
    }

    pub(crate) fn steps() -> Vec<Step> {
        STATE.with_borrow(|s| s.steps.clone())
    }
    pub(crate) fn labels() -> Vec<String> {
        STATE.with_borrow(|s| s.labels.clone())
    }
    pub(crate) fn misuse() -> bool {
        STATE.with_borrow(|s| s.misuse)
    }
    fn commands(menu: &Menu) -> impl Iterator<Item = &MenuRow> {
        menu.groups.iter().flatten()
    }
    /// The commands of the menu as it would open now.
    pub(crate) fn configured_menu() -> Vec<MenuRow> {
        let build = STATE.with_borrow(|s| s.configured.clone());
        build.map_or_else(Vec::new, |b| commands(&b()).cloned().collect())
    }
    /// The commands of the open menu.
    pub(crate) fn shown_menu() -> Option<Vec<MenuRow>> {
        STATE.with_borrow(|s| s.shown.as_ref().map(|m| commands(m).cloned().collect()))
    }
    /// The open menu with its status lines.
    pub(crate) fn open_menu() -> Option<Menu> {
        STATE.with_borrow(|s| s.shown.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::services::menubar::compose::{MenubarState, compose};
    use crate::ui::ds::components::probe;
    use std::path::Path;

    const SOURCE: &str = include_str!("status_item.rs");

    fn native() -> String {
        let code = probe::code_only(SOURCE);
        let mac = code
            .split_once("#[cfg(all(target_os = \"macos\", not(test)))]")
            .unwrap()
            .1;
        mac.split_once("#[cfg(all(not(target_os")
            .unwrap()
            .0
            .split_whitespace()
            .collect()
    }

    fn body<'a>(source: &'a str, name: &str) -> &'a str {
        let start = source
            .split_once(&format!("fn{name}("))
            .unwrap()
            .1
            .split_once('{')
            .unwrap()
            .1;
        let mut depth = 1;
        for (i, c) in start.char_indices() {
            match c {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => continue,
            }
            if depth == 0 {
                return &start[..i];
            }
        }
        panic!("no closing brace for {name}");
    }

    #[test]
    fn a_screen_without_a_notch_gives_no_hint() {
        fake::enable();
        fake::set_item_screen_has_notch(true);
        assert!(!item_screen_has_a_notch(), "no item");
        fake::enable();
        let _events = install().unwrap();
        assert!(!item_screen_has_a_notch(), "no screen");
        fake::set_item_screen_has_notch(false);
        assert!(!item_screen_has_a_notch());
        fake::set_item_screen_has_notch(true);
        assert!(item_screen_has_a_notch());
        assert_eq!(fake::visibility_reads(), 3);
        let code = native();
        let query = body(&code, "item_screen_has_a_notch");
        assert!(query.contains(".item.button(mtm)?.window()?.screen()?"));
        assert!(query.contains("screen.safeAreaInsets().top"));
        assert!(!query.contains("NSScreen::"));
    }

    #[test]
    fn status_item_has_exactly_the_declared_unsafe_sites() {
        let declared: usize = SOURCE
            .split_once("There are exactly ")
            .unwrap()
            .1
            .split_whitespace()
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let code = probe::code_only(SOURCE);
        let sites = code
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .filter(|word| *word == "unsafe")
            .count();
        assert_eq!(sites, declared);
        assert_eq!(native().matches("unsafe{").count(), 4);
    }

    #[test]
    fn status_item_checks_the_main_thread_before_every_unsafe_block() {
        let code = native();
        assert!(code.contains("#[thread_kind=MainThreadOnly]"));
        for name in ["new", "install", "show_menu", "set_value"] {
            let prefix = body(&code, name).split_once("unsafe{").unwrap().0;
            assert!(
                prefix.starts_with("letSome(mtm)=MainThreadMarker::new()else{return"),
                "{name}"
            );
        }
    }

    #[test]
    fn the_click_target_only_sends() {
        let code = native();
        let allowed = [
            "Some",
            "Ok",
            "MainThreadMarker::new",
            "NSApplication::sharedApplication",
            "currentEvent",
            "is_some_and",
            "r#type",
            "modifierFlags",
            "contains",
            "with",
            "get",
            "try_send",
            "try_borrow_mut",
            "is_ok",
            "show_menu",
            "release_button",
            "as_ref",
            "as_deref",
            "and_then",
            "downcast_ref::<NSMenuItem>",
            "u32::try_from",
            "tag",
            "SystemTime::now",
            "Event::MenuOpened",
            "Event::Click",
            "Event::MenuChoice",
        ];
        for name in ["clicked", "chosen"] {
            let callback = body(&code, name);
            for forbidden in ["gpui", "crate::", "settings", "!"] {
                assert!(!callback.contains(forbidden), "{callback}");
            }
            for (at, _) in callback.match_indices('(') {
                let call = callback[..at]
                    .rsplit(|c: char| !c.is_alphanumeric() && !"_:#<>".contains(c))
                    .next()
                    .unwrap();
                let call = call
                    .strip_prefix("let")
                    .or_else(|| call.strip_prefix("iflet"))
                    .unwrap_or(call);
                assert!(allowed.contains(&call), "unexpected call {call} in {name}");
            }
        }
    }

    /// The square item has room for an image alone, and the one title it is
    /// ever given is empty. Every other way to put text beside or in place of
    /// the image stays out of the module.
    #[test]
    fn the_item_never_has_a_title() {
        let code = native();
        assert_eq!(code.matches("button.setTitle(").count(), 1);
        assert!(body(&code, "install").contains(r#"button.setTitle(&NSString::from_str(""))"#));
        assert_eq!(code.matches("statusItemWithLength(").count(), 1);
        assert!(code.contains("statusItemWithLength(NSSquareStatusItemLength)"));
        // The other two titles are those of the menu's lines and rows.
        assert_eq!(
            code.matches(".setTitle(").count() - 1,
            body(&code, "show_menu").matches("entry.setTitle(").count()
        );
        for text in [
            "setAttributedTitle",
            "setAlternateTitle",
            "setLength",
            "setImagePosition",
            "setView",
            "setStringValue",
            "item.setTitle",
        ] {
            assert!(!code.contains(text), "{text}");
        }
    }

    /// AppKit posts nothing when a value is set, so VoiceOver reads the value
    /// with the focus and does not announce each second. That holds as long
    /// as nothing here posts a notification either.
    #[test]
    fn a_new_value_is_never_announced() {
        let code = native();
        assert_eq!(code.matches("setAccessibilityValue(").count(), 1);
        for call in ["PostNotification", "Announcement", "LiveRegion"] {
            assert!(!code.contains(call), "{call}");
        }
        // The name comes with the image and nowhere else.
        assert_eq!(code.matches("setAccessibilityDescription(").count(), 1);
        for call in ["setAccessibilityLabel(", "setAccessibilityTitle("] {
            assert!(!code.contains(call), "{call}");
        }
    }

    /// Status lines and grey rows cannot be picked, and the menu is built
    /// when it opens, from what the service left for it.
    #[test]
    fn the_menu_is_built_as_it_opens_and_its_lines_cannot_be_picked() {
        let code = native();
        let show = body(&code, "show_menu");
        assert!(show.contains("menu.setAutoenablesItems(false)"));
        assert!(
            show.contains(
                "letbuild=installed.menu.borrow().clone();letMenu{status,groups}=build();"
            )
        );
        let (lines, rows) = show.split_once("forgroupingroups").unwrap();
        assert!(lines.contains("entry.setEnabled(false)"));
        assert!(!lines.contains("setAction") && !lines.contains("setTag"));
        assert!(rows.contains("entry.setEnabled(row.enabled)"));
    }

    /// Only a Mac shows that the button stops waiting. This keeps the
    /// release matched to the press and in this process's own queue.
    #[test]
    fn the_button_gets_the_release_the_menu_took() {
        let code = native();
        let release = body(&code, "release_button");
        assert!(release.contains(
            "ifpressed.r#type()==NSEventType::RightMouseDown{NSEventType::RightMouseUp}else{NSEventType::LeftMouseUp}"
        ));
        assert!(release.contains("pressed.windowNumber()"));
        assert!(release.contains(".postEvent_atStart(&event,true)"));
        assert_eq!(code.matches("postEvent").count(), 1);
        assert!(!code.contains("CGEvent"));
    }

    #[test]
    fn the_menu_is_shown_only_from_the_click_target() {
        let code = native();
        let popup = "popUpMenuPositioningItem_atLocation_inView(";
        assert_eq!(code.matches(popup).count(), 1);
        assert!(body(&code, "show_menu").contains(popup));
        assert_eq!(code.matches("show_menu(").count(), 2);
        let click = body(&code, "clicked");
        // AppKit runs a nested event loop while tracking the menu. Both
        // kinds of click must take the same guard before sending anything.
        let guard = click
            .find("letOk(_tracking)=installed.tracking.try_borrow_mut()else{return")
            .expect("reject a second click while the menu tracks");
        assert!(guard < click.find("try_send(").unwrap());
        assert!(!body(&code, "chosen").contains("tracking"));
        assert!(click.contains("letat=SystemTime::now();ifmenu{ifinstalled.events.try_send(Event::MenuOpened(at)).is_ok(){show_menu(installed)"));
        assert!(
            click
                .contains("show_menu(installed);release_button(pressed.as_deref());let_=installed.events.try_send(Event::MenuClosed)")
        );
        assert!(click.contains("try_send(Event::Click(at))"));
        let mut files = Vec::new();
        probe::rust_files(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("src/app/services/menubar"),
            &mut files,
        );
        assert!(!files.is_empty());
        for path in files {
            let source = probe::code_only(&std::fs::read_to_string(&path).unwrap());
            for call in [
                popup,
                "show_menu(",
                "popUpStatusItemMenu(",
                "popUpContextMenu",
            ] {
                assert!(!source.contains(call), "{path:?}");
            }
        }
    }

    #[test]
    fn the_real_module_makes_the_calls_the_fake_stands_for() {
        let code = native();
        for call in [
            "statusItemWithLength(NSSquareStatusItemLength)",
            "setTemplate(true)",
            "setAutosaveName(",
            "sendActionOn(NSEventMask::LeftMouseDown|NSEventMask::RightMouseDown)",
            "setAccessibilityDescription(",
            "setImage(Some(&image))",
            "image.addRepresentation(",
            "popUpMenuPositioningItem_atLocation_inView(",
            "entry.setTag(row.idasisize)",
            "event.r#type()==NSEventType::RightMouseDown||control_click",
            "event.r#type()==NSEventType::LeftMouseDown&&event.modifierFlags().contains(NSEventModifierFlags::Control)",
            "row.tag()",
            "installed.item.setVisible(visible)",
        ] {
            assert!(code.contains(call), "missing {call}");
        }
        for receiver in ["button", "entry"] {
            for call in ["setTarget", "setAction"] {
                assert!(code.contains(&format!("{receiver}.{call}(")));
            }
        }
    }

    #[test]
    fn the_item_and_its_click_target_are_kept_together() {
        let code = native();
        assert!(
            code.contains(
                "structInstalled{item:Retained<NSStatusItem>,target:Retained<ClickTarget>,"
            )
        );
        assert_eq!(code.matches("thread_local!").count(), 1);
        assert!(code.contains("staticINSTALLED:OnceCell<ManuallyDrop<Installed>>"));
        assert_eq!(code.matches("Installed{").count(), 2);
        let install = body(&code, "install");
        assert_eq!(code.matches("ClickTarget::new(").count(), 1);
        assert!(install.contains("lettarget=ClickTarget::new()?;"));
        assert!(install.contains("letvalue=Installed{item,target,"));
        assert!(install.contains("slot.set(ManuallyDrop::new(value))"));
        assert!(install.contains("letunused=ManuallyDrop::into_inner(unused);"));
        assert!(install.contains("letinstalled=slot.get()?;"));
        assert!(body(&code, "clicked").contains("letSome(installed)=slot.get()"));
        for change in ["take()", "replace(", "drop(", "=None"] {
            assert!(!code.contains(change), "{change}");
        }
        assert_eq!(code.matches(".setTarget(").count(), 2);
        assert_eq!(
            code.matches(".setTarget(Some(&installed.target))").count(),
            2
        );
    }

    #[test]
    fn every_selector_is_a_method_of_the_click_target() {
        let code = native();
        let class = code
            .split_once("define_class!(")
            .unwrap()
            .1
            .split_once(");implClickTarget")
            .unwrap()
            .0;
        assert_eq!(code.matches("sel!(").count(), 2);
        assert_eq!(code.matches("setAction(").count(), 2);
        assert_eq!(code.matches("setAction(Some(sel!(").count(), 2);
        for selector in code.split("sel!(").skip(1) {
            let method = selector.split_once(')').unwrap().0;
            assert!(class.contains(&format!("#[unsafe(method({method}))]")));
        }
        assert!(code.contains("button.setAction(Some(sel!(clicked:)))"));
        assert!(code.contains("entry.setAction(Some(sel!(chosen:)))"));
    }

    fn installed() -> Receiver<Event> {
        fake::enable();
        install().unwrap()
    }

    fn row(id: u32) -> MenuRow {
        MenuRow {
            id,
            label: format!("Row {id}"),
            key: None,
            enabled: true,
            hint: None,
        }
    }

    fn set_rows(rows: Vec<MenuRow>) {
        set_menu(move || Menu {
            status: vec!["How things are".into()],
            groups: vec![rows.clone()],
        });
    }

    #[test]
    fn the_item_is_installed_once() {
        fake::reset();
        assert!(install().is_none());
        let events = installed();
        assert!(install().is_none());
        fake::click();
        assert!(matches!(events.try_recv(), Ok(Event::Click(_))));
        assert_eq!(fake::steps(), [fake::Step::Install]);
        assert!(!fake::misuse());
    }

    #[test]
    fn a_right_click_shows_the_rows_set_last_and_sends_no_click() {
        let events = installed();
        set_rows(vec![row(10)]);
        set_rows(vec![row(21)]);
        fake::right_click();
        assert!(matches!(events.try_recv(), Ok(Event::MenuOpened(_))));
        assert!(events.is_empty());
        assert_eq!(fake::shown_menu(), Some(vec![row(21)]));
        assert_eq!(fake::steps().last(), Some(&fake::Step::ShowMenu));
    }

    #[test]
    fn no_click_arrives_while_the_menu_is_open() {
        let events = installed();
        set_rows(vec![row(10)]);
        fake::right_click();
        assert!(matches!(events.try_recv(), Ok(Event::MenuOpened(_))));
        fake::click();
        fake::right_click();
        assert!(fake::shown_menu().is_some());
        fake::choose(1);
        assert!(fake::shown_menu().is_none());
        assert_eq!(events.try_recv(), Ok(Event::MenuClosed));
        assert!(events.is_empty());
        fake::right_click();
        fake::dismiss_menu();
        fake::click();
        assert!(matches!(events.try_recv(), Ok(Event::MenuOpened(_))));
        assert_eq!(events.try_recv(), Ok(Event::MenuClosed));
        assert!(matches!(events.try_recv(), Ok(Event::Click(_))));
    }

    #[test]
    fn a_choice_carries_the_id_of_the_row_that_was_shown() {
        let events = installed();
        set_rows(vec![row(71), row(85)]);
        fake::right_click();
        set_rows(vec![row(85)]);
        assert_eq!(fake::configured_menu(), [row(85)]);
        assert_eq!(fake::shown_menu(), Some(vec![row(71), row(85)]));
        fake::choose(0);
        assert!(matches!(events.try_recv(), Ok(Event::MenuOpened(_))));
        assert_eq!(events.try_recv(), Ok(Event::MenuChoice(71)));
        assert_eq!(events.try_recv(), Ok(Event::MenuClosed));
        assert!(fake::shown_menu().is_none());
        fake::choose(0);
        assert!(events.is_empty());
    }

    #[test]
    fn a_grey_row_does_not_answer() {
        let events = installed();
        set_rows(vec![
            MenuRow {
                enabled: false,
                ..row(10)
            },
            row(21),
        ]);
        fake::right_click();
        fake::choose(0);
        assert!(matches!(events.try_recv(), Ok(Event::MenuOpened(_))));
        assert_eq!(events.try_recv(), Ok(Event::MenuClosed));
        assert!(events.is_empty());
    }

    #[test]
    fn the_menu_is_built_when_it_opens_and_stands_still_while_open() {
        let _events = installed();
        let count = Rc::new(std::cell::Cell::new(0));
        let seen = count.clone();
        set_menu(move || Menu {
            status: vec![format!("{}", seen.get())],
            groups: Vec::new(),
        });
        count.set(7);
        fake::right_click();
        count.set(8);
        assert_eq!(fake::open_menu().unwrap().status, ["7"]);
        fake::dismiss_menu();
        fake::right_click();
        assert_eq!(fake::open_menu().unwrap().status, ["8"]);
    }

    #[test]
    fn setting_the_image_before_install_is_noted_as_misuse() {
        fake::enable();
        let image = compose(MenubarState {
            locked: true,
            ..Default::default()
        });
        set_image(image, "locked");
        assert!(fake::misuse());
        assert!(fake::labels().is_empty());
        fake::enable();
        set_rows(vec![row(12)]);
        assert!(fake::misuse());
        fake::enable();
        set_value(Some("7"));
        assert!(fake::misuse());
        assert!(fake::steps().is_empty());
        let _events = installed();
        set_image(image, "locked");
        assert_eq!(fake::labels(), ["locked"]);
        assert_eq!(
            fake::steps().last(),
            Some(&fake::Step::SetImage {
                locked: true,
                fill: 0
            })
        );
    }
}
