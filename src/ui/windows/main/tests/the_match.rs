//! The sidebar during a search and after it: which row is marked, that it is
//! in view, and where the window is when the search is over.

use gpui::{Role, size};

use super::*;
use crate::ui::ds::components::main_window::heard;
use crate::ui::vm::main::{SidebarItem, Zone};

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
    /// Types into the search field and pauses, as somebody does.
    pub(super) fn search_for(&self, cx: &mut TestAppContext, words: &str) {
        self.type_quickly(cx, words);
        self.wait(cx, TYPING_RESTS);
    }

    fn type_quickly(&self, cx: &mut TestAppContext, words: &str) {
        self.keys(cx, "cmd-f cmd-a");
        for letter in words.chars() {
            self.keys(cx, &letter.to_string());
        }
        let (typed, query) = self.view.read_with(cx, |view, cx| {
            let typed = view.search.read(cx).value().to_string();
            (typed, view.vm.query().to_string())
        });
        assert_eq!((typed.as_str(), query.as_str()), (words, words));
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

    /// Where the marked row is drawn, and the part of the sidebar it is in.
    fn marked_row(&self, cx: &mut TestAppContext) -> (Bounds<Pixels>, Bounds<Pixels>) {
        self.view.read_with(cx, |view, cx| {
            let pane = view.sidebar_pane.read(cx);
            (pane.marked_at.get().expect("the row"), pane.scroll_area())
        })
    }

    /// Whether the row the keys are on is in view.
    fn sees_the_keys(&self, cx: &mut TestAppContext) -> bool {
        self.view.read_with(cx, |view, cx| {
            let pane = view.sidebar_pane.read(cx);
            let (row, shows) = (pane.measured(), pane.scroll_area());
            row.is_some_and(|row| shows.top() <= row.top() && row.bottom() <= shows.bottom())
        })
    }

    /// Asks to see an entry, as quick access does.
    fn show_from_outside(&self, cx: &mut TestAppContext, title: &str) {
        let entry = self.id(cx, title);
        self.state
            .update(cx, |state, cx| state.show_entry(entry.as_str(), cx));
        cx.run_until_parked();
        assert_eq!(self.shown(cx), Some(entry));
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

    /// Clicks the button that clears the search.
    fn clicks_the_x(&self, cx: &mut TestAppContext) {
        let field = self.at(cx, "fp-search-capsule").expect("the field");
        self.click(cx, point(field.right() - px(17.), field.center().y));
    }

    pub(super) fn searches_still(&self, cx: &mut TestAppContext) -> bool {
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

    app.type_quickly(cx, "entry100");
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
/// the entry in view, and its row is, also when that all goes so quickly that
/// the row had not come into view before.
#[gpui::test]
fn every_way_to_clear_a_search_ends_at_the_picked_match(cx: &mut TestAppContext) {
    let app = opened(cx);
    let entry = app.id(cx, "Row077");
    for way in ["escape", "the button", "the text"] {
        app.go_to_folder(cx, "Folder 002");
        app.folders_go_down(cx, -3_000.);
        app.type_quickly(cx, "row077");
        app.keys(cx, "down up");
        assert_eq!(app.folders_are_at(cx), px(0.), "{way}");
        assert_eq!(app.shown(cx).as_ref(), Some(&entry), "{way}");
        match way {
            "the button" => app.clicks_the_x(cx),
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
/// row stays under the pointer, also at the edge, where the rows fade.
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
                let (row, shows) = app.marked_row(cx);
                let to_the_edge = f32::from(row.bottom() - shows.bottom());
                app.folders_go_down(cx, to_the_edge + 3.);
                let mut before = app.folders_are_at(cx);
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
                    before = app.folders_are_at(cx);
                    app.tap(cx, "enter");
                } else {
                    let (row, _) = app.marked_row(cx);
                    app.click(cx, row.center());
                }
                assert!(!app.searches_still(cx), "{when}");
                assert_eq!(app.shown(cx).as_ref(), Some(&entry), "{when}");
                assert!(app.list_is_in_view(cx), "{when}: the row in the list");
                assert_eq!(app.mark(cx).expect("a row").0, "Folder 060", "{when}");
                assert_eq!(app.folders_are_at(cx), before, "{when}");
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

/// Somebody wants to go to another folder and stays with an edit after all.
/// The search ends as if they had never pressed that row.
#[gpui::test]
fn an_edit_that_is_kept_keeps_the_way_back(cx: &mut TestAppContext) {
    let app = opened(cx);
    app.go_to_folder(cx, "Folder 060");
    app.folders_go_down(cx, 13.);
    app.search_for(cx, "row077");
    app.marks(cx, "Folder 060", "far down");
    app.keys(cx, "cmd-e x");
    let (row, _) = app.marked_row(cx);
    app.click(cx, row.center());
    assert!(app.asks_to_save(cx));
    app.answers(cx, "escape");
    assert!(!app.asks_to_save(cx) && app.searches_still(cx));
    app.keys(cx, "cmd-z escape");
    assert!(app.view.read_with(cx, |view, _| !view.is_editing()));
    app.keys(cx, "cmd-f escape");
    assert!(!app.searches_still(cx));
    assert_eq!(app.folders_are_at(cx), px(-13.));
}

/// However far the folders are scrolled, the row of the shown vault stays over
/// them, also in the smallest window.
#[gpui::test]
fn the_shown_vault_is_always_in_sight(cx: &mut TestAppContext) {
    let app = opened(cx);
    app.knows_another_vault(cx);
    app.see(cx).simulate_resize(size(px(900.), px(600.)));
    cx.run_until_parked();
    let row = |cx: &mut TestAppContext| app.at(cx, "fp-place-chooses").expect("the row");
    let before = row(cx);
    app.folders_go_down(cx, 100_000.);
    assert!(app.folders_are_at(cx) < px(-600.), "they are scrolled");
    assert_eq!(row(cx), before);
    let folders = (app.view).read_with(cx, |view, cx| view.sidebar_pane.read(cx).scroll_area());
    assert!(
        before.bottom() <= folders.top(),
        "{before:?} over {folders:?}"
    );
}

/// Before somebody has stopped typing the row is not in view yet. When they
/// turn to the folders meanwhile, with the wheel or with the keys, nothing
/// moves them any more.
#[gpui::test]
fn whoever_turns_to_the_folders_is_left_alone(cx: &mut TestAppContext) {
    let app = opened(cx);
    app.knows_another_vault(cx);
    for way in ["the wheel", "a row", "a row, and back", "a button"] {
        app.go_to_folder(cx, "Folder 002");
        app.type_quickly(cx, "entry100");
        assert_eq!(app.folders_are_at(cx), px(0.), "{way}");
        match way {
            "the wheel" => app.folders_go_down(cx, 200.),
            "a button" => app.with(cx, |view, window, cx| {
                let plus = view.sidebar_pane.read(cx).new_vault.clone();
                window.focus(&plus, cx);
            }),
            _ => app.keys_to_folder(cx, "Folder 005"),
        }
        if way == "a row, and back" {
            app.with(cx, |view, window, cx| view.focus_search(window, cx));
        }
        let there = app.folders_are_at(cx);
        app.wait(cx, TYPING_RESTS);
        assert_eq!(app.folders_are_at(cx), there, "{way}");
        assert_eq!(
            app.mark(cx),
            Some(("Folder 100".to_string(), false)),
            "{way}"
        );

        // The next match is something new.
        if way == "the wheel" {
            app.search_for(cx, "entry110");
            app.marks(cx, "Folder 110", way);
        }
        app.keys(cx, "cmd-f escape escape");
        assert!(!app.searches_still(cx));
        assert_eq!(app.folders_are_at(cx), px(0.), "{way}: as before");
    }
}

/// Escape and the button in the field take the keys out of the sidebar, so the
/// folders go back to where they were. While the keys are in there, neither
/// another match nor the end of the search scrolls them out of view.
#[gpui::test]
fn the_folders_stay_where_the_keys_are(cx: &mut TestAppContext) {
    let app = opened(cx);
    app.go_to_folder(cx, "Folder 002");
    for way in ["escape", "the button", "voiceover"] {
        app.search_for(cx, "entry100");
        app.keys_to_folder(cx, "Folder 105");
        assert!(app.sees_the_keys(cx));
        match way {
            "the button" => app.clicks_the_x(cx),
            // It leaves the keyboard where it is.
            "voiceover" => app.with(cx, |view, window, cx| view.press_clear(window, cx)),
            key => app.keys(cx, key),
        }
        assert!(!app.searches_still(cx) && !app.keys_are_in_the_sidebar(cx));
        assert_eq!(app.folders_are_at(cx), px(0.), "{way}");
    }

    app.with(cx, |view, window, cx| {
        view.go_to(Place::AllItems, window, cx)
    });
    app.search_for(cx, "entry");
    app.keys_to_folder(cx, "Folder 105");
    let there = app.folders_are_at(cx);
    app.show_from_outside(cx, "Entry020");
    assert!(app.searches_still(cx));
    assert_eq!(app.folders_are_at(cx), there, "another match");
    app.show_from_outside(cx, "Row077");
    assert!(!app.searches_still(cx));
    assert_eq!(app.at_the_keys(cx).as_deref(), Some("Folder 105"));
    assert!(app.sees_the_keys(cx));
    assert_eq!(app.folders_are_at(cx), there);
}

/// An entry without a folder has its row above those that scroll, so nothing
/// had to come into view when the search for it ended. That is not made up for
/// when somebody presses a folder afterwards. VoiceOver presses it without
/// taking the keys there.
#[gpui::test]
fn a_pressed_folder_stays_where_it_is_after_a_search(cx: &mut TestAppContext) {
    let app = opened(cx);
    // So high that the edge goes through a row.
    let window = app.with(cx, |_, window, _| window.viewport_size());
    app.see(cx)
        .simulate_resize(size(window.width, window.height + px(14.)));
    let mut at_the_edge: Option<String> = None;
    for by in ["the pointer", "voiceover"] {
        app.go_to_folder(cx, "Folder 002");
        app.search_for(cx, "mailbox");
        app.keys(cx, "down up escape");
        assert!(!app.searches_still(cx));
        let place = app.view.read_with(cx, |view, _| view.vm.place().clone());
        assert_eq!(place, Place::AllItems, "{by}");

        let before = app.folders_are_at(cx);
        if let Some(folder) = &at_the_edge {
            let id = app.folder_id(cx, folder);
            let item = SidebarItem::Place(Place::Group(id.to_string()));
            app.with(cx, |view, window, cx| {
                view.open_row(&item, &ClickEvent::default(), window, cx)
            });
        } else {
            // The last row that shows is cut off by the edge.
            let shows = app
                .view
                .read_with(cx, |view, cx| view.sidebar_pane.read(cx).scroll_area());
            app.click(cx, point(shows.center().x, shows.bottom() - px(4.)));
        }
        let (folder, in_view) = app.mark(cx).expect("a folder");
        assert!(!in_view, "{by}: the row is cut off");
        app.wait(cx, TYPING_RESTS);
        assert_eq!(app.folders_are_at(cx), before, "{by}");
        at_the_edge = Some(folder);
    }
}

/// A link on the page takes the keys to the list, wherever they were. The
/// folders follow the entry it leads to then, and Tab comes to its folder.
#[gpui::test]
fn a_link_takes_the_keys_out_of_the_folders(cx: &mut TestAppContext) {
    let app = opened(cx);
    let follow = |cx: &mut TestAppContext, title: &str| {
        let entry = app.id(cx, title);
        app.with(cx, |view, window, cx| view.show_entry(&entry, window, cx));
        assert_eq!(app.shown(cx).as_ref(), Some(&entry));
        assert!(!app.keys_are_in_the_sidebar(cx));
    };
    app.with(cx, |view, window, cx| {
        view.go_to(Place::AllItems, window, cx)
    });
    app.search_for(cx, "entry");
    app.keys_to_folder(cx, "Folder 105");
    follow(cx, "Entry020");
    assert!(app.searches_still(cx));
    app.wait(cx, TYPING_RESTS);
    app.marks(cx, "Folder 020", "the link leads to another match");
    let (tab, marked) = app.view.read_with(cx, |view, _| {
        (view.cursor_in(Zone::Middle), view.marked_in(Zone::Middle))
    });
    assert_eq!(Some(tab), marked, "Tab comes to its folder");

    app.keys_to_folder(cx, "Folder 105");
    follow(cx, "Row077");
    assert!(!app.searches_still(cx));
    assert_eq!(app.folders_are_at(cx), px(0.), "as before the search");
}

/// Quick access asks for an entry during a search. If that finds it as well,
/// the mark goes to its folder, and if not, the search is over and leaves
/// nothing behind for the next one.
#[gpui::test]
fn an_entry_shown_from_outside_is_marked_as_any_other(cx: &mut TestAppContext) {
    let app = opened(cx);
    app.go_to_folder(cx, "Folder 002");
    app.search_for(cx, "entry");
    app.show_from_outside(cx, "Entry100");
    assert!(app.searches_still(cx));
    app.marks(cx, "Folder 100", "another match");
    app.search_for(cx, "row077");
    app.show_from_outside(cx, "Entry003");
    assert!(!app.searches_still(cx));

    app.go_to_folder(cx, "Folder 050");
    app.folders_go_down(cx, -3_000.);
    app.folders_go_down(cx, 40.);
    app.search_for(cx, "entry100");
    app.marks(cx, "Folder 100", "the next search");
    app.keys(cx, "escape escape");
    assert_eq!(app.folders_are_at(cx), px(-40.), "back where it began");
}

/// While the page "What's new" is there no row is marked, so none comes into
/// view and Tab comes to none for it. The row does when the list is back.
#[gpui::test]
fn behind_the_news_no_row_comes_into_view(cx: &mut TestAppContext) {
    let app = whats_new::updated_with(cx, crowded());
    app.lock_screen_is_gone(cx);
    app.go_to_folder(cx, "Folder 002");
    app.type_quickly(cx, "entry100");
    app.click_on(cx, "fp-hint-line");
    assert!(app.shows_news(cx));
    app.wait(cx, TYPING_RESTS);
    assert_eq!(app.folders_are_at(cx), px(0.));
    assert_eq!(app.mark(cx), None);
    let stop = |cx: &mut TestAppContext| {
        app.view.read_with(cx, |view, _| {
            let at = view.cursor_in(Zone::Middle);
            view.rows_of(Zone::Middle)
                .nth(at)
                .map(|row| row.name.to_string())
        })
    };
    assert_eq!(stop(cx).as_deref(), Some("Folder 002"));
    app.keys(cx, "escape");
    assert!(!app.shows_news(cx));
    app.marks(cx, "Folder 100", "the list is there again");
}
