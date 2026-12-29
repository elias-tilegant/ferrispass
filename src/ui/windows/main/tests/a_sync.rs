//! A sync brings what others have saved while somebody searches. Most often that is
//! right after an unlock.

use super::*;

const OLD: &str = "https://old.example.com/";
const OTHER: &str = "https://other.example.com/";
const NEW: &str = "https://new.example.com/";

fn add(database: &mut Database, title: &str) {
    let mut top = database.root_mut();
    new(title)
        .login("theirs", "pw-theirs")
        .url(NEW)
        .add(&mut top);
}

/// What is typed, the keyboard and the entry on the page stay, whatever row that one
/// is in now. The keys mean that entry and never the better match over it.
#[gpui::test]
fn a_sync_leaves_the_search_and_the_entry(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            new("Jira archive").login("mine", "pw-1").url(OLD).add(root);
            new("Jira backup")
                .login("mine", "pw-2")
                .url(OTHER)
                .add(root);
        }),
    );
    app.lock_screen_is_gone(cx);
    for (picks, title, value, url) in [
        (false, "Jira archive", "pw-1", OLD),
        (true, "Jira backup", "pw-2", OTHER),
    ] {
        app.search_for(cx, "jir");
        let entry = app.id(cx, title);
        // What the first sync has brought stands over it.
        for _ in 0..3 {
            if picks && app.shown(cx).as_ref() != Some(&entry) {
                app.keys(cx, "down");
            }
        }
        assert_eq!(app.shown(cx).as_ref(), Some(&entry));
        let has_the_keyboard = |cx: &mut TestAppContext| {
            app.with(cx, |view, window, cx| view.search_has_focus(window, cx))
        };
        let was_there = has_the_keyboard(cx);
        app.the_sync_does(cx, |database| {
            add(database, if picks { "Jir" } else { "Jira" });
            add(database, "Something else");
        });
        assert!(app.searches_still(cx), "{title}");
        assert_eq!(has_the_keyboard(cx), was_there, "{title}");
        assert_eq!(app.shown(cx).as_ref(), Some(&entry), "{title}");
        // It has been on the page all the time, so the keys act at once.
        app.keys(cx, "cmd-shift-c");
        assert!(app.copied().as_deref() == Some(value), "{title}");
        app.keys(cx, "enter");
        assert_eq!(cx.opened_url().as_deref(), Some(url), "{title}");
    }
}

/// Nothing was found, and a sync brings an exact match. Nobody has chosen it, so no
/// key does anything with it, however long it has been there.
#[gpui::test]
fn a_match_that_a_sync_brings_is_not_chosen(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            new("Jira archive").login("mine", "pw-1").url(OLD).add(root);
        }),
    );
    app.lock_screen_is_gone(cx);
    app.search_for(cx, "wiki");
    app.the_sync_does(cx, |database| add(database, "Wiki"));
    for pause in [0, 1] {
        app.wait(cx, Duration::from_secs(pause));
        assert_eq!(app.shown(cx), None, "{pause}");
        app.keys(cx, "cmd-shift-c cmd-c enter");
        assert_eq!(cx.opened_url(), None, "{pause}");
        assert_eq!(app.copied(), None, "{pause}");
        assert!(app.searches_still(cx), "{pause}");
    }
}

/// A sync takes the entry away that somebody is about to use, and the next match
/// moves up. No key means that one before somebody can have seen it.
#[gpui::test]
fn what_a_sync_puts_in_the_place_of_an_entry_waits(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            new("Jira archive").login("mine", "pw-1").url(OLD).add(root);
            new("Jira backup")
                .login("mine", "pw-2")
                .url(OTHER)
                .add(root);
        }),
    );
    app.lock_screen_is_gone(cx);
    app.search_for(cx, "jir");
    let (archive, backup) = (app.id(cx, "Jira archive"), app.id(cx, "Jira backup"));
    assert_eq!(app.shown(cx).as_ref(), Some(&archive));
    app.the_sync_does(cx, |database| {
        let mut all = database.iter_all_entries();
        let entry = all.find(|entry| entry.get(fields::TITLE) == Some("Jira archive"));
        let entry = entry.expect("the entry").id();
        drop(all);
        database.entry_mut(entry).expect("the entry").remove();
    });
    assert_eq!(app.shown(cx).as_ref(), Some(&backup));
    app.keys(cx, "cmd-shift-c cmd-c enter");
    assert_eq!(cx.opened_url(), None);
    assert_eq!(app.copied(), None);
    app.wait(cx, Duration::from_secs(1));
    app.keys(cx, "cmd-shift-c");
    assert!(app.copied().as_deref() == Some("pw-2"));
    app.keys(cx, "enter");
    assert_eq!(cx.opened_url().as_deref(), Some(OTHER));
    assert!(app.searches_still(cx));
}
