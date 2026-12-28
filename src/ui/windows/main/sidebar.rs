//! The places at the side, the state of the sync, and the lock.
//!
//! The model says which rows there are. A row shows the number of its entries
//! nowhere: the head of the list does, for the place that is shown. A vault
//! that others get to has two rings, and everybody's own has one.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, ElementId, FocusHandle, InteractiveElement as _,
    IntoElement as _, Pixels, Point, Render, ScrollHandle, SharedString, Styled as _, WeakEntity,
    Window, div, point, prelude::ParentElement as _, px,
};

use super::folders::KeysAt;
use super::on_screen::{Drawn, TheKeys, ThePlaces};
use super::{MainView, on};
use crate::app::actions::{
    InstallUpdate, MainToggleSidebar, OpenSettings, OpenSyncSettings, OpenVaultSwitcher,
    RestartToUpdate, SaveVault, SyncNow,
};
use crate::app::read::VaultStanding;
use crate::app::{SyncFailure, SyncQuestion};
use crate::news::About;
use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::components::Chest;
use crate::ui::ds::components::main_window::{
    Carried, HintLine, Measured, PlaceRow, PlaceZone, Sidebar, SyncLine, SyncState as Mark, Tool,
    VaultMark, ZoneHead, places_to_draw,
};
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::vm::main::{
    Adds, EndSign, Place, RowMark, SidebarGroup, SidebarItem, SidebarRow, SidebarVm, Subject,
    SyncState, UpdateHint, Zone,
};
use crate::ui::vm::news::NewsLine;
use crate::ui::vm::save::InTheBar;

pub(super) struct SidebarPane {
    main: WeakEntity<MainView>,
    scroll: ScrollHandle,
    /// A search has marked another row, which is still to come into view, and
    /// where the rows were then.
    another_mark: Rc<Cell<bool>>,
    marked_from: Point<Pixels>,
    /// The place that was shown when the search began, and where the rows were
    /// then.
    before_search: Option<(Place, Point<Pixels>)>,
    /// The stop for Tab of the button in each head with customers under it,
    /// and which folder that is.
    heads: Vec<(SharedString, FocusHandle)>,
    /// Where the row or the head is that the keyboard is on.
    at_the_keys: Measured,
    /// What the last frame showed: where the keyboard was, what was there,
    /// and all rows.
    keys: Option<KeysAt>,
    pub shown_item: Drawn<SidebarItem>,
    pub shown_places: Drawn<ThePlaces>,
    /// The plus over the vaults: its stop for Tab, and where it is.
    pub new_vault: FocusHandle,
    pub new_vault_at: Measured,
    /// Where the line of the sync is.
    pub foot_at: Measured,
    #[cfg(test)]
    pub drawn: usize,
    /// How many rows the last frame has.
    #[cfg(test)]
    pub rows: Cell<usize>,
    /// Where the marked row of the part that scrolls was drawn last.
    #[cfg(test)]
    pub marked_at: Measured,
}

impl SidebarPane {
    pub fn new(main: WeakEntity<MainView>, cx: &App) -> Self {
        Self {
            main,
            scroll: ScrollHandle::new(),
            another_mark: Rc::default(),
            marked_from: Point::default(),
            before_search: None,
            heads: Vec::new(),
            at_the_keys: Measured::default(),
            keys: None,
            shown_item: Drawn::default(),
            shown_places: Drawn::default(),
            new_vault: cx.focus_handle(),
            new_vault_at: Measured::default(),
            foot_at: Measured::default(),
            #[cfg(test)]
            drawn: 0,
            #[cfg(test)]
            rows: Default::default(),
            #[cfg(test)]
            marked_at: Default::default(),
        }
    }

    pub fn forget(&mut self) {
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.another_mark.set(false);
        self.marked_from = Point::default();
        self.before_search = None;
        self.heads.clear();
        self.at_the_keys.set(None);
        self.keys = None;
        self.shown_item = Drawn::default();
        self.shown_places = Drawn::default();
    }

