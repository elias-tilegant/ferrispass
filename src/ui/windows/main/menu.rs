//! The menus of the window: which kinds the list shows, what else can be
//! done with an entry, and the menu of a row for the right mouse button.
//!
//! The first two hang under the button that opened them, the last one at the
//! pointer, or under its row when ⌃Return opened it. The arrow keys move in a
//! menu, Return runs a row, and Escape or a click elsewhere closes it. While
//! it is open it has the keyboard, so that VoiceOver is in it.
//!
//! What a menu offers and what each command is called comes from the one
//! list of commands (`app::registry`). The menu of a row has nothing that is
//! only in there.

use std::ops::Range;
use std::path::PathBuf;
use std::time::Instant;

use gpui::{
    Anchor, AnyElement, App, BoxShadow, ClickEvent, Context, FocusHandle, InteractiveElement as _,
    IntoElement as _, ParentElement as _, Pixels, Point, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, accesskit, anchored,
    deferred, div, point, prelude::FluentBuilder as _, px,
};

use super::commands::Then;
use super::edit::Begin;
use super::on_screen::TheKeys;
use super::{MainView, on};
use crate::app::actions::{
    AddSharePointVault, CreateVault, LockVault, OpenReconnect, OpenVault,
    PerformAutoTypeForSelected, SyncNow,
};
use crate::app::registry::CommandId;
use crate::platform::key_repeat;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::aid::AidAction as _;
use crate::ui::ds::components::Shortcut;
use crate::ui::ds::components::main_window::{DRAWN_WHOLE, brought_into_view, prose, rows_to_draw};
use crate::ui::ds::icons::{FpIcon, IconSize, glyph};
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::{MEDIUM, TextStyle, TextStyled as _, tabular_figures, u};
use crate::ui::vm::main::{
    Does, EntryKey, FieldId, MenuCommand, Narrow, PressedBy, SignedOut, Subject, SyncState,
    asks_for_an_account, name_of_the_list, signed_out,
};
use crate::ui::vm::question::QUESTION_RESTS;
use crate::ui::windows::connect::{self, About};
use crate::ui::windows::settings::{self, Place};
use crate::{tp, tr};

/// How wide a menu is, in points.
pub(super) const WIDTH: f32 = 240.;

/// The same of the list of accounts.
const ACCOUNTS: f32 = 300.;

/// The room for a check mark in front of the rows, and what it takes with the
/// gap after it.
const MARK: f32 = 16.;
pub(super) const MARKED: f32 = MARK + dimension::SPACE_8;

/// How high a menu grows before it scrolls, in points. Every command of an
/// entry has room in it, and it has room in the lowest window.
const HEIGHT: f32 = 460.;

/// Which menu is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MenuKind {
    /// The kinds and what else the list can be narrowed to.
    Kinds,
    /// What else to do with the entry.
    Entry,
    /// What can be done with a row of the list or of the sidebar.
    Row,
}

/// The open menu, and the row the keys are on, if they are on one: a menu
/// that opened at the pointer waits for either to move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct OpenMenu {
    pub kind: MenuKind,
    pub at: Option<usize>,
}

/// The menu of a row, while it is open.
pub(super) struct RowMenu {
    pub about: Subject,
    /// Its upper left corner in the window.
    hangs: Point<Pixels>,
    /// Where the keyboard was in the sidebar or the search. It goes back
    /// there, and to the list from everywhere else.
    came_from: Option<FocusHandle>,
    /// What [`Subject::Accounts`] has to choose from.
    accounts: Vec<SignedOut>,
}

/// What a row does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Runs {
    Show(Option<Narrow>),
    Command(CommandId),
    /// Somebody signs in again for this vault, and all others of its account.
    SignIn(PathBuf),
    /// Its page in the settings.
    ShowTheVault(PathBuf),
}

pub(super) struct MenuRow {
    pub label: SharedString,
    /// A second line.
    about: Option<SharedString>,
    pub runs: Runs,
    /// The keys that do the same.
    keys: Option<&'static str>,
    pub count: Option<usize>,
    pub chosen: Option<bool>,
    /// A line stands before it.
    apart: bool,
}

impl From<MenuCommand> for MenuRow {
    fn from(command: MenuCommand) -> Self {
        Self {
            label: command.label,
            about: None,
            runs: Runs::Command(command.id),
            keys: command.keys,
            count: None,
            chosen: command.chosen,
            apart: command.apart,
        }
    }
}

impl From<&SignedOut> for MenuRow {
    fn from(account: &SignedOut) -> Self {
        let vault = account.vault.clone();
        Self {
            label: account.name.clone(),
            about: Some(account.about.clone()),
            runs: match account.can_sign_in {
                true => Runs::SignIn(vault),
                false => Runs::ShowTheVault(vault),
            },
            keys: None,
            count: None,
            chosen: None,
            apart: false,
        }
    }
}

