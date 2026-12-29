//! "Differences" on the right side of the window: the page about the question
//! that is selected in the list, and what a press on it does.
//!
//! How the page looks is in `differences.rs`, and what it says in
//! `ui::vm::main::differences`. The row of a question is no entry, so nothing
//! that works on an entry does anything here. The page has a few keys of its
//! own: ⌘Y shows both passwords, and ⌘C and ⇧⌘C copy the user and the password
//! where there is only one. Of two passwords, ⇧⌘C copies the one whose buttons
//! have the keyboard. Return goes on with the next question once this one has
//! an answer.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, FocusHandle, InteractiveElement as _,
    IntoElement as _, KeyboardButton, KeyboardClickEvent, ParentElement as _, SharedString,
    Styled as _, WeakEntity, Window, div, px,
};
use zeroize::Zeroizing;

use super::MainView;
use super::at_once;
use super::copy::{Face, FromSide};
use super::decided;
use super::differences::{Asking, CodeLine, Press, Reading, Stops};
use super::entry::{ALWAYS, PagePane, says_of_a_copy};
use super::list::difference_tile;
use super::many;
use crate::app::OpenVaultId;
use crate::app::services::one_time_code::{self, Copying};
use crate::keepass::merge::Side;
use crate::keepass::merge::question::{Thing, What};
use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::components::main_window::{Edge, EntryTile, FieldLine, LiveLine};
use crate::ui::ds::icons::FpIcon;
use crate::ui::vm::main::differences::{DifferencePage, GoesTo, Outcome, Value};
use crate::ui::vm::main::{Apart, Page};
use crate::ui::vm::panel::{PanelError, web_url};

/// What is around the keyboard while it is on one of these pages. The question
/// in the form has a name of its own, with keys of its own.
pub(super) const DIFFERENCES: &str = "MainDifferences";

/// How long a code of a key nobody can read would hold. Its ring stands still.
const USUAL: Duration = Duration::from_secs(30);

/// What the view of the page keeps for the question it shows.
#[derive(Default)]
pub(super) struct Decides {
    /// Which question the rest is about.
    number: Option<u64>,
    reading: Reading,
    /// What the last frame of the page says about what shows over the answers.
    edge: Edge,
    stops: Option<Stops>,
    codes: Vec<Code>,
    /// The stops for Tab of the copy buttons, so that the keyboard can come
    /// back to the one a copy was made with.
    copies: Vec<((What, Side), FocusHandle)>,
}

/// The line of a one-time code, which draws itself while it counts.
struct Code {
    side: Side,
    /// How the page wants it in its last frame. The line draws itself from this
    /// in between.
    wanted: Rc<RefCell<Option<Wanted>>>,
    line: Entity<LiveLine>,
}

#[derive(Clone)]
struct Wanted {
    line: CodeLine,
    /// How long a code holds, or `None` for a key nobody can read.
    holds: Option<Duration>,
    stop: Option<FocusHandle>,
}

impl Wanted {
    /// The line as it is now.
    fn draw(&self, main: &MainView, this: &WeakEntity<MainView>, cx: &App) -> FieldLine {
        let line = &self.line;
        let now = one_time_code::now(cx);
        let left = self.holds;
        let left = left.map_or(Duration::ZERO, |holds| one_time_code::left(holds, now));
        let drawn = line.draw(left, self.holds.unwrap_or(USUAL));
        let stop = self.stop.as_ref();
        main.with_its_copy(this, drawn, stop, (&line.what, line.side), cx)
    }
}

impl Decides {
    /// The rings begin anew with the next frame, at the rate the window needs
    /// by then.
    pub fn stop_ticking(&mut self) {
        self.codes.clear();
    }

    #[cfg(test)]
    pub fn rings(&self) -> usize {
        self.codes.len()
    }

    #[cfg(test)]
    pub fn stops(&self) -> &Stops {
        self.stops.as_ref().expect("a question is on the page")
    }

