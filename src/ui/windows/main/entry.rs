//! The page of an entry, and the view around every page.
//!
//! A one-time code counts down in a line of its own, so its ring draws this
//! view and never the list. A secret is read from the vault for the frame it
//! is drawn in, and nothing here keeps it.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, ClickEvent, Context, Div, ElementId, Entity, FocusHandle, IntoElement,
    ParentElement as _, Pixels, Render, ScrollHandle, SharedString, Styled as _, WeakEntity,
    Window, div, point, px,
};

use super::copy::{Copied, Face};
use super::decide::Decides;
use super::edit::Begin;
use super::list::tile;
use super::menu::{MenuKind, with_menu};
use super::on_screen::{Drawn, TheAdvice, TheAnswers, TheButtons, TheEntry};
use super::sign_in::Button;
use super::versions::Stops;
use super::{MainView, Told, on};
use crate::app::actions::SaveVault;
use crate::app::editor::OpenStep;
use crate::app::services::one_time_code;
use crate::keepass::EntryField;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::components::main_window::{
    EntryColumn, EntryShape, EntryTitle, EntryTop, FOLD, Fact, Facts, FieldLine, FirstStep,
    LiveLine, MainAction, NoteText, Notice as NoticeLine, NoticeTone, QuietVerb, StateLine,
    SystemLine, SystemRole as RoleColumn, SystemStop, Tool, WhyAsked, entry_width, list_width,
    sidebar_width,
};
use crate::ui::ds::icons::FpIcon;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::u;
use crate::ui::vm;
use crate::ui::vm::main::differences::{TheQuestion, Undecided};
use crate::ui::vm::main::{
    DetailVm, Does, EntryKey, FieldId, FieldValue, FieldVm, LineVm, ListKind, Notice, Page,
    ProductionQuestion, SystemRole, TheVersions,
};
use crate::ui::vm::question::QUESTION_RESTS;
use crate::ui::vm::security::Tone;
use crate::{tp, tr};

/// How long the line of a one-time code goes on drawing itself. The code has
/// no end, only a next one, so this is longer than any window stays open.
pub(super) const ALWAYS: Duration = Duration::from_secs(60 * 60 * 24 * 365);

/// The room under the words of a question: in a narrow entry "Cancel" stands
/// there, and the lower edge fades while more follows.
const UNDER_A_QUESTION: f32 = dimension::SPACE_40 + FOLD;

/// Whatever the right side of the window shows.
pub(super) struct PagePane {
    pub(super) main: WeakEntity<MainView>,
    scroll: ScrollHandle,
    /// A question was asked, and the page has not gone to it yet.
    goes_to_the_question: bool,
    /// The line of the one-time code, and whose it is.
    code: Option<(EntryKey, Entity<LiveLine>)>,
    /// The stop for Tab of each field, so that the focus can come back to the
    /// line a copy was made from.
    lines: Vec<(FieldId, FocusHandle)>,
    pub versions: Stops,
    /// Of the page about a difference.
    pub decides: Decides,
    /// The first of the files that came up last, and its stop for Tab.
    pub new_file: (Option<u64>, FocusHandle),
    /// What the keys and the buttons did in the last frame.
    pub shown_entry: Drawn<TheEntry>,
    pub shown_buttons: Drawn<TheButtons>,
    pub shown_advice: Drawn<TheAdvice>,
    pub shown_versions: Drawn<TheVersions>,
    pub shown_question: Drawn<TheQuestion>,
    /// The same for its two answers, which always have to stand there for a
    /// moment.
    pub shown_answers: Drawn<TheAnswers>,
    /// There was no entry, and a key about one says so.
    pub shown_no_entry: Drawn<()>,
    #[cfg(test)]
    pub drawn: usize,
    /// The entry of the last frame.
    #[cfg(test)]
    pub drawn_entry: Option<EntryKey>,
    /// Whether the last frame asked if something is to be deleted for good.
    #[cfg(test)]
    pub drawn_question: bool,
}

impl PagePane {
    pub fn new(main: WeakEntity<MainView>, cx: &mut Context<Self>) -> Self {
        Self {
            main,
            scroll: ScrollHandle::new(),
            goes_to_the_question: false,
            code: None,
            lines: Vec::new(),
            versions: Stops::new(cx),
            decides: Decides::default(),
            new_file: (None, cx.focus_handle()),
            shown_entry: Drawn::default(),
            shown_buttons: Drawn::default(),
            shown_advice: Drawn::default(),
            shown_versions: Drawn::default(),
            shown_question: Drawn::default(),
            shown_answers: Drawn::default(),
            shown_no_entry: Drawn::default(),
            #[cfg(test)]
            drawn: 0,
            #[cfg(test)]
            drawn_entry: None,
            #[cfg(test)]
            drawn_question: false,
        }
    }