impl MainView {
    /// The rows of a menu, or none when there is nothing to choose from.
    pub(super) fn menu_rows(&self, kind: MenuKind) -> Vec<MenuRow> {
        let commands = match kind {
            MenuKind::Kinds => {
                let Some(head) = self.vm.list().map(|list| &list.head) else {
                    return Vec::new();
                };
                let begins_the_tags = |at: usize| {
                    let is_tag = |at: usize| matches!(head.more[at].to, Some(Narrow::Tag(_)));
                    is_tag(at) && at.checked_sub(1).is_none_or(|before| !is_tag(before))
                };
                let more = head.more.iter().enumerate();
                let more = more.map(|(at, choice)| (choice, at == 0 || begins_the_tags(at)));
                return head
                    .kinds
                    .iter()
                    .map(|kind| (kind, false))
                    .chain(more)
                    .map(|(choice, apart)| MenuRow {
                        label: choice.word.clone(),
                        about: None,
                        runs: Runs::Show(choice.to.clone()),
                        keys: None,
                        count: Some(choice.count),
                        chosen: Some(choice.chosen),
                        apart,
                    })
                    .collect();
            }
            MenuKind::Entry if self.the_entry().is_none() => return Vec::new(),
            MenuKind::Entry => self.vm.more_commands(),
            MenuKind::Row => match &self.row_menu {
                Some(menu) if menu.about == Subject::Accounts => {
                    return menu.accounts.iter().map(MenuRow::from).collect();
                }
                Some(menu) => self.vm.commands_of(&menu.about),
                None => Vec::new(),
            },
        };
        commands.into_iter().map(MenuRow::from).collect()
    }

    pub(super) fn menu_is_open(&self, kind: MenuKind) -> bool {
        self.menu.is_some_and(|menu| menu.kind == kind)
    }

    /// Whether the open menu is that of the row for `about`, which stays as
    /// it is under the pointer meanwhile.
    pub(super) fn has_its_menu(&self, about: &Subject) -> bool {
        self.row_menu
            .as_ref()
            .is_some_and(|menu| menu.about == *about)
    }

    /// Whether the open menu has other commands than when it was opened, or none
    /// at all. Such a menu goes: what stands in a row would no longer be what
    /// somebody has read there. Another number beside a kind is the same command.
    pub(super) fn has_other_commands(&self) -> bool {
        let Some(menu) = self.menu else {
            return false;
        };
        let rows = self.menu_rows(menu.kind);
        rows.is_empty() || !rows.iter().map(|row| &row.runs).eq(&self.offers)
    }

    /// The button of a menu was pressed. A press of the mouse outside an open
    /// menu closes it, also one on its own button. The click such a press
    /// ends in closed the menu and does not open it again.
    pub(super) fn toggle_menu(
        &mut self,
        kind: MenuKind,
        click: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.began(click, cx).over == Some(kind) {
            return;
        }
        if self.menu_is_open(kind) {
            self.close_menu(window, cx);
            return;
        }
        let rows = self.menu_rows(kind);
        if rows.is_empty() {
            return;
        }
        let at = rows
            .iter()
            .position(|row| row.chosen == Some(true))
            .unwrap_or(0);
        self.close_menu(window, cx);
        self.begin_menu(OpenMenu { kind, at: Some(at) });
        self.show_in_menu(&rows, at, window);
        self.opens_over_the_page();
        window.focus(&self.menu_focus, cx);
        self.menu_changed(kind, cx);
    }

    /// Every menu begins at its first row, wherever the last one was left.
    fn begin_menu(&mut self, menu: OpenMenu) {
        let rows = self.menu_rows(menu.kind).into_iter();
        self.offers = rows.map(|row| row.runs).collect();
        self.menu = Some(menu);
        self.menu_scroll.set_offset(Point::default());
    }

    /// The right mouse button went down on the row of an entry or a deleted
    /// folder. The menu is about what the page shows, so the row is picked
    /// first, as with a click. An entry of another vault is not on the page
    /// before that vault is, so there the button does what a click does.
    pub(super) fn menu_of_entry(
        &mut self,
        key: &EntryKey,
        hangs: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.click_row(key, window, cx);
        if self.shown() == Some(key) {
            self.open_row_menu(Subject::Shown, hangs, None, window, cx);
        }
    }

    /// Opens the menu of a row with its upper left corner at `hangs`. The
    /// keys begin at the row `at`.
    pub(super) fn open_row_menu(
        &mut self,
        about: Subject,
        hangs: Point<Pixels>,
        at: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // What a menu does with an entry, it does with what is saved.
        if self.is_covered(cx) || about == Subject::Shown && self.is_editing() {
            return;
        }
        self.put_away(window, cx);
        self.catch_up(window, cx);
        if self.vm.commands_of(&about).is_empty() {
            return;
        }
        self.hang_row_menu(about, Vec::new(), hangs, at, window, cx);
    }

