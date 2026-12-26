//! Questions that come from no comparison, for the tests of the page that
//! asks them. What becomes of real ones is tested with real files.

use super::*;

/// What there is to decide, as a test wants it.
#[derive(Clone)]
pub(crate) struct MadeUp {
    pub(crate) questions: Vec<Question>,
    pub(crate) answers: HashMap<Thing, Side>,
    pub(crate) again: HashMap<Thing, Both<bool>>,
    pub(crate) other: Other,
    pub(crate) then: Option<(Thing, Then)>,
    /// `Failed` comes from [`AppState::fail_save_for_test`].
    pub(crate) phase: Phase,
}

impl MadeUp {
    /// All of them are open, and the other copy is in iCloud Drive.
    pub(crate) fn new(questions: Vec<Question>) -> Self {
        Self {
            questions,
            answers: HashMap::new(),
            again: HashMap::new(),
            other: Other::Cloud(CloudPlace::ICloudDrive),
            then: None,
            phase: Phase::Asking,
        }
    }
}

/// Later than every state of a vault.
const LATER: u64 = u64::MAX;

impl AppState {
    /// Whether anything is known of a question that nothing shows now.
    pub(crate) fn is_a_question_still_known(&self) -> bool {
        !self.decisions.still_known.is_empty()
    }

    /// This is what there is to decide about `vault` now, with a stamp of its
    /// own. Without a question nobody asks any more.
    pub(crate) fn make_up(&mut self, vault: OpenVaultId, all: MadeUp) {
        let stamp = self.decisions.next_stamp();
        self.decisions.ready.remove(&vault.0);
        if all.questions.is_empty() {
            self.decisions.held.remove(&vault.0);
            return;
        }
        let target = self.path_for_vault_session(vault.0).expect("an open vault");
        let document = self.document_for_session(&target, vault.0);
        let generation = document.expect("its document").generation();
        let theirs = match all.other {
            Other::File => Theirs::File(Box::new(ChangedFile::made_up())),
            Other::Cloud(place) => Theirs::Cloud {
                database: Box::new(Database::new()),
                revision: "1".to_string(),
                place,
                session: SyncSession {
                    vault: vault.0,
                    binding: 0,
                },
            },
        };
        let report = ConflictReport {
            questions: all.questions,
            ..ConflictReport::default()
        };
        let mut asked = Asked::new(report, Known::default(), generation);
        for (thing, side) in all.answers {
            if asked.is_about(&thing) {
                asked.answers.give(thing, side);
            }
        }
        asked.again = all.again;
        let held = Held {
            theirs: Rc::new(theirs),
            asked,
            way: match all.phase {
                Phase::Asking => Way::Asking,
                Phase::Saving | Phase::Failed(_) => Way::InTheVault(LATER),
            },
            stamp,
            wish: all.then,
        };
        self.decisions.held.insert(vault.0, held);
    }

    /// What there is to decide now, for a test that changes something in it.
    pub(crate) fn made_up(&self, vault: OpenVaultId) -> Option<MadeUp> {
        let all = self.differences(vault)?;
        let questions = all.questions().to_vec();
        let answers = questions.iter().filter_map(|question| {
            let side = all.answer(&question.thing)?;
            Some((question.thing.clone(), side))
        });
        Some(MadeUp {
            answers: answers.collect(),
            again: all.held.asked.again.clone(),
            other: all.other(),
            then: all.then().map(|(thing, then)| (thing.clone(), then)),
            phase: all.phase(),
            questions,
        })
    }

    /// [`AppState::answer_difference`] for a model that has no window. The last
    /// answer is on its way to the file then, and gets there with
    /// [`AppState::made_up_is_saved`].
    pub(crate) fn answer_for_test(
        &mut self,
        vault: OpenVaultId,
        things: &[Thing],
        side: Side,
        stamp: u64,
    ) {
        let next = self.decisions.next_stamp();
        let Some(held) = self.asked(vault, stamp) else {
            return;
        };
        for thing in things {
            held.asked.give(thing.clone(), side);
        }
        held.stamp = next;
        if held.asked.open() == 0 {
            held.way = Way::InTheVault(LATER);
        }
    }

    /// The last question has gone by itself. An answer that waited is all there
    /// is, and it is on its way into the file.
    pub(crate) fn only_an_answer_is_saved(&mut self, vault: OpenVaultId) {
        let held = self.decisions.held.get_mut(&vault.0).expect("a question");
        let generation = held.asked.generation;
        held.asked = Asked::new(ConflictReport::default(), Known::default(), generation);
        held.way = Way::InTheVault(LATER);
    }

    /// The file has all answers now.
    pub(crate) fn made_up_is_saved(&mut self, vault: OpenVaultId) {
        assert!(self.decisions.is_in_the_file(vault.0, LATER).is_some());
    }
}
