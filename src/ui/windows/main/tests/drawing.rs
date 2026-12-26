//! How much is drawn, and that what is drawn is what the model says.

use std::rc::Rc;

use super::*;
use crate::app::services::settings::change_in_memory;
use crate::app::settings::ListDensity;
use crate::ui::ds::motion::TIMER_OTP_HZ;

/// How often each part of the window was drawn. `rows` counts rows, the
/// others count panes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Drawn {
    sidebar: usize,
    head: usize,
    rows: usize,
    page: usize,
}

impl App {
    fn drawn(&self, cx: &mut TestAppContext) -> Drawn {
        self.view.read_with(cx, |view, cx| Drawn {
            sidebar: view.sidebar_pane.read(cx).drawn,
            head: view.list_pane.read(cx).drawn,
            rows: view.rows_pane.read(cx).built.get(),
            page: view.page_pane.read(cx).drawn,
        })
    }

    fn move_to(&self, cx: &mut TestAppContext, at: Point<Pixels>) {
        self.see(cx)
            .simulate_mouse_move(at, None, Modifiers::default());
        cx.run_until_parked();
    }

    /// Lets `time` pass in steps of a frame that has something to say.
    fn pass(&self, cx: &mut TestAppContext, time: Duration) {
        let step = Duration::from_millis(100);
        for _ in 0..time.as_millis() / step.as_millis() {
            self.wait(cx, step);
        }
    }
}

fn large(count: usize) -> VaultDocument {
    vault(|root| {
        new("Aaa first")
            .login("first", "pw-first")
            .url("https://first.example")
            .code()
            .add(root);
        for at in 1..count {
            new(&format!("Entry {at:04}"))
                .login("somebody", "pw")
                .add(root);
        }
    })
}

/// The choice in the settings holds in the list at once.
#[gpui::test]
fn the_rows_are_as_high_as_the_settings_say(cx: &mut TestAppContext) {
    let app = open(cx, large(40));
    let height = |cx: &mut TestAppContext| {
        let row = app.see(cx).debug_bounds("fp-entry-row");
        row.expect("a row").size.height
    };
    assert_eq!(height(cx), px(44.));
    for (density, points) in [(ListDensity::Compact, 28.), (ListDensity::TwoLines, 44.)] {
        cx.update(|cx| change_in_memory(cx, |settings| settings.list_density = density));
        cx.run_until_parked();
        assert_eq!(height(cx), px(points), "{density:?}");
    }
}

/// The countdown of a copy, the ring of a code and the pointer draw no row
/// and no place. It holds for a small vault and for one of 5,000 entries. A
/// page with a code is drawn with its ring, any other once a second.
fn ticks_draw_no_row(cx: &mut TestAppContext, document: VaultDocument, title: &str, code: bool) {
    let app = open(cx, document);
    app.pick(cx, title);
    app.keys(cx, "cmd-shift-c");
    // The copy itself is said in the list and at the field.
    app.pass(cx, Duration::from_secs(1));
    let (before, builds) = (app.drawn(cx), builds(&app, cx));
    app.pass(cx, Duration::from_secs(20));
    let after = app.drawn(cx);
    assert_eq!(after.sidebar, before.sidebar, "the places");
    assert_eq!(after.rows, before.rows, "the rows");
    assert!(after.page > before.page, "the page counts down");
    let page = after.page - before.page;
    let most = if code {
        20 * TIMER_OTP_HZ as usize + 20
    } else {
        20
    };
    assert!(page <= most, "the page was drawn {page} times in 20 s");

    // The first move after a key draws everything once: GPUI shows the rings
    // of the focus only while the keyboard is in use.
    let (list, page) = (px(300.), px(900.));
    app.move_to(cx, gpui::point(page, px(300.)));
    let before = app.drawn(cx);
    for step in 0..20 {
        app.move_to(cx, gpui::point(page, px(200. + 20. * step as f32)));
    }
    let after = app.drawn(cx);
    assert_eq!(after.sidebar, before.sidebar, "the pointer over the entry");
    assert_eq!(after.rows, before.rows, "the pointer over the entry");
    // Over the list the row under the pointer changes its color, so the rows
    // on the screen are drawn again, and no other.
    for step in 0..20 {
        app.move_to(cx, gpui::point(list, px(150. + 20. * step as f32)));
    }
    let drawn = app.drawn(cx).rows - after.rows;
    assert!(drawn <= 20 * 20, "{drawn} rows for 20 moves");
    assert_eq!(app.drawn(cx).sidebar, before.sidebar, "over the list");
    assert_eq!(self::builds(&app, cx), builds, "the model built nothing");
}

