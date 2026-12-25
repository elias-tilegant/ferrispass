//! The list: what stands above the rows, and the rows.
//!
//! They are two views side by side. The upper one counts down while a copy
//! runs and blinks while somebody types, and neither may draw a row. The rows
//! are a virtual list: only those on the screen are built, whatever the
//! vault holds.

use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext as _, ClickEvent, ContentMask, Context, ElementId, Entity,
    FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton,
    ParentElement as _, Pixels, Point, Render, SharedString, Size, Styled as _, Subscription,
    WeakEntity, Window, canvas, div, point, prelude::FluentBuilder as _, px, size,
};
use gpui_component::input::InputState;
use gpui_component::{VirtualListScrollHandle, v_virtual_list};

use super::copy::{Copied, Face};
use super::differences::own_picture;
use super::menu::{MenuKind, hanging};
use super::on_screen::Drawn;
use super::{MainView, on, title};
use crate::app::actions::{MainToggleSidebar, NewEntry};
use crate::app::kinds::Sid;
use crate::app::services::copy_clock::CopyClock;
use crate::app::services::settings::SettingsStore;
use crate::app::settings::ListDensity;
use crate::domain::FaviconImage;
use crate::keepass::SaveTrouble;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::components::RowParts;
use crate::ui::ds::components::main_window::{
    Announcement, ENTRY_ROW_GAP, EntryList, EntryRow, EntryTile, FOLD, GONE_ROWS, GROUP_HEAD,
    GROUP_HEAD_STICKS, GroupHead, KindWord, ListFoot, ListHead, ListZone, QuietVerb, RowName,
    RowWord, SearchCapsule, TileLetter, Tool, VaultMark, Voice, WindowThread, gone_above,
    list_width, more_below,
};
use crate::ui::ds::components::security::ListEnd;
use crate::ui::ds::icons::FpIcon;
use crate::ui::ds::tokens::{TEXT_SIZE_STANDARD, dimension};
use crate::ui::ds::typography::u;
use crate::ui::vm::main::differences::{Behind, DifferenceRow};
use crate::ui::vm::main::{
    Apart, EndDoes, EntryKey, EntryRow as RowVm, FolderRow, ListEnd as EndVm, ListItem, ListKind,
    Narrow, Step,
};
use crate::ui::vm::save;
use crate::{tp, tr};