    /// Scrolls back to the top.
    pub fn begin_again(&mut self) {
        self.scroll.set_offset(point(px(0.), px(0.)));
    }

    /// Something else is under the mouse now, or has gone. The press that is on
    /// its way does not mean what the page shows.
    pub fn waits_again(&mut self, now: Instant) {
        self.shown_entry.waits_again(now);
        self.shown_buttons.waits_again(now);
        self.shown_advice.waits_again(now);
        self.shown_versions.waits_again(now);
        self.shown_question.waits_again(now);
        self.shown_answers.waits_again(now);
        self.shown_no_entry.waits_again(now);
    }

    pub(super) fn scroll_handle(&self) -> &ScrollHandle {
        &self.scroll
    }

    /// Goes to the question with the next frame that has it. What stands over
    /// it can be higher than the page, such as why a save failed.
    pub fn show_question(&mut self, cx: &mut Context<Self>) {
        self.goes_to_the_question = true;
        cx.notify();
    }

    /// The question is in the frame and ends that far below the edge. The page
    /// is scrolled no further than it takes to see it with both answers, and
    /// only once: whoever scrolls on stays there.
    fn question_is_drawn(&mut self, below: Pixels, window: &Window, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.goes_to_the_question) {
            return;
        }
        let at = self.scroll.offset();
        let room = u(UNDER_A_QUESTION).to_pixels(window.rem_size());
        let to = (at.y - below - room).min(px(0.));
        if to != at.y {
            self.scroll.set_offset(point(at.x, to));
            // Nothing can ask for a frame while one is drawn.
            let page = cx.entity_id();
            cx.defer(move |cx| cx.notify(page));
        }
    }

    /// Lets go of the line of the one-time code. It comes back with the next
    /// frame, at the rate the window needs by then.
    pub fn stop_ticking(&mut self) {
        self.code = None;
        self.decides.stop_ticking();
    }

    /// The vault is gone, and what was drawn of it goes as well.
    pub fn forget(&mut self) {
        self.stop_ticking();
        self.lines.clear();
        self.versions.forget();
        self.new_file.0 = None;
        self.shown_entry = Drawn::default();
        self.shown_buttons = Drawn::default();
        self.shown_advice = Drawn::default();
        self.shown_versions = Drawn::default();
        self.shown_question = Drawn::default();
        self.shown_answers = Drawn::default();
        self.decides = Decides::default();
        self.shown_no_entry = Drawn::default();
        self.goes_to_the_question = false;
        self.begin_again();
    }

    /// These lines are on the page. What another entry had, or this one before
    /// a change, is no stop any more, and nothing gives the keyboard to a line
    /// that is gone. No two lines share a stop, which would hold the keyboard
    /// on its way back: a vault has each field of an entry once.
    pub(super) fn has_lines(&mut self, ids: &[FieldId], cx: &mut Context<Self>) {
        let mut before: HashMap<FieldId, FocusHandle> = self.lines.drain(..).collect();
        for id in ids {
            let focus = before
                .entry(id.clone())
                .or_insert_with(|| cx.focus_handle());
            self.lines.push((id.clone(), focus.clone()));
        }
    }

    /// The stop of the line `copied` was made from, while that is on the page.
    pub fn copied_from(&self, copied: &Copied) -> Option<&FocusHandle> {
        match &copied.side {
            Some(from) => self.decides.side_focus(&from.what, from.side),
            None => self.line_focus(copied.field.as_ref()?),
        }
    }

    pub fn line_focus(&self, field: &FieldId) -> Option<&FocusHandle> {
        self.lines
            .iter()
            .find_map(|(id, focus)| (id == field).then_some(focus))
    }
}

/// What an element of the page is drawn with.
pub(super) struct On<'a> {
    pub(super) main: &'a MainView,
    pub(super) this: &'a WeakEntity<MainView>,
    pub(super) page: &'a DetailVm,
    pub(super) shape: EntryShape,
    /// What is still to be done about a password that was changed.
    pub(super) step: Option<OpenStep>,
}

impl MainView {
    /// Whether signing in would send a new password to an SAP system that
    /// does not know it yet. Return in the list does not do that; the button
    /// does.
    pub(super) fn signs_in_too_early(&self, cx: &App) -> bool {
        let key = self.vm.page().and_then(Page::entry).map(|page| &page.key);
        let step = key.and_then(|key| self.state.read(cx).open_step(key.as_str()));
        step.is_some_and(|step| step.signing_in.is_some())
    }

