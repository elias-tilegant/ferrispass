//! What two copies of a vault differ in and only a person can decide, held
//! until it is decided.
//!
//! The rules:
//!
//! 1. A question takes nothing away from anybody. Nothing opens by itself, the
//!    vault stays as it is, and commands go on working on it. What was found
//!    waits here, for each open vault on its own, also for one behind another.
//! 2. Nothing is merged before the last answer, and the last answer saves. The
//!    vault has all of them first and the file second, so whatever happens in
//!    the meantime comes on top of them. They count as decided once they are
//!    in the file.
//! 3. An answer counts for what somebody has seen. Whenever the two copies are
//!    compared once more, it stays if neither side holds anything else in what
//!    it decides, and nobody has decided it on the other side since. Otherwise
//!    the question comes again and says which side has changed. A call with an
//!    old stamp does nothing. If the copy it was about is gone and nothing can
//!    be merged with the new one, all of it goes.
//! 4. One copy at a time, and the file comes first: a vault that can't be saved
//!    has nothing to send. The save after the last answer meets the cloud, and
//!    brings its questions again. An answer about one copy says nothing about
//!    the other one.
//! 5. Whoever wants to edit an entry in question gets to it once their answers
//!    are in the file. If the question about it goes in any other way, so does
//!    the wish.
//! 6. Questions, answers and the other copy go with the lock and with the
//!    vault, and those about the cloud with the connection. Written down is only
//!    which entries the cloud is asked about, by their ids.

use super::*;
use crate::keepass::merge::question::{Both, Question, Thing};
use crate::keepass::merge::{Answers, ApplyError, Known, apply, can_be_merged, compare};
use crate::keepass::{ChangedFile, SaveTrouble};
use crate::sync::config::CloudPlace;
use uuid::Uuid;

/// Where the other copy is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Other {
    /// In the file of the vault. Another program has written it.
    File,
    Cloud(CloudPlace),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Somebody can answer, and can change every answer.
    Asking,
    /// Everything is answered, and the file does not have it yet.
    Saving,
    /// The same, and the last try has failed. FerrisPass goes on trying by
    /// itself where that can help.
    Failed(SaveTrouble),
}

/// What somebody wanted to do with an entry that is in question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Then {
    Edit,
    ChangePassword,
}

/// What became of an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answered {
    /// It is noted, and so many questions are still open. That can be more
    /// than before: with the last answer the two copies are compared once
    /// more if the vault has changed since.
    Marked { open: usize },
    /// It was the last one.
    Saves,
    /// Nothing was noted: something has changed since the page was drawn. Or
    /// it was the last one, and the two copies cannot be put together. Then
    /// nobody is asked any more, the vault is as it was, and the save or the
    /// sync says why.
    Stale,
}

/// The copy the vault was compared with.
enum Theirs {
    File(Box<ChangedFile>),
    Cloud {
        database: Box<Database>,
        revision: String,
        place: CloudPlace,
        session: SyncSession,
    },
}

impl Theirs {
    fn database(&self) -> &Database {
        match self {
            Self::File(file) => file.database(),
            Self::Cloud { database, .. } => database,
        }
    }

    fn is_cloud(&self) -> bool {
        matches!(self, Self::Cloud { .. })
    }
}

/// How far the answers of a vault are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    Asking,
    /// All are given, and the vault has them in this state.
    InTheVault(u64),
}

/// The questions of one comparison, and what was answered so far.
struct Asked {
    report: ConflictReport,
    /// Where in the report the question about something is.
    places: HashMap<Thing, usize>,
    /// What was known when the two were compared.
    known: Known,
    /// The state of the vault that was compared.
    generation: u64,
    answers: Answers,
    /// Which side has changed since somebody had answered.
    again: HashMap<Thing, Both<bool>>,
}

impl Asked {
    fn new(report: ConflictReport, known: Known, generation: u64) -> Self {
        let questions = report.questions().iter().enumerate();
        let places = questions.map(|(at, question)| (question.thing.clone(), at));
        Self {
            places: places.collect(),
            report,
            known,
            generation,
            answers: Answers::default(),
            again: HashMap::new(),
        }
    }

    fn is_about(&self, thing: &Thing) -> bool {
        self.places.contains_key(thing)
    }

    fn question(&self, thing: &Thing) -> Option<&Question> {
        self.report.questions().get(*self.places.get(thing)?)
    }

    fn open(&self) -> usize {
        self.places.len() - self.answers.count()
    }

    fn give(&mut self, thing: Thing, side: Side) {
        self.again.remove(&thing);
        self.answers.give(thing, side);
    }

