//! The question that is selected: its page, which of its secrets show, and
//! what somebody takes a copy of.
//!
//! The values are those of the question. A secret is handed out for the frame
//! it is drawn in or for the clipboard, and never kept. Of a one-time code only
//! the code of the moment is, since its key gives every code there will be.

use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use chrono::NaiveDate;
use gpui::SharedString;
use zeroize::Zeroizing;

use super::super::{Apart, EntryKey, MainWindowVm, RevealBy, Surroundings};
use super::{Around, DifferencePage, Next, ToDecide, Value, page};
use crate::app::AppState;
use crate::i18n::{Language, current_language};
use crate::keepass::merge::Side;
use crate::keepass::merge::question::{Both, Deletion, Question, Shown, Thing, What, Why};
use crate::keepass::{OtpDisplay, one_time_code_at, period_of_one_time_code};
use crate::ui::vm::security::names::VaultNames;

/// The page about the question that is selected, and what it was built from.
pub(in super::super) struct OnThePage {
    pub(in super::super) key: EntryKey,
    pub(in super::super) thing: Thing,
    /// Where the question is among all of them, as long as they have the same
    /// stamp. Every line of the page asks for it in every frame.
    pub(in super::super) at: usize,
    pub(in super::super) language: Language,
    /// "Today at 10:42" is another day's sentence tomorrow.
    pub(in super::super) today: NaiveDate,
    pub(in super::super) stamp: u64,
    /// See [`MainWindowVm::difference_number`].
    pub(in super::super) number: u64,
    pub(in super::super) about: About,
    pub(in super::super) page: Rc<DifferencePage>,
}

/// What a question is about and what can go with an answer, without a value.
/// Once it is something else, nobody has read the page.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in super::super) struct About {
    /// See [`Question::fingerprint`].
    held: u64,
    place: Option<Why>,
    deleted: Option<Deletion>,
    other_stays: Both<bool>,
}

/// A secret of one side that shows, and until when.
#[derive(Clone, PartialEq, Eq)]
pub(in super::super) struct ShownSide {
    pub(in super::super) what: What,
    pub(in super::super) side: Side,
    pub(in super::super) until: Instant,
}

/// What the page is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecidesAbout {
    /// One question, by [`MainWindowVm::difference_number`].
    One(u64),
    AllAtOnce,
    /// All of them, before the first question.
    Overview,
}

/// The question on the page, for a press that was on its way: it means what was
/// on the screen, and nothing once an answer or a side is another one.
#[derive(Clone, PartialEq, Eq)]
pub struct TheQuestion {
    about: DecidesAbout,
    stamp: u64,
}

impl DifferencePage {
    /// The value of `side`, as the line of `what` has it. What there is only
    /// one value of is on this side.
    fn value(&self, what: &What, side: Side) -> Option<&Value> {
        let of_two = self.fields.iter().find(|field| field.what == *what);
        if let Some(field) = of_two {
            let mut sides = field.sides.iter();
            return sides.find(|it| it.side == side).map(|it| &it.value);
        }
        let mut once = self.once.iter().filter(|_| side == Side::Local);
        once.find(|one| one.what == *what).map(|one| &one.value)
    }

    /// What a copy of it is called: "Password from this Mac".
    pub fn name_of(&self, what: &What, side: Side) -> Option<SharedString> {
        let of_two = self.fields.iter().find(|field| field.what == *what);
        if let Some(field) = of_two {
            let mut sides = field.sides.iter();
            return sides.find(|it| it.side == side).map(|it| it.name.clone());
        }
        let mut once = self.once.iter().filter(|_| side == Side::Local);
        let one = once.find(|one| one.what == *what)?;
        Some(one.name.clone())
    }

    /// Whether the line of `what` has a button that copies it, and so says what
    /// became of a copy.
    pub fn copies(&self, what: &What, side: Side) -> bool {
        match self.value(what, side) {
            Some(Value::Secret | Value::Code) => true,
            Some(Value::Words(_)) => {
                self.has_one(what) && matches!(what, What::User | What::Website)
            }
            _ => false,
        }
    }

    /// The sides whose password is covered.
    fn passwords(&self) -> impl Iterator<Item = Side> + '_ {
        let sides = super::SIDES.into_iter();
        sides.filter(|side| self.value(&What::Password, *side) == Some(&Value::Secret))
    }

    /// Whether ⌘Y shows something.
    pub fn has_a_password(&self) -> bool {
        self.passwords().next().is_some()
    }

    /// Whether there is only one value of it, so that a key can mean no other.
    pub fn has_one(&self, what: &What) -> bool {
        self.once.iter().any(|one| one.what == *what)
    }
}