    fn hang_row_menu(
        &mut self,
        about: Subject,
        accounts: Vec<SignedOut>,
        hangs: Point<Pixels>,
        at: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.row_menu = Some(RowMenu {
            about,
            hangs,
            came_from: self.comes_from(window, cx),
            accounts,
        });
        self.begin_menu(OpenMenu {
            kind: MenuKind::Row,
            at,
        });
        self.opens_over_the_page();
        window.focus(&self.menu_focus, cx);
        self.menu_changed(MenuKind::Row, cx);
        self.draw_sidebar(cx);
    }

    fn foot_asks_for_a_sign_in(&self) -> bool {
        let sync = self.vm.sidebar().map(|sidebar| sidebar.sync);
        sync == Some(SyncState::SignInNeeded)
    }

    /// The list of accounts is empty once there are others than when it was opened,
    /// or once the foot it hangs over says something else.
    pub(super) fn accounts_follow(&mut self, cx: &App) {
        if !self.has_its_menu(&Subject::Accounts) {
            return;
        }
        let is_asked = self.foot_asks_for_a_sign_in();
        let accounts = is_asked.then(|| signed_out(self.state.read(cx)));
        if let Some(menu) = &mut self.row_menu
            && accounts.as_ref() != Some(&menu.accounts)
        {
            menu.accounts.clear();
        }
    }

    /// The foot of the sidebar was pressed while a sign-in is missing. With one
    /// account there is only one thing to do, and that is for the vault that is
    /// shown. With several of them the foot cannot know which one is meant.
    pub(super) fn sign_in_at_the_foot(
        &mut self,
        click: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.began(click, cx).over == Some(MenuKind::Row) {
            return;
        }
        // VoiceOver presses without a press of the mouse before it.
        if self.has_its_menu(&Subject::Accounts) {
            self.close_menu(window, cx);
            return;
        }
        if self.is_covered(cx) {
            return;
        }
        self.put_away(window, cx);
        self.catch_up(window, cx);
        if !self.foot_asks_for_a_sign_in() {
            return;
        }
        let accounts = signed_out(self.state.read(cx));
        if accounts.len() < 2 {
            match accounts.into_iter().find(|account| !account.can_sign_in) {
                Some(SignedOut { vault, .. }) => settings::open(Some(Place::Vault(vault)), cx),
                None => window.dispatch_action(Box::new(OpenReconnect), cx),
            }
            return;
        }
        let foot = self.sidebar_pane.read(cx).foot_at.get();
        let hangs = foot.map_or_else(|| click.position(), |foot| foot.origin);
        let first = matches!(click, ClickEvent::Keyboard(_)).then_some(0);
        self.hang_row_menu(Subject::Accounts, accounts, hangs, first, window, cx);
    }

    /// The plus over the vaults was pressed, or the row that adds the first
    /// one to the only vault. Its menu hangs below it.
    pub(super) fn menu_of_a_new_vault(
        &mut self,
        click: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The press that ends in this click has closed the menu.
        if self.began(click, cx).over == Some(MenuKind::Row) {
            return;
        }
        let plus = self.sidebar_pane.read(cx).new_vault_at.get();
        let hangs = plus.map_or_else(|| click.position(), |plus| plus.bottom_left());
        // With the mouse nothing is marked before it moves.
        let first = matches!(click, ClickEvent::Keyboard(_)).then_some(0);
        self.open_row_menu(Subject::NewVault, hangs, first, window, cx);
    }

    /// ⌃Return, which is macOS's key for the menu of the right mouse button:
    /// that of the row the keyboard is on.
    pub(super) fn menu_by_key(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Then {
        if key_repeat::is_a_repeat() {
            return Then::Done;
        }
        if self.menu.is_some() {
            self.close_menu(window, cx);
            return Then::Done;
        }
        let first = Some(0);
        if self.in_the_sidebar(window) {
            if self.the_keys_mean(window, cx) == TheKeys::Nothing {
                return Then::Done;
            }
            let Some((about, row)) = self.row_at_the_keys(window, cx) else {
                return Then::GoesOn;
            };
            let hangs = point(row.left() + px(dimension::SPACE_24), row.bottom());
            self.open_row_menu(about, hangs, first, window, cx);
            return Then::Done;
        }
        let selected = self.vm.selected().cloned();
        let Some(key) = selected.filter(|_| self.keys_mean_the_list(window, cx)) else {
            return Then::GoesOn;
        };
        let under = self.rows_pane.update(cx, |rows, cx| {
            cx.notify();
            rows.brings_to(&key)
        });
        if let Some(hangs) = under {
            self.open_row_menu(Subject::Shown, hangs, first, window, cx);
        }
        Then::Done
    }

    /// The one way a menu ends, whatever ends it: the panes that show it are
    /// cached and have to hear of it, and what had the keyboard is gone.
    pub(super) fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.menu.take() else {
            return;
        };
        let row_menu = self.row_menu.take();
        if self.menu_focus.is_focused(window) {
            let came_from = row_menu.as_ref().and_then(|menu| menu.came_from.as_ref());
            self.give_back(came_from, window, cx);
        }
        if row_menu.is_some() {
            self.draw_sidebar(cx);
        }
        self.menu_changed(menu.kind, cx);
    }