/// What the second line of the head says, at most one thing at a time.
pub(super) enum Says<'a> {
    /// What could not be done, as it is drawn and as VoiceOver reads it out.
    News(&'a SharedString, &'a SharedString),
    /// An entry or a folder went somewhere, and ⌘Z still takes it back.
    TakesBack(SharedString),
    /// A copy waits for the next one-time code.
    WaitsForCode,
    /// A copy of an entry that is not shown any more.
    Copied(&'a Copied, Face),
    /// The last save failed, and no entry is shown whose page says so.
    NotSaved(SaveTrouble),
    /// Where the search went.
    Scope(&'a SharedString),
}

impl MainView {
    /// What the head of the list has to say, the most urgent first.
    pub(super) fn says(&self, cx: &App) -> Option<Says<'_>> {
        if let Some(news) = &self.news {
            let words = self.news_in_short.as_ref().unwrap_or(news);
            return Some(Says::News(words, news));
        }
        if let Some(words) = self.vm.undo_words(cx.background_executor().now()) {
            return Some(Says::TakesBack(words));
        }
        if self.waits_for_code() {
            return Some(Says::WaitsForCode);
        }
        if let Some((copied, face)) = self.copy_elsewhere(cx)
            && face != Face::Nothing
        {
            return Some(Says::Copied(copied, face));
        }
        if let Some(unsaved) = self.vm.unsaved_beside_the_page() {
            return Some(Says::NotSaved(unsaved.trouble));
        }
        // Where it went says the page, when it found nothing.
        let list = self.vm.list().filter(|list| !list.found_nothing())?;
        list.head.scope.as_ref().map(Says::Scope)
    }

    /// What is true for all rows of "Differences", which stands under them.
    pub(super) fn what_waits(&self) -> Option<SharedString> {
        let page = self.vm.differences()?;
        page.waits(&self.vault_name())
    }

    /// In how many lines it says that.
    pub(super) fn lines_said(&self, window: &Window, cx: &App) -> usize {
        match self.says(cx) {
            None => 0,
            Some(Says::News(words, _)) => {
                ListHead::lines_of(words, list_width(window.viewport_size().width), window)
            }
            Some(_) => 1,
        }
    }

    /// Whether the head of the list or the page of the entry says that the
    /// last save failed. One place says it, and the foot of the sidebar does
    /// where neither can: a vault without an entry has no list, and the page
    /// about a version stands in the place of both. "Differences" says only
    /// what follows from it, and the foot names it all the same.
    pub(super) fn says_what_failed(&self, cx: &App) -> bool {
        self.vm.unsaved().is_some()
            && !self.vm.question_is_why()
            && self.list_is_on_screen()
            && (self.vm.unsaved_beside_the_page().is_none()
                || !self.starts() && matches!(self.says(cx), Some(Says::NotSaved(_))))
    }

    fn voice(&self, this: &WeakEntity<Self>, cx: &App) -> Option<Voice> {
        Some(match self.says(cx)? {
            Says::News(words, says) => Voice::Refusal {
                words: words.clone(),
                says: says.clone(),
            },
            Says::TakesBack(words) => Voice::News(
                words,
                Some(Box::new(
                    QuietVerb::new("main-undo", tr!("main.undo.verb"))
                        .keys("cmd-z")
                        .on_click(on(this, |main, click, window, cx| {
                            let began = main.began(click, cx);
                            main.take_back(began.at, window, cx);
                        })),
                )),
            ),
            Says::WaitsForCode => Voice::News(tr!("quick.footer.waiting_for_code"), None),
            Says::Copied(copied, Face::Running(seconds)) => {
                let after = copied.clears_after.map_or(seconds, |time| time.as_secs());
                Voice::Copied {
                    words: [
                        tr!(
                            "main.head.copied_field",
                            field = copied.label,
                            seconds = seconds
                        ),
                        tr!("main.head.copied", seconds = seconds),
                    ],
                    says: tp!(
                        "main.head.copied_says",
                        usize::try_from(after).unwrap_or(usize::MAX),
                        field = copied.label
                    ),
                    clear: Box::new(
                        QuietVerb::new("main-clear", tr!("main.tools.clear_now"))
                            .on_click(on(this, |main, _, window, cx| main.clear_copy(window, cx))),
                    ),
                }
            }
            Says::Copied(_, Face::Cleared) => Voice::News(tr!("quick.footer.cleared"), None),
            Says::Copied(copied, _) => {
                Voice::News(tr!("main.head.copied_kept", field = copied.label), None)
            }
            Says::NotSaved(trouble) => {
                let text = save::not_saved(trouble, false);
                let help = save::InTheBar::of(trouble).label();
                Voice::Trouble {
                    words: [text.in_short, text.shortest],
                    says: text.said,
                    verb: Box::new(
                        QuietVerb::new("main-save-help", help)
                            .on_click(on(this, |main, _, window, cx| {
                                main.about_the_failed_save(window, cx)
                            })),
                    ),
                }
            }
            Says::Scope(words) if matches!(self.vm.apart(), Some(Apart::Leaving(_))) => {
                Voice::Leads(
                    [words.clone(), words.clone()],
                    Box::new(
                        QuietVerb::new("main-back", tr!("after_leave.back"))
                            .keys("escape")
                            .on_click(on(this, |main, _: &ClickEvent, window, cx| {
                                main.open_security(window, cx);
                                main.take_focus(window, cx);
                            })),
                    ),
                )
            }
            Says::Scope(words) if self.vm.offers_all_at_once() => {
                let list = self.vm.differences();
                let short = list.map_or_else(|| words.clone(), |list| list.in_short.clone());
                let verb = tr!("differences.at_once.verb");
                let verb = QuietVerb::new("differences-at-once", verb)
                    .chosen(self.asks_about_all())
                    .on_click(on(this, |main, _: &ClickEvent, window, cx| {
                        main.ask_about_all(window, cx)
                    }));
                Voice::Leads([words.clone(), short], Box::new(verb))
            }
            Says::Scope(words) => Voice::Words(words.clone()),
        })
    }

    /// The first line of the head: the place, or the kinds a search found. A
    /// search that found nothing has none, "All 0" would only repeat the page.
    fn list_head(&self, this: &WeakEntity<Self>) -> Option<ListHead> {
        let list = self.vm.list()?;
        if list.found_nothing() {
            return Some(ListHead::new("main-list-head", ""));
        }
        let head = &list.head;
        let open = self.menu_is_open(MenuKind::Kinds);
        let other = head.more.iter().find(|choice| choice.chosen);
        let pick = |label: &SharedString| {
            let verb = QuietVerb::new("main-pick-kind", label.clone())
                .opens(open)
                .on_click(on(this, |main, click, window, cx| {
                    main.toggle_menu(MenuKind::Kinds, click, window, cx);
                }));
            match short(label) {
                Some(few) => verb.always_short(few),
                None => verb,
            }
        };
        if head.searching {
            let kinds = head.kinds.iter().enumerate().map(|(at, kind)| {
                let shows = kind.to.clone();
                KindWord::new(("main-kind", at), kind.word.clone(), kind.count)
                    .chosen(kind.chosen)
                    .on_click(on(this, move |main, click, window, cx| {
                        main.narrow(shows.clone(), window, cx);
                        main.back_to_the_list(click, window, cx);
                    }))
            });
            let rest = other.map_or_else(|| tr!("main.group.rest"), |tag| tag.word.clone());
            let heads = ListHead::kinds("main-list-head", kinds, pick(&rest));
            return Some(heads.offers_more(!head.more.is_empty()));
        }
        let named = ListHead::new("main-list-head", head.name.clone());
        let named = match head.number {
            Some(number) => named.count(number),
            None => named,
        };
        let chosen = other.or_else(|| head.kinds.iter().find(|kind| kind.chosen));
        Some(match chosen {
            Some(choice) => named.pick(pick(&choice.word)),
            None => named,
        })
    }

    pub(super) fn narrow(
        &mut self,
        to: Option<Narrow>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.vm.narrow(to);
        self.acted(window, cx);
        self.rows_pane.update(cx, |rows, _| rows.begin_again());
    }

    /// A click on a row picks its entry and gives the list the keyboard.
    pub(super) fn click_row(
        &mut self,
        key: &EntryKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_menu(window, cx);
        // There is nothing left to ask about it.
        match self.vm.behind_a_decided_row(key) {
            Some(Behind::Entry(entry)) => self.show_entry(&entry, window, cx),
            Some(Behind::Folder(place)) => self.go_to(place, window, cx),
            None => self.pick(key, window, cx),
        }
        self.focus_list(window, cx);
        self.draw_rows(cx);
    }

    /// A letter typed while the list has the keyboard starts a search, or
    /// goes on with the one that is there. Returns whether it was one.
    pub(super) fn type_into_search(
        &mut self,
        press: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let keys = &press.keystroke;
        let held = keys.modifiers;
        let Some(typed) = keys.key_char.clone().filter(|typed| {
            !held.platform
                && !held.control
                && !held.function
                && !typed.chars().any(char::is_control)
                && (!typed.trim().is_empty() || self.vm.is_searching())
        }) else {
            return false;
        };
        if !self.is_shown() || self.starts() {
            return false;
        }
        self.focus_search(window, cx);
        self.search.update(cx, |search, cx| {
            let end = search.value().len();
            search.set_selected_range(end..end, cx);
            search.insert(typed, window, cx);
        });
        true
    }
}