    /// A search marks another row, or none any more. If it is one of those that
    /// scroll, it comes into view. When the search is over and the window shows
    /// the same place as before, the rows are where they were instead, unless
    /// the keys are among them.
    fn mark_moved(&mut self, place: &Place, searching: bool, has_keys: bool) {
        let comes = if searching {
            let now = || (place.clone(), self.scroll.offset());
            self.before_search.get_or_insert_with(now);
            true
        } else {
            match self.before_search.take() {
                Some((shown, offset)) if shown == *place => {
                    if !has_keys {
                        self.scroll.set_offset(offset);
                    }
                    false
                }
                Some(_) => true,
                // A press on a row ended the search, and that is where they
                // look.
                None => false,
            }
        };
        self.another_mark.set(comes);
        self.marked_from = self.scroll.offset();
    }

    /// A press on a row, which stays where it is. That goes for what an earlier
    /// search has left to come into view as well: its place can have a row that
    /// does not scroll.
    pub fn stays_put(&mut self) {
        self.before_search = None;
        self.another_mark.set(false);
    }

    /// Whether the marked row is still to come into view. Not any more once
    /// somebody has scrolled since, or has the keys among the rows.
    fn mark_comes(&self, has_keys: bool) -> bool {
        if has_keys || self.scroll.offset() != self.marked_from {
            self.another_mark.set(false);
        }
        self.another_mark.get()
    }

    /// Whether the marked row is still to come into view.
    pub fn has_another_mark(&self) -> bool {
        self.another_mark.get()
    }

    #[cfg(test)]
    pub fn measured(&self) -> Option<Bounds<Pixels>> {
        self.at_the_keys.get()
    }

    #[cfg(test)]
    pub fn scrolled(&self) -> Pixels {
        self.scroll.offset().y
    }

    /// Where the folders and the vaults show. What is scrolled out of it lies
    /// behind the places above and below.
    pub fn scroll_area(&self) -> Bounds<Pixels> {
        self.scroll.bounds()
    }

    /// The heads are those with these folders now. Returns whether one is gone
    /// that had the keyboard. That did not go to `rows` by hand.
    pub fn heads_are(
        &mut self,
        folders: Vec<SharedString>,
        rows: KeysAt,
        window: &Window,
        cx: &App,
    ) -> bool {
        let lost = self
            .head_at_the_keys(window)
            .is_some_and(|folder| !folders.contains(&folder));
        self.heads.retain(|(id, _)| folders.contains(id));
        for folder in folders {
            if self.head_focus(&folder).is_none() {
                self.heads.push((folder, cx.focus_handle()));
            }
        }
        if lost {
            self.keys = Some(rows);
        }
        lost
    }

    pub fn head_focus(&self, folder: &str) -> Option<FocusHandle> {
        let mut heads = self.heads.iter();
        heads
            .find(|(id, _)| id == folder)
            .map(|(_, focus)| focus.clone())
    }

    /// Whether the pointer is so `near` one of the ends of the places that they
    /// scroll, and whether they go down then. They end somewhere.
    pub fn scrolls_by(&self, window: &Window, near: f32) -> Option<bool> {
        let (places, at) = (self.scroll_area(), window.mouse_position());
        if !places.contains(&at) {
            return None;
        }
        let gone = -self.scroll.offset().y;
        if at.y < places.top() + px(near) {
            (gone > px(0.)).then_some(false)
        } else if at.y > places.bottom() - px(near) {
            (gone < self.scroll.max_offset().y).then_some(true)
        } else {
            None
        }
    }

    /// Scrolls the places, down with a positive number.
    pub fn scroll_a_bit(&self, by: f32) {
        let gone = -self.scroll.offset().y + px(by);
        let gone = gone.clamp(px(0.), self.scroll.max_offset().y);
        self.scroll.set_offset(point(px(0.), -gone));
    }

    /// Whether `focus` is that of a button in one of the heads.
    pub fn has_stop(&self, focus: &FocusHandle) -> bool {
        *focus == self.new_vault || self.heads.iter().any(|(_, own)| own == focus)
    }

