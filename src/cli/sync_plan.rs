//! What `sync now` asks about, and what it settles when nobody is there.
//!
//! A script that synced before must not stop because more is asked about than
//! before. So a question with an answer that was given without a word up to
//! 0.9 gets the same one, and the plan and the result say so: the entry, the
//! fields, the side and what becomes of the other one. `--ask-all` puts these
//! questions among the conflicts.

use std::collections::HashSet;

use serde_json::{Value, json};

use crate::keepass::merge::{
    Answers, ConflictReport, FieldDiff, Question, Reason, Resolutions, Side, Thing,
};

/// One sync, sorted into what needs an answer and what does not.
pub(super) struct Plan<'r> {
    report: &'r ConflictReport,
    settled: Vec<(&'r Question, Side)>,
    /// Deletions that are asked about, with `--ask-all`.
    deleted: Vec<&'r Question>,
}

/// The answer to a question that has one: the later side where both times are
/// known, and the side that still has what the other one has deleted.
fn answer(question: &Question) -> Option<Side> {
    if question.deleted.is_some() {
        return question.who_has_it();
    }
    let has_times = question
        .content
        .is_some_and(|why| why.reason == Reason::BothChanged);
    let is_an_entry = matches!(question.thing, Thing::Entry(_));
    if has_times && is_an_entry && question.place.is_none() {
        question.later()
    } else {
        None
    }
}

fn side(side: Side) -> &'static str {
    match side {
        Side::Local => "local",
        Side::Remote => "remote",
    }
}

fn names(fields: &[FieldDiff]) -> Vec<String> {
    let fields = fields.iter().filter(|field| field.differs);
    fields
        .map(|field| field.label.in_english().into_owned())
        .collect()
}

impl<'r> Plan<'r> {
    pub(super) fn of(report: &'r ConflictReport, ask_all: bool) -> Self {
        let questions = report.questions();
        let (settled, deleted) = if ask_all {
            let deleted = questions.iter().filter(|it| it.deleted.is_some());
            (Vec::new(), deleted.collect())
        } else {
            let settled = questions.iter();
            let settled = settled.filter_map(|question| Some((question, answer(question)?)));
            (settled.collect(), Vec::new())
        };
        Self {
            report,
            settled,
            deleted,
        }
    }

    /// Anything that changes both copies, whoever decides it.
    pub(super) fn has_questions(&self) -> bool {
        !self.report.questions().is_empty()
    }

    /// Whether the plan needs input.
    pub(super) fn is_undecided(&self) -> bool {
        self.settled.len() < self.report.questions().len()
    }

    fn is_settled(&self, id: &str) -> bool {
        let mut settled = self.settled.iter();
        settled.any(|(question, _)| match &question.thing {
            Thing::Entry(settled) | Thing::Folder(settled) => settled.to_string() == id,
            Thing::Setting(_) => false,
        })
    }

    pub(super) fn conflicts(&self) -> Vec<Value> {
        let conflicts = self.report.conflicts.iter();
        let mut listed: Vec<Value> = conflicts
            .filter(|conflict| !self.is_settled(&conflict.id))
            .map(|conflict| json!({"entry_id":conflict.id,"fields":names(&conflict.fields)}))
            .collect();
        listed.extend(self.deleted.iter().filter_map(|question| {
            let (Thing::Entry(id), Some(deletion)) = (&question.thing, question.deleted) else {
                return None;
            };
            Some(json!({
                "entry_id":id.to_string(),
                "fields":[],
                "deleted":side(deletion.on),
            }))
        }));
        listed
    }

    pub(super) fn group_conflicts(&self) -> Vec<Value> {
        let conflicts = self.report.group_conflicts.iter();
        let mut listed: Vec<Value> = conflicts
            .map(|conflict| {
                json!({
                    "group_id":conflict.id,
                    "name":conflict.name,
                    "path":conflict.path,
                    "fields":names(&conflict.fields),
                })
            })
            .collect();
        listed.extend(self.deleted.iter().filter_map(|question| {
            let (Thing::Folder(id), Some(deletion)) = (&question.thing, question.deleted) else {
                return None;
            };
            Some(json!({
                "group_id":id.to_string(),
                "name":question.name,
                "path":question.folders,
                "fields":[],
                "deleted":side(deletion.on),
            }))
        }));
        listed
    }

    pub(super) fn metadata_conflict(&self) -> Option<Value> {
        let conflict = self.report.metadata_conflict.as_ref();
        conflict.map(|conflict| json!({"fields":names(&conflict.fields)}))
    }