fn builds(app: &App, cx: &mut TestAppContext) -> crate::ui::vm::main::Builds {
    app.view.read_with(cx, |view, _| view.vm.builds())
}

/// FerrisPass is open all day. While nobody touches it and no code runs out,
/// it draws nothing and asks the display for no frame.
#[gpui::test]
fn at_rest_nothing_is_drawn(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.lock_screen_is_gone(cx);
    for (title, code) in [("Mailbox", false), ("NHP 100", true)] {
        app.pick(cx, title);
        app.pass(cx, Duration::from_secs(5));
        let (before, builds) = (app.drawn(cx), builds(&app, cx));
        let mut asked = 0;
        for _ in 0..300 {
            app.wait(cx, Duration::from_millis(100));
            asked += app.with(cx, |_, window, cx| window.simulate_next_frame(cx));
        }
        assert!((app.drawn(cx) != before) == code, "{title}");
        assert_eq!(self::builds(&app, cx), builds, "{title}");
        assert_eq!(asked, 0, "{title}");
    }
}

#[gpui::test]
fn a_countdown_draws_no_row_and_no_place(cx: &mut TestAppContext) {
    ticks_draw_no_row(cx, consultant(), "NHQ 100", true);
}

#[gpui::test]
fn without_a_code_the_page_is_drawn_once_a_second(cx: &mut TestAppContext) {
    ticks_draw_no_row(cx, consultant(), "NHD 200", false);
}

#[gpui::test]
fn nor_does_it_with_five_thousand_entries(cx: &mut TestAppContext) {
    ticks_draw_no_row(cx, large(5_000), "Aaa first", true);
}

/// Only the rows on the screen are built, whatever the vault holds.
#[gpui::test]
fn a_large_vault_builds_the_rows_on_the_screen(cx: &mut TestAppContext) {
    let app = open(cx, large(5_000));
    let before = app.drawn(cx).rows;
    app.with(cx, |view, _, cx| view.draw_rows(cx));
    let built = app.drawn(cx).rows - before;
    assert!((5..40).contains(&built), "{built} rows for one frame");
}

/// A letter blinks and counts in the field and draws no row by itself.
#[gpui::test]
fn the_caret_draws_no_row(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.keys(cx, "cmd-f");
    app.wait(cx, Duration::from_secs(1));
    let before = app.drawn(cx);
    app.pass(cx, Duration::from_secs(5));
    let after = app.drawn(cx);
    assert_eq!(after.rows, before.rows);
    assert_eq!(after.sidebar, before.sidebar);
    assert_eq!(after.page, before.page);
}

/// With assistive technology a pane from the last frame would write no node
/// into its tree, so every frame draws them all.
#[gpui::test]
fn with_voiceover_every_frame_has_all_panes(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHQ 100");
    super::super::draw_every_pane(true);
    app.keys(cx, "cmd-shift-c");
    app.wait(cx, Duration::from_secs(1));
    let before = app.drawn(cx);
    app.wait(cx, Duration::from_secs(1));
    let after = app.drawn(cx);
    super::super::draw_every_pane(false);
    assert!(after.page > before.page, "a tick was drawn");
    assert!(after.sidebar > before.sidebar, "with the places");
    assert!(after.rows > before.rows, "and the rows");
}