// ------------------------------------------------------------ above the rows --

/// The search, the thread of a copy, and the head of the list.
pub(super) struct ListPane {
    main: WeakEntity<MainView>,
    thread: Entity<Thread>,
    /// What the last frame offered to take back.
    pub shown_undo: Drawn<Step>,
    #[cfg(test)]
    pub drawn: usize,
}

impl ListPane {
    pub fn new(
        main: WeakEntity<MainView>,
        clock: &Entity<CopyClock>,
        search: &Entity<InputState>,
        cx: &mut Context<Self>,
    ) -> Self {
        // The field is no view of its own: a letter and the caret are drawn
        // by the pane it stands in.
        cx.observe(search, |_, _, cx| cx.notify()).detach();
        let thread = cx.new(|cx| {
            cx.observe(clock, |_: &mut Thread, _, cx| cx.notify())
                .detach();
            Thread {
                main: main.clone(),
                clock: clock.clone(),
            }
        });
        Self {
            main,
            thread,
            shown_undo: Drawn::default(),
            #[cfg(test)]
            drawn: 0,
        }
    }

    /// The vault is gone, and what was offered of it goes as well.
    pub fn forget(&mut self) {
        self.shown_undo = Drawn::default();
    }
}

impl Render for ListPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.drawn += 1;
        }
        let this = self.main.clone();
        let around = div().relative().size_full();
        let Some(main) = this.upgrade() else {
            return around;
        };
        let main = main.read(cx);
        if !main.covered {
            let now = cx.background_executor().now();
            self.shown_undo
                .shows(main.the_undo(cx), main.noticed.rests.undo, now);
        }
        let search = SearchCapsule::new("main-search", main.search_name(cx), &main.search)
            .keys("cmd-f")
            .on_clear(
                tr!("main.search.clear"),
                on(&this, |main, _, window, cx| {
                    main.clear_search(window, cx);
                    main.focus_search(window, cx);
                }),
            );
        let plus = Tool::new("main-new-entry", FpIcon::Plus, tr!("main.tools.new_entry"))
            .keys("cmd-n")
            .on_click(|_, window, cx| window.dispatch_action(Box::new(NewEntry), cx));
        let mut zone = ListZone::new(search).plus(plus).thread(self.thread.clone());
        if !main.has_sidebar() {
            // The surface under the pointer keeps off the green button.
            let begins = title::BUTTONS_END + dimension::SPACE_6;
            let begins = px(begins - dimension::SPACE_8 - dimension::SPACE_12);
            let show = Tool::new(
                "main-show-sidebar",
                FpIcon::Sidebar,
                tr!("main.sidebar.show"),
            )
            .keys("ctrl-cmd-s")
            .on_click(|_, window, cx| window.dispatch_action(Box::new(MainToggleSidebar), cx));
            zone = zone.leading(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .pl(begins)
                    .child(show),
            );
        }
        let head = main
            .list_head(&this)
            .map(|head| match main.voice(&this, cx) {
                Some(voice) => head.voice(voice).lines(main.lines_said(window, cx)),
                None => head,
            });
        // How many there are is said once somebody pauses.
        let results = main
            .vm
            .list()
            .filter(|list| list.head.searching && main.rested)
            .map(|list| {
                Announcement::new("main-results", tp!("main.search.results", list.head.count))
            });
        let under_the_pick = ListZone::HEIGHT + dimension::SPACE_8 + 22.;
        around
            .child(zone)
            .children(head)
            .children(results)
            .children(
                hanging(main, MenuKind::Kinds, &this, window, cx).map(|menu| {
                    div()
                        .absolute()
                        .top(u(under_the_pick))
                        .right(px(dimension::SPACE_8))
                        .child(menu)
                }),
            )
    }
}

impl MainView {
    /// What the search field is called: with one vault "Search", with more of
    /// them the one it goes through.
    pub(super) fn search_name(&self, cx: &App) -> SharedString {
        if self.state.read(cx).known_vaults().len() > 1 {
            tr!("main.search.in_vault", vault = self.vault_name())
        } else {
            tr!("main.search.short")
        }
    }
}

/// The thread of a copy, which draws itself with every tick of the clock.
struct Thread {
    main: WeakEntity<MainView>,
    clock: Entity<CopyClock>,
}

impl Render for Thread {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.clock.read(cx).shown(cx).thread;
        WindowThread::new("main-thread", state).on_clear(on(&self.main, |main, _, window, cx| {
            main.clear_copy(window, cx);
        }))
    }
}

// ------------------------------------------------------------------ the rows --

/// Where every item of a list stands, worked out once for a list, a size of
/// the text and a height of the rows.
struct Measured {
    items: Rc<[ListItem]>,
    text_size: f32,
    density: ListDensity,
    /// The upper edge of each item, and the lower one of the last.
    edges: Vec<Pixels>,
    sizes: Rc<Vec<Size<Pixels>>>,
    /// The place of each item among those that can be selected.
    places: Vec<usize>,
    count: usize,
}

impl Measured {
    fn of(items: &Rc<[ListItem]>, text_size: f32, density: ListDensity) -> Self {
        let unit = text_size / TEXT_SIZE_STANDARD;
        let mut edges = Vec::with_capacity(items.len() + 1);
        let mut sizes = Vec::with_capacity(items.len());
        let mut places = Vec::with_capacity(items.len());
        let (mut end, mut count) = (px(0.), 0);
        for item in items.iter() {
            let height = px(item.height(density) * unit);
            edges.push(end);
            sizes.push(size(px(0.), height));
            places.push(count);
            end += height;
            count += usize::from(item.key().is_some());
        }
        edges.push(end);
        Self {
            items: items.clone(),
            text_size,
            density,
            edges,
            sizes: Rc::new(sizes),
            places,
            count,
        }
    }

