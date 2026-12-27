//! The sidebar during a search and after it: which row is marked, that it is
//! in view, and where the window is when the search is over.

use gpui::Role;

use super::*;
use crate::ui::ds::components::main_window::heard;
use crate::ui::vm::main::Zone;

/// 120 folders with an entry in each, and 90 more entries in one of them, so
/// that neither the folders nor what is in that one have room in the window.
fn crowded() -> VaultDocument {
    vault(|root| {
        new("Mailbox").login("nora", "pw-mail").add(root);
        for at in 0..120 {
            folder(root, &format!("Folder {at:03}"), |group| {
                new(&format!("Entry{at:03}")).login("nora", "pw").add(group);
                for row in 0..if at == 60 { 90 } else { 0 } {
                    new(&format!("Row{row:03}")).login("nora", "pw").add(group);
                }
            });
        }
    })
}

fn opened(cx: &mut TestAppContext) -> App {
    let app = open(cx, crowded());
    app.lock_screen_is_gone(cx);
    app
}

impl App {
    /// Types into the search field, as somebody does.
    fn search_for(&self, cx: &mut TestAppContext, words: &str) {
        self.keys(cx, "cmd-f cmd-a");
        for letter in words.chars() {
            self.keys(cx, &letter.to_string());
        }
        let (typed, query) = self.view.read_with(cx, |view, cx| {
            let typed = view.search.read(cx).value().to_string();
            (typed, view.vm.query().to_string())
        });
        assert_eq!((typed.as_str(), query.as_str()), (words, words));
        self.wait(cx, TYPING_RESTS);
    }

    /// The name of the row that is marked in the part that scrolls, and
    /// whether all of it is in view.
    fn mark(&self, cx: &mut TestAppContext) -> Option<(String, bool)> {
        self.see(cx);
        self.view.read_with(cx, |view, cx| {
            let at = view.marked_in(Zone::Middle)?;
            let name = view.rows_of(Zone::Middle).nth(at)?.name.to_string();
            let pane = view.sidebar_pane.read(cx);
            let shows = pane.scroll_area();
            let in_view = pane
                .marked_at
                .get()
                .is_some_and(|row| shows.top() <= row.top() && row.bottom() <= shows.bottom());
            Some((name, in_view))
        })
    }

    #[track_caller]
    fn marks(&self, cx: &mut TestAppContext, folder: &str, why: &str) {
        assert_eq!(self.mark(cx), Some((folder.to_string(), true)), "{why}");
    }

    fn folders_are_at(&self, cx: &mut TestAppContext) -> Pixels {
        self.view
            .read_with(cx, |view, cx| view.sidebar_pane.read(cx).scrolled())
    }

    /// Turns the wheel over the folders, down with a positive number.
    fn folders_go_down(&self, cx: &mut TestAppContext, by: f32) {
        let places = self
            .view
            .read_with(cx, |view, cx| view.sidebar_pane.read(cx).scroll_area());
        self.see(cx).simulate_event(ScrollEvent {
            position: places.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-by))),
            ..ScrollEvent::default()
        });
        cx.run_until_parked();
    }

    fn searches_still(&self, cx: &mut TestAppContext) -> bool {
        self.view.read_with(cx, |view, cx| {
            let typed = !view.search.read(cx).value().is_empty();
            assert_eq!(typed, view.vm.is_searching(), "the field says it as well");
            typed
        })
    }
}

