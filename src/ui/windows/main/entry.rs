//! The page of an entry, and the view around every page.
//!
//! A one-time code counts down in a line of its own, so its ring draws this
//! view and never the list. A secret is read from the vault for the frame it
//! is drawn in, and nothing here keeps it.

use std::time::Duration;

use gpui::{
    AnyElement, App, ClickEvent, Context, ElementId, Entity, FocusHandle, IntoElement,
    ParentElement as _, Render, ScrollHandle, SharedString, Styled as _, WeakEntity, Window, div,
    point, px,
};

use super::copy::Face;
use super::list::tile;
use super::menu::{MenuKind, with_menu};
use super::on_screen::{Drawn, TheButtons, TheEntry};
use super::sign_in::Button;
use super::{MainView, Told, on};
use crate::app::actions::SaveVault;
use crate::app::editor::OpenStep;
use crate::app::services::one_time_code;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::components::main_window::{
    EntryColumn, EntryShape, EntryTitle, EntryTop, Fact, Facts, FieldLine, FirstStep, LiveLine,
    MainAction, NoteText, Notice as NoticeLine, NoticeTone, QuietVerb, StateLine, SystemLine,
    SystemRole as RoleColumn, SystemStop, Tool, VaultMark, entry_width, list_width, sidebar_width,
};
use crate::ui::ds::icons::FpIcon;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::u;
use crate::ui::vm::main::{
    DetailVm, EntryKey, FieldId, FieldValue, FieldVm, LineVm, ListKind, MainAction as EntryAction,
    Notice, Page, ProductionQuestion, SystemRole,
};
use crate::{tp, tr};

/// How long the line of a one-time code goes on drawing itself. The code has
/// no end, only a next one, so this is longer than any window stays open.
const ALWAYS: Duration = Duration::from_secs(60 * 60 * 24 * 365);

/// Whatever the right side of the window shows.
pub(super) struct PagePane {
    main: WeakEntity<MainView>,
    scroll: ScrollHandle,
    /// The line of the one-time code, and whose it is.
    code: Option<(EntryKey, Entity<LiveLine>)>,
    /// The stop for Tab of each field, so that the focus can come back to the
    /// line a copy was made from.
    lines: Vec<(FieldId, FocusHandle)>,
    /// What the keys and the buttons did in the last frame.
    pub shown_entry: Drawn<TheEntry>,
    pub shown_buttons: Drawn<TheButtons>,
    #[cfg(test)]
    pub drawn: usize,
    /// The entry of the last frame.
    #[cfg(test)]
    pub drawn_entry: Option<EntryKey>,
}

impl PagePane {
    pub fn new(main: WeakEntity<MainView>) -> Self {
        Self {
            main,
            scroll: ScrollHandle::new(),
            code: None,
            lines: Vec::new(),
            shown_entry: Drawn::default(),
            shown_buttons: Drawn::default(),
            #[cfg(test)]
            drawn: 0,
            #[cfg(test)]
            drawn_entry: None,
        }
    }

    /// Scrolls back to the top.
    pub fn begin_again(&mut self) {
        self.scroll.set_offset(point(px(0.), px(0.)));
    }

    /// Lets go of the line of the one-time code. It comes back with the next
    /// frame, at the rate the window needs by then.
    pub fn stop_ticking(&mut self) {
        self.code = None;
    }

    /// The vault is gone, and what was drawn of it goes as well.
    pub fn forget(&mut self) {
        self.stop_ticking();
        self.lines.clear();
        self.shown_entry = Drawn::default();
        self.shown_buttons = Drawn::default();
        self.begin_again();
    }

    pub fn line_focus(&self, field: &FieldId) -> Option<&FocusHandle> {
        self.lines
            .iter()
            .find_map(|(id, focus)| (id == field).then_some(focus))
    }
}