    /// The name that stands at the upper edge of the list when it is scrolled
    /// down by `top`, and how far the next head has pushed it out. The head of
    /// the group itself is there until its name has come to the same place.
    fn head_at(&self, top: Pixels) -> Option<(&SharedString, Pixels)> {
        let unit = px(self.text_size / TEXT_SIZE_STANDARD);
        let sticks = match self.density {
            ListDensity::TwoLines => GROUP_HEAD_STICKS.0,
            ListDensity::Compact => GROUP_HEAD_STICKS.1,
        };
        let top = top - unit * sticks;
        let last = self.items.len().checked_sub(1)?;
        let at = self
            .edges
            .partition_point(|edge| *edge <= top)
            .checked_sub(1)?
            .min(last);
        let name = self.items[..=at].iter().rev().find_map(|item| match item {
            ListItem::Head(name) => Some(name),
            _ => None,
        })?;
        let end = top + unit * GROUP_HEAD.0;
        let pushed = (at + 1..=last)
            .take_while(|next| self.edges[*next] < end)
            .find(|next| matches!(self.items[*next], ListItem::Head(_)))
            .map_or(px(0.), |next| end - self.edges[next]);
        Some((name, pushed))
    }

    /// Whether anything of the item `at` is in view, scrolled down by `top`
    /// in a list of the height `view`.
    fn shows(&self, at: usize, top: Pixels, view: Pixels) -> bool {
        self.edges[at + 1] > top && self.edges[at] < top + view
    }

    /// How far the list has to be scrolled down for the item `at` to be in
    /// view, from `top` in a list of the height `view`. It keeps clear of the
    /// head that sticks above, or of the fade there, and of the fade below. On
    /// the way down it stops where the list begins with a whole row under the
    /// head of its group, or with the head of a group itself.
    fn scroll_to(&self, at: usize, top: Pixels, view: Pixels) -> Pixels {
        let unit = self.text_size / TEXT_SIZE_STANDARD;
        let headed = self
            .items
            .iter()
            .any(|item| matches!(item, ListItem::Head(_)));
        let above = px(unit * if headed { GROUP_HEAD.0 } else { GONE_ROWS });
        // Behind the last entry comes what ends the list, which no key goes to.
        let ends = |item: &&ListItem| matches!(item, ListItem::End(_));
        let ends = self.items[at + 1..].iter().take_while(ends).count();
        let (upper, lower) = (
            self.edges[at] - above,
            self.edges[at + 1 + ends] + px(FOLD * unit),
        );
        let wanted = if upper < top {
            upper
        } else if lower > top + view {
            // In a list so low that this item alone fills it, it is the first.
            let least = lower - view;
            (0..at)
                .map(|first| match self.items[first] {
                    ListItem::Entry(_) | ListItem::Folder(_) | ListItem::Difference(_)
                        if headed =>
                    {
                        self.edges[first] - px(HIDES * unit)
                    }
                    _ => self.edges[first],
                })
                .find(|edge| *edge >= least)
                .unwrap_or(upper)
        } else {
            top
        };
        wanted.clamp(px(0.), self.last(view))
    }

    /// How far down a list of this height goes at most.
    fn last(&self, view: Pixels) -> Pixels {
        let room = px(ROOM * (self.text_size / TEXT_SIZE_STANDARD));
        (self.edges[self.items.len()] + room - view).max(px(0.))
    }
}

/// Under this much of the head that sticks nothing of a row shows, in points:
/// what it leaves of the row above is its lower edge, which is empty.
const HIDES: f32 = 28.;

/// The room under the last row, in points.
const ROOM: f32 = dimension::SPACE_8;

/// The rows under the head.
pub(super) struct RowsPane {
    main: WeakEntity<MainView>,
    scroll: VirtualListScrollHandle,
    measured: Option<Measured>,
    /// The selected row has to come into view with the next frame.
    wanted: bool,
    /// The list of before comes back with the next frame, so far down.
    back_at: Option<Pixels>,
    /// How high the head above is, and how much it grew since the last frame.
    head: Option<Pixels>,
    grown: Pixels,
    /// The same for the sentence under the rows. Without one it is nothing.
    foot: Pixels,
    foot_grown: Pixels,
    /// The rows behind the entries, as far as the list has any.
    ends: Vec<End>,
    #[cfg(test)]
    pub built: Rc<std::cell::Cell<usize>>,
}

/// A row behind the entries, and whether the keyboard is in it.
struct End {
    does: EndDoes,
    focus: FocusHandle,
    _reached: Subscription,
}

impl End {
    fn new(does: EndDoes, window: &mut Window, cx: &mut Context<RowsPane>) -> Self {
        let focus = cx.focus_handle();
        // GPUI says so while it still draws, when nothing can ask to be drawn,
        // so the list scrolls a moment later.
        let reached = cx.on_focus_in(&focus, window, move |_, window, cx| {
            cx.defer_in(window, move |rows, window, cx| {
                rows.end_is_reached(does, window, cx);
            });
        });
        Self {
            does,
            focus,
            _reached: reached,
        }
    }
}

impl RowsPane {
    pub fn new(main: WeakEntity<MainView>, cx: &mut Context<Self>) -> Self {
        // How high a row is stands there.
        let settings = SettingsStore::handle(cx);
        cx.observe(&settings, |_, _, cx| cx.notify()).detach();
        Self {
            main,
            ends: Vec::new(),
            scroll: VirtualListScrollHandle::new(),
            measured: None,
            wanted: false,
            back_at: None,
            head: None,
            grown: px(0.),
            foot: px(0.),
            foot_grown: px(0.),
            #[cfg(test)]
            built: Rc::default(),
        }
    }