/// The row of the match comes into view once somebody has stopped typing, and
/// not for what the first letters find. The keyboard stays in the field.
/// Whoever scrolls on is not taken back while the next match is in the same
/// place. A search that is taken back leaves the folders where they were.
#[gpui::test]
fn the_marked_row_is_in_view_and_the_keyboard_where_it_was(cx: &mut TestAppContext) {
    let app = opened(cx);
    app.go_to_folder(cx, "Folder 002");
    // The keys were on another row before.
    app.keys_to_folder(cx, "Folder 003");
    app.folders_go_down(cx, 13.);
    let before = app.folders_are_at(cx);
    assert_eq!(before, px(-13.));

    app.search_for(cx, "entry004");
    app.marks(cx, "Folder 004", "it is in view");
    assert_eq!(app.folders_are_at(cx), before, "and nothing moves for it");

    app.keys(cx, "cmd-f cmd-a e n t r y 1 0 0");
    assert_eq!(app.mark(cx), Some(("Folder 100".to_string(), false)));
    assert_eq!(app.folders_are_at(cx), before, "somebody types");
    app.wait(cx, TYPING_RESTS);
    // Of so many rows only some are drawn. The frame that scrolls has this one.
    let drawn = app.view.read_with(cx, |view, cx| {
        view.sidebar_pane.read(cx).marked_at.get().is_some()
    });
    assert!(drawn, "in the first frame");
    app.marks(cx, "Folder 100", "far down");
    let there = app.folders_are_at(cx);
    assert!(there < before);
    assert!(app.with(cx, |view, window, cx| view.search_has_focus(window, cx)));
    app.search_for(cx, "entry099");
    app.marks(cx, "Folder 099", "the row above it");
    assert_eq!(app.folders_are_at(cx), there, "is in view already");

    app.search_for(cx, "row0");
    app.marks(cx, "Folder 060", "back up");
    app.folders_go_down(cx, 900.);
    let away = app.folders_are_at(cx);
    app.keys(cx, "down down");
    assert_eq!(app.folders_are_at(cx), away, "the same folder");
    assert_eq!(app.mark(cx), Some(("Folder 060".to_string(), false)));

    app.search_for(cx, "entry110");
    app.marks(cx, "Folder 110", "another one");
    app.keys(cx, "escape");
    assert!(!app.searches_still(cx));
    app.marks(cx, "Folder 002", "nobody picked anything");
    assert_eq!(app.folders_are_at(cx), before, "as before the search");
}

/// During a search no place is the selected one for VoiceOver either. It hears
/// where the match is, and after the search what is shown.
#[gpui::test]
fn voiceover_hears_where_the_match_is(cx: &mut TestAppContext) {
    let app = opened(cx);
    let rows = |cx: &mut TestAppContext| {
        let nodes = heard::again(&mut app.see(cx)).into_iter();
        let rows = nodes.filter(|node| node.role == Role::TreeItem);
        let stand_out = rows
            .filter(|node| node.selected == Some(true) || node.name.contains("the selected match"));
        stand_out
            .map(|node| (node.name, node.selected))
            .collect::<Vec<_>>()
    };
    let says = |name: &str, selected| vec![(name.to_string(), Some(selected))];
    app.go_to_folder(cx, "Folder 002");
    assert_eq!(rows(cx), says("Folder 002", true));
    app.search_for(cx, "row077");
    let marked = says("Folder 060, contains the selected match", false);
    assert_eq!(rows(cx), marked);
    app.keys(cx, "down up escape escape");
    assert_eq!(rows(cx), says("Folder 060", true));
}

/// The sidebar can be hidden while somebody searches. The row is in view when
/// it comes back.
#[gpui::test]
fn the_marked_row_is_in_view_when_the_sidebar_comes_back(cx: &mut TestAppContext) {
    let app = opened(cx);
    app.keys(cx, "ctrl-cmd-s");
    app.search_for(cx, "entry100");
    assert_eq!(app.at(cx, "fp-sidebar"), None);
    app.keys(cx, "ctrl-cmd-s");
    app.marks(cx, "Folder 100", "drawn for the first time");
}

/// Escape, the button in the field and deleting the text end a search.
/// With a match that was picked each of them ends in the folder of that, with
/// the entry in view, and its row is.
#[gpui::test]
fn every_way_to_clear_a_search_ends_at_the_picked_match(cx: &mut TestAppContext) {
    let app = opened(cx);
    let entry = app.id(cx, "Row077");
    for way in ["escape", "the button", "the text"] {
        app.go_to_folder(cx, "Folder 002");
        app.search_for(cx, "row077");
        app.keys(cx, "down up");
        assert_eq!(app.shown(cx).as_ref(), Some(&entry), "{way}");
        match way {
            "the button" => {
                let field = app.at(cx, "fp-search-capsule").expect("the field");
                app.click(cx, point(field.right() - px(17.), field.center().y));
            }
            "the text" => app.keys(cx, "cmd-f cmd-a backspace"),
            key => app.keys(cx, &format!("{key} {key}")),
        }
        assert!(!app.searches_still(cx), "{way}");
        assert_eq!(app.shown(cx).as_ref(), Some(&entry), "{way}");
        assert!(app.list_is_in_view(cx), "{way}: the row in the list");
        app.marks(cx, "Folder 060", way);
    }
}

