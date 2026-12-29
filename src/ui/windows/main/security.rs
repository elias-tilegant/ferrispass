//! "Security" and "When someone leaves": what stands on the right while no
//! entry is selected, the notice above the fields of one that is, and what a
//! press does there.
//!
//! The list in the middle is the window's own (`list.rs`), and an entry has
//! the page it has everywhere (`entry.rs`). Two things are different here.
//! Return changes the password of the entry that is shown, or goes on to the
//! next one, and never signs in: only the button "Sign in" of a step does.
//! And an entry can be in a vault the window does not show. That vault is
//! shown then, and the page comes back in it.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnyElement, App, AppContext as _, ClickEvent, Context, ElementId, Entity, FocusHandle,
    Focusable as _, IntoElement as _, Pixels, ScrollHandle, SharedString, Subscription, Task,
    WeakEntity, Window, px,
};

use super::edit::Begin;
use super::entry::On;
use super::list::tile;
use super::{MainView, on};
use crate::app::{EntryInVault, HideError, OpenVaultId};
use crate::keepass::EntryField;
use crate::keepass::merge::question::Thing;
use crate::tr;
use crate::ui::ds::components::main_window::{
    EntryColumn, EntryShape, MainAction as MainButton, QuietVerb, VerbTone,
};
use crate::ui::ds::components::security::{
    Advice, AdviceStep, AdviceTone, DayField, DayPicked, DayRow, DayShown, First, MarkedRow,
    PageHead, RowMark, SideNote, Tallies, Tally, ThinBar,
};
use crate::ui::ds::components::{FerrisMoment, Holds};
use crate::ui::ds::icons::FpIcon;
use crate::ui::vm::after_leave::{AfterLeaveVm, StepAction as LeavingAction};
use crate::ui::vm::main::{Apart, EndDoes, EntryKey, ListKind, MainWindowVm, Page, PressedBy};
use crate::ui::vm::security::{
    Beside, Check, MainAction, Notice, Overview, SecurityVm, StepAction, Tone,
};
use crate::ui::windows::settings::{self, Place};

/// What the view keeps for the two pages.
pub(super) struct Kept {
    /// The last day of somebody who leaves.
    pub(super) day: Entity<DayField>,
    /// The vault the row with that day was about, while it is on the page.
    asks_about: Option<OpenVaultId>,
    /// Waits for the moment the pages say something else by themselves.
    pub(super) ends: Option<Task<()>>,
    /// How the window was at each step of the way back, which the model keeps.
    pub(super) ways: Vec<Way>,
    _picked: Subscription,
}

/// How the window was when one of the pages came up.
pub(super) struct Way {
    /// So far down were the rows.
    top: Pixels,
    selected: Option<EntryKey>,
    /// Where the keyboard was.
    keys: Option<FocusHandle>,
}

impl Kept {
    pub fn new(window: &mut Window, cx: &mut Context<MainView>) -> Self {
        let day = cx.new(DayField::new);
        let picked = cx.subscribe_in(&day, window, |main, _, picked: &DayPicked, window, cx| {
            main.keep_last_day(*picked, window, cx);
        });
        Self {
            day,
            asks_about: None,
            ends: None,
            ways: Vec::new(),
            _picked: picked,
        }
    }

    /// Whether the calendar is open.
    pub fn is_open(&self, cx: &App) -> bool {
        self.day.read(cx).is_open()
    }

    /// Closes the calendar. If that had the keyboard, its row has it then.
    pub fn close(&self, window: &mut Window, cx: &mut Context<MainView>) {
        self.day.update(cx, |day, cx| day.close(window, cx));
    }

    /// The row with the last day is gone, by a lock or because somebody went
    /// on. Nothing of the day stays behind, and the calendar does not come up
    /// with the row the next time. Returns whether the row had the keyboard.
    pub fn forget_the_day(&mut self, window: &mut Window, cx: &mut Context<MainView>) -> bool {
        self.asks_about = None;
        self.close(window, cx);
        self.day.update(cx, |day, cx| {
            day.forget(cx);
            day.focus_handle(cx).is_focused(window)
        })
    }
}

impl MainView {
    // ----------------------------------------------------------- the pages --

    pub(super) fn open_security(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.go_apart(MainWindowVm::go_to_security, window, cx);
    }