    /// Scrolls to the selected row with the next frame, if it is not in view.
    pub fn bring_into_view(&mut self) {
        self.wanted = true;
    }

    /// The head above has this height in the frame that is drawn next. Its
    /// second line comes and goes, and a list that is scrolled makes up for
    /// it: the rows stay where they are and the pointer on the one it is on.
    pub fn head_is(&mut self, height: Pixels) {
        if let Some(before) = self.head.replace(height) {
            self.grown += height - before;
        }
    }

    /// The sentence under the rows has this height in the frame that is drawn
    /// next. It takes its room from them at the lower edge.
    pub fn foot_is(&mut self, height: Pixels) {
        self.foot_grown += height - self.foot;
        self.foot = height;
    }

    /// Scrolls back to the top. What comes is another list, in which nothing
    /// was in view yet.
    pub fn begin_again(&mut self) {
        (self.wanted, self.back_at) = (false, None);
        self.measured = None;
        self.scroll.set_offset(point(px(0.), px(0.)));
    }

    /// How far down the list is.
    pub fn top(&self) -> Pixels {
        -self.scroll.offset().y
    }

    /// The list that was here before is here again, as far down as it was.
    /// `moved`: another row is selected in it by now, and has to be in view.
    pub fn come_back(&mut self, top: Pixels, moved: bool) {
        self.begin_again();
        (self.wanted, self.back_at) = (moved, Some(top));
    }

    /// The vault is gone, and what the rows said with it.
    pub fn forget(&mut self) {
        (self.head, self.grown) = (None, px(0.));
        (self.foot, self.foot_grown) = (px(0.), px(0.));
        self.ends.clear();
        self.begin_again();
    }

    #[cfg(test)]
    pub fn holds_rows(&self) -> bool {
        self.measured.is_some()
    }

    /// The upper and the lower edge of a row in the window.
    #[cfg(test)]
    pub fn place_of(&self, key: Option<&EntryKey>) -> (Pixels, Pixels) {
        let measured = self.measured.as_ref().expect("a list");
        let at = measured
            .items
            .iter()
            .position(|item| key.is_some() && item.key() == key)
            .expect("the row");
        let begins = self.scroll.bounds().top() + self.scroll.offset().y;
        (begins + measured.edges[at], begins + measured.edges[at + 1])
    }

    /// Brings the row of `key` into view at once, for the menu that hangs from
    /// it, and returns where that is: under the row.
    pub fn brings_to(&mut self, key: &EntryKey) -> Option<Point<Pixels>> {
        let measured = self.measured.as_ref()?;
        let row = |item: &ListItem| item.key() == Some(key);
        let at = measured.items.iter().position(row)?;
        let list = self.scroll.bounds();
        let top = measured.scroll_to(at, -self.scroll.offset().y, list.size.height);
        self.scroll.set_offset(point(px(0.), -top));
        let bottom = list.top() - top + measured.edges[at + 1];
        let left = list.left() + px(dimension::SPACE_24);
        Some(point(left, bottom.clamp(list.top(), list.bottom())))
    }

    /// The upper edge of the row of `key` in the list of the last frame, if
    /// anything of it was in view there.
    fn seen_at(&self, key: &EntryKey) -> Option<Pixels> {
        let measured = self.measured.as_ref()?;
        let row = |item: &ListItem| item.key() == Some(key);
        let at = measured.items.iter().position(row)?;
        let (top, view) = (-self.scroll.offset().y, self.scroll.bounds().size.height);
        measured.shows(at, top, view).then_some(measured.edges[at])
    }

    fn follow_selection(&mut self, at: Option<usize>) {
        let before = self.scroll.bounds().size.height;
        let grown = std::mem::take(&mut self.grown);
        let foot_grown = std::mem::take(&mut self.foot_grown);
        // Before the first frame nothing is known of the height.
        if before <= px(0.) {
            return;
        }
        let Some(measured) = &self.measured else {
            return;
        };
        let (top, view) = (-self.scroll.offset().y, before - grown - foot_grown);
        let mut wanted = std::mem::take(&mut self.wanted);
        let mut to = top;
        if let Some(back) = self.back_at.take() {
            // It was that far down under the head it has now.
            to = back;
        } else if grown != px(0.) || foot_grown != px(0.) {
            wanted |= at.is_some_and(|at| measured.shows(at, top, before));
            if top > px(0.) {
                to = (top + grown).max(px(0.));
            }
        }
        if let Some(at) = at.filter(|_| wanted) {
            to = measured.scroll_to(at, to, view);
        }
        if to != top {
            self.scroll.set_offset(point(px(0.), -to));
        }
    }