    /// The folder whose name stands in the head the keyboard is in.
    pub fn head_at_the_keys(&self, window: &Window) -> Option<SharedString> {
        let focused = |(_, focus): &&(SharedString, FocusHandle)| focus.is_focused(window);
        self.heads.iter().find(focused).map(|(id, _)| id.clone())
    }
}

/// The id of a row. It goes with what the row stands for: rows come and go
/// between the press of a button and its end, and the click means the one it
/// began on.
fn row_id(item: &SidebarItem) -> ElementId {
    let own = match item {
        SidebarItem::Place(Place::Group(id)) => id.clone(),
        SidebarItem::Vault { path, .. } => path.to_string_lossy().into_owned(),
        other => format!("{other:?}"),
    };
    (ElementId::from("main-place"), SharedString::from(own)).into()
}

/// What the menu of a row is about. The places that are always there have
/// none.
fn subject(item: &SidebarItem) -> Option<Subject> {
    match item {
        SidebarItem::Place(Place::Group(id)) => Some(Subject::Folder(id.clone().into())),
        SidebarItem::Head(Some(Adds::Folder(Some(id)))) => Some(Subject::Folder(id.clone())),
        SidebarItem::Head(Some(Adds::Vault)) | SidebarItem::AddVault => Some(Subject::NewVault),
        SidebarItem::Vault { path, .. } => Some(Subject::Vault(path.clone())),
        _ => None,
    }
}

impl MainView {
    /// The row or the head of the sidebar the keyboard is on, if it has a
    /// menu, and where it is.
    pub(super) fn row_at_the_keys(
        &self,
        window: &Window,
        cx: &App,
    ) -> Option<(Subject, Bounds<Pixels>)> {
        let pane = self.sidebar_pane.read(cx);
        let about = subject(self.item_at_the_keys(pane, window)?)?;
        Some((about, pane.at_the_keys.get()?))
    }

    /// A search marks another row of the sidebar, or none any more. Tab comes
    /// to that one then, wherever the keys stood in there before.
    pub(super) fn the_mark_moved(&mut self, window: &Window, cx: &mut Context<Self>) {
        let has_keys = self.keys_are_at_the_folders(window, cx);
        for (cursor, focus) in self.cursors.iter_mut().zip(&self.zone_focus) {
            if !focus.is_focused(window) {
                *cursor = None;
            }
        }
        let (place, searching) = (self.vm.place().clone(), self.vm.is_searching());
        self.sidebar_pane
            .update(cx, |pane, _| pane.mark_moved(&place, searching, has_keys));
        self.draw_sidebar(cx);
    }

    pub(super) fn open_row(
        &mut self,
        item: &SidebarItem,
        click: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A row went by itself, and another one is where the keyboard is.
        let by_key = matches!(click, ClickEvent::Keyboard(_));
        if by_key && self.the_keys_mean(window, cx) == TheKeys::Nothing {
            return;
        }
        // What these two open lies over the window. Whoever came by key is at the
        // row again afterwards.
        match item {
            SidebarItem::AddVault => {
                self.back_to_the_list(click, window, cx);
                self.menu_of_a_new_vault(click, window, cx);
                return;
            }
            SidebarItem::Vault {
                standing: VaultStanding::Shown,
                ..
            } if self.leads_to_other_vaults() => {
                self.back_to_the_list(click, window, cx);
                self.came_from = window.focused(cx).filter(|_| by_key);
                window.dispatch_action(Box::new(OpenVaultSwitcher), cx);
                return;
            }
            _ => {}
        }
        self.cursors = [None; 3];
        match item {
            SidebarItem::Head(_) | SidebarItem::Draft | SidebarItem::AddVault => return,
            // The keyboard goes to its name.
            SidebarItem::NewFolder => {
                self.begin_folder(None, window, cx);
                return;
            }
            SidebarItem::Place(place) => self.open_place(place.clone(), true, window, cx),
            SidebarItem::Differences => self.open_differences(None, window, cx),
            SidebarItem::Security => self.open_security(window, cx),
            SidebarItem::Vault {
                standing: VaultStanding::Shown,
                ..
            } => self.open_place(Place::AllItems, true, window, cx),
            SidebarItem::Vault { path, .. } => self.open_vault(path.clone(), window, cx),
        }
        self.draw_sidebar(cx);
        self.back_to_the_list(click, window, cx);
    }