/// A request from quick access changes the model before the view asks it
/// what is new. The page that is drawn is the one of the request.
#[gpui::test]
fn a_request_is_drawn_and_not_only_selected(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.with(cx, |view, window, cx| {
        view.go_to(Place::Favorites, window, cx);
    });
    app.pick(cx, "Ticket portal");
    let before = app.drawn(cx);
    // It is no favorite, so the place changes as well.
    let other = app.id(cx, "Mailbox");
    app.state
        .update(cx, |state, cx| state.show_entry(other.as_str(), cx));
    cx.run_until_parked();
    let after = app.drawn(cx);
    assert_eq!(app.shown(cx).as_ref(), Some(&other));
    assert!(after.page > before.page, "the page");
    assert!(after.rows > before.rows, "the selected row");
    assert!(after.sidebar > before.sidebar, "the place it is in");
    app.view.read_with(cx, |view, cx| {
        let page = view.page_pane.read(cx);
        assert_eq!(page.drawn_entry.as_ref(), Some(&other), "what it drew");
        assert_eq!(page.drawn_entry.as_ref(), view.vm.selected());
    });
}

/// A vault that was made or fetched in another window comes in behind the one
/// on screen. Whoever searches there goes on searching.
#[gpui::test]
fn a_vault_that_comes_in_behind_moves_nothing(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.keys(cx, "cmd-f n h q");
    let shown = app.shown(cx);
    assert!(shown.is_some());
    app.state.update(cx, |state, cx| {
        let now = std::time::SystemTime::now();
        assert!(state.unlock_behind(path("Second"), household(), now, cx));
    });
    cx.run_until_parked();
    app.view.read_with(cx, |view, cx| {
        assert_eq!(view.vault_name().as_ref(), "Work");
        assert_eq!(view.vm.query(), "nhq");
        assert_eq!(view.search.read(cx).value().as_ref(), "nhq");
    });
    assert_eq!(app.shown(cx), shown);
}

/// Another unlocked vault takes the place of the first at once. Nothing of
/// the first stays, and a request in the second is followed.
#[gpui::test]
fn nothing_of_one_vault_stays_in_the_next(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    // Asking for another vault parks the first, which stays unlocked.
    app.state
        .update(cx, |state, cx| state.request_password(path("Second"), cx));
    cx.run_until_parked();
    app.unlock(cx, "Second", household());
    app.state
        .update(cx, |state, cx| state.request_password(path("Work"), cx));
    cx.run_until_parked();
    assert!(app.is_open(cx), "both stay unlocked");
    app.lock_screen_is_gone(cx);

    let first = app.id(cx, "NHQ 100");
    app.state
        .update(cx, |state, cx| state.show_entry(first.as_str(), cx));
    cx.run_until_parked();
    app.keys(cx, "cmd-f n h q");
    app.pick(cx, "NHQ 100");
    app.keys(cx, "cmd-shift-c enter");
    app.with(cx, |view, window, cx| {
        view.say("Something went wrong", cx);
        view.cursors = [Some(2); 3];
        view.toggle_menu(menu::MenuKind::Entry, &ClickEvent::default(), window, cx);
        assert!(view.told.is_some() && view.menu.is_some());
    });

    app.state
        .update(cx, |state, cx| state.request_password(path("Second"), cx));
    cx.run_until_parked();
    app.view.read_with(cx, |view, cx| {
        assert_eq!(view.vault_name().as_ref(), "Second");
        assert!(view.news.is_none() && view.told.is_none() && view.menu.is_none());
        assert!(view.copied.is_none() && view.deleting.is_none());
        assert_eq!(view.cursors, [None; 3]);
        assert_eq!(view.vm.query(), "");
        assert_eq!(view.search.read(cx).value().as_ref(), "");
    });

    let second = app.id(cx, "Garden");
    app.state
        .update(cx, |state, cx| state.show_entry(second.as_str(), cx));
    cx.run_until_parked();
    assert_eq!(app.shown(cx), Some(second), "the first request here counts");
}

