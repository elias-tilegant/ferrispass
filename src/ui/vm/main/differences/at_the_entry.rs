//! What the page of an entry says while the other side has it differently.
//! The page shows the values of this side, and nothing on it tells that by
//! itself.

use gpui::SharedString;
use uuid::Uuid;

use super::{Mark, asked_in, from, heading, is_only_place, is_only_two, saved};
use crate::app::differences::{Differences, Other, Phase};
use crate::app::read::SnapshotId;
use crate::app::{AppState, OpenVaultId};
use crate::keepass::merge::Side;
use crate::keepass::merge::question::{Question, Thing, What};
use crate::sync::config::SyncProvider;
use crate::tr;

/// The entry on the page is one somebody is asked about.
#[derive(Clone, PartialEq, Eq)]
pub struct Undecided {
    pub thing: Thing,
    /// What is different on the other side. With the file on that side it is
    /// that nothing is saved yet.
    pub headline: SharedString,
    /// In one or two sentences, which each keep together where they fit.
    pub says: Vec<SharedString>,
}

impl Undecided {
    fn of(question: &Question, is_answered: bool, other: Other) -> Self {
        let (headline, says) = if is_answered {
            let here = from(other, Side::Local);
            let until_then = tr!("differences.entry.until_then", from = here);
            let says = vec![saved(true, 0, None), until_then];
            (tr!("differences.entry.answered"), says)
        } else {
            match other {
                Other::Cloud(place) => in_the_cloud(question, place),
                Other::File => (tr!("differences.entry.not_saved"), in_the_file(question)),
            }
        };
        Self {
            thing: question.thing.clone(),
            headline,
            says,
        }
    }
}

/// What is different there, and whose values the page shows.
fn in_the_cloud(question: &Question, place: SyncProvider) -> (SharedString, Vec<SharedString>) {
    let (other, there) = (Other::Cloud(place), place.display_name());
    let here = from(other, Side::Local);
    if question.deleted.is_some() {
        return (heading(question, other), vec![whether()]);
    }
    if is_only_place(question) {
        let elsewhere = tr!("differences.entry.cloud.folder", place = there);
        return (elsewhere, vec![which_folder()]);
    }
    if is_only_two(question, &What::Password) {
        return (
            tr!("differences.entry.cloud.password", place = there),
            vec![
                tr!("differences.entry.here.password", from = here),
                tr!("differences.entry.which.password"),
            ],
        );
    }
    (
        tr!("differences.entry.cloud.details", place = there),
        vec![
            tr!("differences.entry.here.details", from = here),
            tr!("differences.entry.which.details"),
        ],
    )
}

fn in_the_file(question: &Question) -> Vec<SharedString> {
    let (what, asks) = match question.deleted.as_ref().map(|deletion| deletion.on) {
        Some(Side::Remote) => (tr!("differences.entry.file.deleted"), whether()),
        Some(Side::Local) => (tr!("differences.entry.file.still_there"), whether()),
        None if is_only_place(question) => (tr!("differences.entry.file.folder"), which_folder()),
        None if is_only_two(question, &What::Password) => (
            tr!("differences.entry.file.password"),
            tr!("differences.entry.which.password"),
        ),
        None => (
            tr!("differences.entry.file.details"),
            tr!("differences.entry.which.details"),
        ),
    };
    vec![what, asks]
}

fn whether() -> SharedString {
    tr!("differences.entry.which.whether")
}

fn which_folder() -> SharedString {
    tr!("differences.entry.which.folder")
}

/// What there is to decide in the vault that is shown.
fn about_the_vault(state: &AppState, shown: SnapshotId) -> Option<Differences<'_>> {
    asked_in(state, OpenVaultId::of(shown.session())?)
}

/// Whether the vault that is shown has its answers and the file does not. A
/// save that failed before for the questions has not failed any more.
pub(in super::super) fn are_being_saved(state: &AppState, shown: SnapshotId) -> bool {
    let all = OpenVaultId::of(shown.session()).and_then(|vault| state.differences(vault));
    all.is_some_and(|all| all.phase() == Phase::Saving)
}

/// How many of its questions nobody has answered. `None` without any question.
pub(in super::super) fn open_differences(state: &AppState, shown: SnapshotId) -> Option<usize> {
    Some(about_the_vault(state, shown)?.open())
}

pub(in super::super) fn mark_of_the_questions(state: &AppState, shown: SnapshotId) -> Option<Mark> {
    Some(Mark::of(state, about_the_vault(state, shown)?))
}

/// What the page of the entry `id` says about its question, for as long as
/// somebody can answer it.
pub(in super::super) fn undecided(
    state: &AppState,
    shown: SnapshotId,
    id: &str,
) -> Option<Undecided> {
    let all = about_the_vault(state, shown)?;
    let all = Some(all).filter(|all| all.phase() == Phase::Asking)?;
    let thing = Thing::Entry(Uuid::parse_str(id).ok()?);
    let is_answered = all.answer(&thing).is_some();
    Some(Undecided::of(
        all.question(&thing)?,
        is_answered,
        all.other(),
    ))
}