    /// Whether the row of the shown vault leads to other ones.
    fn leads_to_other_vaults(&self) -> bool {
        let sidebar = self.vm.sidebar();
        sidebar.is_some_and(|sidebar| sidebar.rows.iter().any(|row| row.shown))
    }

    /// Folds a folder of the middle zone, or unfolds it. Rows come and go
    /// with that: after a click nobody is at one of them with the keys, and
    /// they mean the list again.
    fn fold(
        &mut self,
        folder: &str,
        click: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(click, ClickEvent::Mouse(_)) {
            self.cursors[Zone::Middle as usize] = None;
        }
        self.state
            .update(cx, |state, cx| state.toggle_group_expanded(folder, cx));
        self.back_to_the_list(click, window, cx);
    }

    fn move_cursor(&mut self, zone: Zone, to: usize, cx: &mut Context<Self>) {
        self.cursors[zone as usize] = Some(to);
        self.draw_sidebar(cx);
    }

    /// What to do about a save that failed: the sheet that says all of it, or
    /// the question when the same thing was changed twice.
    pub(super) fn about_the_failed_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(unsaved) = self.vm.unsaved() else {
            return;
        };
        match InTheBar::of(unsaved.trouble) {
            InTheBar::WhatToDo => {
                let advice = self.host.save_advice.clone();
                window.defer(cx, move |window, cx| advice(window, cx));
            }
            InTheBar::Choose if self.go_and_decide(window, cx) => {}
            // Nobody has looked what it is about since the window is there. A
            // save does, and the sidebar says it then.
            InTheBar::Choose => self.leave_then(
                |_, window, cx| window.dispatch_action(Box::new(SaveVault), cx),
                window,
                cx,
            ),
        }
    }

    /// What a press on the line of the sync does. `None` while there is
    /// nothing to do but wait.
    fn sync_press(state: SyncState) -> Option<SyncPress> {
        Some(match state {
            SyncState::Silent | SyncState::Running | SyncState::Saving => return None,
            SyncState::UpToDate(_) | SyncState::Offline | SyncState::Failed(SyncFailure::Other) => {
                |_, _, window, cx| window.dispatch_action(Box::new(SyncNow), cx)
            }
            SyncState::SignInNeeded => Self::sign_in_at_the_foot,
            SyncState::NotSaved => |main, _, window, cx| main.about_the_failed_save(window, cx),
            SyncState::Undecided => |main, _, window, cx| {
                if !main.go_and_decide(window, cx) {
                    window.dispatch_action(Box::new(SyncNow), cx);
                }
            },
            // The settings of the vault have the question and its answers, and
            // say what the sync waits for. Where it failed for a reason with a
            // name, another try comes too early or finds the same again, and they
            // say what helps.
            SyncState::Asks(_) | SyncState::Waiting | SyncState::Failed(_) => {
                |_, _, window, cx| window.dispatch_action(Box::new(OpenSyncSettings), cx)
            }
        })
    }
}

/// What a press on the line of the sync does.
type SyncPress = fn(&mut MainView, &ClickEvent, &mut Window, &mut Context<MainView>);

/// Opens the menu about `about` at the pointer.
fn opens_menu(
    this: &WeakEntity<MainView>,
    about: Subject,
) -> impl Fn(&Point<Pixels>, &mut Window, &mut App) + 'static {
    on(this, move |main, at: &Point<Pixels>, window, cx| {
        main.open_row_menu(about.clone(), *at, None, window, cx);
    })
}