    /// A menu goes because something changed: what it was about is gone, or it
    /// has nothing to choose from any more. When that came by itself, the key
    /// that was on its way to it is none for the entry on the page, nor for
    /// what the keyboard is on now.
    pub(super) fn menu_goes(&mut self, by_hand: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.close_menu(window, cx);
        if !by_hand {
            let now = cx.background_executor().now();
            self.keys_wait = Some(now + QUESTION_RESTS);
            self.page_pane.update(cx, |page, _| page.waits_again(now));
            self.the_bar_waits(now);
        }
    }

    /// Draws what the menu hangs in: its pane, or the window.
    fn menu_changed(&self, kind: MenuKind, cx: &mut Context<Self>) {
        match kind {
            MenuKind::Kinds => self.draw_head(cx),
            MenuKind::Entry => self.page_pane.update(cx, |_, cx| cx.notify()),
            MenuKind::Row => cx.notify(),
        }
    }

    /// The pointer moved over the row `at`. There is one mark for the keys
    /// and the pointer, and it goes with the one that moved last.
    fn point_in_menu(&mut self, kind: MenuKind, at: usize, cx: &mut Context<Self>) {
        let there = OpenMenu { kind, at: Some(at) };
        if self.menu_is_open(kind) && self.menu != Some(there) {
            self.menu = Some(there);
            self.menu_changed(kind, cx);
        }
    }

    /// ↑ and ↓ in the open menu. They stop at its ends. From no row they come
    /// to the first and the last one.
    pub(super) fn move_in_menu(&mut self, delta: isize, window: &Window, cx: &mut Context<Self>) {
        self.go_in_menu(window, cx, |at, last| match at {
            Some(at) => at.saturating_add_signed(delta).min(last),
            None if delta > 0 => 0,
            None => last,
        });
    }

    /// Home and End in the open menu.
    pub(super) fn move_to_end_of_menu(
        &mut self,
        last: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.go_in_menu(window, cx, |_, end| if last { end } else { 0 });
    }

    /// Marks the row that `to` makes out of the one with the mark and the last
    /// one.
    fn go_in_menu(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
        to: impl FnOnce(Option<usize>, usize) -> usize,
    ) {
        let Some(menu) = self.menu else {
            return;
        };
        let rows = self.menu_rows(menu.kind);
        let at = to(menu.at, rows.len().saturating_sub(1));
        self.show_in_menu(&rows, at, window);
        let at = Some(at);
        self.menu = Some(OpenMenu { at, ..menu });
        self.menu_changed(menu.kind, cx);
    }

    /// Scrolls the menu to its row `at`, and behind the last one to its end:
    /// what it leaves out is said there. Many tags are more than it has room
    /// for.
    fn show_in_menu(&self, rows: &[MenuRow], at: usize, window: &Window) {
        if rows.len() <= DRAWN_WHOLE || self.has_its_menu(&Subject::Accounts) {
            self.menu_scroll.scroll_to_item(at);
            return;
        }
        // The row has no element yet to scroll to. So many rows are always
        // higher than the menu can get.
        let top = row_tops(rows, window);
        let to = if at + 1 == rows.len() {
            // Too far, and the next frame stops at the end.
            top(rows.len())
        } else {
            let scrolled = scrolled_down(&self.menu_scroll, rows, window);
            let row = (top(at), top(at + 1));
            brought_into_view(scrolled, menu_height(window), row, px(0.))
        };
        self.menu_scroll.set_offset(point(px(0.), -to));
    }

    /// The row `at` of the menu `kind` was chosen, by a press that began at
    /// `began`.
    pub(super) fn run_menu_row(
        &mut self,
        kind: MenuKind,
        at: usize,
        began: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.offers.get(at).cloned() {
            Some(runs) => self.run_in_menu(kind, runs, began, window, cx),
            None => self.close_menu(window, cx),
        }
    }