    /// The measures of the page in the window as it is now.
    pub(super) fn shape(&self, window: &Window, cx: &App) -> EntryShape {
        let width = window.viewport_size().width;
        let list = if self.starts() {
            px(0.)
        } else {
            list_width(width)
        };
        let text_size = px(cx.ds().text_size);
        let sidebar = self.has_sidebar().then(|| sidebar_width(width, text_size));
        EntryShape::for_width(entry_width(width, list, sidebar), text_size)
    }
}

impl On<'_> {
    fn verbs(&self, window: &Window, cx: &App) -> Vec<AnyElement> {
        // The way out of the trash is the large button.
        if self.page.in_trash {
            return Vec::new();
        }
        let key = self.page.key.clone();
        let first = self.main.first_star.as_ref();
        let first = first
            .filter(|(of, _)| self.page.starred && *of == key)
            .and_then(|(_, star)| star.figure(window, cx));
        let star = match first {
            Some(starfish) => Tool::drawn("main-star", starfish, tr!("main.tools.favorite")),
            None => {
                let star = if self.page.starred {
                    FpIcon::StarFill
                } else {
                    FpIcon::Star
                };
                Tool::new("main-star", star, tr!("main.tools.favorite"))
            }
        };
        let more = Tool::new("main-more", FpIcon::More, tr!("main.tools.more"))
            .expanded(self.main.menu_is_open(MenuKind::Entry))
            .on_click(on(self.this, |main, click, window, cx| {
                main.toggle_menu(MenuKind::Entry, click, window, cx);
            }));
        vec![
            QuietVerb::new("main-edit", tr!("main.tools.edit"))
                .focus_handle(self.main.edit_focus.clone())
                .on_click(self.edits(Begin::Name))
                .into_any_element(),
            star.toggled(self.page.starred)
                .keys("cmd-d")
                .on_click(on(self.this, move |main, click, window, cx| {
                    if !main.means_what_shows(click, &key, window, cx) {
                        return;
                    }
                    main.toggle_star(&key, window, cx);
                    main.back_to_the_list(click, window, cx);
                }))
                .into_any_element(),
            with_menu(
                more.into_any_element(),
                self.main,
                MenuKind::Entry,
                self.this,
                window,
                cx,
            ),
        ]
    }

    /// A press on a button of this page that opens the editor for its entry.
    fn edits(&self, begin: Begin) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let key = self.page.key.clone();
        on(self.this, move |main, click: &ClickEvent, window, cx| {
            if main.means_what_shows(click, &key, window, cx) {
                main.edit_shown(begin.clone(), window, cx);
            }
        })
    }

    pub(super) fn title(&self) -> EntryTitle {
        let page = self.page;
        let tile = tile(
            page.kind,
            page.sid.as_ref(),
            page.icon.clone(),
            page.letter.clone(),
            page.production,
        );
        let (mark, vault) = self.main.who_sees_it(&page.vault);
        let mut title =
            EntryTitle::new("main-title", self.shape, tile, page.title.clone()).who(mark, vault);
        if let Some(what) = &page.what {
            title = if page.production {
                title.production(what.clone())
            } else {
                title.what(what.clone())
            };
        }
        if let Some(folder) = &page.folder {
            title = title.place(folder.clone());
        }
        title
    }

    fn notice(&self, notice: Notice) -> NoticeLine {
        let (tone, icon) = match notice {
            Notice::NotSaved(_) => (NoticeTone::Danger, FpIcon::StatusDanger),
            Notice::Password(_) => (NoticeTone::Attention, FpIcon::Clock),
        };
        let line = NoticeLine::new("main-notice", self.shape, tone, icon, notice.text());
        let Some(verb) = notice.verb() else {
            return line;
        };
        let verb = QuietVerb::new("main-notice-verb", verb);
        line.verb(match notice {
            Notice::NotSaved(unsaved) => match unsaved.leads_on() {
                true => verb.on_click(on(self.this, |main, click, window, cx| {
                    main.verb_above_the_buttons(click, window, cx, MainView::about_the_failed_save);
                })),
                false => verb.on_click(on(self.this, |main, click, window, cx| {
                    main.verb_above_the_buttons(click, window, cx, |main, window, cx| {
                        window.dispatch_action(Box::new(SaveVault), cx);
                        main.back_to_the_list(click, window, cx);
                    });
                })),
            }
            .busy(unsaved.trying),
            Notice::Password(_) => verb.on_click(self.edits(Begin::In(EntryField::Password))),
        })
    }

    /// The other side has this entry differently, and the way to the question.
    fn undecided(&self, undecided: &Undecided) -> WhyAsked {
        let looks = on(self.this, MainView::look_at_the_question);
        let (what, why) = (undecided.headline.clone(), undecided.says.clone());
        WhyAsked::new("main-asked", self.shape, what, why)
            .verb(QuietVerb::new("main-asked-verb", tr!("differences.entry.verb")).on_click(looks))
    }

    /// What is new about the entry, at the top of its page.
    pub(super) fn news(&self, id: &'static str, words: impl Into<SharedString>) -> NoticeLine {
        NoticeLine::new(id, self.shape, NoticeTone::News, FpIcon::Clock, words)
    }

    /// The new password is saved, and has to be changed where somebody signs
    /// in with it. This stays until they say it is done, or until the lock.
    fn open_step(&self, step: &OpenStep) -> NoticeLine {
        let (tone, icon) = (NoticeTone::News, FpIcon::Dice);
        let line = NoticeLine::new("main-step", self.shape, tone, icon, step.text.clone());
        let done =
            QuietVerb::new("main-step-done", tr!("main.password.done")).on_click(on(self.this, {
                let key = self.page.key.clone();
                move |main, click: &ClickEvent, window, cx| {
                    if !main.means_what_shows(click, &key, window, cx) {
                        return;
                    }
                    main.state
                        .update(cx, |state, cx| state.finish_step(key.as_str(), cx));
                    // The button is gone now, and its focus with it.
                    main.leave_the_page(window, cx);
                }
            }));
        if !step.has_previous {
            return line.verb(done.focus_handle(self.main.step_focus.clone()));
        }
        let copy = QuietVerb::new("main-step-copy", tr!("main.password.copy_previous"))
            .focus_handle(self.main.step_focus.clone())
            .on_click(on(self.this, {
                let key = self.page.key.clone();
                move |main, click: &ClickEvent, window, cx| {
                    if !main.means_what_shows(click, &key, window, cx) {
                        return;
                    }
                    main.copy_previous(&key, window, cx);
                    main.back_to_the_list(click, window, cx);
                }
            }));
        line.verb(copy).verb(done)
    }

    pub(super) fn first_step(&self) -> Option<FirstStep> {
        let first = self.page.first_step.as_ref()?;
        let (to_open, to_copy) = (first.key.clone(), first.key.clone());
        let key = self.page.key.clone();
        Some(
            FirstStep::new(
                "main-first",
                self.shape,
                tr!("main.first.label"),
                first.name.clone(),
                format!("{} {}", tr!("main.tools.open"), first.name),
            )
            .copy(
                Tool::new(
                    "main-first-copy",
                    FpIcon::Copy,
                    tr!("main.first.copy_password", entry = first.name),
                )
                .on_click(on(self.this, move |main, click, window, cx| {
                    if !main.means_what_shows(click, &key, window, cx) {
                        return;
                    }
                    main.copy(&to_copy, FieldId::Password, window, cx);
                    main.back_to_the_list(click, window, cx);
                })),
            )
            .on_open(on(self.this, move |main, _: &ClickEvent, window, cx| {
                main.show_entry(&to_open, window, cx);
            })),
        )
    }

    /// Whether the page asks something: about a production system, or whether
    /// to delete the entry for good.
    pub(super) fn asks(&self) -> bool {
        self.page.question.is_some() || self.main.asks_to_delete(&self.page.key)
    }

    /// Whether the large button would sign in now.
    pub(super) fn can_sign_in(&self) -> bool {
        let action = self.page.action.as_ref();
        action.is_some_and(|action| action.does == Does::SignIn && action.lacks.is_none())
    }

    /// What became of the last press on a button of this page.
    fn became(&self) -> Option<&Told> {
        let told = self.main.told.as_ref();
        told.and_then(|(key, told)| (*key == self.page.key).then_some(told))
    }

    /// The same as the line under the large button.
    pub(super) fn told(&self) -> Option<StateLine> {
        match self.became()? {
            Told::HandedOver(words) | Told::BroughtBack(words) => {
                Some(StateLine::told("main-told", words.clone()))
            }
            Told::AsksThere => Some(StateLine::told("main-told", tr!("main.action.asks_there"))),
            Told::Failed(words) => Some(StateLine::asks("main-failed", words.clone())),
            Told::HasChanged => None,
        }
    }

    /// The large button, what stands beside it, and the line under it.
    pub(super) fn action(&self) -> Option<MainAction> {
        let page = self.page;
        let pressed = |button| pressed(self.this, &page.key, button);
        if self.main.asks_to_delete(&page.key) {
            let question = tr!("msg.delete_permanently", entry = page.title);
            let question = if page.in_trash {
                question
            } else {
                format!("{} {question}", tr!("main.action.trash_is_off")).into()
            };
            let shape = self.shape;
            return Some(answers_for_good(
                self.main, self.this, shape, question, pressed,
            ));
        }
        // A note has no button.
        let action = page.action.as_ref()?;
        // On "Security" Return does not sign in, so the button is calm there.
        // So it is while the system does not know the new password.
        let step = self.step.as_ref();
        let too_early = step.and_then(|step| step.signing_in.clone());
        let is_early = too_early.is_some() && page.question.is_none();
        let takes_return = action.takes_return() && self.main.vm.apart().is_none() && !is_early;
        let mut drawn = MainAction::new("main-action", self.shape, action.label.clone())
            .calm(!takes_return)
            .focus_handle(self.main.action_focus.clone())
            .on_click(pressed(Button::Main));
        if let Some(second) = &page.second {
            drawn = drawn.second(
                QuietVerb::new("main-second", second.label.clone())
                    .focus_handle(self.main.second_focus.clone())
                    .on_click(pressed(Button::Second)),
            );
        }
        let state = if let Some(question) = &page.question {
            let ProductionQuestion {
                word,
                asks,
                about,
                says,
            } = question.clone();
            let asks = StateLine::confirms("main-asks", word, asks, about, says);
            Some(heard(self.this, asks))
        } else {
            let told = self.told();
            let needs = || {
                let reason = action.reason.clone()?;
                Some(StateLine::needs("main-needs", reason))
            };
            told.or_else(needs)
                .or_else(|| too_early.map(|words| StateLine::plain("main-needs", words)))
        };
        Some(match state {
            Some(line) => drawn.state(line),
            None => drawn,
        })
    }

    /// The line of a field with everything but its value.
    fn with_tools(
        &self,
        line: FieldLine,
        field: &FieldVm,
        focus: Option<&FocusHandle>,
    ) -> FieldLine {
        let key = &self.page.key;
        let label = &field.label;
        let mut line = line.assistive(self.main.assistive).on_copy(
            tr!("main.field.copy", field = label),
            on(self.this, {
                let (key, id) = (key.clone(), field.id.clone());
                move |main, click, window, cx| {
                    if !main.means_what_shows(click, &key, window, cx) {
                        return;
                    }
                    main.copy(&key, id.clone(), window, cx);
                    main.back_to_the_list(click, window, cx);
                }
            }),
        );
        if let Some(focus) = focus {
            line = line.focus_handle(focus.clone());
        }
        let (face, flash) = self.main.copy_at(key, &field.id, None);
        self.copy_says(line.flash(flash), label, face)
    }

    /// The line with what it says of a copy of its value.
    pub(super) fn copy_says(&self, line: FieldLine, label: &SharedString, face: Face) -> FieldLine {
        says_of_a_copy(self.main, self.this, line, label, face)
    }

    fn field(&self, at: usize, focus: Option<&FocusHandle>, cx: &App) -> Option<FieldLine> {
        let field = self.page.fields.get(at)?;
        let id = ("main-field", at);
        let (shape, label) = (self.shape, field.label.clone());
        let line = match &field.value {
            // A website is read as a name, and the host of a server letter by
            // letter.
            FieldValue::Text(value)
            | FieldValue::Address {
                shown: value,
                opens: true,
            } => FieldLine::text(id, shape, label, value.clone()),
            FieldValue::Address { shown, .. } => {
                FieldLine::identifier(id, shape, label, shown.clone())
            }
            FieldValue::Secret => {
                let value = self.main.revealed_value(&self.page.key, &field.id, cx);
                let name = if value.is_some() {
                    tr!("main.field.hide", field = field.label)
                } else {
                    tr!("main.field.show", field = field.label)
                };
                let line = FieldLine::secret(id, shape, label).on_reveal(
                    name,
                    on(self.this, {
                        let (key, id) = (self.page.key.clone(), field.id.clone());
                        move |main, click, window, cx| {
                            if !main.means_what_shows(click, &key, window, cx) {
                                return;
                            }
                            main.toggle_secret(&key, id.clone(), window, cx);
                            main.back_to_the_list(click, window, cx);
                        }
                    }),
                );
                match value {
                    Some(value) => line.revealed(value),
                    None => line,
                }
            }
            // The ring needs the time and never the code. A seed nobody can
            // read has no code. The line stays, and a press on it says so.
            FieldValue::Code { period } => {
                let left = period.map_or(Duration::ZERO, |period| {
                    one_time_code::left(period, one_time_code::now(cx))
                });
                let period = period.unwrap_or(Duration::from_secs(30));
                FieldLine::code(id, shape, label, left, period)
            }
        };
        Some(self.with_tools(line, field, focus))
    }

    fn system_line(&self, line: &LineVm) -> SystemLine {
        let columns = line.stops.iter().map(|stop| {
            if stop.systems.is_empty() {
                return RoleColumn::gap(stop.word.clone(), tr!("main.line.missing"));
            }
            let systems: Vec<_> = stop
                .systems
                .iter()
                .map(|system| {
                    let drawn = SystemStop::new(system.name.clone()).open(system.shown);
                    if system.shown {
                        return drawn;
                    }
                    let key = system.key.clone();
                    drawn.on_open(on(self.this, move |main, _: &ClickEvent, window, cx| {
                        main.show_entry(&key, window, cx);
                    }))
                })
                .collect();
            RoleColumn::new(stop.word.clone(), systems)
                .production(stop.role == Some(SystemRole::Production))
        });
        let drawn = SystemLine::new("main-line", self.shape, line.label.clone(), columns);
        match &line.name {
            Some(name) => drawn.landscape(name.clone()),
            None => drawn,
        }
    }

    pub(super) fn fact_lines(&self, id: &'static str, facts: &[vm::main::Fact]) -> Option<Facts> {
        let facts = facts.iter().map(fact_line);
        (facts.len() > 0).then(|| Facts::new(id, self.shape, facts))
    }

    /// When the entry was changed, and the way to what it was before.
    fn changed(&self, way_in: &FocusHandle) -> Option<Facts> {
        let changed = self.page.changed.as_ref()?;
        let mut fact = Fact::new(tr!("main.facts.changed"), changed.clone());
        if let Some(versions) = &self.page.earlier_versions {
            let key = self.page.key.clone();
            fact = fact.verb(
                QuietVerb::new("main-to-versions", versions.clone())
                    .focus_handle(way_in.clone())
                    .on_click(on(self.this, move |main, click, window, cx| {
                        main.open_versions(click, &key, window, cx);
                    })),
            );
        }
        Some(Facts::new("main-changed", self.shape, [fact]))
    }

    pub(super) fn notes(&self) -> Option<NoteText> {
        let notes = self.page.notes.as_ref()?;
        Some(if self.page.kind == ListKind::Note {
            NoteText::secure("main-notes", self.shape, notes).assistive(self.main.assistive)
        } else {
            NoteText::notes("main-notes", self.shape, tr!("editor.label.notes"), notes)
        })
    }
}

