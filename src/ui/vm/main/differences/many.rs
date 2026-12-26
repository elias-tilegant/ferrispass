//! What is still open, in the order somebody goes through it, and the page
//! "Differences" begins with once that is a lot.
//!
//! After an old backup was brought back, or with a clock that is far off,
//! hundreds of entries can differ, and only a few of them in something nobody
//! can guess. So a few secrets come first, one by one, and the rest has one
//! answer after that. The page says how many there are of both, and leads to
//! the first.

use std::rc::Rc;

use gpui::SharedString;

use super::super::MainWindowVm;
use super::at_once::{Sort, answered_one_by_one, kinds, what_differs};
use super::{Counted, GoesTo, MANY, are_two, on_first, side_of};
use crate::app::differences::{Differences, Other};
use crate::i18n::fmt;
use crate::keepass::merge::question::{Kind, Question, Reason, Thing, What, Which};
use crate::{tp, tr};

/// So many secrets somebody can look at one by one. One answer for all is
/// there once these have theirs. With more of them it is there from the start,
/// and its page says how many they are.
const LOOKED_AT: usize = 20;

/// With fewer entries there is nothing to do at once.
const AT_LEAST: usize = 2;

/// The page before the first question.
#[derive(PartialEq, Eq)]
pub struct Overview {
    pub title: SharedString,
    /// How many of them somebody has to look at, or how many can have one
    /// answer.
    pub says: SharedString,
    pub verb: SharedString,
    pub leads_to: LeadsTo,
    pub kinds: Vec<Counted>,
    /// What is neither a secret nor has an answer with others, and why.
    pub one_by_one: Option<SharedString>,
    /// The reason, if it is the same one for all of them.
    pub why_so_many: Option<SharedString>,
}

/// Where the verb of the page leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeadsTo {
    TheFirst,
    AllAtOnce,
}

/// The questions without an answer, by how somebody gets through them.
pub(super) struct Left<'a> {
    /// What one answer is about, now or once the secrets have theirs. Fewer
    /// than two are none.
    meant: Vec<&'a Question>,
    /// All the others.
    pub(super) others: Vec<&'a Question>,
    pub(super) secrets_come_first: bool,
    /// There are few enough secrets to look at each, whether they have an
    /// answer or not.
    are_few: bool,
    /// With many entries, how many are about a secret, whether they have an
    /// answer or not, and the open ones.
    secrets: Vec<&'a Question>,
    open_secrets: Vec<&'a Question>,
}

fn is_entry(question: &Question) -> bool {
    matches!(question.thing, Thing::Entry(_))
}

/// Whether so many entries differ that the few with a secret stand apart.
pub(super) fn are_many(questions: &[Question]) -> bool {
    questions.iter().filter(|one| is_entry(one)).count() >= MANY
}

pub(super) fn has_two_passwords(question: &Question) -> bool {
    let mut differences = question.differences.iter();
    differences.any(|one| one.what == What::Password && are_two(one))
}