    /// The row of the item `at`, or the head of a group.
    fn item(&self, at: usize, window: &Window, cx: &App) -> AnyElement {
        #[cfg(test)]
        self.built.set(self.built.get() + 1);
        let (Some(measured), Some(main)) = (&self.measured, self.main.upgrade()) else {
            return div().into_any_element();
        };
        let compact = measured.density == ListDensity::Compact;
        let main = main.read(cx);
        let (mut is_meant, mut leads) = (false, true);
        let (key, drawn) = match measured.items.get(at) {
            Some(ListItem::Head(name)) => {
                return GroupHead::new(name.clone())
                    .compact(compact)
                    .into_any_element();
            }
            Some(ListItem::Entry(row)) => {
                let id = row_id("main-row", &row.key);
                (&row.key, row_part(id, row, main.vault_name()))
            }
            Some(ListItem::Folder(row)) => (&row.key, folder_part(row, main.vault_name())),
            Some(ListItem::Difference(row)) => {
                is_meant = row.is_meant && main.asks_about_all();
                // Once all is decided there is no question behind it any more.
                leads = main.vm.all_decided().is_none()
                    || main.vm.behind_a_decided_row(&row.key).is_some();
                (&row.key, difference_part(row))
            }
            // Its place. The row itself is drawn over it (`ends`).
            Some(ListItem::End(_)) | None => return div().into_any_element(),
        };
        let drawn = if main.can_carry(key) {
            let this = self.main.clone();
            drawn.carries(key.as_str().to_string(), move |card, window, cx| {
                let _ = this.update(cx, |main, cx| main.begins_to_carry(card, window, cx));
            })
        } else {
            drawn
        };
        let drawn = drawn
            .compact(compact)
            .selected(is_meant || main.marked_row() == Some(key))
            .ringed(main.rings(key, window))
            .list_focused(main.list_has_focus(window, cx))
            .in_list(&main.list_focus)
            .place(measured.places[at], measured.count)
            .when(leads, |drawn| {
                let key = key.clone();
                drawn.on_click(on(&self.main, move |main, _, window, cx| {
                    main.click_row(&key, window, cx);
                }))
            })
            .on_menu(on(&self.main, {
                let key = key.clone();
                move |main, at: &Point<Pixels>, window, cx| {
                    main.menu_of_entry(&key, *at, window, cx);
                }
            }));
        div()
            .w_full()
            .pb(u(if compact { 0. } else { ENTRY_ROW_GAP }))
            .child(drawn)
            .into_any_element()
    }
}

impl RowsPane {
    /// The rows behind the entries. The list draws what is in view, and these
    /// are there for Tab and VoiceOver wherever it is scrolled to, so they are
    /// drawn always: each at its place under the last entry, in view or not.
    fn ends(&self, measured: &Measured) -> impl IntoElement {
        let from_the_last = measured.items.iter().enumerate().rev();
        let mut rows: Vec<_> = from_the_last
            .map_while(|(at, item)| match item {
                ListItem::End(end) => {
                    let height = measured.edges[at + 1] - measured.edges[at];
                    Some((measured.edges[at], height, self.end(end)))
                }
                _ => None,
            })
            .collect();
        rows.reverse();
        let scroll = self.scroll.clone();
        canvas(
            move |_, window, cx| {
                // The list has just settled how far it is scrolled.
                let list = scroll.bounds();
                let begins = list.origin + point(px(0.), scroll.offset().y);
                window.with_content_mask(Some(ContentMask { bounds: list }), |window| {
                    for (top, height, row) in &mut rows {
                        let room = size(list.size.width.into(), (*height).into());
                        row.prepaint_as_root(begins + point(px(0.), *top), room, window, cx);
                    }
                });
                (list, rows)
            },
            |_, (list, mut rows), window, cx| {
                window.with_content_mask(Some(ContentMask { bounds: list }), |window| {
                    for (_, _, row) in &mut rows {
                        row.paint(window, cx);
                    }
                });
            },
        )
        .absolute()
        .size_0()
    }

    /// Hears from now on when the keyboard comes to one of the rows behind the
    /// entries of `items`.
    fn hear_the_ends(&mut self, items: &[ListItem], window: &mut Window, cx: &mut Context<Self>) {
        let ends = items.iter().filter_map(|item| match item {
            ListItem::End(end) => Some(End::new(end.does, window, cx)),
            _ => None,
        });
        self.ends = ends.collect();
    }

    /// The keyboard came to a row behind the entries, which can be far below.
    /// One that is pressed stays under the pointer.
    fn end_is_reached(&mut self, does: EndDoes, window: &Window, cx: &mut Context<Self>) {
        let Some(measured) = &self.measured else {
            return;
        };
        let row = |item: &ListItem| matches!(item, ListItem::End(end) if end.does == does);
        let Some(at) = measured.items.iter().rposition(row) else {
            return;
        };
        let (top, view) = (-self.scroll.offset().y, self.scroll.bounds().size.height);
        if window.last_input_was_keyboard() || !measured.shows(at, top, view) {
            let to = measured.scroll_to(at, top, view);
            self.scroll.set_offset(point(px(0.), -to));
            cx.notify();
        }
    }

    /// A row behind the entries.
    fn end(&self, end: &EndVm) -> AnyElement {
        let does = end.does;
        let id = SharedString::from(match does {
            EndDoes::ShowHidden => "main-end-hidden".to_string(),
            EndDoes::SomeoneLeaves(vault) => format!("main-end-leaves-{vault:?}"),
        });
        let kept = self.ends.iter().find(|kept| kept.does == does);
        let row = ListEnd::new(id, end.words.clone())
            .ruled(end.first)
            .on_click(on(&self.main, move |main, click, window, cx| {
                main.press_end(does, click, window, cx);
            }));
        let row = match &end.verb {
            Some(verb) => row.verb(verb.clone()),
            None => row,
        };
        // Around the row, which has a focus of its own. A press beside it
        // brings the keyboard nowhere.
        let around = div()
            .w_full()
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default());
        div()
            .w_full()
            .when_some(kept, |this, kept| this.track_focus(&kept.focus))
            .child(around.child(row))
            .into_any_element()
    }
}