fn place_row(main: &MainView, this: &WeakEntity<MainView>, row: &SidebarRow, cx: &App) -> PlaceRow {
    let id = row_id(&row.item);
    if let Some(field) = main.naming.as_ref().filter(|_| row.naming) {
        return PlaceRow::new(id, tr!("main.folder.name"))
            .depth(row.indent)
            .naming(&field.input);
    }
    let mark = main.mark_of(row);
    let mut drawn = PlaceRow::new(id, row.name.clone())
        .depth(row.indent)
        .current(mark == Some(RowMark::Shown))
        .on_open(on(this, {
            let item = row.item.clone();
            move |main, click, window, cx| main.open_row(&item, click, window, cx)
        }));
    if row.shown {
        drawn = drawn
            .shown(tr!("main.line.shown"))
            .chooses(tr!("main.sidebar.switches_the_vault"));
    }
    if mark == Some(RowMark::HasTheMatch) {
        drawn = drawn.has_match(tr!("main.place.has_match"));
    }
    if let Some(about) = subject(&row.item) {
        drawn = drawn
            .held(main.has_its_menu(&about))
            .on_menu(opens_menu(this, about));
    }
    drawn = match &row.item {
        SidebarItem::Place(Place::AllItems) => drawn.glyph(FpIcon::AllEntries),
        SidebarItem::Place(Place::Favorites) => drawn.glyph(FpIcon::Star),
        SidebarItem::Place(Place::RecentlyUsed) => drawn.glyph(FpIcon::Clock),
        SidebarItem::Place(Place::Trash) => drawn.glyph(FpIcon::Trash),
        SidebarItem::Differences => drawn.glyph(FpIcon::StatusDecision),
        SidebarItem::Security => drawn.glyph(FpIcon::Security),
        SidebarItem::Vault { .. } if row.shared => {
            drawn.shared_vault(tr!("main.place.vault_shared"))
        }
        SidebarItem::Vault { .. } => drawn.vault(VaultMark::own()),
        SidebarItem::NewFolder | SidebarItem::AddVault => drawn.glyph(FpIcon::Plus),
        SidebarItem::Place(_) | SidebarItem::Head(_) | SidebarItem::Draft => drawn,
    };
    if let Some(words) = &row.words {
        drawn = drawn.words(words.clone());
        if let Some(count) = row.count {
            drawn = drawn.or_count(count);
        }
    }
    let drawn = super::drag::takes(drawn, row, main, this);
    match (row.end, &row.item) {
        (Some(EndSign::ShutChest), _) => drawn.sign(shut_chest(cx), tr!("main.place.vault_locked")),
        (Some(EndSign::Attention), _) => drawn.attention(tr!("main.place.vault_attention")),
        (Some(EndSign::SignIn), _) => drawn.attention(tr!("main.sync.sign_in_needed")),
        (Some(EndSign::Decided), _) => {
            let colors = cx.ds().colors;
            let ink = if mark == Some(RowMark::Shown) {
                colors.status_ok_text
            } else {
                colors.ground_text_secondary
            };
            let check = glyph(FpIcon::Check, IconSize::Chip12).text_color(ink.hsla);
            drawn.sign(check, tr!("differences.decided.title"))
        }
        (
            Some(sign @ (EndSign::Folded | EndSign::Unfolded)),
            SidebarItem::Place(Place::Group(folder)),
        ) => drawn.unfolded(
            sign == EndSign::Unfolded,
            on(this, {
                let folder = folder.clone();
                move |main, click, window, cx| main.fold(&folder, click, window, cx)
            }),
        ),
        _ => drawn,
    }
}

/// The line about FerrisPass itself. While its page is open it is the place
/// somebody is at, and nothing to press.
fn news_line(line: &NewsLine, this: &WeakEntity<MainView>) -> HintLine {
    let id = "main-news";
    match line {
        NewsLine::Update(update) => update_line(update, this),
        NewsLine::OfferIsOpen { words, failed } => {
            let line = HintLine::new(id, words.clone()).current(true);
            if *failed { line.failed() } else { line }
        }
        NewsLine::Greeting {
            words,
            is_open: true,
        } => HintLine::new(id, words.clone()).installed().current(true),
        NewsLine::Greeting { words, .. } => HintLine::new(id, words.clone())
            .installed()
            .explains(tr!("news.line.opens"))
            .hide(
                Tool::new("main-news-hide", FpIcon::Close, tr!("news.line.hide"))
                    .on_click(on(this, MainView::hide_the_line)),
            )
            .on_click(on(this, |main, click, window, cx| {
                main.leaves_the_line(click, window, cx);
                main.open_news(About::Running, window, cx);
            })),
    }
}