    /// Whether the answers to `page` lead to the rest of it.
    pub fn lead_on(&self, page: &DifferencePage) -> bool {
        self.reading.holds_back(page)
    }

    pub fn side_focus(&self, what: &What, side: Side) -> Option<&FocusHandle> {
        let mut copies = self.copies.iter();
        copies.find_map(|((of, at), focus)| ((of, *at) == (what, side)).then_some(focus))
    }

    /// This is the question on the page now, and these of its lines have a
    /// button that copies. What was seen of another one says nothing about it.
    fn is_about(&mut self, number: u64, lines: Vec<(What, Side)>, cx: &mut Context<PagePane>) {
        if self.number != Some(number) {
            *self = Self {
                number: Some(number),
                ..Self::default()
            };
        }
        self.copies.retain(|(line, _)| lines.contains(line));
        for line in lines {
            if self.side_focus(&line.0, line.1).is_none() {
                self.copies.push((line, cx.focus_handle()));
            }
        }
    }
}

/// The lines of the page with the value of a side, or with the one there is.
fn lines_of(page: &DifferencePage) -> impl Iterator<Item = (&What, Side, &Value)> {
    let sides = page.fields.iter().flat_map(|field| {
        let sides = field.sides.iter();
        sides.map(|side| (&field.what, side.side, &side.value))
    });
    let once = page.once.iter();
    sides.chain(once.map(|one| (&one.what, Side::Local, &one.value)))
}

/// The page around the keyboard.
fn in_differences(page: AnyElement) -> AnyElement {
    let around = div().size_full().key_context(DIFFERENCES);
    around.child(page).into_any_element()
}

impl PagePane {
    /// The page about a question or about all of them, or the one that says that
    /// all is decided.
    pub(super) fn difference(
        &mut self,
        main: &Entity<MainView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let view = main.read(cx);
        let asked = view.vm.difference().cloned();
        let shape = view.shape(window, cx);
        let text_size = px(cx.ds().text_size);
        let shape = shape.in_height(window.viewport_size().height, text_size);
        let Some((page, number)) = asked.zip(view.vm.difference_number()) else {
            // The stops stay from frame to frame, and the keyboard on them.
            let stops = self.decides.stops.take();
            let stops = stops.unwrap_or_else(|| Stops::new(cx));
            self.decides = Decides {
                stops: Some(stops.clone()),
                ..Decides::default()
            };
            let (this, scroll) = (&self.main, self.scroll_handle());
            let page = at_once::page(view, this, shape, scroll, &self.decides.edge, &stops);
            let page = page.or_else(|| many::page(view, this, shape, scroll));
            let page = page.or_else(|| decided::page(view, this, shape, scroll));
            return page.map(in_differences);
        };
        // Nothing counts down under a dialog.
        let counts = !view.covered;
        // What needs this view to change comes first.
        let lines = lines_of(&page).filter(|(what, side, _)| page.copies(what, *side));
        let lines = lines.map(|(what, side, _)| (what.clone(), side));
        self.decides.is_about(number, lines.collect(), cx);
        self.decides.edge = Edge::default();
        let stops = self.decides.stops.get_or_insert_with(|| Stops::new(cx));
        let stops = stops.clone();
        let codes = lines_of(&page).filter(|(.., value)| **value == Value::Code);
        let codes: Vec<Side> = codes.map(|(_, side, _)| side).collect();
        self.has_codes(if counts { &codes } else { &[] }, window, cx);

        let view = main.read(cx);
        let this = &self.main;
        let shown = |what: &What, side| view.side_that_shows(what, side, cx);
        let code = |line: CodeLine| {
            let stop = self.decides.side_focus(&line.what, line.side);
            let wanted = Wanted {
                holds: view.vm.period_of_side(view.state.read(cx), line.side),
                stop: stop.cloned(),
                line,
            };
            let mut ticking = self.decides.codes.iter();
            match ticking.find(|code| code.side == wanted.line.side) {
                Some(code) => {
                    code.wanted.replace(Some(wanted));
                    code.line.clone().into_any_element()
                }
                None => wanted.draw(view, this, cx).into_any_element(),
            }
        };
        let row = view
            .vm
            .selected()
            .and_then(|key| view.vm.list()?.difference(key));
        let (pressed, read) = (this.clone(), this.clone());
        let asking = Asking {
            page: &page,
            shape,
            scroll: self.scroll_handle(),
            assistive: view.assistive,
            reading: &self.decides.reading,
            edge: &self.decides.edge,
            stops: &stops,
            entry_tile: &|| row.map_or_else(|| EntryTile::new(FpIcon::Key), difference_tile),
            shown: &shown,
            says_copy: &|line, what, side| {
                let stop = self.decides.side_focus(what, side);
                view.with_its_copy(this, line, stop, (what, side), cx)
            },
            code: &code,
            on_press: Rc::new(move |press, click, window, cx| {
                let _ = pressed.update(cx, |main, cx| {
                    main.press_in_question(press, click, window, cx);
                });
            }),
            on_read: Rc::new(move |window, cx| {
                let _ = read.update(cx, |main, cx| main.go_to_the_answers(window, cx));
            }),
        };
        Some(in_differences(asking.draw()))
    }