    fn open_leaving(&mut self, vault: OpenVaultId, window: &mut Window, cx: &mut Context<Self>) {
        self.go_apart(move |vm| vm.go_to_leaving(vault), window, cx);
    }

    /// Shows "Differences" of the vault that is shown, with the row of `at`, or
    /// else the first one nobody has answered.
    pub(super) fn open_differences(
        &mut self,
        at: Option<&Thing>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shown = self.state.read(cx).open_vault().map(|vault| vault.id());
        let Some(vault) = shown.and_then(|shown| OpenVaultId::of(shown.session())) else {
            return;
        };
        let at = at.cloned();
        let opens = move |main: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            main.state
                .update(cx, |state, cx| state.look_at_differences(vault, cx));
            main.goes_apart(|vm| vm.go_to_differences(vault, at.as_ref()), window, cx);
            main.bring_the_row_into_view(window, cx);
            // Whatever was clicked, "Later" can be under the mouse now.
            main.noticed.rests.for_another_page();
        };
        self.close_menu(window, cx);
        self.leave_then(opens, window, cx);
    }

    fn go_apart(
        &mut self,
        goes: impl FnOnce(&mut MainWindowVm) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_menu(window, cx);
        let opens = |main: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            main.goes_apart(goes, window, cx);
        };
        self.leave_then(opens, window, cx);
    }

    /// The one way in, once the form is closed. It keeps how the window is now
    /// for the way back.
    fn goes_apart(
        &mut self,
        goes: impl FnOnce(&mut MainWindowVm),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // What was there before the page about a version is behind it.
        let keys = match self.leave_news(cx) {
            Some(open) => open.came_from,
            None => self.comes_from(window, cx),
        };
        let way = Way {
            top: self.rows_pane.read(cx).top(),
            selected: self.vm.selected().cloned(),
            keys,
        };
        let ways = &mut self.security.ways;
        debug_assert_eq!(ways.len(), self.vm.steps_back());
        goes(&mut self.vm);
        if self.vm.steps_back() > ways.len() {
            ways.push(way);
        }
        self.acted(window, cx);
        self.search_follows(window, cx);
        self.rows_pane.update(cx, |rows, _| rows.begin_again());
        self.page_pane.update(cx, |page, _| page.begin_again());
    }

    /// The model has gone a step back, because somebody wanted to or because
    /// there is nothing to say on the page any more. The rows are as far down
    /// as they were, or where the entry next to the one that is gone is.
    pub(super) fn follow_the_way(
        &mut self,
        came_back: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(step) = came_back {
            let way = self.security.ways.get(step);
            let moved = way.is_some_and(|way| way.selected.as_ref() != self.vm.selected());
            let top = way.map_or(px(0.), |way| way.top);
            self.rows_pane
                .update(cx, |rows, _| rows.come_back(top, moved));
            self.page_pane.update(cx, |page, _| page.begin_again());
            self.search_follows(window, cx);
        }
        self.security.ways.truncate(self.vm.steps_back());
    }

    /// Escape, and "Back" above the list. The keyboard is where it was before
    /// the page. Returns whether there was a way back.
    pub(super) fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let was = self.vm.apart();
        let keys = self.security.ways.last().and_then(|way| way.keys.clone());
        if !self.vm.go_back() {
            return false;
        }
        // From an entry to the overview the list stays where it is.
        let keys = keys.filter(|_| self.vm.apart() != was);
        self.acted(window, cx);
        self.give_back(keys.as_ref(), window, cx);
        true
    }

    /// The page leads to the lock screen of a vault that is locked, and is there
    /// again once that is open.
    pub(super) fn unlock_a_vault(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let opens = |main: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            main.vm.unlocks_a_vault();
            main.open_vault_at(path, window, cx);
        };
        self.leave_then(opens, window, cx);
    }

    /// Shows the vault of the entry that was picked, when that is another one
    /// than the window shows. The page is there again then, with the entry.
    pub(super) fn show_its_vault(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let vault = self.vm.wants_vault();
        let path = vault.and_then(|vault| state.open_vault_path(vault));
        if let Some(path) = path.map(PathBuf::from) {
            self.open_vault_at(path, window, cx);
        }
    }

    /// A row that ends the list was pressed.
    pub(super) fn press_end(
        &mut self,
        does: EndDoes,
        click: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match does {
            EndDoes::ShowHidden => self.show_hidden(window, cx),
            EndDoes::SomeoneLeaves(vault) => self.open_leaving(vault, window, cx),
        }
        self.back_to_the_list(click, window, cx);
    }

    fn show_hidden(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.vm.show_hidden();
        self.acted(window, cx);
    }

    /// The entry `id` of the vault that is shown got a new password. The
    /// editor says so as soon as the vault has it, before anything is drawn.
    pub fn password_saved(&mut self, id: &str, cx: &mut Context<Self>) {
        let vault = self.state.read(cx).open_vault().map(|vault| vault.id());
        if let Some(vault) = vault {
            let key = EntryKey::new(vault.session(), id);
            self.vm.password_saved(&key, chrono::Local::now());
        }
    }

    /// The command in the menu of an entry.
    pub(super) fn hide_shown_notice(
        &mut self,
        hidden: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = self.shown().and_then(EntryKey::in_vault) else {
            return;
        };
        let done = self
            .state
            .update(cx, |state, cx| state.hide_notice(&key, hidden, cx));
        self.kept_or_say(done, tr!("security.hidden.not_kept"), cx);
        self.settle(window, cx);
    }

    fn keep_last_day(
        &mut self,
        DayPicked(day): DayPicked,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(vault) = self.asks_for_a_day() else {
            return;
        };
        if !self.sees_the_vault(cx) {
            return;
        }
        let done = self
            .state
            .update(cx, |state, cx| state.set_last_day(vault, day, cx));
        self.kept_or_say(done, tr!("after_leave.day.not_kept"), cx);
        self.settle(window, cx);
    }

    fn kept_or_say(
        &mut self,
        done: Result<(), HideError>,
        failed: SharedString,
        cx: &mut Context<Self>,
    ) {
        if done.is_err() {
            self.say(failed, cx);
        }
    }

    /// The vault the row with the last day is about, while it is on the page.
    fn asks_for_a_day(&self) -> Option<OpenVaultId> {
        match (self.vm.apart(), self.vm.page()) {
            (Some(Apart::Leaving(vault)), Some(Page::Apart)) => Some(vault),
            _ => None,
        }
    }

    /// Forgets the last day once its row is gone, and waits until an entry
    /// expires or a day begins. The number in the sidebar goes by that, so it
    /// waits wherever the window is.
    pub(super) fn care_settled(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (before, now) = (self.security.asks_about, self.asks_for_a_day());
        let is_gone = before.is_some() && before != now;
        if is_gone && self.security.forget_the_day(window, cx) {
            self.take_focus(window, cx);
        }
        self.security.asks_about = now;
        let until = self.vm.good_until();
        self.security.ends = until.map(|until| {
            let wait = until - chrono::Utc::now();
            // A Mac that sleeps does not count, so a long wait looks again.
            let wait = wait.to_std().unwrap_or_default().min(LOOKS_AGAIN);
            cx.spawn_in(window, async move |view, cx| {
                cx.background_executor()
                    .timer(wait + Duration::from_millis(50))
                    .await;
                let _ = view.update_in(cx, |view, window, cx| view.catch_up(window, cx));
            })
        });
    }

    // ------------------------------------------------------------ presses --

    /// What the large button does that shows: the one of the notice, or the
    /// one the overview begins with. It never signs in.
    pub(super) fn advised(&self) -> Option<MainAction> {
        if self.shown().is_some() {
            Some(self.vm.advice()?.main.as_ref()?.action.clone())
        } else if self.vm.apart()? == Apart::Security {
            first(self.vm.security()).map(MainAction::GoOn)
        } else {
            None
        }
    }

    /// Return in the list of one of the pages: what its large button does. It
    /// answers no question, and does nothing on a page without that button.
    pub(super) fn press_return_apart(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.the_question().is_some() {
            return self.press_return_in_question(window, cx);
        }
        let now = cx.background_executor().now();
        if let Some(does) = self.means_the_advice(now, window, cx) {
            self.run_advice(does, window, cx);
        }
    }

    /// The large button itself.
    pub(super) fn press_advice(
        &mut self,
        click: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let began = self.began(click, cx);
        let Some(does) = self.means_the_advice(began.at, window, cx) else {
            return;
        };
        self.run_advice(does, window, cx);
        if !began.by_key {
            self.noticed.rests.for_the_mouse();
            // The next entry comes with its vault, which is not there yet.
            self.noticed.clicked = self.vm.wants_vault().is_some();
        }
    }

    fn run_advice(&mut self, action: MainAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            MainAction::ChangePassword => {
                self.edit_shown(Begin::In(EntryField::Password), window, cx);
            }
            // Nothing but the day is over.
            MainAction::EnterDetails => {
                self.edit_shown(Begin::In(EntryField::Expires), window, cx);
            }
            MainAction::GoOn(next) => self.go_on_with(&next, window, cx),
        }
    }

    fn go_on_with(&mut self, next: &EntryInVault, window: &mut Window, cx: &mut Context<Self>) {
        self.go_on_with_row(&EntryKey::from(next.clone()), window, cx);
    }

    pub(super) fn go_on_with_row(
        &mut self,
        next: &EntryKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pick(next, window, cx);
        self.bring_the_row_into_view(window, cx);
    }

    /// The row that is selected by now, with the keyboard on it.
    pub(super) fn bring_the_row_into_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.rows_pane.update(cx, |rows, cx| {
            rows.bring_into_view();
            cx.notify();
        });
        self.focus_list(window, cx);
    }

    /// A button of a step of the notice of `key`.
    fn run_step(
        &mut self,
        key: &EntryKey,
        action: StepAction,
        click: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let began = self.began(click, cx);
        if !self.means_what_shows(click, key, window, cx) {
            return;
        }
        match action {
            StepAction::OpenWebsite => self.open_website(key, cx),
            // The button itself was pressed, by whatever means. In production
            // it asks, and the second press on it is the answer.
            StepAction::SignIn => self.press(PressedBy::Click, began.at, window, cx),
            // Not offered while the app cannot type from here.
            StepAction::TypeIn => {}
        }
        self.back_to_the_list(click, window, cx);
    }

    /// The button of a step on the page "When someone leaves". Nothing
    /// happens for a vault that was locked meanwhile.
    pub(super) fn run_leaving_step(
        &mut self,
        vault: OpenVaultId,
        action: LeavingAction,
        cx: &mut Context<Self>,
    ) {
        let path = self.state.read(cx).open_vault_path(vault);
        let Some(path) = path.map(PathBuf::from) else {
            return;
        };
        match action {
            LeavingAction::ChangeTeamPassword => settings::open(Some(Place::Vault(path)), cx),
            // Not offered while the address of the file is not known.
            LeavingAction::OpenInBrowser => {}
        }
    }
}