pub(super) fn fact_line(fact: &vm::main::Fact) -> Fact {
    let (label, value) = (fact.label.clone(), fact.value.clone());
    match fact.identifier {
        true => Fact::identifier(label, value),
        false => Fact::new(label, value).warns(fact.warns),
    }
}

/// A press on `button` of the page of `key`.
pub(super) fn pressed(
    this: &WeakEntity<MainView>,
    key: &EntryKey,
    button: Button,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let key = key.clone();
    on(this, move |main, click: &ClickEvent, window, cx| {
        main.pressed_with(click, &key, button, window, cx);
    })
}

/// What stands under the title and the button of a page.
pub(super) fn body(shape: EntryShape) -> Div {
    div().pt(u(if shape.narrow() {
        dimension::SPACE_8
    } else {
        dimension::SPACE_12
    }))
}

/// A question that says when it is on the screen. No answer counts before
/// that.
pub(super) fn heard(this: &WeakEntity<MainView>, question: StateLine) -> StateLine {
    let main = this.clone();
    question.on_seen(move |seen, below, window, cx| {
        let now = cx.background_executor().now();
        let _ = main.update(cx, |main, cx| {
            main.question_is_seen(seen, now);
            let page = main.page_pane.clone();
            page.update(cx, |page, cx| page.question_is_drawn(below, window, cx));
        });
    })
}

