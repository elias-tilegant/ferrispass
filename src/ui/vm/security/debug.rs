//! What a log may say about the pages "Security" and "When someone leaves".
//!
//! Their texts name entries, users, folders and vaults, say which entries
//! share a password, and when somebody was there last. None of that belongs
//! in a log, and neither does a text that has a name in it only sometimes. So
//! `Debug` prints what kind of thing stands where, how many there are, and by
//! its id which entry it is about, as the rows of the window do.

use std::fmt::{Debug, Formatter, Result};

use super::{
    Beside, Check, Count, EndRow, First, Item, LockedVault, MainVerb, Notice, Overview, Row,
    SecurityVm, Step, StepVerb, UnsavedVault,
};
use crate::ui::vm::after_leave::{self, AfterLeaveVm, Day};

/// `Debug` for a type with these fields and no others.
macro_rules! prints {
    ($type:ty, $name:literal, $this:ident => { $($field:literal: $value:expr),* $(,)? }) => {
        impl Debug for $type {
            fn fmt(&self, formatter: &mut Formatter<'_>) -> Result {
                let $this = self;
                formatter
                    .debug_struct($name)
                    $(.field($field, &$value))*
                    .finish()
            }
        }
    };
}

prints!(SecurityVm, "SecurityVm", page => {
    "count": page.count,
    "items": page.items,
    "ends": page.ends,
    "beside": page.beside,
});
prints!(Row, "Row", row => {
    "key": row.key,
    "state": row.state,
    "role": row.role,
    "hidden": row.hidden,
});
prints!(Overview, "Overview", overview => {
    "first": overview.first,
    "unsaved": overview.unsaved,
    "locked": overview.locked.len(),
    "counts": overview.counts,
    "checks": overview.checks,
});
prints!(First, "First", first => { "key": first.key });
prints!(UnsavedVault, "UnsavedVault", vault => { "has_verb": vault.verb.is_some() });
prints!(LockedVault, "LockedVault", _vault => {});
prints!(Count, "Count", count => { "reason": count.reason, "number": count.number });
prints!(Notice, "Notice", notice => {
    "tone": notice.tone,
    "steps": notice.steps,
    "main": notice.main,
});
prints!(Step, "Step", step => { "number": step.number, "verbs": step.verbs });
prints!(StepVerb, "StepVerb", verb => { "action": verb.action });
prints!(MainVerb, "MainVerb", verb => { "action": verb.action });

impl Debug for Item {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> Result {
        match self {
            Self::Group(_) => formatter.write_str("Group"),
            Self::Entry(row) => row.fmt(formatter),
        }
    }
}

impl Debug for EndRow {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> Result {
        match self {
            Self::Hidden { .. } => formatter.write_str("Hidden"),
            Self::SomeoneLeaves { vault, .. } => write!(formatter, "SomeoneLeaves({vault:?})"),
        }
    }
}

impl Debug for Beside {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> Result {
        match self {
            Self::Overview(overview) => overview.fmt(formatter),
            Self::Entry {
                key,
                notice,
                hidden,
            } => formatter
                .debug_struct("Entry")
                .field("key", key)
                .field("notice", notice)
                .field("hidden", hidden)
                .finish(),
        }
    }
}

impl Debug for Check {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> Result {
        formatter.write_str(match self {
            Self::Fine { .. } => "Fine",
            Self::Hidden { .. } => "Hidden",
        })
    }
}

prints!(AfterLeaveVm, "AfterLeaveVm", page => {
    "vault": page.vault,
    "entries": page.entries,
    "groups": page.groups,
    "day": page.day,
    "steps": page.steps,
});
prints!(after_leave::Group, "Group", group => {
    "standing": group.standing,
    "rows": group.rows,
});
prints!(after_leave::Row, "Row", row => { "key": row.key, "role": row.role });
prints!(Day, "Day", day => { "is_chosen": day.chosen.is_some() });
prints!(after_leave::Step, "Step", step => {
    "number": step.number,
    "done": step.done,
    "progress": step.progress,
});
prints!(after_leave::Progress, "Progress", bar => { "new": bar.new, "all": bar.all });