fn household() -> VaultDocument {
    vault(|root| {
        new("Garden")
            .login("nora", "pw-garden")
            .notes("The gate sticks.")
            .add(root);
        new("House").login("nora", "pw-house").add(root);
    })
}

/// A click on the button of an open menu closes it, and does not open it
/// again when the mouse comes up.
#[gpui::test]
fn a_second_click_on_its_button_closes_a_menu(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHQ 100");
    let open = |cx: &mut TestAppContext| app.view.read_with(cx, |view, _| view.menu.is_some());
    app.click_on(cx, "fp-menu-button");
    assert!(open(cx), "the first click opens it");
    app.click_on(cx, "fp-menu-button");
    assert!(!open(cx), "the second closes it");
    app.click_on(cx, "fp-menu-button");
    assert!(open(cx), "the third opens it again");
    let list = app.at(cx, "fp-entry-list").expect("the list");
    app.click(cx, gpui::point(list.center().x, list.bottom() - px(4.)));
    assert!(!open(cx), "a click elsewhere closes it");
    app.click_on(cx, "fp-menu-button");
    assert!(open(cx), "and does not cost the next click on the button");
}

/// The keys and the pointer move one mark, so Return runs the row that
/// looks chosen.
#[gpui::test]
fn a_menu_has_one_mark_for_keys_and_pointer(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let key = app.pick(cx, "NHQ 100");
    app.click_on(cx, "fp-menu-button");
    app.keys(cx, "down down");
    let first = app.at(cx, "fp-main-menu-row-0").expect("the first row");
    app.see(cx)
        .simulate_mouse_move(first.center(), None, Modifiers::default());
    cx.run_until_parked();
    let at = app
        .view
        .read_with(cx, |view, _| view.menu.and_then(|menu| menu.at));
    assert_eq!(at, Some(0), "the mark goes with the pointer");
    app.keys(cx, "enter");
    assert_eq!(app.in_trash(cx, &key), Some(false), "the row the keys left");
    app.view
        .read_with(cx, |view, _| assert!(view.menu.is_none()));
}

/// The page of a new vault always has its sidebar, so the key for it changes
/// nothing there, neither at once nor once the first entry is made.
#[gpui::test]
fn the_buttons_of_macos_stay_where_the_sidebar_is(cx: &mut TestAppContext) {
    let app = open(cx, vault(|_| {}));
    let place = |cx: &mut TestAppContext| app.view.read_with(cx, |view, _| view.buttons);
    let with_sidebar = place(cx).expect("they were put somewhere");
    app.keys(cx, "ctrl-cmd-s");
    assert_eq!(place(cx), Some(with_sidebar));
    assert!(app.view.read_with(cx, |view, _| view.sidebar_shown));

    app.unlock(cx, "Second", household());
    assert_eq!(place(cx), Some(with_sidebar));
    app.keys(cx, "ctrl-cmd-s");
    let without = place(cx).expect("they were put somewhere");
    assert_ne!(without, with_sidebar, "they move to the line of the list");
    app.unlock(cx, "Third", vault(|_| {}));
    assert_eq!(
        place(cx),
        Some(with_sidebar),
        "the new vault has its sidebar"
    );
}

/// The first frame after unlocking has everything: the places, the rows and
/// the page, and the list has the keyboard.
#[gpui::test]
fn the_first_frame_is_complete(cx: &mut TestAppContext) {
    let app = open_locked(cx);
    assert_eq!(app.at(cx, "fp-main-window"), None, "nothing before that");
    app.unlock(cx, "Work", consultant());
    for part in ["fp-sidebar", "fp-entry-list", "fp-entry-row", "fp-shelf"] {
        assert!(app.at(cx, part).is_some(), "{part}");
    }
    assert!(app.with(cx, |view, window, _| view.list_focus.is_focused(window)));
    app.lock(cx);
    assert!(!app.is_open(cx));
    app.view.read_with(cx, |view, _| {
        assert!(!view.is_shown());
        assert!(view.vm.page().is_none() && view.vm.sidebar().is_none());
    });
}