impl Question {
    fn about(&self) -> About {
        About {
            held: self.fingerprint(),
            place: self.place,
            deleted: self.deleted,
            other_stays: self.other_stays,
        }
    }

    fn held(&self, what: &What, side: Side) -> Option<&Shown> {
        let differs = self.differences.iter().find(|one| one.what == *what);
        differs.map(|one| one.values.on(side)).or_else(|| {
            let mut settled = self.settled.iter();
            settled.find(|(of, _)| of == what).map(|(_, held)| held)
        })
    }

    fn text(&self, what: &What, side: Side) -> Option<&str> {
        match self.held(what, side)? {
            Shown::Text(text) => Some(text.reveal()),
            _ => None,
        }
    }
}

impl MainWindowVm {
    /// The page about the question that is selected, while "Differences" shows.
    pub fn difference(&self) -> Option<&Rc<DifferencePage>> {
        Some(&self.care.asked.as_ref()?.page)
    }

    /// Another number for every question that comes up on the page, and when
    /// one of its sides is not what it was, secrets too, or when something else
    /// can go. With another answer, language or day it is the same number.
    pub fn difference_number(&self) -> Option<u64> {
        Some(self.care.asked.as_ref()?.number)
    }

    pub fn the_question(&self) -> Option<TheQuestion> {
        let (about, stamp) = if let Some(stamp) = self.stamp_of_all() {
            (DecidesAbout::AllAtOnce, stamp)
        } else if let Some(asked) = &self.care.asked {
            (DecidesAbout::One(asked.number), asked.stamp)
        } else {
            self.overview()?;
            (
                DecidesAbout::Overview,
                self.care.differences.as_ref()?.stamp,
            )
        };
        Some(TheQuestion { about, stamp })
    }

    pub fn decides_about(&self) -> Option<DecidesAbout> {
        Some(self.the_question()?.about)
    }

    /// Builds the page about the question that is selected. Returns whether it
    /// is another one than before.
    pub(in super::super) fn choose_question(
        &mut self,
        state: &AppState,
        around: &Surroundings,
    ) -> bool {
        let before = self.care.asked.take();
        let Some((key, thing)) = self.selected_question() else {
            self.sides.clear();
            return before.is_some();
        };
        let (language, today) = (current_language(), around.now.date_naive());
        let Some((_, all)) = &self.care.to_decide else {
            return before.is_some();
        };
        let is_built = |built: &OnThePage| {
            (&built.key, built.language, built.today, built.stamp)
                == (&key, language, today, all.stamp)
        };
        if before.as_ref().is_some_and(is_built) {
            self.care.asked = before;
            return false;
        }
        let Some((at, question)) = all.find(&thing) else {
            return before.is_some();
        };
        let mut around = all.around(state, around, &thing);
        around.next = self.next_question(&thing);
        let page = Rc::new(page(question, &around));
        let about = question.about();
        let is_that = |before: &&OnThePage| (&before.key, before.about) == (&key, about);
        let same = before.as_ref().filter(is_that);
        let number = same.map_or_else(another_number, |before| before.number);
        if same.is_none() {
            self.sides.clear();
        }
        // Another password looks the same on the page while it is covered.
        let is_new = before.is_none_or(|before| {
            (&before.key, before.number, &before.page) != (&key, number, &page)
        });
        self.care.asked = Some(OnThePage {
            stamp: all.stamp,
            key,
            thing,
            at,
            language,
            today,
            number,
            about,
            page,
        });
        is_new
    }

    fn next_question(&self, thing: &Thing) -> Option<Next> {
        let list = self.care.differences.as_ref()?;
        list.page.next_after(thing, list.vault.session())
    }

    /// The row of "Differences" that is selected. A search goes through the
    /// vault, and nothing is asked meanwhile.
    fn selected_question(&self) -> Option<(EntryKey, Thing)> {
        if !matches!(self.apart(), Some(Apart::Differences(_))) {
            return None;
        }
        let row = self.list()?.difference(self.selected()?)?;
        Some((row.key.clone(), row.line.thing.clone()))
    }

    /// The question the page was built from, and nothing that came since.
    fn asked_about(&self) -> Option<&Question> {
        let asked = self.care.asked.as_ref()?;
        let (_, all) = self.care.to_decide.as_ref()?;
        let question = all.questions.get(asked.at)?;
        (all.stamp == asked.stamp && question.thing == asked.thing).then_some(question)
    }

    // ------------------------------------------------------------- values --

