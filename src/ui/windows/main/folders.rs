//! Folders: their names, the trash they go to, and the way back.
//!
//! A folder gets its name where it stands in the sidebar, a new one in a row
//! of its own, and no dialog opens for it. Return keeps the name and Escape
//! drops it. Going on with something else keeps it too, as in the Finder. A
//! row without a name makes nothing.
//!
//! The name is written when it is kept and never before, so there is nothing
//! to take back. While a dialog lies over the window, or another app is in
//! front of it, the name waits. When quick access leads to another vault from
//! there, it is kept first.

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, Focusable as _,
    IntoElement as _, ParentElement as _, ScrollHandle, SharedString, Subscription, WeakEntity,
    Window,
};
use gpui_component::input::{InputEvent, InputState};

use super::MainView;
use super::entry::{answers_for_good, body, pressed};
use super::on_screen::TheKeys;
use super::sidebar::SidebarPane;
use super::sign_in::Button;
use crate::tr;
use crate::ui::ds::components::after_the_caret;
use crate::ui::ds::components::main_window::{
    EntryColumn, EntryShape, EntryTile, EntryTitle, EntryTop, Fact, Facts, MainAction, QuietVerb,
};
use crate::ui::ds::icons::FpIcon;
use crate::ui::vm::main::{
    FolderPage, Naming, Place, RowMark, SidebarItem, SidebarRow, Subject, Zone,
};
use crate::ui::vm::question::Question;

/// The field the name of a folder is written in.
pub(super) struct NameField {
    pub input: Entity<InputState>,
    /// Where the keyboard was in the sidebar or the search, and goes back to.
    came_from: Option<FocusHandle>,
    _subscriptions: [Subscription; 2],
}