    /// The same by what the row said when it was drawn. If the menu no longer has
    /// that, nothing happens.
    pub(super) fn run_in_menu(
        &mut self,
        kind: MenuKind,
        runs: Runs,
        began: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // This closes a menu that has other commands by now.
        let means = self.means_the_menu(kind, began, window, cx) && self.offers.contains(&runs);
        let about = self.row_menu.as_ref().map(|menu| menu.about.clone());
        self.close_menu(window, cx);
        if !means {
            return;
        }
        match runs {
            Runs::Show(to) => self.narrow(to, window, cx),
            Runs::Command(id) => {
                let about = about.unwrap_or(Subject::Shown);
                self.run_command(id, &about, began, window, cx);
            }
            Runs::SignIn(vault) => connect::open(About::SignInAgain, vault, cx),
            Runs::ShowTheVault(vault) => settings::open(Some(Place::Vault(vault)), cx),
        }
    }

    /// Runs a command of a menu on what the menu is about. It does what the
    /// key of the command does, except that a key may wait when nobody has
    /// picked the entry: this menu is the one of the entry it hangs on.
    fn run_command(
        &mut self,
        id: CommandId,
        about: &Subject,
        began: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match about {
            Subject::Shown => self.run_on_the_shown(id, began, window, cx),
            Subject::Folder(folder) => match id {
                CommandId::APP_NEW_ENTRY => self.new_entry_in(folder, window, cx),
                CommandId::FOLDER_NEW => self.begin_folder(Some(folder.clone()), window, cx),
                CommandId::FOLDER_RENAME => self.begin_rename(folder, window, cx),
                CommandId::FOLDER_TO_TRASH => self.delete_folder(folder, window, cx),
                _ => {}
            },
            Subject::NewVault => match id {
                CommandId::VAULT_NEW => window.dispatch_action(Box::new(CreateVault), cx),
                CommandId::VAULT_OPEN_FILE => window.dispatch_action(Box::new(OpenVault), cx),
                CommandId::VAULT_ADD_SHAREPOINT => {
                    window.dispatch_action(Box::new(AddSharePointVault), cx);
                }
                _ => {}
            },
            Subject::Vault(path) => match id {
                CommandId::VAULT_SHOW | CommandId::VAULT_UNLOCK => {
                    self.open_vault(path.clone(), window, cx);
                }
                CommandId::VAULT_SIGN_IN => connect::open(About::SignInAgain, path.clone(), cx),
                CommandId::VAULT_SYNC => window.dispatch_action(Box::new(SyncNow), cx),
                CommandId::VAULT_SETTINGS => {
                    settings::open(Some(Place::Vault(path.clone())), cx);
                }
                CommandId::APP_LOCK_ALL => window.dispatch_action(Box::new(LockVault), cx),
                _ => {}
            },
            Subject::Accounts => {}
        }
    }

    fn run_on_the_shown(
        &mut self,
        id: CommandId,
        began: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = self.shown().cloned() else {
            return;
        };
        match id {
            // The page has the answers to its question. No row of a menu is
            // one, so this only brings it back into view.
            CommandId::ENTRY_PRIMARY if self.vm.asks() => self.show_question(cx),
            CommandId::ENTRY_PRIMARY => self.press(PressedBy::Click, began, window, cx),
            CommandId::ENTRY_TYPE => self.hand_on(&PerformAutoTypeForSelected, window, cx),
            CommandId::ENTRY_COPY_USERNAME => self.copy_by_key(FieldId::User, window, cx),
            CommandId::ENTRY_COPY_PASSWORD => self.copy_by_key(FieldId::Password, window, cx),
            CommandId::ENTRY_COPY_CODE => self.copy_by_key(FieldId::Code, window, cx),
            CommandId::ENTRY_COPY_URL => self.copy_by_key(FieldId::Address, window, cx),
            CommandId::ENTRY_EDIT => self.edit_shown(Begin::Name, window, cx),
            CommandId::ENTRY_FAVORITE => self.toggle_star(&key, window, cx),
            CommandId::ENTRY_DUPLICATE => self.duplicate_shown(window, cx),
            CommandId::ENTRY_MOVE => self.edit_shown(Begin::Places, window, cx),
            CommandId::ENTRY_HIDE_NOTICE => {
                if let Some(hidden) = self.vm.notice_is_hidden() {
                    self.hide_shown_notice(!hidden, window, cx);
                }
            }
            CommandId::ENTRY_TO_TRASH => self.delete_shown(window, cx),
            CommandId::TRASH_RESTORE => {
                self.acted(window, cx);
                self.run(&key, Does::Restore, window, cx);
            }
            CommandId::TRASH_DELETE_FOREVER => {
                self.acted(window, cx);
                self.run(&key, Does::DeleteForever, window, cx);
            }
            _ => {}
        }
    }

