//! The title of the window an app has in front, and who has the keyboard.
//!
//! On macOS these come through the Accessibility API; on Windows from
//! `GetForegroundWindow` and `GetWindowTextW`.
//!
//! Auto-Type compares this title with the window associations of an entry.
//! The window list of CoreGraphics has titles too, but macOS fills them in
//! only for apps with the Screen Recording permission, which FerrisPass does
//! not have and does not ask for. The Accessibility API needs the permission
//! that typing needs anyway.
//!
//! The window list does tell without any permission which app has a window on
//! the screen. It is asked when an app gives no title, because some apps do
//! not describe their windows to the Accessibility API. An entry the user
//! chose may still be typed into those. Only an app without a window is
//! refused.
//!
//! Which window counts: the focused one, because the keystrokes go there. A
//! sheet or a popover belongs to a window and has no title of its own on
//! screen, so the window it belongs to counts. A dialog is a window. If it has
//! no title, there is no title: the title of another window of the app would
//! describe a place the keystrokes do not go to.
//!
//! Who has the keyboard is a question of its own. A panel can take it without
//! its app coming to the front, as Spotlight does, and the keystrokes then go
//! to the panel. `NSWorkspace` still names the app behind it. [`keyboard`]
//! asks the system.
//!
//! Every question goes to the other app, which answers when it gets to it.
//! [`BUDGET`] limits the wait, for a title and for the keyboard alike, so an
//! app that hangs costs FerrisPass half a second each time.
//!
//! No crate we depend on offers these functions, so the modules `ax` and
//! `window_list` below declare them themselves, and calling a foreign function
//! is `unsafe`. That is the whole reason this file allows `unsafe_code`. What
//! the functions hand over is wrapped at once in a type that releases it, and
//! every value is checked for its type before it is used as one.

#![allow(unsafe_code)]

#[cfg(target_os = "macos")]
use std::time::Duration;

/// The longest wait for all answers of an app together. Titles come within
/// 1 ms once an app has been asked before and within 40 ms the first time;
/// Safari was seen to take 395 ms while a page loads (docs/gpui-matrix.md,
/// "Reading browsers through the accessibility API").
#[cfg(target_os = "macos")]
const BUDGET: Duration = Duration::from_millis(500);

/// A longer title counts as none. A web page sets its title freely, and the
/// matcher goes through it once per association.
#[cfg(any(target_os = "macos", target_os = "windows"))]
const MAX_TITLE_UTF16: usize = 4096;

/// How far up to look for the window that a sheet or popover belongs to. A
/// popover hangs on a control, which can sit deep in its window.
#[cfg(target_os = "macos")]
const MAX_PARENTS: usize = 16;

/// The smallest window that counts as one, in points. Apps keep tiny helper
/// windows on the screen that nobody sees.
#[cfg(target_os = "macos")]
const MIN_WINDOW_SIZE: f64 = 50.0;

#[cfg(target_os = "macos")]
const FOCUSED_WINDOW: &str = "AXFocusedWindow";
#[cfg(target_os = "macos")]
const FOCUSED_APPLICATION: &str = "AXFocusedApplication";
#[cfg(target_os = "macos")]
const FOCUSED_CONTROL: &str = "AXFocusedUIElement";
#[cfg(target_os = "macos")]
const ROLE: &str = "AXRole";
#[cfg(target_os = "macos")]
const TITLE: &str = "AXTitle";
#[cfg(target_os = "macos")]
const PARENT: &str = "AXParent";

#[cfg(target_os = "macos")]
const ROLE_WINDOW: &str = "AXWindow";
#[cfg(target_os = "macos")]
const ROLE_APPLICATION: &str = "AXApplication";
/// The Finder's desktop, which it reports like a window.
#[cfg(target_os = "macos")]
const ROLE_DESKTOP: &str = "AXScrollArea";

/// What an app has in front, as far as it can be told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FrontWindow {
    /// A window with this title.
    Titled(String),
    /// A window without a title to go by: it has none, or the app does not
    /// describe it or did not answer in time, or FerrisPass may not ask.
    Untitled,
    /// No window to type into: the app has none on the screen, or the focus
    /// is on the Finder's desktop. Keystrokes there select and rename files.
    Missing,
}