    fn take_back(&mut self, thing: &Thing) {
        self.answers.take_back(thing);
        self.report.forget_the_answer(thing);
    }

    /// What is known for the next time: the same, what is asked now and what
    /// was answered to that.
    fn known_next(&self) -> Known {
        let mut known = self.known.clone();
        known.keep(&self.report, &self.answers);
        known
    }

    /// Takes over what still counts of the questions `before` these, about the
    /// same copy. `are_in_the_vault`: it has the answers since then.
    fn follow(&mut self, before: &Self, are_in_the_vault: bool) {
        for question in self.report.questions() {
            let thing = &question.thing;
            let Some(earlier) = before.question(thing) else {
                continue;
            };
            let answer = before.answers.of(thing);
            let changed = match answer.filter(|_| are_in_the_vault) {
                Some(taken) => question.changed_since_the_answer(earlier, taken),
                None => question.changed_since(earlier),
            };
            if let Some(side) = answer.filter(|_| changed == Both::default()) {
                self.answers.give(thing.clone(), side);
                continue;
            }
            let earlier = before.again.get(thing).copied();
            if answer.is_some() || earlier.is_some() {
                let earlier = earlier.unwrap_or_default();
                let changed = Both {
                    here: earlier.here || changed.here,
                    there: earlier.there || changed.there,
                };
                self.again.insert(thing.clone(), changed);
            }
        }
    }

    /// Whether they look the same to whoever is asked.
    fn is_like(&self, before: &Self) -> bool {
        self.report.questions() == before.report.questions()
            && self.answers == before.answers
            && self.again == before.again
    }
}

/// What is to be decided about one vault.
struct Held {
    theirs: Rc<Theirs>,
    asked: Asked,
    way: Way,
    stamp: u64,
    /// What somebody wants to do first. They get to it once the file has the
    /// answers: before that they would edit a version that is over, and theirs
    /// would be the latest.
    wish: Option<(Thing, Then)>,
}

impl Held {
    /// The last question has gone, and an answer that waited is on its way
    /// into the file. There is nothing to show.
    fn asks_nothing(&self) -> bool {
        self.asked.places.is_empty()
    }
}

/// Everything about questions that wait for a person.
#[derive(Default)]
pub(super) struct Decisions {
    /// Another number for every change, whichever vault it is about.
    stamp: u64,
    /// Another window has led to the questions about this vault.
    wanted: Option<VaultSessionId>,
    held: HashMap<VaultSessionId, Held>,
    /// What was asked and answered about the copy in the cloud (`true`) or
    /// about the file, and is not in the vault. Nothing shows it now: a merge
    /// may settle it and be given up again, or somebody is asked about the
    /// other of the two first. The next comparison goes on from there.
    still_known: HashMap<(VaultSessionId, bool), Asked>,
    /// The state of a vault that has all answers about the cloud, if a question
    /// about the file has come before that state was saved.
    cloud_is_answered: HashMap<VaultSessionId, u64>,
    settled: HashMap<VaultSessionId, Vec<Thing>>,
    /// The wishes whose time has come.
    ready: HashMap<VaultSessionId, (Thing, Then)>,
}

/// Numbers only, as with [`Differences`].
impl std::fmt::Debug for Decisions {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Decisions")
            .field("held", &self.held.len())
            .finish_non_exhaustive()
    }
}

impl Decisions {
    fn next_stamp(&mut self) -> u64 {
        self.stamp += 1;
        self.stamp
    }

    /// With the lock.
    pub(super) fn forget(&mut self) {
        self.wanted = None;
        self.held.clear();
        self.still_known.clear();
        self.cloud_is_answered.clear();
        self.settled.clear();
        self.ready.clear();
        self.next_stamp();
    }

    pub(super) fn forget_vault(&mut self, vault: VaultSessionId) {
        self.wanted.take_if(|wanted| *wanted == vault);
        self.held.remove(&vault);
        self.still_known.retain(|(it, _), _| *it != vault);
        self.cloud_is_answered.remove(&vault);
        self.settled.remove(&vault);
        self.ready.remove(&vault);
    }

    fn has_questions(&self, vault: &VaultSessionId) -> bool {
        let held = self.held.get(vault);
        held.is_some_and(|held| !held.asks_nothing())
    }

    /// What waits for an answer about the cloud copy of this vault, or about
    /// its file. None of it is in the vault yet.
    fn waits_for(&self, vault: VaultSessionId, is_cloud: bool) -> Option<&Held> {
        let held = self.held.get(&vault)?;
        let is_open = !matches!(held.way, Way::InTheVault(_));
        (is_open && held.theirs.is_cloud() == is_cloud).then_some(held)
    }