/// The question whether to delete something for good, in the place of the
/// buttons of its page, with its answers below. A second press where "Delete
/// for good" was hits the question or "Cancel". The keyboard goes from the verb
/// that asked to "Cancel", so a second Space cancels as well. Return in the list
/// never deletes.
pub(super) fn answers_for_good<F: Fn(&ClickEvent, &mut Window, &mut App) + 'static>(
    main: &MainView,
    this: &WeakEntity<MainView>,
    shape: EntryShape,
    question: SharedString,
    pressed: impl Fn(Button) -> F,
) -> MainAction {
    let for_good = tr!("main.action.delete_forever_confirmed");
    MainAction::new("main-keep", shape, tr!("common.cancel"))
        .focus_handle(main.second_focus.clone())
        .on_click(pressed(Button::KeepIt))
        .asks_first(
            heard(this, StateLine::asks("main-asks", question)),
            QuietVerb::new("main-for-good", for_good).on_click(pressed(Button::DeleteForever)),
        )
}

/// `line` with what it says of a copy of its value, which is called `label`.
pub(super) fn says_of_a_copy(
    main: &MainView,
    this: &WeakEntity<MainView>,
    line: FieldLine,
    label: &SharedString,
    face: Face,
) -> FieldLine {
    match face {
        Face::Nothing => line,
        Face::Running(seconds) => {
            let after = main
                .copied
                .as_ref()
                .and_then(|copied| copied.clears_after)
                .map_or(seconds, |time| time.as_secs());
            line.copied(
                tr!("main.head.copied", seconds = seconds),
                tr!("main.head.copied_short", seconds = seconds),
                tp!(
                    "main.head.copied_says",
                    usize::try_from(after).unwrap_or(usize::MAX),
                    field = label
                ),
            )
            .on_clear(
                tr!("main.tools.clear_now"),
                on(this, |main, _: &ClickEvent, window, cx| {
                    main.clear_copy(window, cx);
                }),
            )
        }
        Face::Kept => {
            let words = tr!("main.head.copied_kept", field = label);
            line.copied(words.clone(), words.clone(), words)
        }
        Face::Cleared => line.cleared(tr!("quick.footer.cleared")),
    }
}

