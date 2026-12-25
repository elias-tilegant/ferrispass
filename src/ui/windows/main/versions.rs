//! The earlier versions of an entry, in the place of its page: the list of
//! them, and one with the way to bring it back.
//!
//! A version looks like the page of its entry and works like it: a secret is
//! covered, shows for as long, and a copy of it is cleared like any other.
//! But nothing here is the entry. Only the button of a value copies it, no
//! key does and no press on the value, and a copy says at its line that it is
//! from this version.

use gpui::{
    AnyElement, App, ClickEvent, Context, ElementId, Entity, FocusHandle, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, Point, SharedString, Styled as _, WeakEntity, Window,
    div,
};
use zeroize::Zeroizing;

use super::entry::{On, PagePane, body, heard};
use super::{MainView, Told, on};
use crate::keepass::{BroughtBack, HistorySeen};
use crate::ui::ds::components::main_window::{
    EntryColumn, EntryTop, FieldLine, MainAction, Notice, NoticeTone, NowRow, QuietVerb, StateLine,
    VersionRow, VersionRows,
};
use crate::ui::ds::icons::FpIcon;
use crate::ui::ds::tokens::dimension;
use crate::ui::ds::typography::u;
use crate::ui::vm::main::{
    BringsBack, EntryKey, FieldId, FieldValue, FieldVm, ListKind, OneVersion, Page, Shows,
    VersionList, WayBack,
};
use crate::{tp, tr};

/// What is around the focus on one of the two pages.
const VERSIONS: &str = "MainVersions";

/// Which version a copy is from. The list can be another one by the time
/// somebody looks, and the number stands for another version then.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct FromVersion {
    pub number: usize,
    pub seen: HistorySeen,
}

/// The stops for Tab of the two pages, and where the page of the entry was.
pub(super) struct Stops {
    /// The verb on the page of the entry that leads here.
    pub way_in: FocusHandle,
    back: FocusHandle,
    /// Of the rows, by the number of their version.
    rows: Vec<(usize, FocusHandle)>,
    /// The row Tab comes to.
    stop: usize,
    /// How far the page of the entry was scrolled.
    came_from: Option<Point<Pixels>>,
}

impl Stops {
    pub fn new(cx: &mut Context<PagePane>) -> Self {
        Self {
            way_in: cx.focus_handle(),
            back: cx.focus_handle(),
            rows: Vec::new(),
            stop: 0,
            came_from: None,
        }
    }

    pub fn forget(&mut self) {
        self.rows.clear();
        (self.stop, self.came_from) = (0, None);
    }

    /// The stop to go to. Tab comes to that row from now on.
    fn goes_to(&mut self, to: GoesTo, cx: &mut Context<PagePane>) -> FocusHandle {
        match to {
            GoesTo::Row(number) => {
                self.stop = number;
                self.row(number, cx)
            }
            GoesTo::Back => self.back.clone(),
            GoesTo::WayIn => self.way_in.clone(),
        }
    }

    fn row(&mut self, number: usize, cx: &mut Context<PagePane>) -> FocusHandle {
        if let Some((_, focus)) = self.rows.iter().find(|(at, _)| *at == number) {
            return focus.clone();
        }
        let focus = cx.focus_handle();
        self.rows.push((number, focus.clone()));
        focus
    }
}

/// What the keyboard goes to after a step between the pages.
#[derive(Clone, Copy)]
enum GoesTo {
    Row(usize),
    Back,
    WayIn,
}

impl MainView {
    // ------------------------------------------------ from page to page --

    /// "3 earlier versions" on the page of `key`.
    pub(super) fn open_versions(
        &mut self,
        click: &ClickEvent,
        key: &EntryKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.means_what_shows(click, key, window, cx) {
            return;
        }
        self.vm.open_versions();
        // A sync can have taken the last one away.
        if !self.vm.is_among_versions() {
            return self.leave_the_page(window, cx);
        }
        self.told = None;
        self.vm.answer_no();
        self.page_pane.update(cx, |pane, _| {
            pane.versions.came_from = Some(pane.scroll_handle().offset());
        });
        self.another_version(Some(click), GoesTo::Row(0), window, cx);
    }