    /// What was asked about that copy and answered so far, also if a merge
    /// settles it by now. None of it is in the vault yet.
    fn asked_about(&self, vault: VaultSessionId, is_cloud: bool) -> Option<&Asked> {
        if let Some(held) = self.waits_for(vault, is_cloud) {
            return Some(&held.asked);
        }
        self.still_known.get(&(vault, is_cloud))
    }

    /// The file has this state of the vault for good. If the answers are part
    /// of it, everything is decided, and this gives back what it was about.
    fn is_in_the_file(&mut self, vault: VaultSessionId, state: u64) -> Option<Rc<Theirs>> {
        let way = self.held.get(&vault)?.way;
        if !matches!(way, Way::InTheVault(answered) if answered <= state) {
            return None;
        }
        let held = self.held.remove(&vault)?;
        let things = held.asked.places.into_keys();
        self.settled.entry(vault).or_default().extend(things);
        self.ready.extend(held.wish.map(|wish| (vault, wish)));
        Some(held.theirs)
    }

    /// The same for answers about the cloud that a question about the file has
    /// taken the place of. A save that began before them does not have them.
    fn has_the_cloud(&mut self, vault: VaultSessionId, state: u64) -> bool {
        let answered = self.cloud_is_answered.get(&vault);
        let is_in_it = answered.is_some_and(|answered| *answered <= state);
        if is_in_it {
            self.cloud_is_answered.remove(&vault);
        }
        is_in_it
    }
}

/// The questions about an open vault, for the page that asks them.
#[derive(Clone, Copy)]
pub struct Differences<'a> {
    held: &'a Held,
    phase: Phase,
}

/// Numbers only. What it holds is out of a vault.
impl std::fmt::Debug for Differences<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Differences")
            .field("questions", &self.held.asked.places.len())
            .field("open", &self.open())
            .field("phase", &self.phase)
            .finish_non_exhaustive()
    }
}

impl<'a> Differences<'a> {
    /// All of them, answered or not, in the order of the comparison.
    pub fn questions(&self) -> &'a [Question] {
        self.held.asked.report.questions()
    }

    pub fn question(&self, thing: &Thing) -> Option<&'a Question> {
        self.held.asked.question(thing)
    }

    pub fn answer(&self, thing: &Thing) -> Option<Side> {
        self.held.asked.answers.of(thing)
    }

    /// Which side has changed since this was answered before. Neither, if it
    /// is asked for the first time.
    pub fn again(&self, thing: &Thing) -> Both<bool> {
        self.held
            .asked
            .again
            .get(thing)
            .copied()
            .unwrap_or_default()
    }

    /// How many have no answer yet.
    pub fn open(&self) -> usize {
        self.held.asked.open()
    }

    pub fn other(&self) -> Other {
        match &*self.held.theirs {
            Theirs::File(_) => Other::File,
            Theirs::Cloud { place, .. } => Other::Cloud(*place),
        }
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// What happens to an entry once everything is decided.
    pub fn then(&self) -> Option<(&'a Thing, Then)> {
        self.held.wish.as_ref().map(|(thing, then)| (thing, *then))
    }

    /// Another number after each change of anything but the phase. An answer
    /// has to bring the one it was given to.
    pub fn stamp(&self) -> u64 {
        self.held.stamp
    }
}

fn in_question(entry: &EntryInVault) -> Option<Thing> {
    Uuid::parse_str(&entry.id).ok().map(Thing::Entry)
}

impl AppState {
    /// Whether somebody has to answer something about the vault at `path`.
    pub fn has_to_decide(&self, path: &Path) -> bool {
        let vault = self.vault_session_id_for(path);
        let held = vault.and_then(|vault| self.decisions.held.get(&vault));
        held.is_some_and(|held| held.way == Way::Asking)
    }

    /// Whether everything about the vault at `path` is answered and the save of
    /// it has failed. Not while the first try runs.
    pub(super) fn answers_are_not_saved(&self, path: &Path) -> bool {
        let vault = self.vault_session_id_for(path);
        vault.is_some_and(|vault| {
            let held = self.decisions.held.get(&vault);
            held.is_some_and(|held| matches!(self.phase_of(vault, held), Phase::Failed(_)))
        })
    }

    /// Another window leads to the questions about the vault at `path`, which
    /// is in front by now. Returns whether the page has any. It has them until
    /// the answers are in the file, and says so if they can't get there.
    pub fn show_differences(&mut self, path: &Path, cx: &mut Context<Self>) -> bool {
        let vault = self.vault_session_id_for(path);
        let vault = vault.filter(|vault| self.decisions.has_questions(vault));
        self.decisions.wanted = vault;
        if vault.is_some() {
            cx.notify();
        }
        vault.is_some()
    }

