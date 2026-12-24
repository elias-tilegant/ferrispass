//! Folders: their names, the trash they go to, and the way back.
//!
//! A folder gets its name where it stands in the sidebar, a new one in a row
//! of its own, and no dialog opens for it. Return keeps the name and Escape
//! drops it. Going on with something else keeps it too, as in the Finder. A
//! row without a name makes nothing.
//!
//! The name is written when it is kept and never before, so there is nothing
//! to take back. While a dialog lies over the window, or another app is in
//! front of it, the name waits.

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, Focusable as _, IntoElement as _,
    ParentElement as _, ScrollHandle, SharedString, Subscription, WeakEntity, Window,
};
use gpui_component::input::{InputEvent, InputState};

use super::MainView;
use super::entry::{answers_for_good, body, pressed};
use super::sidebar::SidebarPane;
use super::sign_in::Button;
use crate::tr;
use crate::ui::ds::components::after_the_caret;
use crate::ui::ds::components::main_window::{
    EntryColumn, EntryShape, EntryTile, EntryTitle, EntryTop, Fact, Facts, MainAction, QuietVerb,
    VaultMark,
};
use crate::ui::ds::icons::FpIcon;
use crate::ui::vm::main::{FolderPage, Naming, Place, SidebarItem, SidebarRow, Zone};
use crate::ui::vm::question::Question;

/// The field the name of a folder is written in.
pub(super) struct NameField {
    pub input: Entity<InputState>,
    /// The keyboard was in the sidebar before, and goes back there.
    in_the_sidebar: bool,
    _subscriptions: [Subscription; 2],
}

/// Where somebody put the keyboard in the sidebar, whatever stands there.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum KeysAt {
    /// The button in the head with the customers in it.
    Head(SharedString),
    /// The row with this number, or that of the place that is shown.
    Row(Option<usize>),
}

impl MainView {
    // ------------------------------------------------------- the sidebar --

    /// The rows of a zone the keys can be on, in their order.
    pub(super) fn rows_of(&self, zone: Zone) -> impl Iterator<Item = &SidebarRow> {
        let rows = self.vm.sidebar().map(|sidebar| sidebar.rows.iter());
        rows.into_iter()
            .flatten()
            .filter(move |row| row.zone == zone && !matches!(row.item, SidebarItem::Head(_)))
    }

    /// The row of a zone the keys are on, or come to with Tab.
    pub(super) fn cursor_in(&self, zone: Zone) -> usize {
        let current = self.rows_of(zone).position(|row| row.current);
        let last = self.rows_of(zone).count().saturating_sub(1);
        // A sync can take rows away below the one the keys are on.
        let cursor = self.cursors[zone as usize].or(current).unwrap_or(0);
        cursor.min(last)
    }

    /// The folder the keyboard is on in the sidebar: its row, or the button
    /// in the head with the customers in it. The keys that change an entry
    /// change that folder then.
    pub(super) fn folder_at_the_keys(&self, window: &Window, cx: &App) -> Option<SharedString> {
        self.folder_with_the_keys(self.sidebar_pane.read(cx), window)
    }

    /// The same for the pane itself, while it is drawn.
    pub(super) fn folder_with_the_keys(
        &self,
        pane: &SidebarPane,
        window: &Window,
    ) -> Option<SharedString> {
        match self.keys_in_the_middle(pane, window)? {
            KeysAt::Head(folder) => Some(folder),
            KeysAt::Row(_) => {
                let at = self.cursor_in(Zone::Middle);
                let row = self.rows_of(Zone::Middle).nth(at)?;
                row.folder().map(|id| id.to_string().into())
            }
        }
    }

    pub(super) fn keys_in_the_middle(&self, pane: &SidebarPane, window: &Window) -> Option<KeysAt> {
        let zone = Zone::Middle as usize;
        let head = pane.head_at_the_keys(window).map(KeysAt::Head);
        head.or_else(|| {
            let focused = self.zone_focus[zone].is_focused(window);
            focused.then(|| KeysAt::Row(self.cursors[zone]))
        })
    }