/// A press on the marked row shows that folder with the match, whether
/// somebody picked it or not, and also when the search began in there. The
/// row stays under the pointer.
#[gpui::test]
fn a_press_on_the_marked_row_shows_the_match_in_its_folder(cx: &mut TestAppContext) {
    let app = opened(cx);
    let entry = app.id(cx, "Row077");
    for from in ["Folder 002", "Folder 060"] {
        for picks in [false, true] {
            for by_key in [false, true] {
                let when = format!("from {from}, picked: {picks}, by key: {by_key}");
                app.go_to_folder(cx, from);
                app.keys_to_folder(cx, "Folder 061");
                app.with(cx, |view, window, cx| view.focus_list(window, cx));
                app.search_for(cx, "row077");
                if picks {
                    app.keys(cx, "down up");
                }
                app.marks(cx, "Folder 060", &when);
                // Somebody has scrolled since the search began.
                app.folders_go_down(cx, 30.);
                let before = app.folders_are_at(cx);
                if by_key {
                    // Tab comes to the marked row.
                    app.keys(cx, "cmd-f");
                    let mut tabs = 0;
                    while app.at_the_keys(cx).is_none() {
                        app.keys(cx, "shift-tab");
                        tabs += 1;
                        assert!(tabs < 20, "{when}: Tab comes to the folders");
                    }
                    assert_eq!(app.at_the_keys(cx).as_deref(), Some("Folder 060"));
                    app.tap(cx, "enter");
                } else {
                    let row = app.view.read_with(cx, |view, cx| {
                        view.sidebar_pane.read(cx).marked_at.get().expect("the row")
                    });
                    app.click(cx, row.center());
                }
                assert!(!app.searches_still(cx), "{when}");
                assert_eq!(app.shown(cx).as_ref(), Some(&entry), "{when}");
                assert!(app.list_is_in_view(cx), "{when}: the row in the list");
                assert_eq!(app.mark(cx).expect("a row").0, "Folder 060", "{when}");
                assert_eq!(app.folders_are_at(cx), before, "{when}");
                app.folders_go_down(cx, -30.);
            }
        }
    }
}

/// With no match the folder from before is not marked, but Tab still comes
/// to it and not to the first one.
#[gpui::test]
fn without_a_match_tab_comes_to_the_folder_from_before(cx: &mut TestAppContext) {
    let app = opened(cx);
    app.go_to_folder(cx, "Folder 003");
    app.search_for(cx, "nothing");
    assert_eq!(app.mark(cx), None);
    let at = app.with(cx, |view, _, _| {
        let at = view.cursor_in(Zone::Middle);
        let row = view.rows_of(Zone::Middle).nth(at);
        row.map(|row| row.name.to_string())
    });
    assert_eq!(at.as_deref(), Some("Folder 003"));
}

/// The sidebar is drawn when the mark moves, and its rows are never built for
/// a search. From one match to the next in the same folder nothing of it is
/// drawn.
#[gpui::test]
fn a_search_builds_no_row_of_the_sidebar(cx: &mut TestAppContext) {
    let app = opened(cx);
    app.go_to_folder(cx, "Folder 002");
    let counts = |cx: &mut TestAppContext| {
        app.view.read_with(cx, |view, cx| {
            (view.vm.builds().sidebar, view.sidebar_pane.read(cx).drawn)
        })
    };
    let (built, drawn) = counts(cx);
    app.search_for(cx, "row0");
    app.marks(cx, "Folder 060", "the first match");
    let (still, drawn_once) = counts(cx);
    assert_eq!(still, built);
    assert!(drawn_once > drawn);
    app.keys(cx, "down down down down");
    assert_eq!(counts(cx), (built, drawn_once));
    app.keys(cx, "escape escape");
    app.marks(cx, "Folder 060", "it was picked");
}