/// On the way down the list begins with a whole row under the head of its
/// group, or with the head of a group. Nothing of the row above looks out.
#[gpui::test]
fn on_the_way_down_the_list_begins_with_a_whole_row(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            for name in ["Brenner", "Nordhafen", "Ostheim"] {
                folder(root, name, |group| {
                    for at in 0..14 {
                        let title = format!("{name} {at:02}");
                        new(&title).login("nora", "pw").add(group);
                    }
                });
            }
        }),
    );
    app.pick(cx, "Brenner 00");
    let top_of_the_list = app.at(cx, "fp-entry-list").expect("the list").top();
    let mut begins = std::collections::BTreeSet::new();
    for _ in 0..38 {
        app.keys(cx, "down");
        let first = app.view.read_with(cx, |view, cx| {
            let rows = view.rows_pane.read(cx);
            let list = view.vm.list().expect("a list");
            let tops = list.rows().map(|row| rows.place_of(Some(&row.key)).0);
            tops.map(|top| top - top_of_the_list)
                .find(|top| *top >= px(0.))
        });
        begins.insert(f32::from(first.expect("a row")).round() as i32);
    }
    assert_eq!(begins.into_iter().collect::<Vec<_>>(), [28, 34]);
}

/// The line about a copy comes into the head of the list with the click on
/// another row and goes again by itself. A list that is scrolled keeps its
/// rows where they are, and the last row in view does not end up in the fade.
#[gpui::test]
fn the_rows_stay_when_the_head_gets_another_line(cx: &mut TestAppContext) {
    let app = open(cx, large(60));
    let first = app.pick(cx, "Entry 0030");
    app.with(cx, |view, _, cx| {
        view.rows_pane.update(cx, |rows, _| rows.bring_into_view());
        view.draw_rows(cx);
    });
    let row = |cx: &mut TestAppContext| {
        app.view.read_with(cx, |view, cx| {
            view.rows_pane.read(cx).place_of(view.vm.selected())
        })
    };
    app.keys(cx, "cmd-shift-c");
    let (list, before) = (app.at(cx, "fp-entry-list").expect("the list"), row(cx));
    app.pick(cx, "Entry 0029");
    let smaller = app.at(cx, "fp-entry-list").expect("the list");
    assert!(smaller.top() > list.top(), "the head has another line");
    let after = row(cx);
    assert_eq!(before.0 - after.0, px(46.), "one row up, and nothing moved");
    assert!(after.1 <= smaller.bottom() - px(24.), "clear of the fade");
    app.wait(cx, Duration::from_secs(30));
    let again = app.at(cx, "fp-entry-list").expect("the list");
    assert_eq!(again.top(), list.top(), "the line is gone");
    assert_eq!(row(cx), after, "and nothing moved");
    assert_ne!(app.shown(cx), Some(first));
}

/// The entry gets a user in the editor, so the line of its code is the third
/// and no longer the second. The code stays on the screen.
#[gpui::test]
fn the_code_stays_when_a_line_comes_before_it(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            new("Portal").login("", "pw").code().add(root);
        }),
    );
    let key = app.pick(cx, "Portal");
    assert!(app.at(cx, "fp-field-ring").is_some(), "the code shows");
    app.edit(cx, &key, |draft| draft.username = "nora".into());
    app.wait(cx, Duration::from_secs(1));
    assert!(app.at(cx, "fp-field-ring").is_some(), "and still shows");
}

/// How often the page is drawn in three seconds.
fn page_in_three_seconds(app: &App, cx: &mut TestAppContext) -> usize {
    let before = app.drawn(cx).page;
    app.pass(cx, Duration::from_secs(3));
    app.drawn(cx).page - before
}

