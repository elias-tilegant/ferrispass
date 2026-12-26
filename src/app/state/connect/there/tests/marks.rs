//! Whose decision a mark in the file there is.

use super::*;

fn mark(db: &mut Database, title: &str) {
    let id = entry_called(db, title);
    let mut entry = db.entry_mut(id).unwrap();
    entry.quality_check = Some(false);
    entry.times.last_modification = Some(keepass::db::Times::now());
}

impl Bench {
    /// The entries whose notices are hidden.
    fn hidden(&self, cx: &mut TestAppContext) -> Vec<String> {
        self.state.update(cx, |state, _| {
            let count = state.document_for_test().held_entries().len();
            let health = state.vault_health().expect("a vault is open");
            let hidden = (0..count).filter(|at| health.is_hidden(*at));
            let mut hidden: Vec<_> = hidden
                .map(|at| health.entry(at).title.to_string())
                .collect();
            hidden.sort();
            hidden
        })
    }
}

/// The file there is shared, and somebody has hidden a notice for themselves. For
/// the owner of this vault only their own mark counts.
#[gpui::test]
fn a_mark_from_a_shared_file_is_not_the_owners(cx: &mut TestAppContext) {
    at_home!("a_mark_from_a_shared_file_is_not_the_owners");
    for is_shared in [true, false] {
        let old = vault_with(3);
        let (mut mine, mut theirs) = (old.clone(), old);
        mark(&mut mine, "Entry 00");
        mark(&mut theirs, "Entry 01");
        let app = bench(SyncProvider::SharePoint, &mine, &theirs, HERE, cx);
        assert_eq!(app.hidden(cx), ["Entry 00"]);
        app.there.others.set(is_shared);
        let same = app.finds_the_same(cx);
        app.tie(same, cx);
        cx.run_until_parked();
        assert_eq!(app.first_sync(cx), FirstSync::Worked);
        let expected: &[&str] = match is_shared {
            true => &["Entry 00"],
            false => &["Entry 00", "Entry 01"],
        };
        assert_eq!(app.hidden(cx), expected);
        config::delete(&app.vault()).unwrap();
    }
}