    /// What `side` holds, for the frame that is drawn or for the clipboard.
    /// The key of a one-time code never leaves here.
    pub fn value_of_side(&self, what: &What, side: Side) -> Option<Zeroizing<String>> {
        if *what == What::OneTimeKey {
            return None;
        }
        let text = self.asked_about()?.text(what, side)?;
        Some(Zeroizing::new(text.to_string()))
    }

    /// A number for the value of `side`, a key too: whoever made a copy of it
    /// can tell by that whether it is still there.
    pub fn fingerprint_of_side(&self, what: &What, side: Side) -> Option<u64> {
        Some(self.asked_about()?.held(what, side)?.fingerprint())
    }

    /// The one-time code of `side` at `now`.
    pub fn code_of_side(&self, side: Side, now: Duration) -> Option<OtpDisplay> {
        one_time_code_at(self.asked_about()?.text(&What::OneTimeKey, side)?, now)
    }

    /// How long a code of `side` holds, or `None` for a key nobody can read.
    pub fn period_of_side(&self, side: Side) -> Option<Duration> {
        period_of_one_time_code(self.asked_about()?.text(&What::OneTimeKey, side)?)
    }

    // ------------------------------------------------------------ showing --

    /// The button with the eye: shows the secret of this side, or covers it.
    /// The other side stays as it is, so that both can be compared.
    pub fn toggle_side(&mut self, what: &What, side: Side, now: Instant) {
        if self.shows_side(what, side, now) {
            self.sides.retain(|it| (&it.what, it.side) != (what, side));
        } else {
            self.show_side(what, side, RevealBy::Button, now);
        }
    }

    /// ⌘Y: a look at both passwords.
    pub fn show_both_passwords(&mut self, now: Instant) {
        let Some(page) = self.difference().cloned() else {
            return;
        };
        for side in page.passwords() {
            self.show_side(&What::Password, side, RevealBy::Key, now);
        }
    }

    /// The key never cuts short what the button started.
    fn show_side(&mut self, what: &What, side: Side, by: RevealBy, now: Instant) {
        let page = self.difference();
        if page.and_then(|page| page.value(what, side)) != Some(&Value::Secret) {
            return;
        }
        let until = now + by.time();
        let mut shown = self.sides.iter_mut();
        match shown.find(|it| (&it.what, it.side) == (what, side)) {
            Some(running) => running.until = running.until.max(until),
            None => self.sides.push(ShownSide {
                what: what.clone(),
                side,
                until,
            }),
        }
    }

    /// Whether the secret of this side shows at `now`. The view asks before
    /// every frame, so a late timer shows nothing for longer.
    pub fn shows_side(&self, what: &What, side: Side, now: Instant) -> bool {
        let mut shown = self.sides.iter();
        shown.any(|it| (&it.what, it.side) == (what, side) && now < it.until)
    }

    // ----------------------------------------------------------- answering --

    /// Marks the answer to the question on the page. The app does not keep the
    /// questions yet, so nothing is written, not even with the last one.
    pub fn answer_question(&mut self, side: Side) {
        let Some(thing) = self.care.asked.as_ref().map(|asked| asked.thing.clone()) else {
            return;
        };
        if let Some((_, all)) = &mut self.care.to_decide
            && all.answers.insert(thing, side) != Some(side)
        {
            all.stamp += 1;
        }
    }
}

impl ToDecide {
    /// The question about `thing`, and its place among all of them.
    fn find(&self, thing: &Thing) -> Option<(usize, &Question)> {
        let mut questions = self.questions.iter().enumerate();
        questions.find(|(_, question)| question.thing == *thing)
    }

    /// What the vault is called, if others read it as well.
    pub(super) fn shared_as(&self, state: &AppState) -> Option<SharedString> {
        let vault = state.open_vault()?;
        let is_shared = state.is_shared(vault.path());
        is_shared.then(|| VaultNames::of(state).name(vault.path()))
    }

    fn around(&self, state: &AppState, around: &Surroundings, thing: &Thing) -> Around {
        let is_open = |question: &&Question| !self.answers.contains_key(&question.thing);
        Around {
            other: self.other,
            now: around.now,
            answer: self.answers.get(thing).copied(),
            // Both come with the state that keeps the questions.
            again: Default::default(),
            after: None,
            open: self.questions.iter().filter(is_open).count(),
            all: self.questions.len(),
            shared: self.shared_as(state),
            next: None,
        }
    }
}

/// No number comes twice, whatever vault was shown in between.
fn another_number() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.fetch_add(1, Ordering::Relaxed) + 1
}