/// The line about a new version, with what a press on it does.
fn update_line(update: &UpdateHint, this: &WeakEntity<MainView>) -> HintLine {
    let line = HintLine::new("main-update", update.words());
    let line = match update.explains() {
        Some(sentence) => line.explains(sentence),
        None => line,
    };
    match update {
        UpdateHint::Install(_) | UpdateHint::Secure(_) => {
            line.on_click(|_, window, cx| window.dispatch_action(Box::new(InstallUpdate), cx))
        }
        UpdateHint::Restart(_) => {
            line.on_click(|_, window, cx| window.dispatch_action(Box::new(RestartToUpdate), cx))
        }
        UpdateHint::Failed(_) => {
            let line = line.failed();
            line.on_click(on(this, |main, click, window, cx| {
                main.leaves_the_line(click, window, cx);
                main.open_what_failed(window, cx);
            }))
        }
        UpdateHint::Loads(_) => line,
    }
}

fn shut_chest(cx: &App) -> AnyElement {
    glyph(FpIcon::ChestShut, IconSize::Standard16)
        .text_color(cx.ds().colors.ground_text_secondary.hsla)
        .into_any_element()
}

/// The head of a group, with the button that adds to it.
fn zone_head(
    main: &MainView,
    this: &WeakEntity<MainView>,
    row: &SidebarRow,
    pane: &SidebarPane,
    window: &Window,
) -> ZoneHead {
    let mut head = ZoneHead::new(row.name.clone());
    if let Some(field) = main.naming.as_ref().filter(|_| row.naming) {
        return head.naming(tr!("main.folder.name"), &field.input);
    }
    match &row.item {
        SidebarItem::Head(Some(Adds::Folder(inside))) => {
            let words = match inside {
                Some(_) => tr!("main.folder.new_in", folder = row.name),
                None => tr!("main.folder.new"),
            };
            let own = inside.clone().unwrap_or_default();
            let id = ElementId::from((ElementId::from("main-new-folder"), own));
            let mut plus = Tool::new(id, FpIcon::Plus, words).on_click(on(this, {
                let inside = inside.clone();
                move |main, _: &ClickEvent, window, cx| {
                    main.begin_folder(inside.clone(), window, cx);
                }
            }));
            if main.new_folder_comes_into(inside.as_ref(), pane, window) {
                plus = plus.keys("cmd-shift-n");
            }
            let mut heads = pane.heads.iter();
            if let Some((_, focus)) = heads.find(|(id, _)| Some(id) == inside.as_ref()) {
                plus = plus.focus_handle(focus.clone());
                if focus.is_focused(window) {
                    head = head.measured(&pane.at_the_keys);
                }
            }
            if let Some(about) = subject(&row.item) {
                head = head.on_menu(opens_menu(this, about));
            }
            head.adds(plus)
        }
        SidebarItem::Head(Some(Adds::Vault)) => {
            let plus = Tool::new(
                "main-new-vault",
                FpIcon::Plus,
                tr!("main.sidebar.add_vault"),
            )
            .expanded(main.has_its_menu(&Subject::NewVault))
            .focus_handle(pane.new_vault.clone())
            .on_click(on(this, |main, click: &ClickEvent, window, cx| {
                main.menu_of_a_new_vault(click, window, cx);
            }));
            head.on_menu(opens_menu(this, Subject::NewVault))
                .adds(plus)
                .adds_measured(&pane.new_vault_at)
        }
        _ => head,
    }
}