    pub(super) fn open_version(
        &mut self,
        click: &ClickEvent,
        number: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_meant(click, window, cx) {
            self.vm.open_version(number);
            self.another_version(Some(click), GoesTo::Back, window, cx);
        }
    }

    /// Escape, and "Back" on both pages: from a version to the list, and from
    /// there to the entry, where that was.
    pub(super) fn leave_versions(
        &mut self,
        click: Option<&ClickEvent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let was = self.vm.open_version_page().map(|(_, number)| number);
        self.vm.leave_version();
        self.another_version(click, was.map_or(GoesTo::WayIn, GoesTo::Row), window, cx);
        if was.is_none() {
            self.page_pane.update(cx, |pane, _| {
                let at = pane.versions.came_from.take();
                pane.scroll_handle().set_offset(at.unwrap_or_default());
            });
        }
    }

    /// Another page is there, by hand, and begins at its top. The keyboard
    /// goes along when somebody is on the way with it. After a click it goes
    /// back to the list, as after every click on a page.
    fn another_version(
        &mut self,
        click: Option<&ClickEvent>,
        to: GoesTo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let was_here = self.in_the_versions(window);
        self.acted(window, cx);
        let focus = self.page_pane.update(cx, |pane, cx| {
            cx.notify();
            pane.begin_again();
            pane.versions.goes_to(to, cx)
        });
        match click {
            Some(ClickEvent::Mouse(_)) => {
                self.take_focus(window, cx);
                // The second half of a double click does not mean what is
                // under the mouse now.
                self.noticed.rests.for_another_page();
            }
            None if !was_here => {}
            _ => window.focus(&focus, cx),
        }
    }

    pub(super) fn more_versions(
        &mut self,
        click: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_meant(click, window, cx) {
            return;
        }
        let first_new = match self.vm.versions().map(|page| &page.shows) {
            Some(Shows::List(list)) => list.rows.len(),
            _ => return,
        };
        self.vm.more_versions();
        self.acted(window, cx);
        self.page_pane.update(cx, |pane, cx| {
            let focus = pane.versions.goes_to(GoesTo::Row(first_new), cx);
            if matches!(click, ClickEvent::Keyboard(_)) {
                window.focus(&focus, cx);
            }
        });
        if matches!(click, ClickEvent::Mouse(_)) {
            // The first of the new rows is under the mouse now.
            self.noticed.rests.for_another_page();
        }
        self.back_to_the_list(click, window, cx);
    }

    fn in_the_versions(&self, window: &Window) -> bool {
        let around = window.context_stack();
        around.iter().any(|context| context.contains(VERSIONS))
    }

    /// The page is another one, and nobody here led to it: a sync changed the
    /// entry, so its list is there anew, or the entry is. The keyboard does
    /// not stay on something that is gone.
    pub(super) fn versions_went(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let list_is_there = self.vm.versions().is_some();
        let focus = self.page_pane.update(cx, |pane, cx| {
            pane.begin_again();
            pane.versions.goes_to(GoesTo::Row(0), cx)
        });
        if !self.in_the_versions(window) {
            return;
        }
        if list_is_there {
            window.focus(&focus, cx);
        } else {
            self.take_focus(window, cx);
        }
    }

    // ------------------------------------------------- its own values --

    /// Whether a press on one of the two pages means what is there now.
    fn is_meant(
        &mut self,
        click: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let began = self.began(click, cx);
        self.means_the_versions(began.at, window, cx)
    }

    /// The version that is open.
    pub(super) fn version_shown(&self) -> Option<FromVersion> {
        let (page, number) = self.vm.open_version_page()?;
        let seen = page.seen();
        Some(FromVersion { number, seen })
    }

    /// A value of the version that is open, for the frame that is drawn or
    /// for the clipboard.
    fn version_value(&self, field: &FieldId, cx: &App) -> Option<Zeroizing<String>> {
        let (page, number) = self.vm.open_version_page()?;
        let read_in = self.vm.versions_read_in()?;
        let state = self.state.read(cx);
        state
            .version_secret(page.key.as_str(), number, field.in_a_version()?, read_in)
            .filter(|value| !value.trim().is_empty())
    }

    pub(super) fn revealed_in_version(
        &self,
        field: &FieldId,
        cx: &App,
    ) -> Option<Zeroizing<String>> {
        let (page, number) = self.vm.open_version_page()?;
        let reveal = self.vm.revealed(cx.background_executor().now())?;
        let shows = reveal.version == Some(number)
            && reveal.key == page.key
            && reveal.field == *field
            && self.is_shown();
        shows.then(|| self.version_value(field, cx)).flatten()
    }

