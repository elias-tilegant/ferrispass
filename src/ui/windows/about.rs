//! The small window "About FerrisPass": which version this is, where to report
//! something, and the licenses. It opens while the switch for the new main
//! window is on; without it this is the dialog of the old one.
//!
//! 1. There is one window. Asking for it again brings it to the front, on the
//!    page it is on.
//! 2. It says nothing about a vault, so it opens while everything is locked,
//!    stays when something locks, and locks nothing when it closes. It never
//!    lies over an entry that is being written, and closes nothing.
//! 3. What it copies is the version and whatever is selected in a license. No
//!    secret is on it, so that goes to the clipboard as any text does.
//! 4. The addresses are the three in `crate::about`. FerrisPass sends nothing:
//!    the browser opens, and somebody writes there or not.
//! 5. A page that opens has the keyboard on its title, and "Back" gives it to
//!    the row that led there. Escape goes back, and closes the first page.
//! 6. What has the keyboard is drawn, or no key would do anything. The long
//!    list draws only the rows that show, so it has the keyboard itself.

use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnyWindowHandle, App, AppContext as _, Context, FocusHandle, Global, InteractiveElement as _,
    IntoElement, KeyBinding, KeyDownEvent, ParentElement as _, Pixels, Point, Render, ScrollHandle,
    ScrollStrategy, SharedString, Size, Styled as _, Subscription, Task, UniformListScrollHandle,
    Window, WindowBounds, WindowOptions, actions, div, point, prelude::FluentBuilder as _, px,
    size,
};
use gpui_base::TextSelection;
use gpui_component::Root;
use gpui_component::input::Copy;

use crate::about::{Libraries, version_line};
use crate::app::actions::{LockVault, OpenSettings};
use crate::app::services::{join, menubar};
use crate::i18n::{Language, current_language};
use crate::news::{self, About};
use crate::platform::{mac_version, on_display};
use crate::tr;
use crate::ui::ds::components::about::WINDOW;
use crate::ui::ds::components::main_window::{Announcement, FOLD};
use crate::ui::ds::tokens::TEXT_SIZE_STANDARD;
use crate::ui::ds::typography::u;
use crate::ui::ds::{ActiveTokens as _, DsTokens};
use crate::ui::vm::about::{self as vm, Leads, Page};
use crate::ui::windows::main::{moves_the_window, new_main_window};
use crate::ui::windows::name::WindowName;
use crate::ui::windows::{input, start};

mod sheet;
#[cfg(test)]
mod tests;

pub use sheet::{AboutSheet, Content, Does};

const CONTEXT: &str = "About";

/// How long it says "Copied".
const COPIED: Duration = Duration::from_secs(2);

/// How far an arrow key scrolls a license, in points.
const LINE: f32 = 40.;

actions!(
    about,
    [
        /// To the row before, or up a few lines in a license.
        Up,
        Down,
        PageUp,
        PageDown,
        Home,
        End,
    ]
);

pub fn bind_keys(cx: &mut App) {
    let in_the_window = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("up", Up, in_the_window),
        KeyBinding::new("down", Down, in_the_window),
        KeyBinding::new("pageup", PageUp, in_the_window),
        KeyBinding::new("pagedown", PageDown, in_the_window),
        KeyBinding::new("home", Home, in_the_window),
        KeyBinding::new("end", End, in_the_window),
        KeyBinding::new("cmd-c", Copy, in_the_window),
        // As in every window of the app.
        KeyBinding::new("cmd-l", LockVault, in_the_window),
        KeyBinding::new("cmd-,", OpenSettings, in_the_window),
    ]);
}

/// The window while it is open.
struct AboutWindow(AnyWindowHandle);

impl Global for AboutWindow {}

/// Opens the window or brings it to the front, if the main window is the new
/// one, and returns whether it is. The old one shows its dialog.
pub fn open_beside_the_new_window(cx: &mut App) -> bool {
    let new = new_main_window();
    if new {
        open(cx);
    }
    new
}