/// The zone `zone` with its rows. The rows under a head are a group.
fn place_zone(
    main: &MainView,
    this: &WeakEntity<MainView>,
    zone: Zone,
    name: SharedString,
    pane: &SidebarPane,
    window: &Window,
    cx: &App,
) -> PlaceZone {
    let id = match zone {
        Zone::Top => "main-places-top",
        Zone::Middle => "main-places-middle",
        Zone::Foot => "main-places-foot",
    };
    let cursor = main.cursor_in(zone);
    let mut drawn = PlaceZone::new(id, name, main.zone_focus[zone as usize].clone())
        .cursor(cursor)
        .on_move({
            let this = this.clone();
            move |to, _, cx| {
                let _ = this.update(cx, |main, cx| main.move_cursor(zone, to, cx));
            }
        });
    let Some(sidebar) = main.vm.sidebar() else {
        return drawn;
    };
    let groups = sidebar.groups.iter();
    let groups: Vec<_> = groups
        .filter(|group| group.zone == zone && !group.rows.is_empty())
        .collect();
    let heights: Vec<(bool, usize)> = groups
        .iter()
        .map(|group| (group.head.is_some(), group.rows.len()))
        .collect();
    let named = named_in(main, sidebar, &groups);
    let marked = main.marked_in(zone).filter(|_| zone == Zone::Middle);
    // While somebody types, every letter can have its first match somewhere
    // else. The rows go to the last one of them. It is among those that are
    // drawn, since Tab comes to it.
    let comes = pane.mark_comes(main.keys_are_at_the_folders(window, cx));
    let rested = main.rested || !main.vm.is_searching();
    if let Some(row) = marked.filter(|_| comes && rested) {
        drawn = drawn.brings(row, &pane.another_mark);
    }
    // Only the zone in the middle scrolls. The vault and the three places at
    // the top and the two at the foot are so few that all are drawn, wherever
    // that one is scrolled to.
    let to_draw = places_to_draw(&heights, cursor, named, &pane.scroll, window);
    let has_keys = main.zone_focus[zone as usize].is_focused(window);
    let mut before = 0;
    for group in groups {
        let all = &sidebar.rows[group.rows.clone()];
        let end = before + all.len();
        let pieces = to_draw.iter();
        let numbers = pieces.flat_map(|piece| piece.start.max(before)..piece.end.min(end));
        let rows = numbers.map(|number| {
            #[cfg(test)]
            pane.rows.update(|rows| rows + 1);
            let row = &all[number - before];
            let mut drawn = place_row(main, this, row, cx).among(row.among);
            #[cfg(test)]
            if marked == Some(number) {
                drawn = drawn.measured(&pane.marked_at);
            }
            if has_keys && number == cursor {
                drawn = drawn.measured(&pane.at_the_keys);
            }
            if row.item == SidebarItem::AddVault {
                drawn = drawn.measured(&pane.new_vault_at);
            }
            (number - before, drawn)
        });
        let head = group.head.map(|head| &sidebar.rows[head]);
        let head = head.map(|head| zone_head(main, this, head, pane, window));
        drawn = drawn.some_rows(head, all.len(), rows.collect());
        before = end;
    }
    drawn
}

/// The row of a zone that gets a name, or the first one under the head that
/// does.
fn named_in(main: &MainView, sidebar: &SidebarVm, groups: &[&SidebarGroup]) -> Option<usize> {
    main.naming.as_ref()?;
    let mut before = 0;
    for group in groups {
        if group.head.is_some_and(|head| sidebar.rows[head].naming) {
            return Some(before);
        }
        let mut rows = sidebar.rows[group.rows.clone()].iter();
        if let Some(at) = rows.position(|row| row.naming) {
            return Some(before + at);
        }
        before += group.rows.len();
    }
    None
}