/// How long a wait for the clock is at most.
const LOOKS_AGAIN: Duration = Duration::from_secs(15 * 60);

/// The entry the overview begins with, while that shows.
fn first(page: Option<&Rc<SecurityVm>>) -> Option<EntryInVault> {
    match &page?.beside {
        Beside::Overview(overview) => overview.first.as_ref().map(|first| first.key.clone()),
        Beside::Entry { .. } => None,
    }
}

// ----------------------------------------------- the notice of an entry --

impl On<'_> {
    /// The notice above the fields of the entry, with everything that can be
    /// done about it.
    pub(super) fn advice(&self, notice: &Notice) -> Advice {
        let (this, shape) = (self.this, self.shape);
        let tone = match notice.tone {
            Tone::Date => AdviceTone::Date,
            Tone::Attention => AdviceTone::Attention,
            Tone::Underway => AdviceTone::Underway,
            Tone::Done => AdviceTone::Done,
        };
        let mut advice = Advice::new("main-advice", shape, tone, notice.headline.clone())
            // It takes the place of another one while the page stays.
            .news(matches!(notice.tone, Tone::Underway | Tone::Done));
        for why in notice.why.iter().chain(&notice.also) {
            advice = advice.why(why.clone());
        }
        // Another entry has to be connected first. That comes before a step
        // that signs in.
        if let Some(first) = self.first_step().filter(|_| !notice.steps.is_empty()) {
            advice = advice.first(first);
        }
        for step in &notice.steps {
            let mut drawn = AdviceStep::new(
                ("main-advice-step", step.number),
                step.number,
                step.title.clone(),
                step.spoken.clone(),
            );
            if let Some(why) = &step.why {
                drawn = drawn.why(why.clone());
            }
            let last = step.verbs.len().saturating_sub(1);
            for (at, verb) in step.verbs.iter().enumerate() {
                if verb.action == StepAction::SignIn && !self.can_sign_in() {
                    continue;
                }
                let (key, action) = (self.page.key.clone(), verb.action);
                let id = ("main-advice-verb", 10 * step.number + at);
                let mut quiet = QuietVerb::new(id, verb.word.clone()).on_click(on(
                    this,
                    move |main, click, window, cx| {
                        main.run_step(&key, action, click, window, cx);
                    },
                ));
                if at == last {
                    quiet = quiet.tone(VerbTone::Primary);
                }
                if action == StepAction::OpenWebsite {
                    quiet = quiet.leads_out();
                }
                drawn = drawn.verb(quiet);
            }
            advice = advice.step(drawn);
        }
        match self.advice_action(notice) {
            Some(action) => advice.action(action),
            None => advice,
        }
    }

    /// The large button of the notice.
    pub(super) fn advice_action(&self, notice: &Notice) -> Option<MainButton> {
        // A question has its answers where the large button is. What became
        // of a press stands under that button too, so without one of its own
        // the notice has the button of the entry then.
        if self.asks() || (notice.main.is_none() && self.told().is_some()) {
            return self.action();
        }
        let main = notice.main.as_ref()?;
        let mut button = MainButton::new("main-advice-action", self.shape, main.word.clone())
            .on_click(on(self.this, |main, click: &ClickEvent, window, cx| {
                main.press_advice(click, window, cx);
            }));
        if matches!(main.action, MainAction::GoOn(_)) {
            // The list has the mark on it, so half a name says no more.
            button = button.short(tr!("security.saved.next_short"));
        }
        Some(match self.told() {
            Some(line) => button.state(line),
            None => button,
        })
    }
}

