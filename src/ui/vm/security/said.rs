//! Everything the pages "Security" and "When someone leaves" say, for tests
//! that look into all of it. `Debug` does not print the texts, so nothing is
//! left out in here: a new field does not compile until it is named.

use gpui::SharedString;

use super::{
    Beside, Check, Count, EndRow, First, Item, LockedVault, MainVerb, Notice, Overview, Row,
    SecurityVm, Step, StepVerb, UnsavedVault, list::Unchecked,
};
use crate::ui::vm::after_leave::{self, AfterLeaveVm, Day};

pub(in crate::ui::vm) fn on_the_page(page: &SecurityVm) -> Vec<SharedString> {
    let SecurityVm {
        title,
        count: _,
        line,
        items,
        vaults: _,
        ends,
        beside,
    } = page;
    let mut all = vec![title.clone(), line.clone()];
    for item in items.iter() {
        match item {
            Item::Group(name) => all.push(name.clone()),
            Item::Entry(row) => {
                let Row {
                    key: _,
                    title,
                    second_line,
                    says,
                    state: _,
                    role: _,
                    folder,
                    names_folder: _,
                    vault,
                    shared: _,
                    names_vault: _,
                    hidden: _,
                    at: _,
                } = &**row;
                all.extend([title, says, vault].map(Clone::clone));
                all.extend(second_line.iter().chain(folder).cloned());
            }
        }
    }
    for end in ends {
        match end {
            EndRow::Hidden { text, verb } => all.extend([text.clone(), verb.clone()]),
            EndRow::SomeoneLeaves { vault: _, text } => all.push(text.clone()),
        }
    }
    match beside {
        Beside::Overview(overview) => add_overview(overview, &mut all),
        Beside::Entry {
            key: _,
            notice,
            hidden: _,
        } => all.extend(in_a_notice(notice)),
    }
    all
}

fn add_overview(overview: &Overview, all: &mut Vec<SharedString>) {
    let Overview {
        title,
        line,
        first,
        unsaved,
        locked,
        counts,
        checks,
        unchecked,
    } = overview;
    all.push(title.clone());
    all.extend(line.clone());
    if let Some(first) = first {
        let First {
            key: _,
            label,
            title,
            reason,
            verb,
        } = first;
        all.extend([label, title, reason, verb].map(Clone::clone));
    }
    for UnsavedVault { title, why, verb } in unsaved {
        all.extend([title, why].map(Clone::clone));
        all.extend(verb.clone());
    }
    for vault in locked {
        let LockedVault {
            path,
            title,
            why,
            verb,
        } = vault;
        all.push(path.display().to_string().into());
        all.extend([title, why, verb].map(Clone::clone));
    }
    for count in counts {
        let Count {
            reason: _,
            number: _,
            name,
            why,
        } = count;
        all.extend([name, why].map(Clone::clone));
    }
    for check in checks {
        match check {
            Check::Fine { title, why } => all.extend([title, why].map(Clone::clone)),
            Check::Hidden { title, why, verb } => {
                all.extend([title, why, verb].map(Clone::clone));
            }
        }
    }
    let Unchecked { title, why } = unchecked;
    all.extend([title, why].map(Clone::clone));
}

pub(in crate::ui::vm) fn in_a_notice(notice: &Notice) -> Vec<SharedString> {
    let Notice {
        tone: _,
        headline,
        why,
        also,
        steps,
        main,
    } = notice;
    let mut all = vec![headline.clone()];
    all.extend(why.iter().chain(also).cloned());
    for step in steps {
        let Step {
            number: _,
            title,
            why,
            verbs,
            spoken,
        } = step;
        all.extend([title, spoken].map(Clone::clone));
        all.extend(why.clone());
        all.extend(
            verbs
                .iter()
                .map(|StepVerb { word, action: _ }| word.clone()),
        );
    }
    let main = main.iter();
    all.extend(main.map(|MainVerb { word, action: _ }| word.clone()));
    all
}

pub(in crate::ui::vm) fn when_someone_leaves(page: &AfterLeaveVm) -> Vec<SharedString> {
    let AfterLeaveVm {
        vault: _,
        name,
        entries: _,
        line,
        back,
        groups,
        title,
        why,
        day,
        steps,
    } = page;
    let mut all = [name, line, back, title, why].map(Clone::clone).to_vec();
    for group in groups {
        let after_leave::Group {
            title,
            rows,
            standing: _,
        } = group;
        all.push(title.clone());
        for row in rows {
            let after_leave::Row {
                key: _,
                title,
                second_line,
                role: _,
                folder,
                names_folder: _,
            } = row;
            all.push(title.clone());
            all.extend(second_line.iter().chain(folder).cloned());
        }
    }
    let Day {
        label,
        chosen,
        text,
        kept,
        remove,
    } = day;
    all.extend([label, text, kept].map(Clone::clone));
    all.extend(chosen.map(|day| day.to_string().into()));
    all.extend(remove.clone());
    for step in steps {
        let after_leave::Step {
            number: _,
            done: _,
            title,
            why,
            verb,
            progress,
        } = step;
        all.extend([title, why].map(Clone::clone));
        all.extend(verb.iter().map(|(word, _)| word.clone()));
        let progress = progress.iter();
        all.extend(progress.map(|bar| {
            let after_leave::Progress {
                new: _,
                all: _,
                spoken,
            } = bar;
            spoken.clone()
        }));
    }
    all
}