    pub(super) fn toggle_in_version(
        &mut self,
        click: &ClickEvent,
        field: FieldId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_meant(click, window, cx) {
            return;
        }
        let now = cx.background_executor().now();
        if self.vm.revealed(now).is_some_and(|it| it.field == field) {
            self.vm.hide_secret();
        } else {
            self.vm.reveal_in_version(field, now);
        }
        self.acted(window, cx);
        self.page_pane.update(cx, |_, cx| cx.notify());
    }

    /// Copies a value of the version that is open. That is no use of the
    /// entry, whose password is another one.
    pub(super) fn copy_from_version(
        &mut self,
        click: &ClickEvent,
        field: FieldId,
        label: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_meant(click, window, cx) {
            return;
        }
        self.acted(window, cx);
        self.stop_waiting(cx);
        let key = self.vm.versions().map(|page| page.key.clone());
        let (Some(key), Some(from)) = (key, self.version_shown()) else {
            return;
        };
        match self.version_value(&field, cx) {
            Some(value) => self.write_from_version(&key, from, field, &label, value, cx),
            None => self.say(tr!("main.field.nothing_to_copy", field = label), cx),
        }
    }

    // --------------------------------------------------- bringing back --

    pub(super) fn bring_back(
        &mut self,
        click: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let began = self.began(click, cx);
        if !self.means_the_versions(began.at, window, cx) {
            return;
        }
        match self.vm.press_bring_back(began.at) {
            BringsBack::Run {
                key,
                number,
                seen,
                lose_now,
            } => {
                let done = self.state.update(cx, |state, cx| {
                    state.bring_back_version(key.as_str(), number, seen, lose_now, cx)
                });
                match done {
                    Ok(BroughtBack::Done) => self.was_brought_back(&key, window, cx),
                    Ok(BroughtBack::WouldLoseNow) => self.asks_about_the_version(window, cx),
                    // Something was changed that this page has not heard of.
                    // Nobody here led to the list that comes now.
                    Ok(
                        BroughtBack::IsTheSame
                        | BroughtBack::Changed
                        | BroughtBack::InTrash
                        | BroughtBack::EditWaits,
                    ) => {
                        self.vm.read_versions_again();
                        self.catch_up(window, cx);
                    }
                    Err(error) => {
                        self.failed(&error, cx);
                        self.settle(window, cx);
                    }
                }
            }
            BringsBack::Asked => self.asks_about_the_version(window, cx),
            BringsBack::Nothing => self.show_question(cx),
        }
        if !began.by_key {
            self.noticed.rests.for_another_page();
        }
    }

    fn asks_about_the_version(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.vm.ask_to_lose_now();
        self.opens_over_the_page();
        self.acted(window, cx);
        self.show_question(cx);
    }

    /// The entry is there again, with the values of that version.
    fn was_brought_back(&mut self, key: &EntryKey, window: &mut Window, cx: &mut Context<Self>) {
        self.vm.close_versions();
        self.acted(window, cx);
        self.page_pane.update(cx, |pane, _| {
            pane.versions.forget();
            pane.begin_again();
        });
        let words = tr!("versions.brought_back");
        let page = self.vm.page().and_then(Page::entry);
        // A note has no button, and so no line under it.
        if page.is_some_and(|page| page.action.is_some()) {
            self.tell(key, Told::BroughtBack(words), cx);
        } else {
            self.say(words, cx);
        }
        self.leave_the_page(window, cx);
    }

    /// "Cancel" beside the question.
    fn keep_it_as_it_is(
        &mut self,
        click: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_meant(click, window, cx) {
            self.vm.answer_no();
            self.another_version(Some(click), GoesTo::Back, window, cx);
        }
    }
}