    /// What is taken without an answer, so that a script can say it.
    pub(super) fn settled(&self) -> Vec<Value> {
        let settled = self.settled.iter();
        settled
            .map(|(question, kept)| {
                let (kind, id) = match &question.thing {
                    Thing::Entry(id) => ("entry_id", id.to_string()),
                    Thing::Folder(id) => ("group_id", id.to_string()),
                    Thing::Setting(_) => ("setting", String::new()),
                };
                let conflicts = &self.report.conflicts;
                let conflict = conflicts.iter().find(|conflict| conflict.id == id);
                let reason = question.deleted.map_or(
                    "changed in both copies, the later one is taken",
                    |deletion| match (deletion.on, deletion.is_moved && !deletion.is_changed) {
                        (Side::Local, false) => "changed remotely, deleted locally",
                        (Side::Local, true) => "moved remotely, deleted locally",
                        (Side::Remote, false) => "changed locally, deleted remotely",
                        (Side::Remote, true) => "moved locally, deleted remotely",
                    },
                );
                let other = match kept {
                    Side::Local => question.other_stays.there,
                    Side::Remote => question.other_stays.here,
                };
                json!({
                    kind:id,
                    "fields":conflict.map(|it| names(&it.fields)).unwrap_or_default(),
                    "keep":side(*kept),
                    "reason":reason,
                    "other_in_history":question.deleted.is_none() && other,
                })
            })
            .collect()
    }

    pub(super) fn expected_entries(&self) -> HashSet<String> {
        let conflicts = self.report.conflicts.iter().map(|it| it.id.clone());
        let conflicts = conflicts.filter(|id| !self.is_settled(id));
        let deleted = self.deleted.iter().filter_map(|it| match &it.thing {
            Thing::Entry(id) => Some(id.to_string()),
            _ => None,
        });
        conflicts.chain(deleted).collect()
    }

    pub(super) fn expected_groups(&self) -> HashSet<String> {
        let conflicts = self.report.group_conflicts.iter().map(|it| it.id.clone());
        let deleted = self.deleted.iter().filter_map(|it| match &it.thing {
            Thing::Folder(id) => Some(id.to_string()),
            _ => None,
        });
        conflicts.chain(deleted).collect()
    }