impl Render for SidebarPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl gpui::IntoElement {
        #[cfg(test)]
        {
            self.drawn += 1;
            self.rows.set(0);
            self.marked_at.set(None);
        }
        let around = div().size_full();
        let this = self.main.clone();
        let Some(main) = this.upgrade() else {
            return around;
        };
        // The row the keyboard is on says it anew, if there is one.
        self.at_the_keys.set(None);
        let main = main.read(cx);
        if !main.covered {
            let (now, rests) = (cx.background_executor().now(), main.noticed.rests);
            // With the keyboard where it was, another row is there because
            // they moved.
            let keys = main.keys_at(self, window);
            let moved = self.keys != keys;
            self.keys = keys;
            let rests_there = if moved { Duration::ZERO } else { rests.places };
            let item = main.item_at_the_keys(self, window).cloned();
            self.shown_item.shows(item, rests_there, now);
            self.shown_places
                .shows(main.the_places(), rests.places, now);
        }
        let Some(vm) = main.vm.sidebar() else {
            return around;
        };
        let zone = |zone, name| place_zone(main, &this, zone, name, self, window, cx);
        let colors = cx.ds().colors;
        let chest = Chest::new(("main-lock", 0_u64))
            .inks(colors.ground_text_secondary.hsla, colors.ground_text.hsla);
        let mut bar = Sidebar::new("main-sidebar", tr!("main.region.places"))
            .top(zone(Zone::Top, tr!("main.region.overview")))
            .middle(zone(Zone::Middle, tr!("main.region.folders_and_vaults")).scrolls(&self.scroll))
            .bottom(zone(Zone::Foot, tr!("glossary.trash")))
            .settings(
                // What the menu calls it, and what it does there.
                Tool::new("main-settings", FpIcon::Settings, tr!("menu.app.settings"))
                    .keys("cmd-,")
                    .on_click(on(&this, |main, click: &ClickEvent, window, cx| {
                        window.dispatch_action(Box::new(OpenSettings), cx);
                        main.back_to_the_list(click, window, cx);
                    })),
            )
            .lock(
                Tool::drawn("main-lock", chest, tr!("main.sidebar.lock_all"))
                    .keys("cmd-l")
                    .on_click(on(&this, |main, click: &ClickEvent, window, cx| {
                        // Locking takes this view down, so it has to be over.
                        // The shell asks the editor first.
                        let (lock, click) = (main.host.lock.clone(), click.clone());
                        window.defer(cx, move |window, cx| lock(&click, window, cx));
                    })),
            );
        if !main.starts() {
            bar = bar.tool(
                Tool::new(
                    "main-hide-sidebar",
                    FpIcon::Sidebar,
                    tr!("main.sidebar.hide"),
                )
                .keys("ctrl-cmd-s")
                .on_click(|_, window, cx| window.dispatch_action(Box::new(MainToggleSidebar), cx)),
            );
        }
        if let Some(line) = &vm.news {
            bar = bar.hint(news_line(line, &this));
        }
        let said = vm.sync == SyncState::NotSaved && main.says_what_failed(cx);
        if let Some(words) = vm.sync_text.as_ref().filter(|_| !said) {
            let mark = match vm.sync {
                SyncState::UpToDate(_) | SyncState::Silent => Mark::UpToDate,
                SyncState::Running | SyncState::Saving => Mark::Running,
                SyncState::SignInNeeded => Mark::SignInNeeded,
                SyncState::Asks(SyncQuestion::Cost { .. }) => Mark::DecisionNeeded,
                SyncState::Offline
                | SyncState::Failed(_)
                | SyncState::Asks(SyncQuestion::OtherPassword) => Mark::Offline,
                SyncState::Waiting | SyncState::Undecided => Mark::Waiting,
                SyncState::NotSaved => Mark::NotSaved,
            };
            let line = SyncLine::new("main-sync", mark, words.clone());
            let mut line = line.or_shorter(vm.sync.shorter());
            if let Some(press) = MainView::sync_press(vm.sync) {
                line = line.on_click(on(&this, move |main, click: &ClickEvent, window, cx| {
                    press(main, click, window, cx);
                }));
            }
            let line = line
                .open(main.has_its_menu(&Subject::Accounts))
                .measured(&self.foot_at);
            bar = bar.sync(line);
        }
        around
            .child(bar)
            .on_drag_move::<Carried>(on(&this, |main, _, window, cx| {
                main.goes_on_with_it(window, cx);
            }))
    }
}