    /// The menu of a row over the whole window, while it is open.
    pub(super) fn row_menu(
        &self,
        this: &WeakEntity<Self>,
        window: &Window,
        cx: &App,
    ) -> Option<AnyElement> {
        let menu = self.row_menu.as_ref()?;
        let drawn = drawn(self, MenuKind::Row, this, window, cx)?;
        let above = menu.about == Subject::Accounts;
        let hung = anchored()
            .when(above, |this| {
                this.anchor(Anchor::BottomLeft)
                    .offset(point(px(0.), px(-dimension::SPACE_4)))
            })
            .position(menu.hangs)
            .snap_to_window_with_margin(px(dimension::SPACE_8))
            .child(drawn);
        Some(deferred(hung).with_priority(1).into_any_element())
    }
}

/// The open menu `kind`. A menu whose rows went is no empty box.
fn drawn(
    main: &MainView,
    kind: MenuKind,
    this: &WeakEntity<MainView>,
    window: &Window,
    cx: &App,
) -> Option<AnyElement> {
    let open = main.menu.filter(|menu| menu.kind == kind)?;
    let rows = main.menu_rows(kind);
    if rows.is_empty() {
        return None;
    }
    let name = match kind {
        MenuKind::Kinds => tr!("main.kind.any"),
        MenuKind::Entry => tr!("main.tools.more"),
        MenuKind::Row => match &main.row_menu {
            Some(menu) if menu.about == Subject::Accounts => name_of_the_list(&menu.accounts),
            menu => {
                let menu = menu.as_ref();
                let name = menu.and_then(|menu| main.vm.name_of(&menu.about));
                tr!("main.menu.about", name = name.unwrap_or_default())
            }
        },
    };
    let head = main.vm.list().map(|list| &list.head);
    let left_out = match (kind, head) {
        (MenuKind::Kinds, Some(head)) => head.more_left_out,
        _ => 0,
    };
    let of_accounts = main
        .row_menu
        .as_ref()
        .filter(|menu| menu.about == Subject::Accounts);
    let accounts = of_accounts.map(|menu| Accounts {
        asks_for_one: asks_for_an_account(&menu.accounts),
        once_is_enough: menu.accounts.iter().all(|account| account.is_sure),
    });
    let rows = MenuRows {
        rows,
        left_out,
        accounts,
    };
    Some(list(name, rows, open, main, this.clone(), window, cx))
}

/// What a menu shows.
struct MenuRows {
    rows: Vec<MenuRow>,
    /// How many tags there are that have no row.
    left_out: usize,
    accounts: Option<Accounts>,
}

/// The rows are accounts, which can take a question over them and a sentence below.
struct Accounts {
    /// Somebody can sign in for at least one of them.
    asks_for_one: bool,
    /// FerrisPass knows of each row whose vaults it has. Without that somebody
    /// signs in for each vault, and the sentence would not be true.
    once_is_enough: bool,
}

/// How far a menu with these rows is scrolled down in the next frame. It can
/// have become shorter since the last one, or its text smaller, and then it
/// stops at its last row. A line about what is left out comes after that. It is
/// less high than the rows that are drawn around those in view.
fn scrolled_down(scroll: &ScrollHandle, rows: &[MenuRow], window: &Window) -> Pixels {
    let end = row_tops(rows, window)(rows.len());
    (-scroll.offset().y)
        .min(end - menu_height(window))
        .max(px(0.))
}

/// The rows to draw of a menu that is scrolled down by `scrolled`, by their
/// number: all of a few, and of many tags those that can show in the next
/// frame. The row `at` with the mark and those with a line before them are
/// always there.
fn rows_in_view(
    rows: &[MenuRow],
    at: Option<usize>,
    scrolled: Pixels,
    window: &Window,
) -> Vec<Range<usize>> {
    let shows = scrolled..scrolled + menu_height(window);
    let lines = (0..rows.len()).filter(|at| rows[*at].apart);
    rows_to_draw(rows.len(), row_tops(rows, window), [shows], lines.chain(at))
}

/// Where each row begins, from the first line of the menu, and the last one
/// ends. A line that sets a row apart belongs to the row.
fn row_tops(rows: &[MenuRow], window: &Window) -> impl Fn(usize) -> Pixels {
    let points = |points| u(points).to_pixels(window.rem_size());
    let (start, row) = (points(dimension::SPACE_6), row_height(window));
    let line = points(dimension::SPACE_6) * 2. + px(1.);
    let lines: Vec<usize> = (0..rows.len()).filter(|at| rows[*at].apart).collect();
    move |at| {
        let lines = lines.iter().filter(|line| **line < at).count();
        start + row * at as f32 + line * lines as f32
    }
}

/// The most room a menu has for its rows.
fn menu_height(window: &Window) -> Pixels {
    u(HEIGHT).to_pixels(window.rem_size())
}

fn row_height(window: &Window) -> Pixels {
    window.pixel_snap(u(dimension::HEIGHT_ACTION).to_pixels(window.rem_size()))
}