impl Render for RowsPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let around = div().size_full().flex().flex_col();
        let Some(main) = self.main.upgrade() else {
            return around;
        };
        let density = SettingsStore::handle(cx).read(cx).get().list_density;
        let main = main.read(cx);
        let Some(list) = main.vm.list() else {
            return around;
        };
        let text_size = cx.ds().text_size;
        let known = self.measured.as_ref().is_some_and(|measured| {
            Rc::ptr_eq(&measured.items, &list.items)
                && (measured.text_size, measured.density) == (text_size, density)
        });
        let measured = (!known).then(|| Measured::of(&list.items, text_size, density));
        let selected = main.marked_row().and_then(|key| list.position(key));
        let focus = main.list_focus.clone();
        let empty = list.keys().next().is_none();
        let waits = main.what_waits();
        if let Some(measured) = measured {
            let was_at = main.marked_row().and_then(|key| self.seen_at(key));
            let is_at = selected.map(|at| measured.edges[at]);
            // The selected row was in view and has another place now: its
            // entry got a new name, or a sync put others before it.
            self.wanted |= was_at.is_some() && was_at != is_at;
            let items = measured.items.clone();
            self.measured = Some(measured);
            self.hear_the_ends(&items, window, cx);
        }
        self.follow_selection(selected);
        let Some(measured) = &self.measured else {
            return around;
        };
        let head = measured
            .head_at(-self.scroll.offset().y)
            .map(|(name, pushed)| GroupHead::new(name.clone()).pushed(pushed));
        let (follows, above) = (self.scroll.clone(), self.scroll.clone());
        let rows = v_virtual_list(
            cx.entity(),
            "main-rows",
            measured.sizes.clone(),
            |pane, range, window, cx| range.map(|at| pane.item(at, window, cx)).collect(),
        )
        .pb(u(ROOM))
        .track_scroll(&self.scroll);
        around
            .child(
                EntryList::new("main-entries", tr!("main.region.entries"), focus)
                    .more(move || more_below(&follows))
                    .gone(move || gone_above(&above))
                    .sticky(head)
                    .empty(empty)
                    .child(rows)
                    .child(self.ends(measured)),
            )
            .children(waits.map(|words| ListFoot::new("main-list-foot", words)))
    }
}

/// The id of the row of an entry. It goes with the entry, so that a list that
/// changed does not take the pointer or the focus of one row for another's.
/// The vault is in it: "Security" can list an entry and its twin in a copy of
/// the vault, which has the same id.
pub(super) fn row_id(name: &'static str, key: &EntryKey) -> ElementId {
    let own = format!("{key:?}");
    ElementId::from((ElementId::from(name), SharedString::from(own)))
}

/// The row of a deleted folder, which says what is in it.
fn folder_part(row: &FolderRow, vault: SharedString) -> EntryRow {
    let (id, tile) = (row_id("main-row", &row.key), EntryTile::new(FpIcon::Folder));
    let holds = row.holds.words();
    let name = RowName::new(row.parts(&vault)).state(holds.clone());
    EntryRow::new(id, tile, row.name.clone(), name).second(holds)
}

/// The row of a thing two copies of the vault do not agree about: what differs
/// under its name, and at the end which side somebody took.
fn difference_part(row: &DifferenceRow) -> EntryRow {
    let line = &row.line;
    let name = RowName::new(RowParts::new(SharedString::default(), line.says.clone()));
    let id = row_id("main-row", &row.key);
    let drawn = EntryRow::new(id, difference_tile(row), line.name.clone(), name);
    let drawn = drawn.second(line.what.clone()).done(row.is_saved);
    match &line.from {
        Some(from) => drawn.word(RowWord::From(from.clone())),
        None => drawn,
    }
}

/// The picture of an entry as everywhere, or that of a folder or the vault.
pub(super) fn difference_tile(row: &DifferenceRow) -> EntryTile {
    match (&row.picture, own_picture(&row.line.thing)) {
        (_, Some(own)) => EntryTile::new(own),
        (Some(of), None) => tile(
            of.kind,
            of.sid.as_ref(),
            of.icon.clone(),
            of.letter.clone(),
            of.production,
        ),
        (None, None) => EntryTile::new(FpIcon::Key),
    }
}

/// A row as the parts draw it, with what the model says of the entry.
pub(super) fn row_part(id: ElementId, row: &RowVm, vault: SharedString) -> EntryRow {
    let tile = tile(
        row.kind,
        row.sid.as_ref(),
        row.icon.clone(),
        row.letter.clone(),
        row.production,
    );
    let mut name = RowName::new(row.parts(&vault));
    if let Some(says) = row.says() {
        name = name.state(says);
    }
    let mut drawn = EntryRow::new(id, tile, row.title.clone(), name);
    if let Some(second) = &row.second_line {
        drawn = drawn.second(second.clone());
    }
    if let Some(role) = row.role_word() {
        drawn = drawn.role(role, row.production);
    }
    if let Some(state) = row.state_word() {
        drawn = drawn.word(RowWord::Due(state));
    }
    if let Some(apart) = &row.apart {
        drawn = drawn.done(apart.done);
        if apart.names_vault {
            drawn = drawn.word(RowWord::Vault(VaultMark::own(), apart.vault.clone()));
        }
    }
    drawn
}

/// The tile of an entry: the id of a system, its own icon, the letter of a
/// website, or the glyph of its kind. A key stands for an entry nothing says
/// the kind of.
pub(super) fn tile(
    kind: ListKind,
    sid: Option<&Sid>,
    icon: Option<FaviconImage>,
    letter: Option<TileLetter>,
    production: bool,
) -> EntryTile {
    let tile = match (sid, icon, kind) {
        (Some(sid), ..) => EntryTile::monogram(sid),
        (None, Some(icon), _) => EntryTile::website(Some(icon), letter),
        (None, None, ListKind::Web) => EntryTile::website(None, letter),
        (None, None, ListKind::Sap) => EntryTile::new(FpIcon::TypeSap),
        (None, None, ListKind::Remote) => EntryTile::new(FpIcon::TypeRemote),
        (None, None, ListKind::Server) => EntryTile::new(FpIcon::TypeServer),
        (None, None, ListKind::Wifi) => EntryTile::new(FpIcon::TypeWifi),
        (None, None, ListKind::Card) => EntryTile::new(FpIcon::TypeCard),
        (None, None, ListKind::Note) => EntryTile::new(FpIcon::TypeNote),
        (None, None, ListKind::Password | ListKind::Other) => EntryTile::new(FpIcon::Key),
    };
    tile.production(production)
}