pub(super) fn left(all: Differences<'_>) -> Left<'_> {
    let is_secret = |question: &&Question| question.kind() == Kind::Secret;
    let is_open = |question: &&Question| all.answer(&question.thing).is_none();
    let questions = all.questions();
    let secrets: Vec<&Question> = if are_many(questions) {
        questions.iter().filter(is_secret).collect()
    } else {
        Vec::new()
    };
    let open_secrets: Vec<&Question> = secrets.iter().copied().filter(is_open).collect();
    let are_few = (1..=LOOKED_AT).contains(&secrets.len());
    let secrets_come_first = are_few && !open_secrets.is_empty();
    let open = questions.iter().filter(is_open);
    let (mut meant, others): (Vec<&Question>, Vec<&Question>) =
        open.partition(|one| one.loses_nothing() && !(secrets_come_first && is_secret(one)));
    if meant.len() < AT_LEAST {
        meant.clear();
    }
    Left {
        meant,
        others,
        secrets_come_first,
        are_few,
        secrets,
        open_secrets,
    }
}

impl<'a> Left<'a> {
    /// What one answer for all would be about. Nothing where it is not offered.
    pub(super) fn at_once(&self) -> &[&'a Question] {
        if self.secrets_come_first {
            &[]
        } else {
            &self.meant
        }
    }

    /// Whether somebody has to look at it, answered or not: it is one of a few
    /// secrets, or no single answer can be about it.
    pub(super) fn is_looked_at(&self, question: &Question) -> bool {
        !question.loses_nothing() || self.are_few && question.kind() == Kind::Secret
    }

    /// The answers to the secrets that came first, once all of them have one
    /// and one answer is offered for what is left.
    pub(super) fn before_the_rest(&self) -> Option<&[&'a Question]> {
        let is_rest = self.open_secrets.is_empty() && !self.secrets.is_empty();
        (is_rest && !self.meant.is_empty()).then_some(&self.secrets)
    }

    /// The page the place begins with, while there is a lot that one answer can
    /// be about.
    pub(super) fn overview(&self, all: Differences<'_>) -> Option<Overview> {
        let open = [&self.others[..], &self.meant].concat();
        let entries = open.iter().filter(|one| is_entry(one)).count();
        if entries < MANY || self.meant.is_empty() {
            return None;
        }
        let count = fmt::count(open.len());
        // A folder or a setting is no entry, and the list counts them as well.
        let are_entries = entries == open.len();
        let title = match (are_entries, all.open() == all.questions().len()) {
            (true, true) => tr!("differences.many.title", count = count),
            (true, false) => tr!("differences.many.still_open", count = count),
            (false, true) => tr!("differences.many.with_folders.title", count = count),
            (false, false) => tr!("differences.many.with_folders.still_open", count = count),
        };
        let first = self.secrets_come_first;
        // No answer for all is about the others, so each is looked at.
        let says = match self.others.len() {
            look if first && look <= LOOKED_AT => tp!("differences.many.only_look_at", look),
            look if first => tr!("differences.many.look_at", count = fmt::count(look)),
            0 => tr!("differences.many.all_at_once"),
            _ => tr!(
                "differences.many.some_at_once",
                count = fmt::count(self.meant.len())
            ),
        };
        let is_apart = |one: &&Question| !first || one.kind() != Kind::Secret;
        let apart: Vec<&Question> = self.others.iter().copied().filter(is_apart).collect();
        let counted = if first {
            [&self.open_secrets[..], &self.meant].concat()
        } else {
            self.meant.clone()
        };
        Some(Overview {
            title,
            says,
            verb: self.verb(),
            leads_to: if first {
                LeadsTo::TheFirst
            } else {
                LeadsTo::AllAtOnce
            },
            kinds: kinds(
                &counted,
                self.before_the_rest().is_some(),
                |sort, these| match sort {
                    Sort::Password => tr!("differences.many.sign_in"),
                    Sort::Detail if first => tr!("differences.many.afterwards"),
                    Sort::Secret | Sort::Detail => what_differs(these),
                },
            ),
            one_by_one: answered_one_by_one(&apart),
            why_so_many: why_so_many(&open, all.other()),
        })
    }

    fn verb(&self) -> SharedString {
        let count = self.open_secrets.len();
        if self.secrets_come_first {
            if self.open_secrets.iter().all(|one| has_two_passwords(one)) {
                tp!("differences.many.verb.passwords", count)
            } else {
                tp!("differences.many.verb.secrets", count)
            }
        } else {
            at_once(self.before_the_rest().is_some())
        }
    }
}

/// One answer for all of them, or for what the secrets have left.
pub(super) fn at_once(is_rest: bool) -> SharedString {
    if is_rest {
        tr!("differences.at_once.rest.verb")
    } else {
        tr!("differences.at_once.verb")
    }
}

/// Why so many of them are a question, if that has one reason. That somebody
/// has changed them on both sides explains nothing, and each says it on its own
/// page.
fn why_so_many(open: &[&Question], other: Other) -> Option<SharedString> {
    let reason = |one: &Question| Some(one.content.as_ref()?.reason);
    let first = reason(open.first()?)?;
    if open.iter().any(|one| reason(one) != Some(first)) {
        return None;
    }
    let on_first = |which: Which| match side_of(which) {
        Some(side) => on_first(other, side),
        None => tr!("differences.on_first.both"),
    };
    match first {
        Reason::Future(which) => Some(tr!(
            "differences.many.why.future",
            on_first = on_first(which)
        )),
        Reason::NoTime(which) => Some(tr!(
            "differences.many.why.no_time",
            on_first = on_first(which)
        )),
        Reason::SameTime => Some(tr!("differences.many.why.same_time")),
        Reason::BothChanged | Reason::StillOpen => None,
    }
}

impl MainWindowVm {
    /// The page before the first question. It is there while there are many of
    /// them and none is selected.
    pub fn overview(&self) -> Option<&Rc<Overview>> {
        let list = self.differences()?;
        let is_there = self.care.at_once.is_none() && self.selected().is_none();
        list.overview.as_ref().filter(|_| is_there)
    }

    /// Where Return leads from the page, and its verb that goes on.
    pub fn goes_on_to(&self) -> Option<GoesTo> {
        match self.overview() {
            Some(page) => match page.leads_to {
                LeadsTo::TheFirst => self.first_to_decide().map(GoesTo::Row),
                LeadsTo::AllAtOnce => Some(GoesTo::AllAtOnce),
            },
            None => Some(self.difference()?.next.as_ref()?.to.clone()),
        }
    }
}

/// Numbers only: the words are out of a vault.
impl std::fmt::Debug for Overview {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let kinds = self.kinds.iter().map(|kind| kind.number);
        formatter
            .debug_struct("Overview")
            .field("leads_to", &self.leads_to)
            .field("kinds", &kinds.collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}