impl On<'_> {
    fn back(&self, focus: &FocusHandle) -> QuietVerb {
        QuietVerb::new("main-versions-back", tr!("common.back"))
            .keys("escape")
            .focus_handle(focus.clone())
            .on_click(on(self.this, |main, click, window, cx| {
                if main.is_meant(click, window, cx) {
                    main.leave_versions(Some(click), window, cx);
                }
            }))
    }

    /// The button that brings the version back, or its question with the two
    /// answers. `Err` is the sentence that says why there is none.
    fn way_back(&self, way: &WayBack) -> Result<MainAction, SharedString> {
        let button = |label: SharedString| {
            MainAction::new("main-bring-back", self.shape, label)
                .calm(true)
                .on_click(on(self.this, |main, click, window, cx| {
                    main.bring_back(click, window, cx);
                }))
        };
        Ok(match way {
            WayBack::None(why) => return Err(why.clone()),
            WayBack::Offered { label, says, .. } => {
                button(label.clone()).state(StateLine::plain("main-changes", says.clone()))
            }
            WayBack::Asks(question) => {
                let asks = StateLine::asks("main-asks", question.clone());
                button(tr!("versions.bring_back_anyway"))
                    .second(
                        QuietVerb::new("main-second", tr!("common.cancel"))
                            .on_click(on(self.this, |main, click, window, cx| {
                                main.keep_it_as_it_is(click, window, cx)
                            })),
                    )
                    .state(heard(self.this, asks))
            }
        })
    }

    /// A line of a version. It has the look of the entry's, and only its
    /// button copies.
    fn old_field(&self, field: &FieldVm, focus: Option<&FocusHandle>, cx: &App) -> FieldLine {
        let id = line_id(&field.id);
        let (shape, label) = (self.shape, field.label.clone());
        let line = match &field.value {
            FieldValue::Text(value)
            | FieldValue::Address {
                shown: value,
                opens: true,
            } => FieldLine::text(id, shape, label, value.clone()),
            FieldValue::Address { shown, .. } => {
                FieldLine::identifier(id, shape, label, shown.clone())
            }
            // No code is among them (`vm/main/versions.rs`).
            FieldValue::Secret | FieldValue::Code { .. } => {
                let value = self.main.revealed_in_version(&field.id, cx);
                let name = if value.is_some() {
                    tr!("main.field.hide", field = field.label)
                } else {
                    tr!("main.field.show", field = field.label)
                };
                let shows = field.id.clone();
                let line = FieldLine::secret(id, shape, label).on_reveal(
                    name,
                    on(self.this, move |main, click, window, cx| {
                        main.toggle_in_version(click, shows.clone(), window, cx);
                    }),
                );
                match value {
                    Some(value) => line.revealed(value),
                    None => line,
                }
            }
        };
        let (copies, name) = (field.id.clone(), field.label.clone());
        let line = line.assistive(self.main.assistive).by_its_button().on_copy(
            tr!("main.field.copy", field = field.label),
            on(self.this, move |main, click, window, cx| {
                main.copy_from_version(click, copies.clone(), name.clone(), window, cx);
            }),
        );
        let line = match focus {
            Some(focus) => line.focus_handle(focus.clone()),
            None => line,
        };
        let from = self.main.version_shown();
        let (face, flash) = self.main.copy_at(&self.page.key, &field.id, from);
        self.copy_says(line.flash(flash), &field.label, face)
    }

    fn list_of_versions(
        &self,
        list: &VersionList,
        rows: Vec<FocusHandle>,
        pane: &PagePane,
        this_pane: WeakEntity<PagePane>,
    ) -> VersionRows {
        let this = self.this;
        let stop = list
            .rows
            .iter()
            .position(|row| row.number == pane.versions.stop)
            .unwrap_or(0);
        let numbers: Vec<_> = list.rows.iter().map(|row| row.number).collect();
        let lines = list.rows.iter().zip(rows).map(|(row, focus)| VersionRow {
            number: row.number,
            day: row.day.clone(),
            time: row.time.clone(),
            what: row.what.clone(),
            says: row.says.clone(),
            focus,
        });
        let heads = [
            tr!("versions.as_of_head"),
            tr!("versions.changed_after_head"),
        ];
        let drawn = VersionRows::new(
            "main-versions",
            self.shape,
            tr!("glossary.earlier_versions"),
            heads,
            pane.scroll_handle(),
        )
        .now(NowRow {
            day: list.now.day.clone(),
            time: list.now.time.clone(),
            what: list.now.what.clone(),
            says: list.now.says.clone(),
        })
        .rows(lines)
        .stop(stop)
        .on_move(move |at, _, cx| {
            let Some(number) = numbers.get(at).copied() else {
                return;
            };
            let _ = this_pane.update(cx, |pane, cx| {
                pane.versions.stop = number;
                cx.notify();
            });
        });
        let main = this.clone();
        let drawn = drawn.on_open(move |number, click, window, cx| {
            let _ = main.update(cx, |main, cx| main.open_version(click, number, window, cx));
        });
        if list.left_out == 0 {
            return drawn;
        }
        drawn.left_out(
            tp!("versions.left_out", list.left_out),
            QuietVerb::new("main-versions-more", tr!("versions.show_more"))
                .on_click(on(this, |main, click, window, cx| {
                    main.more_versions(click, window, cx)
                })),
        )
    }
}