/// There is a ring to draw only for a code that can be made, and only while
/// nothing lies over the window.
#[gpui::test]
fn only_a_code_that_can_be_seen_counts_down(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            new("Portal").login("nora", "pw").code().add(root);
            let mut broken = root.add_entry();
            broken.set_unprotected(fields::TITLE, "Broken");
            broken.set_protected(fields::OTP, "0189!");
        }),
    );
    app.pick(cx, "Broken");
    app.wait(cx, Duration::from_secs(1));
    assert_eq!(page_in_three_seconds(&app, cx), 0, "a seed nobody can read");
    app.pick(cx, "Portal");
    assert!(page_in_three_seconds(&app, cx) > 20, "the ring moves");
    app.open_dialog(cx);
    app.wait(cx, Duration::from_secs(1));
    assert_eq!(page_in_three_seconds(&app, cx), 0, "under a dialog");
    app.close_dialog(cx);
    assert!(page_in_three_seconds(&app, cx) > 20, "and moves again");
}

/// A copy and a code count down by themselves. Neither the shell nor the state
/// says once a second that it has changed.
#[gpui::test]
fn no_second_draws_the_whole_window(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHQ 100");
    // The old selection is on an entry with a code as well.
    app.keys(cx, "cmd-e");
    app.close_dialog(cx);
    app.keys(cx, "cmd-shift-c");
    app.wait(cx, Duration::from_secs(1));
    let said = Rc::new(std::cell::Cell::new((0, 0)));
    let subscriptions = cx.update(|cx| {
        let shell = crate::app::with_shared_shell(cx, |_, cx| cx.entity()).expect("the shell");
        let (of_shell, of_state) = (said.clone(), said.clone());
        [
            cx.observe(&shell, move |_, _| {
                let (shell, state) = of_shell.get();
                of_shell.set((shell + 1, state));
            }),
            cx.observe(&app.state, move |_, _| {
                let (shell, state) = of_state.get();
                of_state.set((shell, state + 1));
            }),
        ]
    });
    app.pass(cx, Duration::from_secs(5));
    assert_eq!(said.get(), (0, 0), "the shell and the state");
    drop(subscriptions);
}

/// An entry gets another name in the editor, and its row goes to the other
/// end of the list. It is still in view there. A row that stays in its place
/// moves nothing, and one that was scrolled away is left alone.
#[gpui::test]
fn the_row_of_a_renamed_entry_stays_in_view(cx: &mut TestAppContext) {
    let app = open(
        cx,
        vault(|root| {
            for at in 0..80 {
                new(&format!("Entry {at:02}")).login("nora", "pw").add(root);
            }
        }),
    );
    let key = app.pick(cx, "Entry 03");
    let rename = |cx: &mut TestAppContext, title: &str| {
        app.edit(cx, &key, |draft| draft.title = title.into());
    };
    let at = |cx: &mut TestAppContext| {
        let view = app.view.clone();
        view.read_with(cx, |view, cx| view.rows_pane.read(cx).place_of(Some(&key)))
            .0
    };
    let list = app.at(cx, "fp-entry-list").expect("the list");
    let first = at(cx);
    rename(cx, "Entry 03b");
    assert_eq!(at(cx), first, "it has the same place");
    rename(cx, "Zebra");
    assert_eq!(app.shown(cx).as_ref(), Some(&key));
    let last = at(cx);
    assert!(last >= list.top() && last < list.bottom(), "at {last:?}");

    app.view.update(cx, |view, cx| {
        view.rows_pane.update(cx, |rows, cx| {
            rows.begin_again();
            cx.notify();
        });
    });
    cx.run_until_parked();
    assert!(at(cx) > list.bottom(), "somebody scrolled away from it");
    rename(cx, "Yak");
    assert!(at(cx) > list.bottom(), "and is not taken back");
}