    /// Each side with a one-time code has a line that draws itself.
    fn has_codes(&mut self, sides: &[Side], window: &Window, cx: &mut Context<Self>) {
        self.decides.codes.retain(|code| sides.contains(&code.side));
        for side in sides {
            if self.decides.codes.iter().any(|code| code.side == *side) {
                continue;
            }
            let wanted: Rc<RefCell<Option<Wanted>>> = Rc::default();
            let (this, drawn) = (self.main.clone(), Rc::clone(&wanted));
            let draw = move |_: Duration, _: &mut Window, cx: &mut App| {
                let main = this.upgrade();
                let line = main
                    .zip(drawn.borrow().as_ref())
                    .map(|(main, wanted)| wanted.draw(main.read(cx), &this, cx));
                line.map_or_else(|| div().into_any_element(), |line| line.into_any_element())
            };
            let until = cx.background_executor().now() + ALWAYS;
            // The ring moves in front of somebody. Behind another window the
            // seconds are enough.
            let line = if window.is_window_active() {
                LiveLine::ring(until, draw, cx)
            } else {
                LiveLine::seconds(until, draw, cx)
            };
            self.decides.codes.push(Code {
                side: *side,
                wanted,
                line,
            });
        }
    }
}

fn is_return(click: &ClickEvent) -> bool {
    matches!(click, ClickEvent::Keyboard(key) if key.button == KeyboardButton::Enter)
}