    /// Puts the keyboard on the row of a folder, if it has one.
    fn keys_go_to(&mut self, folder: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let at = self
            .rows_of(Zone::Middle)
            .position(|row| row.folder() == Some(folder));
        if at.is_some() {
            self.cursors[Zone::Middle as usize] = at;
            window.focus(&self.zone_focus[Zone::Middle as usize], cx);
        }
        at.is_some()
    }

    // --------------------------------------------------------- the names --

    /// Begins a new folder in the folder `inside`, or at the top of the
    /// vault.
    pub(super) fn begin_folder(
        &mut self,
        inside: Option<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.begin_name(Naming::New { inside }, SharedString::default(), window, cx);
    }

    /// ⇧⌘N: a folder at the top, as the plus beside "Folders" makes one. With
    /// the keyboard on a folder in the sidebar it is what the menu of that
    /// folder does, which shows the same keys.
    pub(super) fn begin_folder_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let inside = self.folder_at_the_keys(window, cx);
        self.begin_folder(inside, window, cx);
    }

    pub(super) fn begin_rename(
        &mut self,
        folder: &SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(name) = self.vm.folder_name(folder) {
            self.begin_name(Naming::Folder(folder.clone()), name, window, cx);
        }
    }

    fn begin_name(
        &mut self,
        naming: Naming,
        name: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_shown() {
            return;
        }
        let in_the_sidebar = self.in_the_sidebar(window)
            || self
                .sidebar_pane
                .read(cx)
                .head_at_the_keys(window)
                .is_some();
        self.put_away(window, cx);
        self.vm.name_folder(Some(naming));
        if self.vm.naming().is_none() {
            return;
        }
        if !self.has_sidebar() {
            self.sidebar_shown = true;
            self.draw_all(cx);
        }
        let hint = after_the_caret(tr!("main.folder.new"));
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(hint)
                .default_value(name)
        });
        let subscriptions = [
            // The field is no view of its own: the sidebar draws it.
            cx.observe(&input, |view, _, cx| view.draw_sidebar(cx)),
            cx.subscribe_in(&input, window, |_, _, event, window, cx| {
                if matches!(event, InputEvent::Blur) {
                    cx.defer_in(window, Self::name_is_left);
                }
            }),
        ];
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        self.naming = Some(NameField {
            input,
            in_the_sidebar,
            _subscriptions: subscriptions,
        });
        self.opens_over_the_page();
        self.settle(window, cx);
        self.draw_sidebar(cx);
        self.draw_rows(cx);
    }

    /// Whether the keyboard is in the field with the name of a folder.
    pub(super) fn name_has_focus(&self, window: &Window, cx: &App) -> bool {
        self.naming
            .as_ref()
            .is_some_and(|field| field.input.read(cx).focus_handle(cx).is_focused(window))
    }

    /// The keyboard is somewhere else now, and the name is kept. A dialog or
    /// another app only comes in between. A press of the mouse ends first:
    /// the rows move once the name is there, and it meant the one it was on.
    pub(super) fn name_is_left(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let waits = self.covered || self.mouse_is_down || !window.is_window_active();
        if self.naming.is_some() && !waits && !self.name_has_focus(window, cx) {
            self.end_name(true, window, cx);
        }
    }

    /// Ends the naming of a folder. With `keep` it gets the name that is
    /// written, if there is one. When the field had the keyboard, that goes
    /// on to the row of the folder, or back to where it was.
    pub(super) fn end_name(&mut self, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        let had_focus = self.name_has_focus(window, cx);
        let Some(field) = self.naming.take() else {
            return;
        };
        let naming = self.vm.naming().cloned();
        self.vm.name_folder(None);
        let name = field.input.read(cx).value().trim().to_string();
        let named = naming
            .filter(|_| keep && !name.is_empty())
            .and_then(|naming| self.name_it(naming, &name, cx));
        self.settle(window, cx);
        self.draw_sidebar(cx);
        self.draw_rows(cx);
        if !had_focus {
            return;
        }
        let there = named.is_some_and(|folder| self.keys_go_to(&folder, window, cx));
        if there {
            return;
        }
        if field.in_the_sidebar {
            window.focus(&self.zone_focus[Zone::Middle as usize], cx);
        } else {
            self.focus_list(window, cx);
        }
    }

    /// Writes the name into the vault, and returns the folder that has it.
    /// When that does not work, the head of the list says why.
    fn name_it(
        &mut self,
        naming: Naming,
        name: &str,
        cx: &mut Context<Self>,
    ) -> Option<SharedString> {
        let done = match naming {
            Naming::Folder(folder) => {
                if self.vm.folder_name(&folder).is_some_and(|is| is == name) {
                    return Some(folder);
                }
                self.state
                    .update(cx, |state, cx| state.rename_group(&folder, name, cx))
                    .map(|()| folder)
            }
            Naming::New { inside } => {
                let folded = inside
                    .as_ref()
                    .map_or_else(Vec::new, |id| self.vm.folded_on_the_way(id));
                let inside = inside.or_else(|| self.vm.top_folder())?;
                self.state.update(cx, |state, cx| {
                    let made = state.add_folder(&inside, name, cx)?;
                    // It stays where somebody can see it.
                    for folder in folded {
                        state.toggle_group_expanded(&folder, cx);
                    }
                    Ok(made.into())
                })
            }
        };
        match done {
            Ok(folder) => Some(folder),
            Err(error) => {
                self.failed(&error, cx);
                None
            }
        }
    }

    // --------------------------------------------------------- the trash --

    /// Puts a folder into the trash with everything in it. In a vault whose
    /// trash is switched off its page asks whether to delete it for good, and
    /// the list beside it shows what would go.
    pub(super) fn delete_folder(
        &mut self,
        folder: &SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.acted(window, cx);
        let Some(key) = self.vm.folder_key(folder) else {
            return;
        };
        if self.vm.trash_is_off() {
            self.told = None;
            self.vm.answer_no();
            self.go_to(Place::Group(folder.to_string()), window, cx);
            self.vm.pick(&key);
            self.deleting = Some(Question::new(key));
            self.opens_over_the_page();
            self.settle(window, cx);
            self.show_question(cx);
            return;
        }
        // The keys stay in the place of the row that goes.
        if self.zone_focus[Zone::Middle as usize].is_focused(window) {
            self.cursors[Zone::Middle as usize] = Some(self.cursor_in(Zone::Middle));
        }
        let done = self
            .state
            .update(cx, |state, cx| state.delete_group(folder, cx));
        match done {
            Ok(()) => self.went_to_the_trash(&key, window, cx),
            Err(error) => self.failed(&error, cx),
        }
    }
}

/// The page of a folder: one that was deleted, or one that is asked about.
pub(super) fn page(
    main: &MainView,
    this: &WeakEntity<MainView>,
    page: &FolderPage,
    shape: EntryShape,
    scroll: &ScrollHandle,
) -> AnyElement {
    let title = EntryTitle::new(
        "main-title",
        shape,
        EntryTile::new(FpIcon::Folder),
        page.name.clone(),
    )
    .who(VaultMark::own(), page.vault.clone())
    .what(page.what());
    let pressed = |button| pressed(this, &page.key, button);
    let action = if main.asks_to_delete(&page.key) {
        answers_for_good(this, shape, page.question(), pressed)
    } else {
        MainAction::new("main-action", shape, tr!("main.action.restore"))
            .on_click(pressed(Button::Main))
            .second(
                QuietVerb::new("main-second", tr!("main.action.delete_forever"))
                    .on_click(pressed(Button::Second)),
            )
    };
    let holds = Fact::new(tr!("main.folder.holds"), page.holds.words());
    EntryColumn::new("main-entry", tr!("main.region.entry"), shape)
        .scroll(scroll)
        .child(EntryTop::new(title).action(action))
        .child(body(shape).child(Facts::new("main-facts", shape, [holds])))
        .into_any_element()
}