/// The word of a choice where the head of the list has no room for all of it.
/// The menu has the whole one.
fn short(word: &SharedString) -> Option<SharedString> {
    const ROOM: usize = 18;
    if word.chars().count() <= ROOM {
        return None;
    }
    let kept: String = word.chars().take(ROOM - 1).collect();
    Some(format!("{}…", kept.trim_end()).into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::settings::ListDensity::{Compact, TwoLines};

    fn items(count: usize) -> Rc<[ListItem]> {
        (0..count)
            .map(|at| ListItem::Head(SharedString::from(format!("Group {at}"))))
            .collect()
    }

    fn without_heads(count: usize) -> Rc<[ListItem]> {
        let end = EndVm {
            does: EndDoes::ShowHidden,
            words: "Show hidden notices".into(),
            verb: None,
            first: false,
        };
        std::iter::repeat_n(end, count).map(ListItem::End).collect()
    }

    /// The head that sticks is the one whose group is under the edge, and
    /// none until the name of the first head has come to its place.
    /// A word that fits stays as it is, and needs no tooltip then.
    #[test]
    fn only_a_long_word_is_cut() {
        assert_eq!(short(&"With one-time code".into()), None);
        let cut = short(&"#a-tag-that-has-no-room-there".into());
        assert_eq!(cut.as_deref(), Some("#a-tag-that-has-n…"));
    }

    #[test]
    fn the_head_of_the_group_under_the_edge_sticks() {
        let measured = Measured::of(&items(3), 13., TwoLines);
        let name = |top: f32| {
            let (name, _) = measured.head_at(px(top))?;
            Some(name.to_string())
        };
        assert_eq!(name(0.), None);
        assert_eq!(name(5.), None);
        assert_eq!(name(6.).as_deref(), Some("Group 0"));
        assert_eq!(name(39.).as_deref(), Some("Group 0"));
        assert_eq!(name(40.).as_deref(), Some("Group 1"));
        assert_eq!(name(500.).as_deref(), Some("Group 2"));
        assert_eq!(Measured::of(&items(0), 13., TwoLines).head_at(px(5.)), None);
    }

    /// Two names never stand over each other: the next head pushes the one
    /// that sticks out, and it is gone when the next one takes its place.
    #[test]
    fn the_next_head_pushes_the_one_that_sticks_out() {
        for text_size in [13., 16.] {
            let unit = text_size / 13.;
            let measured = Measured::of(&items(3), text_size, TwoLines);
            let pushed = |top: f32| {
                let (_, pushed) = measured.head_at(px(top * unit)).expect("a head");
                f32::from(pushed) / unit
            };
            for top in 7..40 {
                // The upper edge of the next head, seen from the list.
                let next = 34. - top as f32;
                let lower_edge = 34. - pushed(top as f32);
                let name_of_the_next = next + 12.;
                assert!((lower_edge - (name_of_the_next - 6.)).abs() < 0.01);
            }
            assert!(pushed(39.9) > 33.8, "gone before the next one is there");
            assert_eq!(pushed(40.1).round(), 0.);
            assert_eq!(pushed(500.), 0., "nothing follows the last group");
        }
    }

    /// Over compact rows the name stands higher in its head, so the two change
    /// places earlier.
    #[test]
    fn a_compact_head_sticks_where_its_name_stands() {
        let measured = Measured::of(&items(3), 13., Compact);
        assert_eq!(measured.head_at(px(1.9)), None);
        for top in 2..30 {
            let top = top as f32;
            let (name, pushed) = measured.head_at(px(top)).expect("a head");
            assert_eq!(name, "Group 0");
            let name_of_the_next = 28. - top + 8.;
            let lower_edge = 34. - f32::from(pushed);
            assert!((lower_edge - (name_of_the_next - 6.)).abs() < 0.01, "{top}");
        }
        let (name, _) = measured.head_at(px(30.)).expect("a head");
        assert_eq!(name, "Group 1");
    }

    /// A row the keys come to is clear of the fade below and of the head
    /// above, and a row in view moves nothing.
    #[test]
    fn a_row_comes_into_view_clear_of_the_edges() {
        let measured = Measured::of(&items(20), 13., TwoLines);
        let view = px(200.);
        assert_eq!(measured.scroll_to(1, px(0.), view), px(0.), "in view");
        let down = measured.scroll_to(8, px(0.), view);
        assert!(down >= px(9. * 34. + FOLD - 200.), "above the fade");
        assert_eq!(
            down,
            px(4. * 34.),
            "a whole item under the head that sticks"
        );
        let low = measured.scroll_to(8, px(0.), px(60.));
        assert_eq!(low, px(8. * 34. - 34.), "in a list with room for one");
        let up = measured.scroll_to(3, px(400.), view);
        assert_eq!(up, px(3. * 34. - 34.), "under the head that sticks");
        assert_eq!(
            measured.scroll_to(19, px(0.), view),
            px(20. * 34. + ROOM - 200.),
            "never past the end"
        );
        assert_eq!(measured.scroll_to(0, px(100.), view), px(0.));

        // Without heads the fade above is what a row has to be clear of.
        let plain = Measured::of(&without_heads(20), 13., TwoLines);
        let row = plain.edges[1];
        let up = plain.scroll_to(3, px(400.), view);
        assert_eq!(up, row * 3. - px(GONE_ROWS), "under the fade above");
    }
}
