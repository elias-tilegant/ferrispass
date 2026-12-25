//! What the page of an entry says while the other side has it differently.
//! The page shows the values of this side, and nothing on it tells that by
//! itself.

use gpui::SharedString;
use uuid::Uuid;

use super::super::MainWindowVm;
use super::super::apart::Care;
use super::{Other, ToDecide, from, heading, is_only_place, is_only_two, saved};
use crate::app::OpenVaultId;
use crate::app::read::SnapshotId;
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

impl ToDecide {
    fn about_the_entry(&self, id: &str) -> Option<Undecided> {
        let thing = Thing::Entry(Uuid::parse_str(id).ok()?);
        let mut all = self.questions.iter();
        let question = all.find(|question| question.thing == thing)?;
        let is_answered = self.answers.contains_key(&thing);
        Some(Undecided::of(question, is_answered, self.other))
    }
}

impl Care {
    /// What there is to decide in the vault that is shown.
    fn about_the_vault(&self, shown: SnapshotId) -> Option<&ToDecide> {
        self.to_decide(OpenVaultId::of(shown.session())?)
    }

    /// How many of its questions nobody has answered. `None` without any
    /// question.
    pub(in super::super) fn open_differences(&self, shown: SnapshotId) -> Option<usize> {
        Some(self.about_the_vault(shown)?.open().count())
    }

    pub(in super::super) fn stamp_of_the_questions(&self, shown: SnapshotId) -> Option<u64> {
        Some(self.about_the_vault(shown)?.stamp)
    }
}

impl MainWindowVm {
    pub(in super::super) fn undecided(&self, shown: SnapshotId, id: &str) -> Option<Undecided> {
        self.care.about_the_vault(shown)?.about_the_entry(id)
    }
}