/// What the foreground process is, for the platforms that read it.
#[cfg(target_os = "windows")]
#[derive(Clone, Debug)]
pub struct ForegroundProcess {
    pub pid: i32,
    pub path: std::path::PathBuf,
}

/// A question got no answer: there is no value, or it has an unexpected type,
/// or the app did not answer in time, or FerrisPass may not ask.
#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct NoAnswer;

/// An object of another app that can be asked for its attributes.
#[cfg(target_os = "macos")]
trait Element: Sized {
    fn text(&self, attribute: &'static str) -> Result<String, NoAnswer>;
    fn element(&self, attribute: &'static str) -> Result<Self, NoAnswer>;
    /// The id of the process it belongs to.
    fn process(&self) -> Result<i32, NoAnswer>;
}

/// The window that the app with this process id has in front.
#[cfg(target_os = "macos")]
pub fn of_app(pid: i32) -> FrontWindow {
    let deadline = std::time::Instant::now() + BUDGET;
    let seen = ax::AxElement::application(pid, deadline).and_then(|app| front_window(&app));
    seen.unwrap_or_else(|| any_window(pid, window_list::on_screen()))
}

#[cfg(target_os = "windows")]
pub fn of_app(pid: i32) -> FrontWindow {
    windows::of_app(pid)
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn of_app(_pid: i32) -> FrontWindow {
    FrontWindow::Untitled
}

/// The process that gets the keystrokes, or `None` if macOS does not say: that
/// process did not answer in time, or the screen is locked. Works on any
/// thread. The system is asked anew every time.
///
/// It is the process that the focused control belongs to. For a web view or an
/// open panel that can be a helper process of the app, see [`is_part_of`].
#[cfg(target_os = "macos")]
pub fn keyboard() -> Option<i32> {
    let system = ax::AxElement::system(std::time::Instant::now() + BUDGET)?;
    process_of(&system, FOCUSED_APPLICATION)
}

#[cfg(target_os = "windows")]
pub fn keyboard() -> Option<i32> {
    windows::keyboard()
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn keyboard() -> Option<i32> {
    None
}

/// `true` if `process` is the app, or if the app names it for its own focused
/// control. A panel of another app is unknown to it.
#[cfg(target_os = "macos")]
pub fn is_part_of(process: i32, app: i32) -> bool {
    shows_part_of(process, app, || {
        ax::AxElement::application(app, std::time::Instant::now() + BUDGET)
    })
}

#[cfg(target_os = "windows")]
pub fn is_part_of(process: i32, app: i32) -> bool {
    process == app
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn is_part_of(process: i32, app: i32) -> bool {
    process == app
}

/// The window in front and the process that owns it, on Windows.
#[cfg(target_os = "windows")]
pub fn foreground_process() -> Option<ForegroundProcess> {
    windows::foreground_process()
}

/// The executable path of another process, on Windows.
#[cfg(target_os = "windows")]
pub fn process_path(pid: i32) -> Option<std::path::PathBuf> {
    windows::process_path(pid)
}

#[cfg(target_os = "macos")]
fn shows_part_of<E: Element>(process: i32, pid: i32, app: impl FnOnce() -> Option<E>) -> bool {
    process == pid || app().and_then(|app| process_of(&app, FOCUSED_CONTROL)) == Some(process)
}

#[cfg(target_os = "macos")]
fn process_of<E: Element>(element: &E, attribute: &'static str) -> Option<i32> {
    element.element(attribute).and_then(|it| it.process()).ok()
}

/// One window on the screen.
#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug)]
struct WindowOnScreen {
    owner: i32,
    width: f64,
    height: f64,
}

/// Whether an app that names no window has one all the same. The window list
/// decides, not the app. Without a list the window gets the benefit of the
/// doubt.
#[cfg(target_os = "macos")]
fn any_window(pid: i32, on_screen: Option<Vec<WindowOnScreen>>) -> FrontWindow {
    let has_window = on_screen.is_none_or(|windows| {
        windows.iter().any(|window| {
            window.owner == pid
                && window.width >= MIN_WINDOW_SIZE
                && window.height >= MIN_WINDOW_SIZE
        })
    });
    if has_window {
        FrontWindow::Untitled
    } else {
        FrontWindow::Missing
    }
}

/// `None` if the app does not tell whether it has a window in front.
#[cfg(target_os = "macos")]
fn front_window<E: Element>(app: &E) -> Option<FrontWindow> {
    let mut element = app.element(FOCUSED_WINDOW).ok()?;
    let mut below = String::new();
    for _ in 0..=MAX_PARENTS {
        // One failed answer ends the search. Asking an app that hangs again
        // would only wait again.
        let role = element.text(ROLE).ok()?;
        match role.as_str() {
            ROLE_WINDOW => return Some(titled(element.text(TITLE))),
            ROLE_APPLICATION if below == ROLE_DESKTOP => return Some(FrontWindow::Missing),
            // The app names itself as its focused window when it hides the
            // real one from the Accessibility API, and for every app while
            // the screen is locked. Its title is the app's name, not the
            // title of a window.
            ROLE_APPLICATION => return None,
            _ => below = role,
        }
        element = element.element(PARENT).ok()?;
    }
    None
}

#[cfg(target_os = "macos")]
fn titled(title: Result<String, NoAnswer>) -> FrontWindow {
    match title {
        Ok(title) if title.trim().is_empty() => FrontWindow::Untitled,
        Ok(title) => FrontWindow::Titled(title),
        Err(_) => FrontWindow::Untitled,
    }
}

#[cfg(target_os = "macos")]
mod ax {
    use std::time::{Duration, Instant};

    use core_foundation::{
        base::{CFRange, CFType, CFTypeID, CFTypeRef, TCFType},
        string::{CFString, CFStringGetCharacters, CFStringRef},
    };

    use super::{Element, MAX_TITLE_UTF16, NoAnswer};

    const SUCCESS: i32 = 0;
    const NO_VALUE: i32 = -25212;
    /// Zero would mean "wait as long as the system default", 6 seconds.
    const SHORTEST_TIMEOUT: Duration = Duration::from_millis(1);

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        safe fn AXUIElementGetTypeID() -> CFTypeID;
        fn AXUIElementCreateApplication(pid: i32) -> CFTypeRef;
        safe fn AXUIElementCreateSystemWide() -> CFTypeRef;
        fn AXUIElementGetPid(element: CFTypeRef, pid: *mut i32) -> i32;
        fn AXUIElementSetMessagingTimeout(element: CFTypeRef, seconds: f32) -> i32;
        fn AXUIElementCopyAttributeValue(
            element: CFTypeRef,
            attribute: CFStringRef,
            value: *mut CFTypeRef,
        ) -> i32;
    }

    /// An `AXUIElement` and the time by which it has to have answered.
    pub(super) struct AxElement {
        element: CFType,
        deadline: Instant,
    }

    impl AxElement {
        pub(super) fn application(pid: i32, deadline: Instant) -> Option<Self> {
            // SAFETY: takes any number and returns null or a new reference.
            unsafe { Self::created(AXUIElementCreateApplication(pid), deadline) }
        }

        /// Stands for the whole system and knows which app has the keyboard.
        /// Its timeout is special: it becomes the default of this process. That
        /// is wanted, because macOS asks the app with the keyboard on its own
        /// and waits for as long as that default. Every other question here
        /// sets a timeout of its own.
        pub(super) fn system(deadline: Instant) -> Option<Self> {
            // SAFETY: returns null or a new reference.
            unsafe { Self::created(AXUIElementCreateSystemWide(), deadline) }
        }

        /// # Safety
        ///
        /// `raw` is null or a new reference to an AXUIElement that nobody else
        /// releases. `CFType` releases it when it is dropped.
        unsafe fn created(raw: CFTypeRef, deadline: Instant) -> Option<Self> {
            if raw.is_null() {
                return None;
            }
            // SAFETY: not null, and ours to release, as the caller promised.
            let element = unsafe { CFType::wrap_under_create_rule(raw) };
            Some(Self { element, deadline })
        }

        fn copy(&self, attribute: &'static str) -> Result<CFType, NoAnswer> {
            let timeout = time_left(self.deadline, Instant::now()).ok_or(NoAnswer)?;
            let name = CFString::from_static_string(attribute);
            let mut value: CFTypeRef = std::ptr::null();
            // SAFETY: `self.element` is an AXUIElement: it comes from `created`
            // above or passed the type check in `element` below. It and `name`
            // live until the calls return, and `value` is a valid place to
            // write one pointer to. What `has_answer` lets through is a new
            // reference, which is ours to release. `CFType` does that when it
            // is dropped.
            unsafe {
                let element = self.element.as_CFTypeRef();
                // The timeout belongs to this one element object, not to the
                // ones it returns, so it is set before every question.
                if AXUIElementSetMessagingTimeout(element, timeout) != SUCCESS {
                    return Err(NoAnswer);
                }
                let error =
                    AXUIElementCopyAttributeValue(element, name.as_concrete_TypeRef(), &mut value);
                if has_answer(error, value) {
                    Ok(CFType::wrap_under_create_rule(value))
                } else {
                    Err(NoAnswer)
                }
            }
        }
    }

    impl Element for AxElement {
        fn text(&self, attribute: &'static str) -> Result<String, NoAnswer> {
            self.copy(attribute)?
                .downcast_into::<CFString>()
                .and_then(|text| to_string(&text))
                .ok_or(NoAnswer)
        }

        fn element(&self, attribute: &'static str) -> Result<Self, NoAnswer> {
            let value = self.copy(attribute)?;
            if value.type_of() != AXUIElementGetTypeID() {
                return Err(NoAnswer);
            }
            Ok(Self {
                element: value,
                deadline: self.deadline,
            })
        }

        fn process(&self) -> Result<i32, NoAnswer> {
            let mut pid = 0;
            // SAFETY: `self.element` is an AXUIElement, see `copy`, and `pid`
            // is a valid place to write one number to. The number is stored in
            // the element, so nobody is asked.
            let error = unsafe { AXUIElementGetPid(self.element.as_CFTypeRef(), &mut pid) };
            if error == SUCCESS {
                Ok(pid)
            } else {
                Err(NoAnswer)
            }
        }
    }

    /// "No value" can come with a value. If the app with the keyboard names no
    /// focused control, macOS says that and hands over the app all the same.
    /// `value` was null before the question.
    pub(super) fn has_answer(error: i32, value: CFTypeRef) -> bool {
        [SUCCESS, NO_VALUE].contains(&error) && !value.is_null()
    }

    /// The seconds until the deadline, `None` once there is nothing left worth
    /// asking for.
    pub(super) fn time_left(deadline: Instant, now: Instant) -> Option<f32> {
        let left = deadline.saturating_duration_since(now);
        (left >= SHORTEST_TIMEOUT).then_some(left.as_secs_f32())
    }

    /// The text of another app, `None` if it is too long. `CFString` has a
    /// `to_string` of its own, but that one panics on half a surrogate pair,
    /// and a web page can put one into its title. A release build would quit.
    pub(super) fn to_string(text: &CFString) -> Option<String> {
        let length = text.char_len();
        let size = usize::try_from(length).ok()?;
        if size > MAX_TITLE_UTF16 {
            return None;
        }
        // An empty `Vec` has no memory to hand to the function below.
        if size == 0 {
            return Some(String::new());
        }
        let mut units = vec![0u16; size];
        let range = CFRange {
            location: 0,
            length,
        };
        // SAFETY: the range is the whole string, `units` has room for exactly
        // that many code units, and nobody else holds the string and could
        // change it in between.
        unsafe { CFStringGetCharacters(text.as_concrete_TypeRef(), range, units.as_mut_ptr()) };
        Some(String::from_utf16_lossy(&units))
    }
}

#[cfg(target_os = "macos")]
mod window_list {
    use core_foundation::{
        array::{CFArray, CFArrayRef},
        base::{CFType, TCFType},
        dictionary::CFDictionary,
        number::CFNumber,
        string::CFString,
    };

    use super::WindowOnScreen;

    const ON_SCREEN_ONLY: u32 = 1 << 0;
    const WITHOUT_THE_DESKTOP: u32 = 1 << 4;
    const RELATIVE_TO_NO_WINDOW: u32 = 0;

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        safe fn CGWindowListCopyWindowInfo(options: u32, relative_to: u32) -> CFArrayRef;
    }

    /// The windows on the screen, of all apps. `None` if there is no list.
    pub(super) fn on_screen() -> Option<Vec<WindowOnScreen>> {
        let raw =
            CGWindowListCopyWindowInfo(ON_SCREEN_ONLY | WITHOUT_THE_DESKTOP, RELATIVE_TO_NO_WINDOW);
        if raw.is_null() {
            return None;
        }
        // SAFETY: a new reference, which is ours to release. The array holds
        // Core Foundation objects; what they are is checked below.
        let list: CFArray<CFType> = unsafe { CFArray::wrap_under_create_rule(raw) };
        Some(
            list.iter()
                .filter_map(|window| {
                    let window = window.downcast::<CFDictionary>()?;
                    let bounds = value(&window, "kCGWindowBounds")?.downcast::<CFDictionary>()?;
                    Some(WindowOnScreen {
                        owner: number(&window, "kCGWindowOwnerPID")?.to_i32()?,
                        width: number(&bounds, "Width")?.to_f64()?,
                        height: number(&bounds, "Height")?.to_f64()?,
                    })
                })
                .collect(),
        )
    }

    fn value(dictionary: &CFDictionary, key: &'static str) -> Option<CFType> {
        let key = CFString::from_static_string(key);
        let found = *dictionary.find(key.as_CFTypeRef())?;
        if found.is_null() {
            return None;
        }
        // SAFETY: the values of these dictionaries are Core Foundation
        // objects, and the dictionary keeps this one alive while we take a
        // reference of our own.
        Some(unsafe { CFType::wrap_under_get_rule(found) })
    }

    fn number(dictionary: &CFDictionary, key: &'static str) -> Option<CFNumber> {
        value(dictionary, key)?.downcast_into()
    }
}

#[cfg(target_os = "windows")]
mod windows {
    use std::path::PathBuf;

    use windows_sys::Win32::Foundation::{CloseHandle, HWND};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
    };

    use super::{ForegroundProcess, FrontWindow, MAX_TITLE_UTF16};

    fn process_of_window(hwnd: HWND) -> Option<i32> {
        let mut pid = 0u32;
        // SAFETY: `pid` is a valid out pointer and `hwnd` comes from the system.
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        (pid != 0).then_some(pid as i32)
    }

    pub(super) fn keyboard() -> Option<i32> {
        // SAFETY: takes no arguments and returns the foreground window or null.
        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd.is_null() {
            return None;
        }
        process_of_window(hwnd)
    }

    pub(super) fn foreground_process() -> Option<ForegroundProcess> {
        // SAFETY: as in `keyboard`.
        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd.is_null() {
            return None;
        }
        let pid = process_of_window(hwnd)?;
        Some(ForegroundProcess {
            pid,
            path: process_path(pid)?,
        })
    }

    pub(super) fn process_path(pid: i32) -> Option<PathBuf> {
        let pid = u32::try_from(pid).ok()?;
        // SAFETY: OpenProcess is given a valid access right mask and pid; the
        // returned handle is closed before returning.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            return None;
        }
        let mut buffer = vec![0u16; 32 * 1024];
        let mut len = buffer.len() as u32;
        // SAFETY: `buffer` has room for `len` UTF-16 units and stays alive for
        // the call; `handle` is a process handle with query rights.
        let ok = unsafe { QueryFullProcessImageNameW(handle, 0, buffer.as_mut_ptr(), &mut len) };
        // SAFETY: `handle` came from OpenProcess and is not used afterwards.
        unsafe { CloseHandle(handle) };
        if ok == 0 || len == 0 {
            return None;
        }
        Some(PathBuf::from(String::from_utf16_lossy(
            &buffer[..len as usize],
        )))
    }

    pub(super) fn of_app(pid: i32) -> FrontWindow {
        // SAFETY: as in `keyboard`.
        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd.is_null() || process_of_window(hwnd) != Some(pid) {
            return FrontWindow::Missing;
        }
        // SAFETY: `hwnd` is the foreground window. We copy at most
        // MAX_TITLE_UTF16 units into a buffer that outlives the call.
        let length = unsafe { GetWindowTextLengthW(hwnd) };
        if length <= 0 || length as usize >= MAX_TITLE_UTF16 {
            return FrontWindow::Untitled;
        }
        let mut buffer = vec![0u16; length as usize + 1];
        // SAFETY: `buffer` holds `length + 1` UTF-16 units as `cchMaxCount` says.
        let copied = unsafe { GetWindowTextW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32) };
        if copied <= 0 {
            return FrontWindow::Untitled;
        }
        let title = String::from_utf16_lossy(&buffer[..copied as usize]);
        if title.trim().is_empty() {
            FrontWindow::Untitled
        } else {
            FrontWindow::Titled(title)
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use std::cell::Cell;

    use super::*;

    /// An app made of plain values. `asked` counts the questions.
    #[derive(Clone, Default)]
    struct Fake<'a> {
        role: Option<&'static str>,
        title: Option<&'a str>,
        /// What `AXFocusedWindow`, `AXParent` and the questions for the
        /// keyboard return.
        next: Option<Box<Fake<'a>>>,
        process: Option<i32>,
        /// The attribute that is never answered in time.
        hangs_on: Option<&'static str>,
        asked: Option<&'a Cell<usize>>,
    }

    impl<'a> Fake<'a> {
        fn ask(&self, attribute: &'static str) -> Result<(), NoAnswer> {
            if let Some(asked) = self.asked {
                asked.set(asked.get() + 1);
            }
            if self.hangs_on == Some(attribute) {
                return Err(NoAnswer);
            }
            Ok(())
        }

        fn inside(mut self, outer: Fake<'a>) -> Self {
            self.next = Some(Box::new(outer));
            self
        }
    }

    impl Element for Fake<'_> {
        fn text(&self, attribute: &'static str) -> Result<String, NoAnswer> {
            self.ask(attribute)?;
            match attribute {
                ROLE => self.role,
                TITLE => self.title,
                other => panic!("nobody asks for the text of {other}"),
            }
            .map(String::from)
            .ok_or(NoAnswer)
        }

        fn element(&self, attribute: &'static str) -> Result<Self, NoAnswer> {
            self.ask(attribute)?;
            // Only the system knows who has the keyboard.
            let known: &[&str] = match self.role {
                Some(SYSTEM) => &[FOCUSED_APPLICATION],
                _ => &[FOCUSED_WINDOW, FOCUSED_CONTROL, PARENT],
            };
            assert!(known.contains(&attribute), "{attribute}");
            self.next.as_deref().cloned().ok_or(NoAnswer)
        }

        fn process(&self) -> Result<i32, NoAnswer> {
            self.process.ok_or(NoAnswer)
        }
    }

