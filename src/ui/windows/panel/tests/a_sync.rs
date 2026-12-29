//! A sync brings what others have saved while somebody uses the panel. Most often
//! that is right after an unlock, when they are in a hurry.

use super::*;

const OLD: &str = "https://old.example.com/";
const NEW: &str = "https://new.example.com/";

impl Harness {
    /// The vault that is open has something else in it, as a merge leaves it.
    pub(super) fn sync_brings(&self, cx: &mut TestAppContext, change: impl FnOnce(&mut Database)) {
        self.state.update(cx, |state, cx| {
            state.document_for_test().synced_for_test(change);
            cx.notify();
        });
        cx.run_until_parked();
    }
}

fn add(database: &mut Database, title: &str, url: &str) {
    let mut top = database.root_mut();
    let mut entry = top.add_entry();
    entry.set_unprotected(fields::TITLE, title);
    entry.set_unprotected(fields::USERNAME, "theirs");
    entry.set_unprotected(fields::URL, url);
    entry.set_protected(fields::PASSWORD, "sp-theirs");
}

pub(super) fn remove(database: &mut Database, title: &str) {
    let mut all = database.iter_all_entries();
    let entry = all.find(|entry| entry.get(fields::TITLE) == Some(title));
    let entry = entry.expect("the entry").id();
    drop(all);
    database.entry_mut(entry).expect("the entry").remove();
}

/// What is typed, the keyboard and the selected entry stay, whatever row that one
/// is in now. A copy that comes too soon for anybody to have seen the new list
/// copies nothing, and the next one that entry.
#[gpui::test]
fn a_sync_leaves_the_search_and_the_entry(cx: &mut TestAppContext) {
    let entries = [
        entry("Jira archive").password("sp-first").url(OLD),
        entry("Jira backup").password("sp-second").url(OLD),
    ];
    let app = open_app(cx, &entries);
    let panel = app.open_panel(cx);
    type_into(cx, panel, "jir");
    look(cx, panel);
    for (picks, title, value) in [
        (false, "Jira archive", "sp-first"),
        (true, "Jira backup", "sp-second"),
    ] {
        if picks {
            keys(cx, panel, "down");
        }
        look(cx, panel);
        let at = |cx: &mut TestAppContext| app.vm(cx).read_with(cx, |vm, _| vm.selection().index());
        let row = at(cx);
        app.sync_brings(cx, |database| {
            // Both are better matches, being shorter.
            add(database, if picks { "Jir" } else { "Jira" }, NEW);
            add(database, "Something else", NEW);
        });
        assert!(panel_is_open(cx) && presses::in_the_search(cx, panel));
        assert_eq!(app.query(cx), "jir");
        assert_eq!(app.selected_title(cx).as_deref(), Some(title));
        assert_ne!(at(cx), row, "{title} is in another row");
        let copied = app.copied();
        keys_at_once(cx, panel, "enter cmd-shift-c cmd-c");
        assert_eq!(cx.opened_url(), None, "{title}");
        assert!(app.copied() == copied, "{title}");
        keys(cx, panel, "cmd-shift-c");
        assert!(app.copied().1.as_deref() == Some(value), "{title}");
    }
    // And what somebody types goes on from there.
    type_into(cx, panel, "a back");
    assert_eq!(app.query(cx), "jira back");
    assert_eq!(app.selected_title(cx).as_deref(), Some("Jira backup"));
}

/// An exact match takes Return at once, but only if it was there when somebody typed
/// it. One that a sync has put under Return a moment ago waits as every row does.
#[gpui::test]
fn what_a_sync_puts_under_return_waits(cx: &mut TestAppContext) {
    let entries = [entry("Jira archive").user("mine").password("pw").url(OLD)];
    let app = open_app(cx, &entries);
    for (words, others) in [
        // Nothing was found so far.
        ("wiki", "Wiki"),
        // The one that was selected is gone.
        ("jira", "Jira"),
    ] {
        let panel = app.open_panel(cx);
        type_into(cx, panel, words);
        look(cx, panel);
        app.sync_brings(cx, |database| {
            add(database, others, NEW);
            if words == "jira" {
                remove(database, "Jira archive");
            }
        });
        assert_eq!(app.selected_title(cx).as_deref(), Some(others));
        let (copied, opened) = (app.copied(), cx.opened_url());
        keys_at_once(cx, panel, "enter");
        assert_eq!(cx.opened_url(), opened, "{words}");
        assert!(panel_is_open(cx), "{words}");
        keys_at_once(cx, panel, "cmd-shift-c cmd-c");
        assert!(app.copied() == copied, "{words}");
        keys(cx, panel, "cmd-c");
        assert_eq!(app.copied().1.as_deref(), Some("theirs"), "{words}");
        keys(cx, panel, "enter");
        assert_eq!(cx.opened_url().as_deref(), Some(NEW), "{words}");
        cx.update(|cx| cx.open_url(OLD));
        app.vm(cx).update(cx, |vm, _| vm.forget());
        // Whoever types it now has it at once, as before.
        let panel = app.open_panel(cx);
        type_into(cx, panel, words);
        keys_at_once(cx, panel, "enter");
        assert_eq!(cx.opened_url().as_deref(), Some(NEW), "{words}");
        cx.update(|cx| cx.open_url(OLD));
        app.vm(cx).update(cx, |vm, _| vm.forget());
    }
}