// ------------------------------------------------- without an entry --

/// The page while no entry is selected.
pub(super) fn page(
    main: &MainView,
    this: &WeakEntity<MainView>,
    shape: EntryShape,
    scroll: &ScrollHandle,
) -> Option<AnyElement> {
    let children = match main.vm.apart()? {
        Apart::Security => match &main.vm.security()?.beside {
            Beside::Overview(overview) => self::overview(main, this, overview, shape),
            Beside::Entry { .. } => return None,
        },
        Apart::Leaving(_) => leaving(main, this, main.vm.leaving()?, shape),
        // One of its questions is always selected (`decide.rs`).
        Apart::Differences(_) => return None,
    };
    let mut column = EntryColumn::new("main-page", tr!("main.region.entry"), shape).scroll(scroll);
    for child in children {
        column = column.child(child);
    }
    Some(column.into_any_element())
}

fn overview(
    main: &MainView,
    this: &WeakEntity<MainView>,
    page: &Overview,
    shape: EntryShape,
) -> Vec<AnyElement> {
    let mut head = PageHead::new("main-security-title", shape, page.title.clone());
    if let Some(line) = &page.line {
        head = head.text(line.clone());
    }
    let covered = main.covered || main.menu.is_some();
    head = head.figure(page.all_is_well().then(|| {
        FerrisMoment::back_to_where_you_were("main-security-ferris", Holds::Key).covered(covered)
    }));
    let mut parts = vec![head.into_any_element()];
    if let Some(first) = &page.first {
        let key = EntryKey::from(first.key.clone());
        // The entry is the first of the list, which has its tile.
        let row = main.vm.list().and_then(|list| list.row(&key));
        let tile = match row {
            Some(row) => tile(
                row.kind,
                row.sid.as_ref(),
                row.icon.clone(),
                row.letter.clone(),
                row.production,
            ),
            None => tile(ListKind::Other, None, None, None, false),
        };
        let start = MainButton::new("main-security-start", shape, first.verb.clone())
            .on_click(on(this, |main, click: &ClickEvent, window, cx| {
                main.press_advice(click, window, cx)
            }));
        let title = row.map_or_else(|| first.title.clone(), |row| row.title.clone());
        parts.push(
            First::new(
                "main-security-first",
                shape,
                first.label.clone(),
                tile,
                title,
                first.reason.clone(),
                start,
            )
            .into_any_element(),
        );
    }
    for (at, vault) in page.unsaved.iter().enumerate() {
        let mut row = MarkedRow::new(
            ("main-security-unsaved", at),
            shape,
            RowMark::Attention(FpIcon::StatusAttention),
            vault.title.clone(),
            vault.why.clone(),
        );
        if let Some(verb) = &vault.verb {
            row = row.verb(
                QuietVerb::new("main-security-save-help", verb.clone())
                    .description(vault.title.clone())
                    .on_click(on(this, |main, _: &ClickEvent, window, cx| {
                        main.about_the_failed_save(window, cx)
                    })),
            );
        }
        parts.push(row.into_any_element());
    }
    for vault in &page.locked {
        let path = vault.path.clone();
        let id = |name| of_the_vault(name, &vault.path);
        let unlock = QuietVerb::new(id("main-security-unlock"), vault.verb.clone())
            .description(vault.title.clone())
            .on_click(on(this, move |main, _: &ClickEvent, window, cx| {
                main.unlock_a_vault(path.clone(), window, cx);
            }));
        parts.push(
            MarkedRow::new(
                id("main-security-locked"),
                shape,
                RowMark::Sign(FpIcon::ChestShut),
                vault.title.clone(),
                vault.why.clone(),
            )
            .verb(unlock)
            .into_any_element(),
        );
    }
    if !page.counts.is_empty() {
        let counts = page
            .counts
            .iter()
            .map(|count| Tally::new(count.number, count.name.clone(), count.why.clone()));
        parts.push(Tallies::new("main-security-counts", shape, counts).into_any_element());
    }
    for (at, check) in page.checks.iter().enumerate() {
        let id: ElementId = ("main-security-check", at).into();
        parts.push(
            match check {
                Check::Fine { title, why } => {
                    MarkedRow::new(id, shape, RowMark::Done, title.clone(), why.clone())
                }
                Check::Hidden { title, why, verb } => MarkedRow::new(
                    id,
                    shape,
                    RowMark::Sign(FpIcon::EyeOff),
                    title.clone(),
                    why.clone(),
                )
                .verb(
                    QuietVerb::new("main-security-show", verb.clone())
                        .description(title.clone())
                        .on_click(on(this, |main, _: &ClickEvent, window, cx| {
                            main.show_hidden(window, cx);
                            main.focus_list(window, cx);
                        })),
                ),
            }
            .into_any_element(),
        );
    }
    parts.push(
        SideNote::new(
            "main-security-unchecked",
            shape,
            page.unchecked.title.clone(),
            page.unchecked.why.clone(),
        )
        .into_any_element(),
    );
    parts
}