    const SYSTEM: &str = "AXSystemWide";

    fn thing<'a>(role: &'static str, title: Option<&'a str>) -> Fake<'a> {
        Fake {
            role: Some(role),
            title,
            ..Fake::default()
        }
    }

    fn app_with<'a>(focused: Fake<'a>) -> Fake<'a> {
        thing(ROLE_APPLICATION, Some("TextEdit")).inside(focused)
    }

    fn window(title: &str) -> Fake<'_> {
        thing(ROLE_WINDOW, Some(title)).inside(thing(ROLE_APPLICATION, Some("TextEdit")))
    }

    #[test]
    fn the_title_is_the_one_of_the_focused_window() {
        assert_eq!(
            front_window(&app_with(window("ferrispass-autotype.txt"))),
            Some(FrontWindow::Titled("ferrispass-autotype.txt".into()))
        );
    }

    #[test]
    fn a_sheet_counts_as_the_window_it_belongs_to() {
        // The sheet has a title, which the user does not see.
        let sheet = thing("AXSheet", Some("Save")).inside(window("Letter.txt"));
        assert_eq!(
            front_window(&app_with(sheet.clone())),
            Some(FrontWindow::Titled("Letter.txt".into()))
        );
        let sheet_on_a_sheet = thing("AXSheet", None).inside(sheet);
        assert_eq!(
            front_window(&app_with(sheet_on_a_sheet)),
            Some(FrontWindow::Titled("Letter.txt".into()))
        );
    }

    #[test]
    fn an_untitled_dialog_does_not_borrow_a_title() {
        for title in [None, Some(""), Some("  ")] {
            let dialog = thing(ROLE_WINDOW, title).inside(window("Main window"));
            // A window all the same, so nobody measures it.
            assert_eq!(front_window(&app_with(dialog)), Some(FrontWindow::Untitled));
        }
    }

    #[test]
    fn the_desktop_is_no_window() {
        let desktop = thing(ROLE_DESKTOP, None).inside(thing(ROLE_APPLICATION, Some("Finder")));
        assert_eq!(front_window(&app_with(desktop)), Some(FrontWindow::Missing));
    }

    #[test]
    fn a_window_the_app_does_not_describe_is_not_called_missing() {
        // No focused window named at all, and one with a role of its own.
        let silent = thing(ROLE_APPLICATION, Some("Citrix Viewer"));
        assert_eq!(front_window(&silent), None);
        let odd = thing("AXUnknown", Some("Game")).inside(silent);
        assert_eq!(front_window(&app_with(odd)), None);
    }

    fn on_screen(owner: i32, width: f64, height: f64) -> WindowOnScreen {
        WindowOnScreen {
            owner,
            width,
            height,
        }
    }

    #[test]
    fn if_the_app_does_not_tell_the_window_list_does() {
        const PID: i32 = 42;
        let seen = |windows| any_window(PID, windows);

        assert_eq!(
            seen(Some(vec![on_screen(PID, 50.0, 50.0)])),
            FrontWindow::Untitled
        );
        assert_eq!(seen(None), FrontWindow::Untitled);

        assert_eq!(seen(Some(Vec::new())), FrontWindow::Missing);
        assert_eq!(
            seen(Some(vec![
                on_screen(PID, 800.0, 1.0),
                on_screen(PID, 1.0, 600.0),
                on_screen(7, 800.0, 600.0),
            ])),
            FrontWindow::Missing
        );
    }

    #[test]
    fn the_keyboard_is_with_the_process_macos_names() {
        let focused = Fake {
            process: Some(42),
            ..Fake::default()
        };
        let system = thing(SYSTEM, None);
        assert_eq!(process_of(&system, FOCUSED_APPLICATION), None);
        let system = system.inside(focused.clone());
        assert_eq!(process_of(&system, FOCUSED_APPLICATION), Some(42));

        let nameless = thing(SYSTEM, None).inside(Fake::default());
        assert_eq!(process_of(&nameless, FOCUSED_APPLICATION), None);
    }

    #[test]
    fn a_process_belongs_to_the_app_that_names_it() {
        const APP: i32 = 42;
        const HELPER: i32 = 43;
        const PANEL: i32 = 99;
        let web_view = || {
            Some(app_with(Fake {
                process: Some(HELPER),
                ..Fake::default()
            }))
        };
        assert!(shows_part_of(HELPER, APP, web_view));
        assert!(!shows_part_of(PANEL, APP, web_view));
        // The app names nothing.
        assert!(!shows_part_of(PANEL, APP, || Some(app_with(
            Fake::default()
        ))));
        assert!(!shows_part_of::<Fake>(PANEL, APP, || None));
        // Its own process needs no question.
        assert!(shows_part_of::<Fake>(APP, APP, || panic!("it is the app")));
    }

    #[test]
    fn the_name_of_the_app_is_not_a_window_title() {
        let itself = thing(ROLE_APPLICATION, Some("TextEdit"));
        assert_eq!(front_window(&app_with(itself)), None);
    }

    #[test]
    fn an_app_that_hangs_is_asked_once_and_not_again() {
        // The attribute that hangs, and how many questions come up to it.
        for (attribute, questions) in [(FOCUSED_WINDOW, 1), (ROLE, 2), (PARENT, 3)] {
            let asked = Cell::new(0);
            let hanging = |role| Fake {
                role: Some(role),
                hangs_on: Some(attribute),
                asked: Some(&asked),
                ..Fake::default()
            };
            let app = hanging(ROLE_APPLICATION).inside(hanging("AXSheet"));
            assert_eq!(front_window(&app), None, "{attribute}");
            assert_eq!(asked.get(), questions, "{attribute}");
        }
    }

    #[test]
    fn a_tree_without_an_end_is_given_up() {
        let mut deep = window("Too far up");
        for _ in 0..=MAX_PARENTS {
            deep = thing("AXGroup", None).inside(deep);
        }
        assert_eq!(front_window(&app_with(deep)), None);
    }

    #[cfg(target_os = "macos")]
    mod system {
        use std::time::Instant;

        use core_foundation::{
            base::{TCFType, kCFAllocatorDefault},
            string::{CFString, CFStringCreateWithCharacters},
        };

        use super::*;

        #[test]
        fn nothing_is_asked_once_the_time_is_up() {
            let now = Instant::now();
            let left = ax::time_left(now + BUDGET, now).expect("time left");
            assert!((left - BUDGET.as_secs_f32()).abs() < 0.001);
            // macOS reads a timeout of zero as "the default", 6 seconds.
            assert_eq!(ax::time_left(now, now), None);
            assert_eq!(ax::time_left(now, now + BUDGET), None);
        }

        #[test]
        fn half_a_surrogate_pair_in_a_title_does_not_quit_the_app() {
            let units = [u16::from(b'a'), 0xD800, u16::from(b'b')];
            // SAFETY: the buffer has the length given, and the new string is
            // ours to release.
            let text = unsafe {
                CFString::wrap_under_create_rule(CFStringCreateWithCharacters(
                    kCFAllocatorDefault,
                    units.as_ptr(),
                    3,
                ))
            };
            assert_eq!(ax::to_string(&text).as_deref(), Some("a\u{FFFD}b"));
        }

        #[test]
        fn a_title_beyond_the_limit_counts_as_none() {
            let longest = "x".repeat(MAX_TITLE_UTF16);
            assert_eq!(ax::to_string(&CFString::new(&longest)), Some(longest));
            let too_long = "x".repeat(MAX_TITLE_UTF16 + 1);
            assert_eq!(ax::to_string(&CFString::new(&too_long)), None);
            assert_eq!(ax::to_string(&CFString::new("")), Some(String::new()));
        }

        #[test]
        fn the_app_with_the_keyboard_counts_without_a_focused_control() {
            const NO_VALUE: i32 = -25212;
            const CANNOT_COMPLETE: i32 = -25204;
            let app = CFString::from_static_string("stands for the app");
            for error in [0, NO_VALUE] {
                assert!(ax::has_answer(error, app.as_CFTypeRef()));
                assert!(!ax::has_answer(error, std::ptr::null()));
            }
            assert!(!ax::has_answer(CANNOT_COMPLETE, app.as_CFTypeRef()));
        }

        #[test]
        fn an_app_is_part_of_itself_and_a_stranger_is_not() {
            let own = i32::try_from(std::process::id()).expect("a process id");
            assert!(is_part_of(own, own));
            assert!(!is_part_of(own + 1, own));
        }

        #[test]
        fn an_element_names_the_process_it_was_made_for() {
            let deadline = Instant::now() + BUDGET;
            let own = i32::try_from(std::process::id()).expect("a process id");
            let app = ax::AxElement::application(own, deadline).expect("an element");
            assert_eq!(app.process(), Ok(own));
            // The one for the whole system belongs to nobody.
            let system = ax::AxElement::system(deadline).expect("an element");
            assert_eq!(system.process(), Err(NoAnswer));
        }
    }
}