    /// Whether the main window is to show the questions now, once. They can
    /// have gone while a dialog was over it. As with
    /// [`Self::take_show_request`] nothing is notified.
    pub fn take_wanted_differences(&mut self) -> bool {
        let wanted = self.decisions.wanted.take();
        wanted.is_some_and(|vault| {
            self.active_vault_session_id == Some(vault) && self.decisions.has_questions(&vault)
        })
    }

    /// What is to be decided about this vault, until all of it is in the file.
    pub fn differences(&self, vault: OpenVaultId) -> Option<Differences<'_>> {
        let held = self.decisions.held.get(&vault.0)?;
        let phase = self.phase_of(vault.0, held);
        (!held.asks_nothing()).then_some(Differences { held, phase })
    }

    fn phase_of(&self, vault: VaultSessionId, held: &Held) -> Phase {
        match held.way {
            Way::Asking => Phase::Asking,
            Way::InTheVault(_) => match self.trouble_to_say(vault) {
                None => Phase::Saving,
                Some(trouble) => Phase::Failed(trouble),
            },
        }
    }

    /// Whether what kept this vault out of its file is settled: it has its
    /// answers, or nobody is asked any more and a save puts both together.
    pub(super) fn nothing_to_choose(&self, vault: VaultSessionId) -> bool {
        match self.decisions.held.get(&vault) {
            Some(held) => held.way != Way::Asking,
            None => self.save_queue_contains_session(vault),
        }
    }

    /// Whether what both sides have changed is settled and on its way into the
    /// file: with answers, also one that waited while no question is left, or
    /// because nothing has to be asked any more.
    pub fn saves_the_answers(&self, vault: OpenVaultId) -> bool {
        match self.decisions.held.get(&vault.0) {
            Some(held) => self.phase_of(vault.0, held) == Phase::Saving,
            None => self.trouble_of(vault.0).is_some() && self.trouble_to_say(vault.0).is_none(),
        }
    }

    /// Whether somebody is asked about this entry, answered or not.
    pub fn is_in_question(&self, entry: &EntryInVault) -> bool {
        let held = self.decisions.held.get(&entry.vault.0);
        held.filter(|held| !matches!(held.way, Way::InTheVault(_)))
            .zip(in_question(entry))
            .is_some_and(|(held, thing)| held.asked.is_about(&thing))
    }

    /// Whoever wants to edit an entry in question is asked first. Then this
    /// returns `true` and remembers what they wanted. Everything else goes on
    /// while a question is open. An earlier wish is over with either: they do
    /// something else now.
    pub fn decide_first(
        &mut self,
        entry: &EntryInVault,
        then: Then,
        cx: &mut Context<Self>,
    ) -> bool {
        self.forget_then(entry.vault);
        if self.is_in_question(entry) {
            // Something else can have settled it since.
            self.compare_again(entry.vault.0, cx);
        }
        let thing = in_question(entry).filter(|_| self.is_in_question(entry));
        let held = self.decisions.held.get_mut(&entry.vault.0);
        let Some((thing, held)) = thing.zip(held) else {
            return false;
        };
        held.wish = Some((thing, then));
        cx.notify();
        true
    }

    /// Somebody has left the questions for later, and does not want to edit
    /// anything any more.
    pub fn forget_then(&mut self, vault: OpenVaultId) {
        self.decisions.ready.remove(&vault.0);
        if let Some(held) = self.decisions.held.get_mut(&vault.0) {
            held.wish = None;
        }
    }

    /// What somebody wanted to do and can do now, once. The window looks after
    /// every change of the state. If it closes just then, its vaults are locked
    /// and the wish has gone with them.
    pub fn take_ready(&mut self, vault: OpenVaultId) -> Option<(Thing, Then)> {
        self.decisions.ready.remove(&vault.0)
    }

    /// What was decided and has got into the file since the last time, once.
    /// It is for the page that says so, and as with [`Self::take_ready`]
    /// nothing waits for a window that is closed.
    pub fn take_settled(&mut self, vault: OpenVaultId) -> Vec<Thing> {
        self.decisions.settled.remove(&vault.0).unwrap_or_default()
    }

    /// What can be answered, if nothing has changed since `stamp`.
    fn asked(&mut self, vault: OpenVaultId, stamp: u64) -> Option<&mut Held> {
        let held = self.decisions.held.get_mut(&vault.0)?;
        (held.stamp == stamp && held.way == Way::Asking).then_some(held)
    }

    /// Notes one answer. The last one saves all of them.
    pub fn answer_difference(
        &mut self,
        vault: OpenVaultId,
        thing: &Thing,
        side: Side,
        stamp: u64,
        cx: &mut Context<Self>,
    ) -> Answered {
        let held = self.asked(vault, stamp);
        let Some(held) = held.filter(|held| held.asked.is_about(thing)) else {
            return Answered::Stale;
        };
        held.asked.give(thing.clone(), side);
        self.go_on_after_an_answer(vault.0, cx)
    }

    /// The same side for each of `things` that has no answer yet. Not for one
    /// where the other version would be gone, see
    /// [`Question::loses_nothing`]: that needs a look of its own. Returns how
    /// many it was.
    pub fn answer_differences(
        &mut self,
        vault: OpenVaultId,
        things: &[Thing],
        side: Side,
        stamp: u64,
        cx: &mut Context<Self>,
    ) -> usize {
        let Some(held) = self.asked(vault, stamp) else {
            return 0;
        };
        let is_meant = |thing: &&Thing| {
            held.asked.answers.of(thing).is_none()
                && held
                    .asked
                    .question(thing)
                    .is_some_and(Question::loses_nothing)
        };
        let meant: HashSet<Thing> = things.iter().filter(is_meant).cloned().collect();
        let count = meant.len();
        for thing in meant {
            held.asked.give(thing, side);
        }
        if count > 0 {
            self.go_on_after_an_answer(vault.0, cx);
        }
        count
    }

    pub fn take_back_answer(&mut self, vault: OpenVaultId, thing: &Thing, cx: &mut Context<Self>) {
        let stamp = self.decisions.next_stamp();
        let held = self.decisions.held.get_mut(&vault.0);
        if let Some(held) = held.filter(|held| held.way == Way::Asking) {
            held.asked.take_back(thing);
            held.stamp = stamp;
            cx.notify();
        }
    }

    /// One more try for answers that did not get into the file. If they are
    /// there by now, another save would only take its time and be sent.
    pub fn retry_differences(&mut self, vault: OpenVaultId, cx: &mut Context<Self>) {
        let held = self.decisions.held.get(&vault.0);
        let waits = held.is_some_and(|held| matches!(held.way, Way::InTheVault(_)));
        if let Some(target) = self.path_for_vault_session(vault.0).filter(|_| waits) {
            self.request_save_for_session(target, vault.0, true, cx);
        }
    }

    fn go_on_after_an_answer(&mut self, vault: VaultSessionId, cx: &mut Context<Self>) -> Answered {
        cx.notify();
        let stamp = self.decisions.next_stamp();
        let Some(held) = self.decisions.held.get_mut(&vault) else {
            return Answered::Stale;
        };
        held.stamp = stamp;
        match held.asked.open() {
            0 => self.save_the_answers(vault, cx),
            open => Answered::Marked { open },
        }
    }

    /// Everything is answered. The vault takes it, and then it is saved.
    fn save_the_answers(&mut self, vault: VaultSessionId, cx: &mut Context<Self>) -> Answered {
        // An answer counts only for the vault it was given for.
        if self.compare_again(vault, cx) {
            let held = self.decisions.held.get(&vault);
            return match held.map(|held| held.asked.open()) {
                Some(0) => Answered::Saves,
                Some(open) => Answered::Marked { open },
                None => Answered::Stale,
            };
        }
        let target = self.path_for_vault_session(vault);
        let Some((target, mut held)) = target.zip(self.decisions.held.remove(&vault)) else {
            return Answered::Stale;
        };
        if self.take_the_answers(&target, vault, &mut held, cx).is_ok() {
            self.decisions.held.insert(vault, held);
            return Answered::Saves;
        }
        // The next save or sync compares again, and somebody can answer
        // something else then.
        match &*held.theirs {
            Theirs::Cloud { session, .. } => {
                let status = SyncStatus::Failed(SyncFailure::CannotMerge.into());
                self.apply_sync_status_for_session(&target, *session, status, cx);
            }
            Theirs::File(_) => {
                self.save_failed(&target, vault, SaveTrouble::ChangedElsewhere, false, cx);
            }
        }
        Answered::Stale
    }

    /// The page comes up. It has to show what is there now.
    pub fn look_at_differences(&mut self, vault: OpenVaultId, cx: &mut Context<Self>) {
        self.compare_again(vault.0, cx);
    }

    /// Compares the two copies once more if the vault has changed since the
    /// questions were put. Returns whether it has.
    pub(super) fn compare_again(&mut self, vault: VaultSessionId, cx: &mut Context<Self>) -> bool {
        let held = self.decisions.held.get(&vault);
        let target = self.path_for_vault_session(vault);
        let Some((held, target)) = held.zip(target) else {
            return false;
        };
        let document = self.document_for_session(&target, vault);
        let is_open = !matches!(held.way, Way::InTheVault(_));
        let changed = |document: &&VaultDocument| document.generation() != held.asked.generation;
        let Some(document) = document.filter(changed).filter(|_| is_open) else {
            return false;
        };
        let theirs = Rc::clone(&held.theirs);
        let known = match theirs.is_cloud() {
            true => self.known_about_the_cloud(&target, vault),
            false => self.known_about_the_file(vault),
        };
        let report = compare(document.database(), theirs.database(), &known);
        let asked = Asked::new(report, known, document.generation());
        self.hold(vault, theirs, asked, cx);
        true
    }

    /// Puts both copies together in the vault and sends that on its way.
    fn take_the_answers(
        &mut self,
        target: &Path,
        vault: VaultSessionId,
        held: &mut Held,
        cx: &mut Context<Self>,
    ) -> Result<(), ApplyError> {
        let Some(document) = self.document_for_session(target, vault) else {
            return Ok(());
        };
        let Asked {
            report,
            known,
            answers,
            ..
        } = &held.asked;
        let theirs = held.theirs.database();
        let mut merged = apply(document.database(), theirs, answers, report)?;
        let (icons, for_the_cloud) = match &*held.theirs {
            Theirs::File(file) => {
                // As in a merge nobody was asked about.
                merged.config = file.database().config.clone();
                (document.known_icons_with(file), None)
            }
            // New icons show as none for as long as the save takes, which
            // decodes them in the background and puts them in place.
            Theirs::Cloud { .. } => (document.known_icons(), Some(merged.clone())),
        };
        let brings = for_the_cloud.as_ref();
        let brings = brings.map_or(0, |merged| self.brought_from_there(target, vault, merged));
        let answered = document.answered(merged, theirs, answers, known, icons);
        self.replace_database_for_session(target, vault, answered, cx);
        self.came_from_there(target, brings);
        if for_the_cloud.is_some() {
            // The write can have to wait for another one.
            self.both_are_put_together(target);
        }
        let state = self.document_generation_for_session(target, vault);
        let state = state.unwrap_or_default();
        held.way = Way::InTheVault(state);
        match (&*held.theirs, for_the_cloud) {
            (Theirs::File(file), _) => {
                self.request_save_over(target.to_path_buf(), vault, file, cx);
            }
            (
                Theirs::Cloud {
                    revision, session, ..
                },
                Some(merged),
            ) if self.sync_session_is_current(target, *session)
                && self.has_sync_binding_for(target) =>
            {
                // It always has to go out: somebody has just decided.
                let revision = revision.clone();
                self.commit_merged_for(target, *session, merged, revision, 0, true, state, cx);
            }
            _ => self.request_save_for_session(target.to_path_buf(), vault, true, cx),
        }
        Ok(())
    }

    /// Before a sync asks for the copy in the cloud, or sends the vault and may
    /// get it back.
    pub(super) fn looks_at_the_copy(&mut self, target: &Path, vault: VaultSessionId) {
        let is_alone = !self.syncs_in_flight.contains_key(target)
            && !self.auto_sync_in_flight.contains_key(target);
        if let Some(document) = self.document_mut_for_session(target, vault) {
            document.looks_at_the_copy(is_alone);
        }
    }

    /// What is known about a vault and its copy in the cloud, beyond what the
    /// two say: when they were last the same, and what is asked by now.
    pub(super) fn known_about_the_cloud(&self, target: &Path, vault: VaultSessionId) -> Known {
        let document = self.document_for_session(target, vault);
        let Some((document, binding)) = document.zip(self.sync_binding_for(target)) else {
            return Known::default();
        };
        let known = document.known_since(
            binding.config.uploaded_local_revision.as_deref(),
            binding.config.last_exchange.time(),
            &binding.config.last_exchange.in_question,
        );
        let Some(asked) = self.decisions.asked_about(vault, true) else {
            return known;
        };
        let mut next = asked.known_next();
        next.together = known.together;
        next
    }

    /// Writes down what is open, for the next time FerrisPass runs. An answer
    /// closes it only once the file has it.
    pub(super) fn note_what_is_open(&mut self, target: &Path, session: SyncSession) {
        let asked = self.decisions.asked_about(session.vault, true);
        let open = asked.map(|asked| asked.known_next().in_writing());
        let open = open.unwrap_or_default();
        self.with_sync_binding_mut_for_session(target, session, |binding| {
            binding.config.last_exchange.in_question = open;
            // Best effort: without it more is settled by its time.
            let _ = crate::sync::config::note_what_is_open(&binding.config);
        });
    }

    /// The same for its file. When both were last the same nobody can say:
    /// another program has written it.
    pub(super) fn known_about_the_file(&self, vault: VaultSessionId) -> Known {
        let asked = self.decisions.asked_about(vault, false);
        asked.map(Asked::known_next).unwrap_or_default()
    }

    /// Whether the cloud has to wait: somebody is asked about the file, or the
    /// answers are not in the file yet. The save after that pushes, and meets
    /// what is in the cloud once more.
    pub(super) fn decides_before_the_cloud(&self, vault: VaultSessionId) -> bool {
        let is_held = self.decisions.held.contains_key(&vault);
        is_held && self.decisions.waits_for(vault, true).is_none()
    }

    /// The copy in the cloud somebody is asked about.
    pub(super) fn revision_in_question(&self, target: &Path) -> Option<&str> {
        let vault = self.vault_session_id_for(target)?;
        match &*self.decisions.waits_for(vault, true)?.theirs {
            Theirs::Cloud { revision, .. } => Some(revision),
            Theirs::File(_) => None,
        }
    }

    /// The copy somebody is asked about is still the one there. If a sync has
    /// failed since, that is over, and the question is what is left.
    pub(super) fn waits_for_answers(
        &mut self,
        target: &Path,
        session: SyncSession,
        cx: &mut Context<Self>,
    ) {
        let has_failed = matches!(self.sync_status_for(target), Some(SyncStatus::Failed(_)));
        if has_failed && self.revision_in_question(target).is_some() {
            self.apply_sync_status_for_session(target, session, SyncStatus::Waiting, cx);
        }
    }

    fn sync_binding_for(&self, target: &Path) -> Option<&SyncBinding> {
        if self.is_active_vault(target) {
            return self.sync.as_ref();
        }
        self.parked.get(target)?.sync.as_ref()
    }

    /// Holds what a sync has to ask. The merge can't be made at all if this
    /// is an error, and nobody is asked for nothing then.
    pub(super) fn ask_about_the_cloud(
        &mut self,
        target: &Path,
        session: SyncSession,
        (theirs, revision): (Database, String),
        report: ConflictReport,
        known: Known,
        cx: &mut Context<Self>,
    ) {
        let document = self.document_for_session(target, session.vault);
        let binding = self.sync_binding_for(target);
        let Some((document, binding)) = document.zip(binding) else {
            return;
        };
        if can_be_merged(document.database(), &theirs).is_err() {
            let status = SyncStatus::Failed(SyncFailure::CannotMerge.into());
            self.nobody_asks(session.vault, true, cx);
            self.apply_sync_status_for_session(target, session, status, cx);
            return;
        }
        let asked = Asked::new(report, known, document.generation());
        let theirs = Theirs::Cloud {
            database: Box::new(theirs),
            revision,
            place: binding.config.place(),
            session,
        };
        self.apply_sync_status_for_session(target, session, SyncStatus::Waiting, cx);
        self.hold(session.vault, Rc::new(theirs), asked, cx);
    }

    /// Holds what a save has to ask that found its file changed. It has ended
    /// by now, and the changes are in the vault and nowhere else.
    pub(super) fn ask_about_the_file(
        &mut self,
        vault: VaultSessionId,
        file: ChangedFile,
        (report, known, generation): (ConflictReport, Known, u64),
        cx: &mut Context<Self>,
    ) {
        let asked = Asked::new(report, known, generation);
        self.hold(vault, Rc::new(Theirs::File(Box::new(file))), asked, cx);
    }

    /// In place of what was asked about this vault before. If everything that
    /// is still asked has its answer already, that was the last question.
    ///
    /// Nothing is taken over from questions about the other copy, also if both
    /// hold the same. Those come back after these, with what was answered. And
    /// whoever wanted to edit an entry has been interrupted: the editor would
    /// open in the middle of the new question.
    fn hold(
        &mut self,
        vault: VaultSessionId,
        theirs: Rc<Theirs>,
        mut asked: Asked,
        cx: &mut Context<Self>,
    ) {
        let (mut stamp, mut wish) = (None, None);
        self.decisions.ready.remove(&vault);
        let is_cloud = theirs.is_cloud();
        if let Some(before) = self.decisions.still_known.remove(&(vault, is_cloud)) {
            asked.follow(&before, false);
        }
        let mut before = self.decisions.held.remove(&vault);
        if let Some(other) = before.take_if(|it| it.theirs.is_cloud() != is_cloud) {
            match other.way {
                Way::Asking => {
                    let place = (vault, !is_cloud);
                    self.decisions.still_known.insert(place, other.asked);
                }
                Way::InTheVault(_) if is_cloud => {}
                Way::InTheVault(state) => {
                    self.decisions.cloud_is_answered.insert(vault, state);
                }
            }
        }
        if let Some(before) = before {
            asked.follow(&before.asked, before.way != Way::Asking);
            let is_like = before.way == Way::Asking && asked.is_like(&before.asked);
            stamp = is_like.then_some(before.stamp);
            // Not if nobody is asked about it any more, and nobody here has
            // decided it.
            wish = before.wish.filter(|(thing, _)| {
                let is_decided = before.asked.answers.of(thing).is_some();
                let was_open = before.way == Way::Asking && before.asked.is_about(thing);
                asked.is_about(thing) || is_decided || !was_open
            });
        }
        if stamp.is_none() {
            cx.notify();
        }
        let is_answered = asked.open() == 0;
        let session = match &*theirs {
            Theirs::Cloud { session, .. } => Some(*session),
            Theirs::File(_) => None,
        };
        let held = Held {
            theirs,
            asked,
            way: Way::Asking,
            stamp: stamp.unwrap_or_else(|| self.decisions.next_stamp()),
            wish,
        };
        self.decisions.held.insert(vault, held);
        if let Some((target, session)) = self.path_for_vault_session(vault).zip(session) {
            self.note_what_is_open(&target, session);
        }
        if is_answered {
            self.save_the_answers(vault, cx);
        }
    }

    /// What was asked about the copy in the cloud, or about the file, has gone
    /// without an answer: both have the same, or something lies there that
    /// can't be opened or merged. What somebody wanted to do goes with it.
    pub(super) fn nobody_asks(
        &mut self,
        vault: VaultSessionId,
        about_the_cloud: bool,
        cx: &mut Context<Self>,
    ) {
        self.decisions.still_known.remove(&(vault, about_the_cloud));
        if self.decisions.waits_for(vault, about_the_cloud).is_some() {
            self.decisions.held.remove(&vault);
            cx.notify();
        }
    }

    /// The same because a merge settles it, which is on its way into the file.
    pub(super) fn a_merge_settles_it(
        &mut self,
        vault: VaultSessionId,
        about_the_cloud: bool,
        cx: &mut Context<Self>,
    ) {
        if self.decisions.waits_for(vault, about_the_cloud).is_none() {
            return;
        }
        if let Some(held) = self.decisions.held.remove(&vault) {
            let place = (vault, about_the_cloud);
            self.decisions.still_known.insert(place, held.asked);
            cx.notify();
        }
    }

    /// The vault has that merge now, and with it whatever has settled them.
    pub(super) fn the_merge_is_in_the_vault(
        &mut self,
        vault: VaultSessionId,
        about_the_cloud: bool,
    ) {
        self.decisions.still_known.remove(&(vault, about_the_cloud));
    }

    /// The vault has no copy in the cloud any more, so nothing of that one may
    /// stay in memory. Answers the vault has already are part of it.
    pub(super) fn forget_the_cloud(&mut self, vault: VaultSessionId) {
        let held = self.decisions.held.get(&vault);
        if held.is_some_and(|held| held.theirs.is_cloud()) {
            self.decisions.held.remove(&vault);
        }
        self.decisions.still_known.remove(&(vault, true));
        self.decisions.cloud_is_answered.remove(&vault);
    }

    /// Whatever the file of this vault has now, it has for good. Returns
    /// whether the answers have got there with it.
    pub(super) fn answers_are_saved(&mut self, vault: VaultSessionId) -> bool {
        let Some(target) = self.path_for_vault_session(vault) else {
            return false;
        };
        let document = self.document_for_session(&target, vault);
        let state = document.map(VaultDocument::state_in_file);
        let theirs = state.and_then(|state| self.decisions.is_in_the_file(vault, state));
        // Only answers close what the settings name. After a start those can be
        // questions that nobody has looked at yet.
        let was_answered = state.is_some_and(|state| self.decisions.has_the_cloud(vault, state));
        let session = match theirs.as_deref() {
            Some(Theirs::Cloud { session, .. }) => Some(*session),
            _ if was_answered => self.sync_session_for(&target),
            _ => None,
        };
        if let Some(session) = session {
            self.note_what_is_open(&target, session);
        }
        theirs.is_some()
    }
}

#[cfg(test)]
pub(crate) mod made_up;
#[cfg(test)]
mod tests;