    /// The input together with what is settled. An answer that is missing in
    /// both stays missing, and the merge refuses. Only the input is what
    /// somebody has decided, and the vault keeps that apart.
    pub(super) fn answers(&self, input: &Resolutions) -> Answers {
        let mut answers = Answers::default();
        for question in self.report.questions() {
            let settled = self
                .settled
                .iter()
                .find(|(it, _)| it.thing == question.thing);
            let given = match &question.thing {
                Thing::Entry(id) => input.entries.get(&id.to_string()).copied(),
                Thing::Folder(id) => input.groups.get(&id.to_string()).copied(),
                Thing::Setting(_) => input.metadata,
            };
            if let Some((_, side)) = settled {
                answers.settle(question.thing.clone(), *side);
            } else if let Some(side) = given {
                answers.give(question.thing.clone(), side);
            }
        }
        answers
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keepass::merge::{Known, apply, compare, diff};
    use chrono::{NaiveDateTime, TimeDelta};
    use keepass::db::{Database, EntryId, Times, fields};

    fn at(minute: i64) -> NaiveDateTime {
        static START: std::sync::OnceLock<NaiveDateTime> = std::sync::OnceLock::new();
        *START.get_or_init(|| Times::now() - TimeDelta::days(3)) + TimeDelta::minutes(minute)
    }

    fn vault() -> (Database, EntryId) {
        let mut db = Database::new();
        let mut root = db.root_mut();
        let mut entry = root.add_entry();
        entry.set_unprotected(fields::TITLE, "Bank");
        entry.set_protected(fields::PASSWORD, "first");
        entry.times.last_modification = Some(at(0));
        entry.times.location_changed = Some(at(0));
        let id = entry.id();
        (db, id)
    }

    fn with(base: &Database, id: EntryId, minute: i64, password: &str) -> Database {
        let mut db = base.clone();
        let mut entry = db.entry_mut(id).expect("the entry");
        crate::keepass::archive(&mut entry);
        entry.set_protected(fields::PASSWORD, password);
        entry.times.last_modification = Some(at(minute));
        db
    }

    fn password(db: &Database, id: EntryId) -> Option<String> {
        let entry = db.entry(id)?;
        entry.get(fields::PASSWORD).map(str::to_string)
    }

    fn says_that_somebody_decided(db: &Database, id: EntryId) -> bool {
        let entry = db.entry(id).expect("the entry");
        let mut keys = entry.custom_data.keys();
        keys.any(|key| key.starts_with("FerrisPass.Answer."))
    }

    /// This went through without a question up to 0.9. It still does, and now
    /// it says what it has done.
    #[test]
    fn a_script_that_worked_goes_on_working_and_hears_what_was_settled() {
        let (base, id) = vault();
        let (ours, theirs) = (with(&base, id, 5, "ours"), with(&base, id, 6, "theirs"));
        let report = diff(&ours, &theirs);
        let plan = Plan::of(&report, false);
        assert!(!plan.is_undecided());
        assert!(plan.conflicts().is_empty());
        assert!(plan.expected_entries().is_empty());
        assert_eq!(
            plan.settled(),
            [json!({
                "entry_id":id.uuid().to_string(),
                "fields":["Password"],
                "keep":"remote",
                "reason":"changed in both copies, the later one is taken",
                "other_in_history":true,
            })]
        );
        let answers = plan.answers(&Resolutions::default());
        let merged = apply(&ours, &theirs, &answers, &report).expect("the merge");
        assert_eq!(password(&merged, id).as_deref(), Some("theirs"));
        assert!(!says_that_somebody_decided(&merged, id));

        let mut gone = base.clone();
        gone.entry_mut(id).expect("it").remove();
        gone.deleted_objects.insert(id.uuid(), Some(at(4)));
        let report = diff(&ours, &gone);
        let plan = Plan::of(&report, false);
        assert!(!plan.is_undecided() && plan.has_questions());
        assert_eq!(plan.settled()[0]["keep"], "local");
        assert_eq!(plan.settled()[0]["other_in_history"], false);
        let answers = plan.answers(&Resolutions::default());
        let merged = apply(&ours, &gone, &answers, &report).expect("the merge");
        assert_eq!(password(&merged, id).as_deref(), Some("ours"));
        assert!(!says_that_somebody_decided(&merged, id));
    }

    /// The vault keeps no earlier version, so the one that is not taken is gone
    /// although the entry lies in the trash. The result says so.
    #[test]
    fn a_password_that_is_gone_in_the_trash_is_listed() {
        let (mut base, id) = vault();
        base.meta.history_max_items = Some(0);
        let bin = base.root_mut().add_group().id();
        base.meta.recyclebin_enabled = Some(true);
        base.meta.recyclebin_uuid = Some(bin.uuid());
        let mut ours = with(&base, id, 5, "ours");
        let mut theirs = with(&base, id, 6, "theirs");
        for db in [&mut ours, &mut theirs] {
            let mut entry = db.entry_mut(id).expect("the entry");
            entry.history = None;
            entry.move_to(bin).expect("the trash");
            entry.times.location_changed = Some(at(7));
        }
        let report = diff(&ours, &theirs);
        let plan = Plan::of(&report, false);
        assert!(!plan.is_undecided());
        let settled = plan.settled();
        assert_eq!(settled.len(), 1);
        assert_eq!(settled[0]["entry_id"], id.uuid().to_string());
        assert_eq!(settled[0]["fields"], json!(["Password"]));
        assert_eq!(settled[0]["other_in_history"], false);
    }

    /// It has the same in it as when both copies were last the same, and lies
    /// somewhere else.
    #[test]
    fn a_moved_entry_is_not_called_changed() {
        let (mut base, id) = vault();
        let folder = base.root_mut().add_group().id();
        let mut moved = base.clone();
        let mut entry = moved.entry_mut(id).expect("the entry");
        entry.move_to(folder).expect("a folder");
        entry.times.location_changed = Some(at(65));
        let mut gone = base;
        gone.entry_mut(id).expect("it").remove();
        gone.deleted_objects.insert(id.uuid(), Some(at(64)));
        for (ours, theirs, reason) in [
            (&moved, &gone, "moved locally, deleted remotely"),
            (&gone, &moved, "moved remotely, deleted locally"),
        ] {
            let mut known = Known::default();
            known.together = Some(at(60));
            let report = compare(ours, theirs, &known);
            let settled = Plan::of(&report, false).settled();
            assert_eq!(settled.len(), 1);
            assert_eq!(settled[0]["reason"], reason);
        }
    }

    #[test]
    fn a_script_can_ask_for_all_of_it() {
        let (base, id) = vault();
        let (ours, theirs) = (with(&base, id, 5, "ours"), with(&base, id, 6, "theirs"));
        let report = diff(&ours, &theirs);
        let plan = Plan::of(&report, true);
        assert!(plan.is_undecided());
        assert_eq!(plan.conflicts().len(), 1);
        assert!(plan.settled().is_empty());
        let nothing = plan.answers(&Resolutions::default());
        assert!(apply(&ours, &theirs, &nothing, &report).is_err());
        let id = plan.expected_entries().into_iter().next().expect("one");
        let input = Resolutions::for_entries([(id, Side::Local)].into());
        let merged = apply(&ours, &theirs, &plan.answers(&input), &report);
        let id = ours.iter_all_entries().next().expect("one").id();
        let merged = merged.expect("the merge");
        assert_eq!(password(&merged, id).as_deref(), Some("ours"));
        assert!(says_that_somebody_decided(&merged, id));
    }

    /// What no time can rank needed an answer before, and still does.
    #[test]
    fn a_tie_still_needs_an_answer() {
        let (base, id) = vault();
        let (ours, theirs) = (with(&base, id, 5, "ours"), with(&base, id, 5, "theirs"));
        let report = diff(&ours, &theirs);
        let plan = Plan::of(&report, false);
        assert!(plan.is_undecided());
        assert_eq!(plan.conflicts().len(), 1);
        assert!(plan.settled().is_empty());
    }
}