/// The menu `kind` while it is open, hung with its right upper corner under
/// the place this stands in, which has no size. It is drawn over everything.
pub(super) fn hanging(
    main: &MainView,
    kind: MenuKind,
    this: &WeakEntity<MainView>,
    window: &Window,
    cx: &App,
) -> Option<AnyElement> {
    let hung = anchored()
        .anchor(Anchor::TopRight)
        .offset(point(px(0.), px(dimension::SPACE_4)))
        .snap_to_window_with_margin(px(dimension::SPACE_8))
        .child(drawn(main, kind, this, window, cx)?);
    Some(
        div()
            .size_0()
            .child(deferred(hung).with_priority(1))
            .into_any_element(),
    )
}

/// The button `anchor` with its menu under it. The right edges of both are
/// the same.
pub(super) fn with_menu(
    anchor: AnyElement,
    main: &MainView,
    kind: MenuKind,
    this: &WeakEntity<MainView>,
    window: &Window,
    cx: &App,
) -> AnyElement {
    div()
        .debug_selector(|| "fp-menu-button".into())
        .relative()
        .flex_none()
        .child(anchor)
        .children(
            hanging(main, kind, this, window, cx)
                .map(|menu| div().absolute().right_0().bottom_0().child(menu)),
        )
        .into_any_element()
}

fn list(
    name: SharedString,
    MenuRows {
        rows,
        left_out,
        accounts,
    }: MenuRows,
    open: OpenMenu,
    main: &MainView,
    this: WeakEntity<MainView>,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let colors = cx.ds().colors;
    let shadows: Vec<BoxShadow> = colors
        .raised
        .iter()
        .map(|layer| BoxShadow {
            color: layer.color.hsla,
            offset: point(px(0.), px(layer.offset_y)),
            blur_radius: px(layer.blur),
            spread_radius: px(layer.spread),
            inset: layer.inset,
        })
        .collect();
    let of = rows.len();
    // One row with a check mark moves all of them in.
    let marks = rows.iter().any(|row| row.chosen == Some(true));
    let kind = open.kind;
    // The commands are longer than the kinds and keep the room they have.
    let room = if marks && kind != MenuKind::Kinds {
        MARKED
    } else if accounts.is_some() {
        ACCOUNTS - WIDTH
    } else {
        0.
    };
    let scrolled = scrolled_down(&main.menu_scroll, &rows, window);
    // They are higher than what the sums are for, and few.
    let pieces = match &accounts {
        Some(_) => std::iter::once(0..of).collect(),
        None => rows_in_view(&rows, open.at, scrolled, window),
    };
    let not_drawn = |rows: usize| {
        let room = div().flex_none().h(row_height(window) * rows as f32);
        (rows > 0).then(|| room.into_any_element())
    };
    let line = |id: &'static str, style: TextStyle, words: SharedString| {
        div()
            .debug_selector(move || id.into())
            .flex_none()
            .p(u(dimension::SPACE_8))
            .text_style(style)
            .text_color(colors.text_secondary.hsla)
            .child(prose(words))
            .into_any_element()
    };
    let mut content: Vec<AnyElement> = Vec::new();
    let mut next = 0;
    for (at, row) in rows.into_iter().enumerate() {
        if !pieces.iter().any(|piece| piece.contains(&at)) {
            continue;
        }
        content.extend(not_drawn(at - next));
        next = at + 1;
        content.push(menu_row(row, at, of, marks, open, &this, cx));
    }
    content.extend(not_drawn(of - next));
    content.extend((left_out > 0).then(|| {
        let words = tp!("main.kind.more_tags", left_out);
        line("fp-main-menu-left-out", TextStyle::Caption, words)
    }));
    let menu = div()
        .id("main-menu")
        .debug_selector(|| "fp-main-menu".into())
        .role(Role::Menu)
        .aria_label(name.clone())
        .track_focus(&main.menu_focus)
        .occlude()
        .flex()
        .flex_col()
        .w(u(WIDTH + room))
        .max_h(u(HEIGHT))
        .p(u(dimension::SPACE_6))
        .rounded(px(dimension::RADIUS_LG))
        .bg(colors.bg_elevated.hsla)
        .shadow(shadows)
        .on_mouse_down_out(on(&this, move |main, _, window, cx| {
            main.close_menu(window, cx);
        }));
    let Some(accounts) = accounts else {
        return menu
            .overflow_y_scroll()
            .track_scroll(&main.menu_scroll)
            .children(content)
            .into_any_element();
    };
    // The question and the sentence stay where they are.
    let rows = div()
        .id("main-menu-accounts")
        .debug_selector(|| "fp-main-menu-accounts".into())
        .flex()
        .flex_col()
        .min_h(px(0.))
        .overflow_y_scroll()
        .track_scroll(&main.menu_scroll)
        .children(content);
    let question = accounts.asks_for_one.then_some(name);
    menu.children(question.map(|name| line("fp-accounts-head", TextStyle::Caption, name)))
        .child(rows)
        .children(accounts.once_is_enough.then(|| {
            let words = tr!("main.accounts.enough");
            line("fp-accounts-foot", TextStyle::Caption, words)
        }))
        .into_any_element()
}