impl PagePane {
    /// The list of the earlier versions, or one of them.
    pub(super) fn earlier_versions(
        &mut self,
        main: &Entity<MainView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // What needs this view to change comes first: the stops for Tab.
        let shown = main.read(cx).vm.versions()?;
        let (numbers, fields): (Vec<usize>, Vec<FieldId>) = match &shown.shows {
            Shows::List(list) => (list.rows.iter().map(|row| row.number).collect(), Vec::new()),
            Shows::One(_) => {
                let fields = shown.page.fields.iter();
                (Vec::new(), fields.map(|field| field.id.clone()).collect())
            }
        };
        self.has_lines(&fields, cx);
        let rows: Vec<FocusHandle> = numbers
            .iter()
            .map(|number| self.versions.row(*number, cx))
            .collect();

        let this_pane = cx.weak_entity();
        let view = main.read(cx);
        let shown = view.vm.versions()?;
        let this = main.downgrade();
        let on = On {
            main: view,
            this: &this,
            page: &shown.page,
            shape: view.shape(window, cx),
            // What is still to do belongs to the entry of today.
            step: None,
        };
        let news = |id: &'static str, words| {
            Notice::new(id, on.shape, NoticeTone::News, FpIcon::Clock, words)
        };
        // Ochre is for the word for a production system, which is not here.
        let what = shown.page.what.clone().unwrap_or_default();
        let mut top = EntryTop::new(on.title().what(what));
        let back = on.back(&self.versions.back);
        let content = match &shown.shows {
            Shows::List(list) => {
                if list.changed {
                    top = top.notice(news("main-versions-changed", tr!("versions.changed")));
                }
                let rows = on.list_of_versions(list, rows, self, this_pane);
                let below = body(on.shape);
                // Nothing stands between the head and the list.
                let below = match list.changed {
                    true => below,
                    false => below.pt(u(dimension::SPACE_24)),
                };
                below.child(rows)
            }
            Shows::One(OneVersion { back, .. }) => {
                top = match on.way_back(back) {
                    Ok(action) => top.action(action),
                    Err(why) => top.notice(news("main-no-way-back", why)),
                };
                let fields = shown.page.fields.iter();
                let fields =
                    fields.map(|field| on.old_field(field, self.line_focus(&field.id), cx));
                // The text of a note is the entry itself and comes first.
                let secure = shown.page.kind == ListKind::Note;
                let (before, after) = match on.notes() {
                    notes if secure => (notes, None),
                    notes => (None, notes),
                };
                body(on.shape)
                    .children(before)
                    .children(fields)
                    .children(on.fact_lines("main-left-out", &shown.page.left_out))
                    .children(on.fact_lines("main-facts", &shown.page.facts))
                    .children(after)
            }
        };
        let column = EntryColumn::new("main-entry", tr!("main.region.entry"), on.shape)
            .verbs([back.into_any_element()])
            .scroll(self.scroll_handle())
            .child(top)
            .child(content);
        Some(
            div()
                .size_full()
                .key_context(VERSIONS)
                .child(column)
                .into_any_element(),
        )
    }
}

/// A line of a version by what it stands for. An own field can have any name,
/// also that of a usual one.
pub(super) fn line_id(field: &FieldId) -> ElementId {
    match field {
        FieldId::User => "main-old-user".into(),
        FieldId::Password => "main-old-password".into(),
        FieldId::Address => "main-old-address".into(),
        FieldId::Code => "main-old-code".into(),
        FieldId::Custom(key) => ("main-old-field", key.number()).into(),
    }
}