/// What an element of the page is drawn with.
struct On<'a> {
    main: &'a MainView,
    this: &'a WeakEntity<MainView>,
    page: &'a DetailVm,
    shape: EntryShape,
    /// What is still to be done about a password that was changed.
    step: Option<OpenStep>,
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
                .on_click(self.edits())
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
                cx,
            ),
        ]
    }

    /// A press on a button of this page that opens the editor for its entry.
    fn edits(&self) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let key = self.page.key.clone();
        on(self.this, move |main, click: &ClickEvent, window, cx| {
            if main.means_what_shows(click, &key, window, cx) {
                main.edit_shown(window, cx);
            }
        })
    }

    fn title(&self) -> EntryTitle {
        let page = self.page;
        let tile = tile(
            page.kind,
            page.sid.as_ref(),
            page.icon.clone(),
            page.letter.clone(),
            page.production,
        );
        let mut title = EntryTitle::new("main-title", self.shape, tile, page.title.clone())
            .who(VaultMark::own(), page.vault.clone());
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
            Notice::NotSaved(unsaved) => verb
                .on_click(on(self.this, |main, click, window, cx| {
                    window.dispatch_action(Box::new(SaveVault), cx);
                    main.back_to_the_list(click, window, cx);
                }))
                .busy(unsaved.trying),
            Notice::Password(_) => verb.on_click(self.edits()),
        })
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

    fn first_step(&self) -> Option<FirstStep> {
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

    /// The large button, what stands beside it, and the line under it.
    fn action(&self) -> Option<MainAction> {
        let page = self.page;
        let action = page.action.as_ref();
        let asks = self.main.asks_to_delete(&page.key);
        // A note has no button but this one.
        let label = if asks {
            tr!("main.action.delete_forever_confirmed")
        } else {
            action?.label.clone()
        };
        let pressed = |button: Button| {
            on(self.this, {
                let key = page.key.clone();
                move |main, click: &ClickEvent, window, cx| {
                    main.pressed_with(click, &key, button, window, cx);
                }
            })
        };
        let (main_button, second_button) = if asks {
            (Button::DeleteForever, Button::KeepIt)
        } else {
            (Button::Main, Button::Second)
        };
        let too_early = self.step.as_ref().and_then(|step| step.signing_in.clone());
        // Return in the list never deletes for good, so that answer is calm.
        let takes_return = action.is_some_and(EntryAction::takes_return);
        let is_calm = asks || !takes_return || too_early.is_some() && page.question.is_none();
        let mut drawn = MainAction::new("main-action", self.shape, label)
            .calm(is_calm)
            .focus_handle(self.main.action_focus.clone())
            .on_click(pressed(main_button));
        let second = if asks {
            Some(tr!("common.cancel"))
        } else {
            page.second.as_ref().map(|second| second.label.clone())
        };
        if let Some(label) = second {
            drawn =
                drawn.second(QuietVerb::new("main-second", label).on_click(pressed(second_button)));
        }
        let told = match &self.main.told {
            Some((key, told)) if *key == page.key => Some(told),
            _ => None,
        };
        let hears = |question: StateLine| {
            let main = self.this.clone();
            question.on_seen(move |seen, _, cx| {
                let now = cx.background_executor().now();
                let _ = main.update(cx, |main, _| main.question_is_seen(seen, now));
            })
        };
        let state = if asks {
            let question = tr!("msg.delete_permanently", entry = page.title);
            let question = if page.in_trash {
                question
            } else {
                format!("{} {question}", tr!("main.action.trash_is_off")).into()
            };
            Some(hears(StateLine::asks("main-asks", question)))
        } else if let Some(question) = &page.question {
            let ProductionQuestion {
                word,
                asks,
                about,
                says,
            } = question.clone();
            Some(hears(StateLine::confirms(
                "main-asks",
                word,
                asks,
                about,
                says,
            )))
        } else {
            match told {
                Some(Told::HandedOver(words)) => Some(StateLine::told("main-told", words.clone())),
                Some(Told::Failed(words)) => Some(StateLine::asks("main-failed", words.clone())),
                None => match action.and_then(|action| action.reason.clone()) {
                    Some(reason) => Some(StateLine::needs("main-needs", reason)),
                    None => too_early.map(|words| StateLine::plain("main-needs", words)),
                },
            }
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
        let (face, flash) = self.main.copy_at(key, &field.id);
        let line = line.flash(flash);
        match face {
            Face::Nothing => line,
            Face::Running(seconds) => {
                let after = self
                    .main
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
                    on(self.this, |main, _: &ClickEvent, window, cx| {
                        main.clear_copy(window, cx);
                    }),
                )
            }
            Face::Kept => {
                let words = tr!("main.head.copied_kept", field = label);
                line.copied(words.clone(), words.clone(), words)
            }
            Face::Cleared => line.cleared(tr!("main.head.cleared"), tr!("quick.footer.cleared")),
        }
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

    fn facts(&self) -> Option<Facts> {
        let facts: Vec<_> = self
            .page
            .facts
            .iter()
            .map(|fact| {
                if fact.identifier {
                    Fact::identifier(fact.label.clone(), fact.value.clone())
                } else {
                    Fact::new(fact.label.clone(), fact.value.clone())
                }
            })
            .collect();
        (!facts.is_empty()).then(|| Facts::new("main-facts", self.shape, facts))
    }

    /// When the entry was changed. How many versions came before is said and
    /// leads nowhere yet, so it is text like the rest of the line.
    fn changed(&self) -> Option<Facts> {
        let changed = self.page.changed.as_ref()?;
        let value: SharedString = match &self.page.earlier_versions {
            Some(versions) => format!("{changed} \u{b7} {versions}").into(),
            None => changed.clone(),
        };
        let fact = Fact::new(tr!("main.facts.changed"), value);
        Some(Facts::new("main-changed", self.shape, [fact]))
    }

    fn notes(&self) -> Option<NoteText> {
        let notes = self.page.notes.as_ref()?;
        Some(if self.page.kind == ListKind::Note {
            NoteText::secure("main-notes", self.shape, notes).assistive(self.main.assistive)
        } else {
            NoteText::notes("main-notes", self.shape, tr!("editor.label.notes"), notes)
        })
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
        // What another entry had, or this one before a change, is no stop any
        // more, and nothing gives the keyboard to a line that is gone.
        self.lines.retain(|(id, _)| ids.contains(id));
        for id in &ids {
            if self.line_focus(id).is_none() {
                self.lines.push((id.clone(), cx.focus_handle()));
            }
        }
        let code = code_at(page);
        // Nothing counts down for a seed nobody can read, or under a dialog.
        let counts = code.is_some_and(|at| {
            matches!(page.fields[at].value, FieldValue::Code { period: Some(_) })
        });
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
                on.field(at, self.line_focus(&ids[at]), cx)?
                    .into_any_element(),
            ),
        });
        let mut top = EntryTop::new(on.title());
        // That something is not in the file yet comes first. The step may be
        // from the save before.
        let trouble = page.notice.filter(|notice| notice.is_trouble());
        if let (Some(step), None) = (&on.step, trouble) {
            top = top.notice(on.open_step(step));
        } else if let Some(notice) = page.notice {
            top = top.notice(on.notice(notice));
        }
        if let Some(first) = on.first_step() {
            top = top.first(first);
        }
        if let Some(action) = on.action() {
            top = top.action(action);
        }
        let secure = page.kind == ListKind::Note;
        let notes = on.notes();
        let (before, after) = if secure { (notes, None) } else { (None, notes) };
        let body = div()
            .pt(u(if on.shape.narrow() {
                dimension::SPACE_8
            } else {
                dimension::SPACE_12
            }))
            .children(before)
            .children(fields)
            .children(page.line.as_ref().map(|line| on.system_line(line)))
            .children(on.facts())
            .children(after)
            .children(on.changed());
        Some(
            EntryColumn::new(
                ElementId::from("main-entry"),
                tr!("main.region.entry"),
                on.shape,
            )
            .verbs(on.verbs(window, cx))
            .scroll(&self.scroll)
            .child(top)
            .child(body)
            .into_any_element(),
        )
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
        if !view.covered {
            let (now, rests) = (cx.background_executor().now(), view.noticed.rests);
            self.shown_entry.shows(view.the_entry(), rests.entry, now);
            self.shown_buttons
                .shows(view.the_buttons(), rests.buttons, now);
        }
        let page = if form.is_some() {
            self.stop_ticking();
            form
        } else if let entry @ Some(_) = self.entry(&main, window, cx) {
            entry
        } else {
            self.stop_ticking();
            super::empty::page(&main, &self.scroll, window, cx)
        };
        div().size_full().children(page)
    }
}
