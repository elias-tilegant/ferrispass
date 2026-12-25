//! "All at once": one answer for all entries that are still open.
//!
//! It covers only what nobody loses anything by: entries that keep the other
//! side among their earlier versions, whichever is taken. Folders and settings
//! have none, an entry that was deleted is a question of its own, and so is the
//! folder an entry is in. They stay open, and the page says so. An answer that
//! was given before stays as it is.

use std::collections::HashMap;
use std::rc::Rc;

use gpui::SharedString;

use super::super::named::enumerated;
use super::super::{Apart, Choice, How, MainWindowVm};
use super::many::has_two_passwords;
use super::{AnswerVm, SIDES, ToDecide, from, is_only_two, name_of, saved, values};
use crate::app::AppState;
use crate::i18n::{Language, current_language, fmt};
use crate::keepass::merge::Side;
use crate::keepass::merge::question::{Kind, Question, Thing, What};
use crate::{tp, tr};

/// So many things have their name in a sentence. Of more there is a number.
const NAMED: usize = 3;

/// The page that asks for one answer.
#[derive(PartialEq, Eq)]
pub struct AllAtOnce {
    pub title: SharedString,
    /// How many entries it is about, or what has an answer already.
    pub about: SharedString,
    pub kinds: Vec<Counted>,
    /// What it is not about, and why.
    pub stays_open: Option<SharedString>,
    /// "Which passwords should stay?", or details if it is not only about
    /// passwords.
    pub asks: SharedString,
    pub answers: [AnswerVm; 2],
    /// What becomes of the side nobody takes, and when it is saved.
    pub fate: [SharedString; 2],
}

/// So many of the entries differ in this.
#[derive(PartialEq, Eq)]
pub struct Counted {
    pub number: usize,
    pub name: SharedString,
    pub why: SharedString,
}

/// While somebody is asked about all of them, and no question is selected.
#[derive(Default)]
pub(in super::super) struct AskedAtOnce {
    /// What was selected before.
    before: Option<Choice>,
    built: Option<Built>,
}

struct Built {
    stamp: u64,
    language: Language,
    page: Rc<AllAtOnce>,
}

/// Whether one answer for many can be about it.
pub(in super::super) fn loses_nothing(question: &Question) -> bool {
    matches!(question.thing, Thing::Entry(_))
        && question.deleted.is_none()
        && question.place.is_none()
        && question.other_stays.here
        && question.other_stays.there
}

impl ToDecide {
    fn all_at_once(&self, shared: Option<SharedString>) -> Option<AllAtOnce> {
        let left = self.left();
        let (meant, others) = (left.at_once(), &left.others);
        if meant.is_empty() {
            return None;
        }
        let count = || fmt::count(meant.len());
        let before = left.before_the_rest();
        let (title, about) = match before {
            None => (
                tr!("differences.at_once.title"),
                tr!("differences.at_once.about", count = count()),
            ),
            Some(secrets) => (
                tr!("differences.at_once.rest.title"),
                if secrets.iter().all(|one| has_two_passwords(one)) {
                    tp!("differences.at_once.rest.passwords", secrets.len())
                } else {
                    tp!("differences.at_once.rest.secrets", secrets.len())
                },
            ),
        };
        let mut saved = saved(!others.is_empty(), self.questions.len(), shared.as_ref());
        if !others.is_empty() {
            saved = tr!("differences.at_once.until_then", saved = saved);
        }
        let is_password = |question: &&Question| is_only_two(question, &What::Password);
        Some(AllAtOnce {
            title,
            about,
            asks: if meant.iter().all(is_password) {
                tr!("differences.question.passwords")
            } else {
                tr!("differences.question.several")
            },
            kinds: kinds(meant, before.is_some(), |sort, these| match sort {
                Sort::Password => tp!("differences.at_once.which_works", these.len()),
                Sort::Secret | Sort::Detail => what_differs(these),
            }),
            stays_open: answered_one_by_one(others),
            answers: SIDES.map(|side| {
                let from = from(self.other, side);
                let label = tr!("differences.at_once.answer", count = count(), from = from);
                AnswerVm {
                    side,
                    says: label.clone(),
                    label,
                    chosen: false,
                }
            }),
            fate: [tr!("differences.at_once.stays"), saved],
        })
    }
}

/// What an answer means for an entry: two passwords of which one works,
/// another secret, or neither. A password that only one side has is there to be
/// named, and nobody has to find out which one works.
#[derive(Clone, Copy)]
pub(super) enum Sort {
    Password,
    Secret,
    Detail,
}

/// The entries by their sort, with what `why` says about each. `goes_on`: the
/// secrets that came before these have their answers.
pub(super) fn kinds(
    meant: &[&Question],
    goes_on: bool,
    why: impl Fn(Sort, &[&Question]) -> SharedString,
) -> Vec<Counted> {
    let (passwords, others): (Vec<&Question>, Vec<&Question>) = meant
        .iter()
        .partition(|question| has_two_passwords(question));
    let (secrets, details): (Vec<&Question>, Vec<&Question>) = others
        .into_iter()
        .partition(|question| question.kind() == Kind::Secret);
    let mut kinds = Vec::new();
    if !passwords.is_empty() {
        let number = passwords.len();
        kinds.push(Counted {
            number,
            name: tp!("differences.at_once.passwords", number),
            why: why(Sort::Password, &passwords),
        });
    }
    if !secrets.is_empty() {
        let number = secrets.len();
        kinds.push(Counted {
            number,
            name: if kinds.is_empty() && !goes_on {
                tp!("differences.at_once.secrets", number)
            } else {
                tp!("differences.at_once.other_secrets", number)
            },
            why: why(Sort::Secret, &secrets),
        });
    }
    if !details.is_empty() {
        let number = details.len();
        kinds.push(Counted {
            number,
            name: if kinds.is_empty() && !goes_on {
                tp!("differences.at_once.details", number)
            } else {
                tp!("differences.at_once.other_details", number)
            },
            why: why(Sort::Detail, &details),
        });
    }
    kinds
}