/// It happens a moment later: this is asked for in the menu, while a window is
/// busy with that.
pub(crate) fn open(cx: &mut App) {
    cx.defer(|cx| {
        if let Some(there) = cx.try_global::<AboutWindow>().map(|open| open.0) {
            let came = there.update(cx, |_, window, _| window.activate_window());
            if came.is_ok() {
                cx.activate(true);
                return;
            }
        }
        let room = cx.primary_display();
        let room = room.map(|display| display.visible_bounds().size);
        let text_size = cx.ds().text_size;
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(size_for(text_size, room), cx)),
            titlebar: Some(start::titlebar(title(), text_size)),
            is_resizable: false,
            is_minimizable: false,
            ..WindowOptions::default()
        };
        let opened = cx.open_window(options, |window, cx| {
            // The red button. ⌘W comes through `close_in_front`.
            window.on_window_should_close(cx, |_, cx| {
                forget(cx);
                true
            });
            cx.set_global(AboutWindow(window.window_handle()));
            let ground = cx.ds().colors.ground_bg.hsla;
            let view = cx.new(|cx| AboutView::new(window, cx));
            cx.new(|cx| Root::new(view, window, cx).bg(ground))
        });
        if let Ok(opened) = opened {
            let _ = opened.update(cx, |_, window, _| window.activate_window());
            cx.activate(true);
        }
    });
}

/// What the window is called, which macOS shows in the menu "Window".
fn title() -> SharedString {
    tr!("about.title")
}

/// The size of the window at `text_size`, on whole points. Everything in it is
/// laid out in the same proportion. It is no larger than `room`, and what has
/// no room then scrolls.
fn size_for(text_size: f32, room: Option<Size<Pixels>>) -> Size<Pixels> {
    let scale = text_size / TEXT_SIZE_STANDARD;
    let whole = size(
        px((WINDOW.0 * scale).round()),
        px((WINDOW.1 * scale).round()),
    );
    room.map_or(whole, |room| whole.min(&room))
}

/// ⌘W: closes the window if it is the one in front, and returns whether it was.
/// Nothing is locked. Not from inside it.
pub(crate) fn close_in_front(cx: &mut App) -> bool {
    let Some(there) = cx.try_global::<AboutWindow>().map(|open| open.0) else {
        return false;
    };
    let was = there.update(cx, |_, window, cx| {
        let is_in_front = window.is_window_active();
        if is_in_front {
            close(window, cx);
        }
        is_in_front
    });
    was.unwrap_or(false)
}

fn close(window: &mut Window, cx: &mut App) {
    forget(cx);
    window.remove_window();
}

fn forget(cx: &mut App) {
    if cx.has_global::<AboutWindow>() {
        cx.remove_global::<AboutWindow>();
    }
}

/// A page somebody has gone on from.
struct Before {
    page: Page,
    /// The row that led on.
    row: usize,
    scrolled: Point<Pixels>,
}

struct AboutView {
    content: Content,
    name: WindowName,
    /// The pages that lead here, the first one first.
    before: Vec<Before>,
    /// Read once somebody goes to the licenses. `None` inside is an app
    /// without the list.
    libraries: Option<Option<Rc<Libraries>>>,
    language: Language,
    /// The window itself, for a click beside everything on it.
    focus: FocusHandle,
    title: FocusHandle,
    rows: Vec<FocusHandle>,
    /// The long list, and which of its rows the keys are for.
    libraries_focus: FocusHandle,
    library: usize,
    scroll: ScrollHandle,
    list: UniformListScrollHandle,
    /// It says "Copied" while this runs.
    copied: Option<Task<()>>,
    /// The text size that the window has room for.
    fits: f32,
    _subscriptions: [Subscription; 3],
}