/// Where somebody put the keyboard in the sidebar, whatever stands there.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum KeysAt {
    /// The button in the head with the customers in it.
    Head(SharedString),
    /// The row with this number in a zone, or that of the place that is
    /// shown.
    Row(Zone, Option<usize>),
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

    /// How a row is marked. While something else is there instead of the list
    /// none is.
    pub(super) fn mark_of(&self, row: &SidebarRow) -> Option<RowMark> {
        self.vm.mark_of(row).filter(|_| self.list_is_on_screen())
    }

    /// The row of a zone that is marked.
    pub(super) fn marked_in(&self, zone: Zone) -> Option<usize> {
        self.rows_of(zone)
            .position(|row| self.mark_of(row).is_some())
    }

    /// Whether the keys are in the part of the sidebar that scrolls: on one of
    /// its rows, or on the button in one of its heads.
    pub(super) fn keys_are_at_the_folders(&self, window: &Window, cx: &App) -> bool {
        self.zone_focus[Zone::Middle as usize].contains_focused(window, cx)
    }

    /// The row of a zone the keys are on, or come to with Tab: the marked one,
    /// or that of the place from before the search.
    pub(super) fn cursor_in(&self, zone: Zone) -> usize {
        let before = || self.rows_of(zone).position(|row| row.current);
        let marked = self.marked_in(zone).or_else(before);
        let last = self.rows_of(zone).count().saturating_sub(1);
        // A sync can take rows away below the one the keys are on.
        let cursor = self.cursors[zone as usize].or(marked).unwrap_or(0);
        cursor.min(last)
    }

    /// The folder the keyboard is on in the sidebar: its row, or the button
    /// in the head with the customers in it.
    pub(super) fn folder_at_the_keys(&self, window: &Window, cx: &App) -> Option<SharedString> {
        let item = self.item_at_the_keys(self.sidebar_pane.read(cx), window)?;
        item.folder().map(|id| id.to_string().into())
    }

    /// What the row or the head stands for that the keyboard is on. The
    /// buttons beside them are neither.
    pub(super) fn item_at_the_keys(
        &self,
        pane: &SidebarPane,
        window: &Window,
    ) -> Option<&SidebarItem> {
        match self.keys_at(pane, window)? {
            KeysAt::Head(folder) => {
                let rows = &self.vm.sidebar()?.rows;
                let items = rows.iter().map(|row| &row.item);
                items
                    .filter(|item| matches!(item, SidebarItem::Head(_)))
                    .find(|item| item.folder() == Some(&folder))
            }
            KeysAt::Row(zone, _) => {
                let row = self.rows_of(zone).nth(self.cursor_in(zone))?;
                Some(&row.item)
            }
        }
    }

    pub(super) fn keys_at(&self, pane: &SidebarPane, window: &Window) -> Option<KeysAt> {
        let head = pane.head_at_the_keys(window).map(KeysAt::Head);
        head.or_else(|| {
            let zones = [Zone::Top, Zone::Middle, Zone::Foot];
            let zone = zones
                .into_iter()
                .find(|zone| self.zone_focus[*zone as usize].is_focused(window))?;
            Some(KeysAt::Row(zone, self.cursors[zone as usize]))
        })
    }

    /// The buttons of the heads go with the heads. When the one the keyboard
    /// is on goes, the rows have it: it is in the sidebar still, and what it
    /// is on now somebody has to read first.
    pub(super) fn heads_follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rows = self.vm.sidebar().map(|sidebar| sidebar.rows.iter());
        let heads: Vec<SharedString> = rows
            .into_iter()
            .flatten()
            .filter(|row| matches!(row.item, SidebarItem::Head(_)))
            .filter_map(|row| Some(row.folder()?.to_string().into()))
            .collect();
        let middle = Zone::Middle as usize;
        let rows = KeysAt::Row(Zone::Middle, self.cursors[middle]);
        let lost = self
            .sidebar_pane
            .update(cx, |pane, cx| pane.heads_are(heads, rows, window, cx));
        if lost {
            window.focus(&self.zone_focus[middle], cx);
        }
    }

    /// Whether ⇧⌘N does what the button in the head of a group does, which
    /// makes a folder in `inside`. Only that one shows the keys.
    pub(super) fn new_folder_comes_into(
        &self,
        inside: Option<&SharedString>,
        pane: &SidebarPane,
        window: &Window,
    ) -> bool {
        self.next_folder_in(pane, window) == inside.map(|id| &**id)
    }

    /// The folder ⇧⌘N makes the next one in: beside the one whose name is
    /// written, or else in the one whose menu is open or the keyboard is on.
    /// `None` is the top of the vault.
    fn next_folder_in(&self, pane: &SidebarPane, window: &Window) -> Option<&str> {
        match (self.vm.naming(), &self.row_menu) {
            (Some(Naming::New { inside }), _) => inside.as_deref(),
            (Some(Naming::Folder(_)), _) => None,
            (None, Some(menu)) => match &menu.about {
                Subject::Folder(folder) => Some(folder),
                _ => None,
            },
            (None, None) => self.item_at_the_keys(pane, window)?.folder(),
        }
    }

    /// Puts the keyboard on the row of a folder, or on the button in its
    /// head, if it has one of them.
    fn keys_go_to(&mut self, folder: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let at = self
            .rows_of(Zone::Middle)
            .position(|row| row.folder() == Some(folder));
        if at.is_some() {
            self.cursors[Zone::Middle as usize] = at;
            window.focus(&self.zone_focus[Zone::Middle as usize], cx);
            return true;
        }
        let head = self.sidebar_pane.read(cx).head_focus(folder);
        head.inspect(|focus| window.focus(focus, cx)).is_some()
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
    /// folder does, which shows the same keys. While the name of a new one is
    /// written it is the next one beside that. In the list of the places of the
    /// form it is the folder that list offers.
    pub(super) fn begin_folder_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.new_folder_goes_into().is_some() {
            self.new_folder(window, cx);
            return;
        }
        if self.vm.naming().is_none() && self.the_keys_mean(window, cx) == TheKeys::Nothing {
            return;
        }
        let inside = self.next_folder_in(self.sidebar_pane.read(cx), window);
        let inside = inside.map(|id| id.to_string().into());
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
        if !self.is_shown() || self.is_covered(cx) {
            return;
        }
        self.put_away(window, cx);
        self.close_list(false, window, cx);
        // Where a name that was written until now has left it.
        let came_from = self.comes_from(window, cx);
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
            came_from,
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
        let waits = self.is_covered(cx) || self.mouse_is_down || !window.is_window_active();
        if self.naming.is_some() && !waits && !self.name_has_focus(window, cx) {
            self.end_name(true, window, cx);
        }
    }

    /// Ends the naming of a folder. With `keep` it gets the name that is
    /// written, if there is one. When the field had the keyboard, that goes
    /// on to the row of the folder, or back to where it was. `false`: the
    /// vault did not take the name, and the head of the list says why.
    pub(super) fn end_name(
        &mut self,
        keep: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let had_focus = self.name_has_focus(window, cx);
        let Some(field) = self.naming.take() else {
            return true;
        };
        let naming = self.vm.naming().cloned();
        self.vm.name_folder(None);
        let name = field.input.read(cx).value().trim().to_string();
        let naming = naming.filter(|_| keep && !name.is_empty());
        let to_name = naming.is_some();
        let named = naming.and_then(|naming| self.name_it(naming, &name, cx));
        let is_kept = named.is_some() || !to_name;
        self.settle(window, cx);
        self.draw_sidebar(cx);
        self.draw_rows(cx);
        if had_focus {
            let there = named.is_some_and(|folder| self.keys_go_to(&folder, window, cx));
            if !there {
                self.give_back(field.came_from.as_ref(), window, cx);
            }
        }
        is_kept
    }

    /// Another window leads to another vault now, and the field goes with
    /// this one. A press in this window would have taken the keyboard out of
    /// it and so kept the name. From elsewhere it still waits, and is kept
    /// here, also under a dialog. `false` as for [`Self::end_name`].
    pub(crate) fn keep_the_name(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.end_name(true, window, cx)
    }

    /// Writes the name into the vault, and returns the folder that has it.
    /// When that does not work, the head of the list says why.
    fn name_it(
        &mut self,
        naming: Naming,
        name: &str,
        cx: &mut Context<Self>,
    ) -> Option<SharedString> {
        // Never into another vault than the one it was written for.
        if !self.is_the_open_vault(cx) {
            return None;
        }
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
        // The head of the list says how to take it back.
        self.leave_news(cx);
        self.acted(window, cx);
        let Some(key) = self.vm.folder_key(folder) else {
            return;
        };
        if self.vm.trash_is_off() {
            let place = Place::Group(folder.to_string());
            let asks = move |main: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                main.told = None;
                main.vm.answer_no();
                main.go_to(place, window, cx);
                main.vm.pick(&key);
                let asks = main.vm.to_delete(main.state.read(cx), &key);
                main.deleting = asks.map(Question::new);
                main.opens_over_the_page();
                main.settle(window, cx);
                main.show_question(cx);
            };
            self.leave_then(asks, window, cx);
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
    let (mark, vault) = main.who_sees_it(&page.vault);
    let title = EntryTitle::new(
        "main-title",
        shape,
        EntryTile::new(FpIcon::Folder),
        page.name.clone(),
    )
    .who(mark, vault)
    .what(page.what());
    let pressed = |button| pressed(this, &page.key, button);
    let action = if main.asks_to_delete(&page.key) {
        answers_for_good(main, this, shape, page.question(), pressed)
    } else {
        MainAction::new("main-action", shape, tr!("main.action.restore"))
            .on_click(pressed(Button::Main))
            .second(
                QuietVerb::new("main-second", tr!("main.action.delete_forever"))
                    .focus_handle(main.second_focus.clone())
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