/// The place of the one-time code among the fields of a page.
fn code_at(page: &DetailVm) -> Option<usize> {
    let code = |field: &FieldVm| field.id == FieldId::Code;
    page.fields.iter().position(code)
}

impl PagePane {
    /// The line of the one-time code, which draws itself while it counts. The
    /// entry can get another line before it meanwhile, so the place of the
    /// line is looked up with every frame.
    fn code_line(
        &mut self,
        key: &EntryKey,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Entity<LiveLine> {
        if let Some((of, line)) = &self.code
            && of == key
        {
            return line.clone();
        }
        let (this, pane, of) = (self.main.clone(), cx.weak_entity(), key.clone());
        let draw = move |_: Duration, window: &mut Window, cx: &mut App| {
            let (Some(main), Some(pane)) = (this.upgrade(), pane.upgrade()) else {
                return div().into_any_element();
            };
            let main = main.read(cx);
            let Some(page) = main.vm.page().and_then(Page::entry) else {
                return div().into_any_element();
            };
            let on = On {
                main,
                this: &this,
                page,
                shape: main.shape(window, cx),
                step: None,
            };
            // The page may be another one by the time this is drawn.
            match code_at(page) {
                Some(at) if page.key == of => {
                    let focus = pane.read(cx).line_focus(&FieldId::Code);
                    let line = on.field(at, focus, cx);
                    div().children(line).into_any_element()
                }
                _ => div().into_any_element(),
            }
        };
        let until = cx.background_executor().now() + ALWAYS;
        // The ring moves in front of somebody. Behind another window the
        // seconds are enough.
        let line = if window.is_window_active() {
            LiveLine::ring(until, draw, cx)
        } else {
            LiveLine::seconds(until, draw, cx)
        };
        self.code = Some((key.clone(), line.clone()));
        line
    }

    fn entry(
        &mut self,
        main: &Entity<MainView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // What needs this view to change comes first: the stops for Tab, and
        // the line that draws itself.
        let page = main.read(cx).vm.page().and_then(Page::entry)?;
        let key = page.key.clone();
        #[cfg(test)]
        {
            self.drawn_entry = Some(key.clone());
        }
        let ids: Vec<FieldId> = page.fields.iter().map(|field| field.id.clone()).collect();
        let code = code_at(page);
        // Nothing counts down for a seed nobody can read, or under a dialog.
        let counts = code.is_some_and(|at| {
            matches!(page.fields[at].value, FieldValue::Code { period: Some(_) })
        });
        self.has_lines(&ids, cx);
        let ticking = if counts && !main.read(cx).covered {
            Some(self.code_line(&key, window, cx))
        } else {
            self.stop_ticking();
            None
        };

        let main = main.read(cx);
        let page = main.vm.page().and_then(Page::entry)?;
        let on = On {
            main,
            this: &self.main,
            page,
            shape: main.shape(window, cx),
            step: main.state.read(cx).open_step(page.key.as_str()),
        };
        let fields = (0..ids.len()).filter_map(|at| match &ticking {
            Some(line) if code == Some(at) => Some(line.clone().into_any_element()),
            _ => Some(
                on.field(at, Some(&self.lines[at].1), cx)?
                    .into_any_element(),
            ),
        });
        let mut top = EntryTop::new(on.title());
        if on.became() == Some(&Told::HasChanged) {
            let news = on.news("main-has-changed", tr!("versions.changed"));
            top = top.notice(news.answers());
        }
        // What to do about the password takes the place of what the entry is
        // for. That a change is not in the file, or that somebody has to say
        // first which side stays, comes before both, and then what is still to
        // do elsewhere: it may be from the save before.
        let advice = main.vm.advice();
        let not_saved = page.notice.is_some_and(Notice::is_trouble);
        let waits = not_saved || page.undecided.is_some();
        if let Some(undecided) = &page.undecided {
            top = top.asked(on.undecided(undecided));
        }
        if let (Some(step), false) = (&on.step, waits) {
            top = top.notice(on.open_step(step));
        } else if let Some(notice) = page.notice.filter(|_| advice.is_none() || not_saved) {
            top = top.notice(on.notice(notice));
        }
        let said_above = not_saved && advice.is_some_and(|it| it.is_about_the_file());
        // The line about what is still to do says already that the new password
        // is saved. Until that is done only the way on is left of the notice.
        let says_it = on.step.is_some() && !waits;
        let only_goes_on = advice.filter(|it| says_it && it.tone == Tone::Done);
        if let Some(action) = only_goes_on.and_then(|notice| on.advice_action(notice)) {
            top = top.action(action);
        }
        // The answers to a question stand in the notice below, and so does
        // what became of a press. Without that one they are up here.
        let speaks = on.asks() || on.told().is_some();
        if advice.is_none() || (said_above && speaks) {
            if let Some(first) = on.first_step() {
                top = top.first(first);
            }
            if let Some(action) = on.action() {
                top = top.action(action);
            }
        }
        let secure = page.kind == ListKind::Note;
        let notes = on.notes();
        let (before, after) = if secure { (notes, None) } else { (None, notes) };
        let body = body(on.shape)
            .children(before)
            .children(fields)
            .children(page.line.as_ref().map(|line| on.system_line(line)))
            .children(on.fact_lines("main-left-out", &page.left_out))
            .children(on.facts_and_files(self))
            .children(after)
            .children(on.changed(&self.versions.way_in));
        let mut column = EntryColumn::new(
            ElementId::from("main-entry"),
            tr!("main.region.entry"),
            on.shape,
        )
        .verbs(on.verbs(window, cx))
        .scroll(&self.scroll)
        .child(top);
        if let Some(advice) = advice.filter(|_| !said_above && only_goes_on.is_none()) {
            column = column.child(on.advice(advice));
        }
        Some(column.child(body).into_any_element())
    }
}

impl Render for PagePane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.drawn += 1;
            self.drawn_entry = None;
        }
        let Some(main) = self.main.upgrade() else {
            return div().size_full();
        };
        let form = main.update(cx, |main, cx| main.form(&self.main, window, cx));
        // Under a dialog nobody reads it.
        let view = main.read(cx);
        #[cfg(test)]
        {
            self.drawn_question = view.deleting.is_some();
        }
        if !view.covered {
            let (now, rests) = (cx.background_executor().now(), view.noticed.rests);
            self.shown_entry.shows(view.the_entry(), rests.entry, now);
            self.shown_buttons
                .shows(view.the_buttons(), rests.buttons, now);
            self.shown_advice
                .shows(view.the_advice(), rests.advice, now);
            self.shown_versions
                .shows(view.the_versions(), rests.versions, now);
            self.shown_question
                .shows(view.the_question(), rests.question, now);
            let no_entry = view.wants_an_entry().then_some(());
            self.shown_no_entry.shows(no_entry, QUESTION_RESTS, now);
        }
        let page = if form.is_some() {
            self.stop_ticking();
            form
        } else if let entry @ Some(_) = self.entry(&main, window, cx) {
            self.decides = Decides::default();
            entry
        } else {
            self.code = None;
            self.difference(&main, window, cx)
                .or_else(|| self.earlier_versions(&main, window, cx))
                .or_else(|| super::empty::page(&main, &self.scroll, window, cx))
        };
        // As they are drawn by now.
        let view = main.read(cx);
        if !view.covered {
            let answers = view.the_answers(&self.decides);
            let now = cx.background_executor().now();
            self.shown_answers.shows(answers, QUESTION_RESTS, now);
        }
        div().size_full().children(page)
    }
}