impl AboutView {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let libraries_focus = cx.focus_handle();
        let subscriptions = [
            // With Tab it can come to a list that is scrolled away from its row.
            cx.on_focus(&libraries_focus, window, |view, window, cx| {
                if window.last_input_was_keyboard() {
                    view.show_the_library(cx);
                }
            }),
            cx.observe_global_in::<DsTokens>(window, |view, window, cx| view.fit(window, cx)),
            input::count_key_presses(window, cx),
        ];
        let content = Content::of(Page::About, None).expect("the first page is always there");
        let mut view = Self {
            content,
            name: WindowName::new(title),
            before: Vec::new(),
            libraries: None,
            language: current_language(),
            focus: cx.focus_handle(),
            title: cx.focus_handle(),
            rows: Vec::new(),
            libraries_focus,
            library: 0,
            scroll: ScrollHandle::new(),
            list: UniformListScrollHandle::new(),
            copied: None,
            fits: cx.ds().text_size,
            _subscriptions: subscriptions,
        };
        view.rows = view.stops(cx);
        window.focus(&view.title, cx);
        view
    }

    /// The window takes the size of a new text size, which the settings can
    /// change beside it. It stays on its display.
    fn fit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text_size = cx.ds().text_size;
        let before = std::mem::replace(&mut self.fits, text_size);
        if before == text_size {
            return;
        }
        // Everything grows alike, so this is the same part of each page.
        let grows = text_size / before;
        let scroll = self.scrolls();
        scroll.set_offset(scroll.offset() * grows);
        for page in &mut self.before {
            page.scrolled *= grows;
        }
        let name = self.name.now().clone();
        window.defer(cx, move |window, cx| {
            let room = window.display(cx);
            let room = room.map(|display| display.visible_bounds().size);
            window.resize(size_for(text_size, room));
            let buttons = start::titlebar(name.clone(), text_size);
            if let Some(at) = buttons.traffic_light_position {
                window.set_traffic_light_position(at);
            }
            // GPUI hands the size to macOS a moment later, in the order in
            // which such things were asked for.
            cx.spawn(async move |_| on_display::keep_on_display(&name))
                .detach();
        });
    }

    // -------------------------------------------------------- the pages --

    /// What the rows have the keyboard with, but for the long list.
    fn stops(&self, cx: &mut Context<Self>) -> Vec<FocusHandle> {
        let has_a_list = self.content.page == Page::Libraries;
        let rows = if has_a_list { 0 } else { self.content.stops() };
        (0..rows).map(|_| cx.focus_handle()).collect()
    }

    /// Shows `page`, and returns whether there is one.
    fn show(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if page == Page::Licenses && self.libraries.is_none() {
            self.libraries = Some(Libraries::of_the_app().map(Rc::new));
        }
        let libraries = self.libraries.clone().flatten();
        let Some(content) = Content::of(page, libraries.as_deref()) else {
            return false;
        };
        self.content = content;
        self.rows = self.stops(cx);
        self.library = 0;
        self.scroll = ScrollHandle::new();
        self.list = UniformListScrollHandle::new();
        self.copied = None;
        // It is a place in the window. Another text there would be selected.
        TextSelection::clear(window, cx);
        cx.notify();
        true
    }

    fn go_to(&mut self, page: Page, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let before = Before {
            page: self.content.page,
            row,
            scrolled: self.scrolls().offset(),
        };
        if self.show(page, window, cx) {
            self.before.push(before);
            window.focus(&self.title, cx);
        }
    }

    /// To the page before, and out of the window from the first one.
    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(before) = self.before.pop() else {
            return close(window, cx);
        };
        self.show(before.page, window, cx);
        self.scrolls().set_offset(before.scrolled);
        self.give_the_row_the_keys(before.row, window, cx);
    }

    /// What scrolls on this page.
    fn scrolls(&self) -> ScrollHandle {
        if self.content.page == Page::Libraries {
            self.list.0.borrow().base_handle.clone()
        } else {
            self.scroll.clone()
        }
    }

    // -------------------------------------------------- what people do --

    fn does(&mut self, does: Does, window: &mut Window, cx: &mut Context<Self>) {
        match does {
            Does::Back => self.back(window, cx),
            Does::CopyVersion => self.copy_version(cx),
            Does::Leads(row, Leads::To(page)) => self.go_to(page, row, window, cx),
            Does::Leads(_, Leads::Out(address)) => cx.open_url(address),
            Does::Leads(_, Leads::WhatsNew) => {
                crate::ui::windows::news::show(About::Running, cx);
                close(window, cx);
            }
        }
    }

    fn copy_version(&mut self, cx: &mut Context<Self>) {
        join::copy(line(), cx);
        self.copied = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(COPIED).await;
            let _ = view.update(cx, |view, cx| {
                view.copied = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = TextSelection::selected_text(window, cx);
        if !selected.is_empty() {
            join::copy(selected, cx);
        } else if self.content.page == Page::About {
            self.copy_version(cx);
        }
    }

    // --------------------------------------------------------- the keys --

    /// To the row before or after the one with the keyboard. A text scrolls.
    fn step(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        if self.content.is_a_text() {
            let line = u(LINE).to_pixels(window.rem_size());
            return self.scroll_by(line * by as f32, cx);
        }
        let to = match self.row_with_the_keys(window) {
            Some(at) => at.saturating_add_signed(by),
            // Of the long list the row it had before.
            None if by > 0 => self.library,
            None => return,
        };
        let last = self.content.stops().saturating_sub(1);
        self.give_the_row_the_keys(to.min(last), window, cx);
    }

    fn row_with_the_keys(&self, window: &Window) -> Option<usize> {
        if self.libraries_focus.is_focused(window) {
            return Some(self.library);
        }
        self.rows.iter().position(|row| row.is_focused(window))
    }

    /// The page comes along.
    fn give_the_row_the_keys(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.content.page == Page::Libraries {
            self.library = row;
            window.focus(&self.libraries_focus, cx);
            self.show_the_library(cx);
        } else if let Some(row) = self.rows.get(row) {
            window.focus(row, cx);
        }
        cx.notify();
    }

    fn show_the_library(&mut self, cx: &mut Context<Self>) {
        self.list
            .scroll_to_item(self.library, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn scroll_by(&mut self, by: Pixels, cx: &mut Context<Self>) {
        let scroll = self.scrolls();
        let least = -scroll.max_offset().y;
        let at = scroll.offset();
        scroll.set_offset(point(at.x, (at.y - by).clamp(least, px(0.))));
        cx.notify();
    }

    /// A page is as much as shows, less what fades at its end.
    fn turn_the_page(&mut self, by: f32, window: &Window, cx: &mut Context<Self>) {
        let fold = u(FOLD).to_pixels(window.rem_size());
        let page = (self.scrolls().bounds().size.height - fold).max(fold);
        self.scroll_by(page * by, cx);
    }

    /// ⌘L, as in the main window.
    fn on_lock(&mut self, _: &LockVault, _: &mut Window, cx: &mut Context<Self>) {
        cx.defer(|cx| {
            menubar::lock_all(cx);
        });
    }

    fn key_down(&mut self, press: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &press.keystroke;
        if key.key == "escape" && !key.modifiers.modified() {
            cx.stop_propagation();
            // Held down, it would go back and then close the window.
            if !press.is_held {
                self.back(window, cx);
            }
        }
    }
}

/// "FerrisPass 1.0, macOS 27.2".
fn line() -> String {
    version_line(&news::running(), mac_version::shown().as_deref())
}

impl Render for AboutView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The settings draw every window anew for another language, and say
        // nothing else about it.
        self.name.follow_the_language(window, cx);
        if self.language != current_language() {
            self.language = current_language();
            let libraries = self.libraries.clone().flatten();
            if let Some(content) = Content::of(self.content.page, libraries.as_deref()) {
                self.content = content;
            }
        }
        let view = cx.weak_entity();
        let copied = self.copied.is_some();
        let sheet = AboutSheet::new(
            self.content.clone(),
            vm::version(&news::running()),
            line().into(),
            move |does, window, cx| {
                let _ = view.update(cx, |view, cx| view.does(does, window, cx));
            },
        )
        .copied(copied)
        .scroll(&self.scroll, &self.list)
        .focus(&self.title, &self.rows)
        .library(&self.libraries_focus, self.library)
        .behind(moves_the_window("about-strip", window, cx));
        div()
            .id("about-window")
            .debug_selector(|| "fp-about-window".into())
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .on_action(cx.listener(Self::on_lock))
            .on_action(cx.listener(|view, _: &Up, window, cx| view.step(-1, window, cx)))
            .on_action(cx.listener(|view, _: &Down, window, cx| view.step(1, window, cx)))
            .on_action(cx.listener(|view, _: &PageUp, window, cx| {
                view.turn_the_page(-1., window, cx);
            }))
            .on_action(cx.listener(|view, _: &PageDown, window, cx| {
                view.turn_the_page(1., window, cx);
            }))
            .on_action(cx.listener(|view, _: &Home, _, cx| {
                view.scroll_by(-view.scrolls().max_offset().y, cx);
            }))
            .on_action(cx.listener(|view, _: &End, _, cx| {
                view.scroll_by(view.scrolls().max_offset().y, cx);
            }))
            .on_action(cx.listener(|view, _: &Copy, window, cx| view.copy(window, cx)))
            .on_key_down(cx.listener(Self::key_down))
            .child(input::pointer_activity())
            .child(sheet)
            .when(copied, |window| {
                window.child(Announcement::new("about-said", tr!("about.copied")))
            })
    }
}