/// The row `at` of a menu with `of` rows, with the line that sets it apart.
fn menu_row(
    row: MenuRow,
    at: usize,
    of: usize,
    marks: bool,
    open: OpenMenu,
    this: &WeakEntity<MainView>,
    cx: &App,
) -> AnyElement {
    let colors = cx.ds().colors;
    let kind = open.kind;
    let line = row.apart.then(|| {
        div()
            .flex_none()
            .h(px(1.))
            .mx(u(dimension::SPACE_8))
            .my(u(dimension::SPACE_6))
            .bg(colors.border_separator.hsla)
    });
    let label = match (row.count, &row.about) {
        (Some(count), _) => SharedString::from(format!("{}, {count}", row.label)),
        (None, Some(about)) => SharedString::from(format!("{}, {about}", row.label)),
        (None, None) => row.label.clone(),
    };
    let keys = row
        .keys
        .map(|keys| Shortcut::from_keystroke(keys, row.label.clone()).keys_text());
    let drawn = div()
        .id(("main-menu-row", at))
        .debug_selector(move || format!("fp-main-menu-row-{at}"))
        .role(Role::MenuItem)
        .aria_label(label)
        .aria_position_in_set(at + 1)
        .aria_size_of_set(of)
        .when_some(keys.clone(), |this, keys| this.aria_keyshortcuts(keys))
        .when_some(row.chosen, |this, chosen| {
            this.aria_toggled(if chosen {
                accesskit::Toggled::True
            } else {
                accesskit::Toggled::False
            })
        })
        .flex()
        .items_center()
        .gap(u(dimension::SPACE_8))
        .h(u(match row.about {
            Some(_) => dimension::HEIGHT_FIELD_ROW,
            None => dimension::HEIGHT_ACTION,
        }))
        .px(u(dimension::SPACE_8))
        .rounded(px(dimension::RADIUS_SM))
        .cursor_pointer()
        .text_style(TextStyle::Body)
        .text_color(colors.text_primary.hsla)
        .relative()
        // The mark of the list in quick access. Its edge shows with
        // increased contrast only.
        .when(open.at == Some(at), |this| {
            this.bg(colors.action_selected_bg.hsla).child(
                div()
                    .absolute()
                    .inset_0()
                    .border_1()
                    .border_color(colors.row_selected_border.hsla)
                    .rounded(px(dimension::RADIUS_SM)),
            )
        })
        .on_mouse_move(on(this, move |main, _, _, cx| {
            main.point_in_menu(kind, at, cx);
        }))
        .on_aid_action(accesskit::Action::Click, {
            let (this, runs) = (this.clone(), row.runs.clone());
            move |window, cx| {
                let _ = this.update(cx, |main, cx| {
                    let now = cx.background_executor().now();
                    main.run_in_menu(kind, runs.clone(), now, window, cx);
                });
            }
        })
        .on_click(on(this, move |main, click: &ClickEvent, window, cx| {
            let began = main.began(click, cx);
            main.run_in_menu(kind, row.runs.clone(), began.at, window, cx);
        }))
        .when(marks, |this| {
            let chosen = row.chosen == Some(true);
            this.child(div().flex_none().w(u(MARK)).children(chosen.then(|| {
                glyph(FpIcon::Check, IconSize::Standard16).text_color(colors.text_primary.hsla)
            })))
        })
        .child(match row.about {
            None => div().flex_1().min_w(px(0.)).child(row.label.clone()),
            Some(about) => div()
                .flex_1()
                .min_w(px(0.))
                .child(
                    div()
                        .font_weight(MEDIUM)
                        .truncate()
                        .child(row.label.clone()),
                )
                .child(
                    div()
                        .text_style(TextStyle::Callout)
                        .text_color(colors.text_secondary.hsla)
                        .truncate()
                        .child(about),
                ),
        })
        // As beside every other verb of this window.
        .children(keys.map(|keys| {
            div()
                .flex_none()
                .text_style(TextStyle::Caption)
                .text_color(colors.text_tertiary.hsla)
                .ends_at_edge()
                .child(keys)
        }))
        .children(row.count.map(|count| {
            div()
                .flex_none()
                .font_features(tabular_figures())
                .text_color(colors.text_secondary.hsla)
                .ends_at_edge()
                .child(count.to_string())
        }));
    div()
        .flex_none()
        .flex()
        .flex_col()
        .children(line)
        .child(drawn)
        .into_any_element()
}