/// What differs in these, by its names, the one most of them have first.
pub(super) fn what_differs(questions: &[&Question]) -> SharedString {
    let mut names: Vec<(SharedString, usize)> = Vec::new();
    // Where each stands in there: own fields can have thousands of names.
    let mut places: HashMap<SharedString, usize> = HashMap::new();
    for question in questions {
        for difference in &question.differences {
            let name = values::name(&difference.what, &question.thing);
            let place = *places.entry(name.clone()).or_insert(names.len());
            match names.get_mut(place) {
                Some((_, count)) => *count += 1,
                None => names.push((name, 1)),
            }
        }
    }
    names.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    let more = names.len().saturating_sub(NAMED);
    let first = names.into_iter().take(NAMED).map(|(name, _)| name);
    let names = enumerated(first.collect(), more).unwrap_or_default();
    tr!("differences.at_once.what", names = names)
}

/// What has an answer of its own, by name, and why.
pub(super) fn answered_one_by_one(left: &[&Question]) -> Option<SharedString> {
    if let [one] = left
        && matches!(one.thing, Thing::Folder(_))
        && one.deleted.is_none()
    {
        let name = name_of(one);
        return Some(tr!("differences.at_once.folder_open", name = name));
    }
    let more = left.len().saturating_sub(NAMED);
    let names = left.iter().take(NAMED).map(|one| name_of(one));
    let names = enumerated(names.collect(), more)?;
    Some(tr!("differences.at_once.others_open", names = names))
}

impl MainWindowVm {
    /// Whether the list offers one answer for all.
    pub fn offers_all_at_once(&self) -> bool {
        let list = self.differences();
        list.is_some_and(|list| list.offers_all_at_once())
    }

    /// Asks about all of them in the place of the question on the page.
    pub fn ask_about_all(&mut self) {
        if self.offers_all_at_once() && self.care.at_once.is_none() {
            self.care.at_once = Some(AskedAtOnce {
                before: self.choice.clone(),
                built: None,
            });
            self.select(None);
        }
    }

    /// The page that asks about all of them, while it shows.
    pub fn all_at_once(&self) -> Option<&Rc<AllAtOnce>> {
        Some(&self.asked_at_once()?.page)
    }

    fn asked_at_once(&self) -> Option<&Built> {
        let asked = self.care.at_once.as_ref()?;
        asked.built.as_ref().filter(|_| {
            matches!(self.apart(), Some(Apart::Differences(_))) && self.selected().is_none()
        })
    }

    pub(super) fn stamp_of_all(&self) -> Option<u64> {
        Some(self.asked_at_once()?.stamp)
    }

    /// Back to the question that was selected before, or to the page before the
    /// first one. A sync can have taken either away, and then the first
    /// question comes up. Returns whether the page was there.
    pub(in super::super) fn leave_all_at_once(&mut self) -> bool {
        let Some(asked) = self.care.at_once.take() else {
            return false;
        };
        let list = self.care.differences.as_ref();
        let is_listed = |choice: &Choice| {
            list.is_some_and(|list| list.page.has(&choice.key, list.vault.session()))
        };
        let before = asked.before.filter(is_listed);
        let first = || {
            let key = self.first_to_decide()?;
            Some(Choice {
                key,
                how: How::Suggested,
                in_trash: false,
            })
        };
        let choice = match before {
            None if self.care.has_an_overview() => None,
            before => before.or_else(first),
        };
        self.select(choice);
        true
    }

    /// Brings the page up to date. Returns whether it is another one.
    pub(in super::super) fn build_all_at_once(&mut self, state: &AppState) -> bool {
        let (Some(asked), Some((_, all))) = (&mut self.care.at_once, &self.care.to_decide) else {
            return false;
        };
        let language = current_language();
        let is_built = |built: &Built| (built.stamp, built.language) == (all.stamp, language);
        if asked.built.as_ref().is_some_and(is_built) {
            return false;
        }
        let page = all.all_at_once(all.shared_as(state));
        let is_new = asked.built.as_ref().map(|built| &*built.page) != page.as_ref();
        asked.built = page.map(|page| Built {
            stamp: all.stamp,
            language,
            page: Rc::new(page),
        });
        is_new
    }

    /// The answer for all the page is about. What stays open is asked next. As
    /// with one answer, nothing is written yet.
    pub fn answer_all(&mut self, side: Side) {
        if self.all_at_once().is_none() {
            return;
        }
        self.care.at_once = None;
        if let Some((_, all)) = &mut self.care.to_decide {
            let left = all.left();
            let meant: Vec<Thing> = left.at_once().iter().map(|one| one.thing.clone()).collect();
            all.answers
                .extend(meant.into_iter().map(|thing| (thing, side)));
            all.stamp += 1;
        }
    }
}

/// Numbers only: the words are out of a vault.
impl std::fmt::Debug for AllAtOnce {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let kinds = self.kinds.iter().map(|kind| kind.number);
        formatter
            .debug_struct("AllAtOnce")
            .field("kinds", &kinds.collect::<Vec<_>>())
            .field("stays_open", &self.stays_open.is_some())
            .finish_non_exhaustive()
    }
}