impl MainView {
    /// Another question is on the page, or none is any more. It begins at its
    /// top, and the keyboard goes to the list: most buttons of the page are the
    /// same ones for every question, so it would stay on "From iCloud Drive" and
    /// answer what nobody has read. The app can put another question after a
    /// press as well: it compares again before it saves the last answer.
    pub(super) fn another_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_waiting(cx);
        self.page_pane.update(cx, |pane, _| pane.begin_again());
        if self.keys_were_in(DIFFERENCES, window) {
            self.take_focus(window, cx);
        }
    }

    /// The secret of a side that shows, for the frame that is drawn.
    pub(super) fn side_that_shows(
        &self,
        what: &What,
        side: Side,
        cx: &App,
    ) -> Option<Zeroizing<String>> {
        let now = cx.background_executor().now();
        let shows = self.is_shown() && self.vm.shows_side(what, side, now);
        shows
            .then(|| self.vm.value_of_side(self.state.read(cx), what, side))
            .flatten()
    }

    /// `line` with what it says of a copy of its value, and the stop of its
    /// button.
    fn with_its_copy(
        &self,
        this: &WeakEntity<Self>,
        line: FieldLine,
        stop: Option<&FocusHandle>,
        (what, side): (&What, Side),
        cx: &App,
    ) -> FieldLine {
        let line = match stop {
            Some(stop) => line.focus_handle(stop.clone()),
            None => line,
        };
        let (face, flash) = self.copy_of_side(what, side, cx);
        let name = self
            .vm
            .difference()
            .and_then(|page| page.name_of(what, side));
        let name = name.unwrap_or_default();
        says_of_a_copy(self, this, line.flash(flash), &name, face)
    }

    // ------------------------------------------------------------ presses --

    pub(super) fn press_in_question(
        &mut self,
        press: Press,
        click: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if press == Press::Later {
            return self.decide_later(click, window, cx);
        }
        let began = self.began(click, cx).at;
        // Return on the answer that was given does what Return does on the page.
        let press = match press {
            Press::Answer(side) if is_return(click) && self.has_answer(side) => Press::GoOn,
            press => press,
        };
        // What leads on comes up under the mouse with an answer, or with the
        // place itself.
        let is_meant = match press {
            Press::Answer(_) | Press::GoOn => self.means_the_answers(began, window, cx),
            _ => self.means_the_question(began, window, cx),
        };
        if !is_meant {
            // The keyboard stays on nothing that has not been pressed.
            self.back_to_the_list(click, window, cx);
            return;
        }
        match press {
            Press::Show(what, side) => {
                let now = cx.background_executor().now();
                self.vm.toggle_side(&what, side, now);
                self.acted(window, cx);
                self.page_pane.update(cx, |_, cx| cx.notify());
            }
            Press::Copy(what, side) => self.copy_side(what, side, window, cx),
            Press::Answer(side) => {
                self.give_the_answer(side, cx);
                self.acted(window, cx);
            }
            Press::OpenWebsite => self.open_website_in_question(window, cx),
            Press::ReadOn => self.page_pane.update(cx, |pane, cx| {
                pane.decides.edge.read_on(pane.scroll_handle(), window);
                cx.notify();
            }),
            Press::GoOn => self.go_on_deciding(click, window, cx),
            Press::Later => {}
        }
        self.back_to_the_list(click, window, cx);
    }

    /// The app notes it for what was on the screen, and nothing if that has
    /// changed since. The last one saves.
    fn give_the_answer(&mut self, side: Side, cx: &mut Context<Self>) {
        let Some(asked) = self.vm.answering(side) else {
            return;
        };
        self.state.update(cx, |state, cx| {
            state.answer_difference(asked.vault, &asked.about, side, asked.stamp, cx);
        });
    }

    /// The verb that led on is gone, and the keyboard was on it. It goes to the
    /// first answer. The next press was still for the verb, so the answers
    /// count a moment later, also when they had not waited.
    pub(super) fn go_to_the_answers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let first = self.page_pane.update(cx, |pane, _| {
            pane.shown_answers.waits_again(now);
            let stops = pane.decides.stops.as_ref();
            stops.map(|stops| stops.first_answer.clone())
        });
        if let Some(first) = first {
            window.focus(&first, cx);
        }
    }

    fn has_answer(&self, side: Side) -> bool {
        let page = self.vm.difference();
        let mut answers = page.iter().flat_map(|page| &page.answers);
        answers.any(|answer| answer.side == side && answer.chosen)
    }

    /// "Review" on the page of an entry leads to its question.
    pub(super) fn look_at_the_question(
        &mut self,
        click: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.verb_above_the_buttons(click, window, cx, |main, window, cx| {
            let entry = main.vm.page().and_then(Page::entry);
            let undecided = entry.and_then(|page| page.undecided.as_ref());
            if let Some(thing) = undecided.map(|undecided| undecided.thing.clone()) {
                main.open_differences(Some(&thing), window, cx);
            }
        });
    }

    /// Such a line comes up by itself, so a press counts once it has stood there
    /// for a moment.
    pub(super) fn verb_above_the_buttons(
        &mut self,
        click: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
        goes: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>),
    ) {
        let began = self.began(click, cx).at;
        if self.means_the_buttons(began, window, cx) {
            goes(self, window, cx);
        }
    }

    /// To the question about the entry that is read or edited, or else to the
    /// first one without an answer. Returns whether there is one.
    pub(super) fn go_and_decide(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let entry = self.edited().or_else(|| self.shown().cloned());
        let state = self.state.read(cx);
        let shown = state.open_vault().map(|vault| vault.id());
        let vault = shown.and_then(|shown| OpenVaultId::of(shown.session()));
        let Some(all) = vault.and_then(|vault| state.differences(vault)) else {
            return false;
        };
        let id = entry.and_then(|key| uuid::Uuid::parse_str(key.as_str()).ok());
        let about = id.map(Thing::Entry);
        let about = about.filter(|thing| all.question(thing).is_some());
        self.open_differences(about.as_ref(), window, cx);
        true
    }

    /// The next question without an answer, or the page about all that are
    /// left. The keyboard is in the list, and never on one of the answers. Or
    /// one more try, if all of them have one and the file has none.
    fn go_on_deciding(&mut self, click: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.vm.all_decided().is_some() {
            self.go_on_from_all_decided(window, cx);
            return self.another_page_came(click);
        }
        let page = self.vm.difference().cloned();
        if let Some(outcome) = page.as_ref().and_then(|page| page.outcome.as_ref()) {
            let again = matches!(
                outcome,
                Outcome::NotSaved {
                    again: Some(_),
                    trying: false,
                    ..
                }
            );
            if let Some(Apart::Differences(vault)) = self.vm.apart().filter(|_| again) {
                self.state
                    .update(cx, |state, cx| state.retry_differences(vault, cx));
                self.acted(window, cx);
            }
            return;
        }
        match self.vm.goes_on_to() {
            None => return,
            Some(GoesTo::Row(key)) => self.go_on_with_row(&key, window, cx),
            Some(GoesTo::AllAtOnce) => self.ask_about_all(window, cx),
        }
        self.another_page_came(click);
    }

    /// "Later" decides nothing and goes back to where somebody came from. So
    /// does "Back" on the page about all of them.
    pub(super) fn decide_later(
        &mut self,
        click: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The page can have ended by itself since the last frame, or have a
        // form over it. "Back" and "Later" stand in the same place.
        let began = self.began(click, cx).at;
        if !self.means_the_question(began, window, cx) {
            self.back_to_the_list(click, window, cx);
            return;
        }
        self.go_back(window, cx);
        self.another_page_came(click);
    }

    /// The second half of a double click does not mean what is under the mouse
    /// now.
    pub(super) fn another_page_came(&mut self, click: &ClickEvent) {
        if matches!(click, ClickEvent::Mouse(_)) {
            self.noticed.rests.for_another_page();
        }
    }

    fn open_website_in_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.acted(window, cx);
        let state = self.state.read(cx);
        let website = self.vm.value_of_side(state, &What::Website, Side::Local);
        match website.and_then(|website| web_url(&website)) {
            Some(url) => cx.open_url(&url),
            None => self.say(PanelError::WebsiteFailed.text(), cx),
        }
    }

    /// ⌘Y: a look at both passwords.
    pub(super) fn show_both_passwords(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        if self.means_the_question(now, window, cx) {
            self.vm.show_both_passwords(now);
            self.acted(window, cx);
            self.page_pane.update(cx, |_, cx| cx.notify());
        }
    }

    /// ⌘C copies the user and ⇧⌘C the password, as on the page of an entry.
    /// They do so only where there is one of it.
    pub(super) fn copy_the_only(
        &mut self,
        what: What,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = cx.background_executor().now();
        let has_one = |page: &Rc<DifferencePage>| page.has_one(&what);
        if self.means_the_question(now, window, cx) && self.vm.difference().is_some_and(has_one) {
            self.copy_side(what, Side::Local, window, cx);
        }
    }

    /// Return in the list, or anywhere on the page that has no use for it.
    pub(super) fn press_return_in_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let click = ClickEvent::Keyboard(KeyboardClickEvent::default());
        self.press_in_question(Press::GoOn, &click, window, cx);
    }

    // ------------------------------------------------------------ copying --

    /// Copies what `side` holds. That is no use of the entry: nobody knows yet
    /// whether it is what the entry is going to have.
    fn copy_side(&mut self, what: What, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        self.acted(window, cx);
        self.stop_waiting(cx);
        if what == What::OneTimeKey {
            let number = self.vm.difference_number();
            let of = self.vm.selected().map(|key| key.as_str().to_string());
            self.copy_or_wait(
                &of.unwrap_or_default(),
                move |main, cx| {
                    let is_there = main.vm.difference_number() == number;
                    is_there.then(|| main.copy_code_of_side(side, cx)).flatten()
                },
                cx,
            );
            return;
        }
        let value = self.vm.value_of_side(self.state.read(cx), &what, side);
        match value.filter(|value| !value.trim().is_empty()) {
            Some(value) => {
                let clears_after = Self::clear_after(cx);
                self.write_side(what, side, value, clears_after, cx);
            }
            None => self.nothing_to_copy(&what, side, cx),
        }
    }

    /// Copies the code of `side` now, or says how long it is until the next one
    /// starts.
    fn copy_code_of_side(&mut self, side: Side, cx: &mut Context<Self>) -> Option<Duration> {
        let now = one_time_code::now(cx);
        let Some(otp) = self.vm.code_of_side(self.state.read(cx), side, now) else {
            self.nothing_to_copy(&What::OneTimeKey, side, cx);
            return None;
        };
        match one_time_code::copying(&otp) {
            Copying::WhenNextStarts { starts_in } => Some(starts_in),
            Copying::Now { code, ends_in } => {
                let clears_after = one_time_code::clear_after(Self::clear_after(cx), ends_in);
                self.write_side(What::OneTimeKey, side, code, Some(clears_after), cx);
                None
            }
        }
    }

    fn nothing_to_copy(&mut self, what: &What, side: Side, cx: &mut Context<Self>) {
        let words = tr!(
            "main.field.nothing_to_copy",
            field = self.name_of_side(what, side)
        );
        self.say(words, cx);
    }

    pub(super) fn name_of_side(&self, what: &What, side: Side) -> SharedString {
        let page = self.vm.difference();
        page.and_then(|page| page.name_of(what, side))
            .unwrap_or_default()
    }

    /// The line of the page with this side as it is now, if it is one that
    /// tells of a copy.
    pub(super) fn line_of_side(&self, what: &What, side: Side, cx: &App) -> Option<FromSide> {
        let page = self.vm.difference()?;
        page.copies(what, side).then_some(())?;
        Some(FromSide {
            what: what.clone(),
            side,
            value: self
                .vm
                .fingerprint_of_side(self.state.read(cx), what, side)?,
        })
    }

    /// What the copy of a side looks like at its line, and whether it was made
    /// this moment.
    pub(super) fn copy_of_side(&self, what: &What, side: Side, cx: &App) -> (Face, bool) {
        // Every line asks this in every frame, and only one can be it.
        let is_of_it = |from: &FromSide| (&from.what, from.side) == (what, side);
        match &self.copied {
            Some(copied)
                if copied.side.as_ref().is_some_and(is_of_it)
                    && copied.key.as_ref() == self.vm.selected()
                    && copied.side == self.line_of_side(what, side, cx) =>
            {
                (self.face, copied.flash)
            }
            _ => (Face::Nothing, false),
        }
    }
}