/// The id of something in the row of a vault. It goes with the vault, so that
/// the keyboard stays on the button when a row above it goes.
fn of_the_vault(name: &'static str, path: &Path) -> ElementId {
    let path = path.to_string_lossy().into_owned();
    ElementId::from((ElementId::from(name), SharedString::from(path)))
}

fn leaving(
    main: &MainView,
    this: &WeakEntity<MainView>,
    page: &AfterLeaveVm,
    shape: EntryShape,
) -> Vec<AnyElement> {
    let day = &page.day;
    let mut parts = vec![
        PageHead::new("main-leaving-title", shape, page.title.clone())
            .text(page.why.clone())
            .into_any_element(),
        DayRow::new(
            "main-leaving-day",
            shape,
            &main.security.day,
            DayShown {
                label: day.label.clone(),
                day: day.chosen,
                today: chrono::Local::now().date_naive(),
                text: day.text.clone(),
                note: day.kept.clone(),
                remove: day.remove.clone().unwrap_or_default(),
            },
        )
        .into_any_element(),
    ];
    let of = page.steps.len();
    parts.extend(page.steps.iter().map(|step| {
        let mark = if step.done {
            RowMark::Done
        } else {
            RowMark::Number(step.number)
        };
        let mut row = MarkedRow::new(
            ("main-leaving-step", step.number),
            shape,
            mark,
            step.title.clone(),
            step.why.clone(),
        )
        .says(tr!(
            "security.step.spoken",
            number = step.number,
            steps = of,
            title = step.title
        ));
        if let Some((word, action)) = &step.verb {
            let (vault, action) = (page.vault, *action);
            let verb = QuietVerb::new(("main-leaving-verb", step.number), word.clone())
                .description(step.title.clone())
                .on_click(on(this, move |main, _: &ClickEvent, _, cx| {
                    main.run_leaving_step(vault, action, cx);
                }));
            row = row.verb(verb);
        }
        if let Some(bar) = &step.progress {
            row = row.bar(ThinBar::new(
                "main-leaving-bar",
                bar.new,
                bar.all,
                bar.spoken.clone(),
            ));
        }
        row.into_any_element()
    }));
    parts
}
