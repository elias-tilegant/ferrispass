//! The page about a version in the place of the list and the entry, and the
//! line in the sidebar that leads to it.

use super::*;
use crate::app::actions::OpenWhatsNew;
use crate::app::time::wall_clock_for_test;
use crate::i18n::{Language, shown_in};
use crate::keepass::SaveTrouble;
use crate::news::{About, Act, Found, RUNS, ThingId, VAULTS_ASKED};
use crate::platform::finder::shown;
use crate::ui::ds::components::main_window::heard;
use crate::ui::ds::components::{FerrisMoment, Holds, Snag};
use crate::ui::vm::main::{Does as VmDoes, Place, Zone};
use crate::ui::vm::question::QUESTION_RESTS;
use crate::ui::windows::news::{Does, NewsPane};
use crate::ui::windows::panel;
use crate::update::{Trouble, UpdateStatus, fake};

/// The window after an update from 0.9.
fn updated(cx: &mut TestAppContext) -> App {
    updated_with(cx, consultant())
}

pub(super) fn updated_with(cx: &mut TestAppContext, document: VaultDocument) -> App {
    RUNS.set(Some((1, 0, 0)));
    fake::reset();
    let app = open(cx, document);
    app.state.update(cx, |state, cx| {
        state.pretend_an_update_from(Found::Nothing { used_before: true });
        cx.notify();
    });
    cx.run_until_parked();
    app
}

fn offer(version: &str) -> About {
    About::Update(Box::new(fake::info(version)))
}

impl App {
    pub(in crate::ui::windows::main) fn news_pane(
        &self,
        cx: &mut TestAppContext,
    ) -> Option<Entity<NewsPane>> {
        self.view
            .read_with(cx, |view, _| Some(view.whats_new.as_ref()?.pane.clone()))
    }

    pub(super) fn shows_news(&self, cx: &mut TestAppContext) -> bool {
        let shows = self.news_pane(cx).is_some();
        assert_eq!(self.at(cx, "fp-news").is_some(), shows, "and it is drawn");
        let entry = self.at(cx, "fp-entry-title").is_some();
        assert!(!(shows && entry), "in the place of the entry");
        shows
    }

    pub(super) fn line(&self, cx: &mut TestAppContext) -> Option<String> {
        self.view.read_with(cx, |view, _| {
            let line = view.vm.sidebar().expect("the sidebar").news.as_ref()?;
            Some(line.words().to_string())
        })
    }

    pub(in crate::ui::windows::main) fn update_is(
        &self,
        cx: &mut TestAppContext,
        status: UpdateStatus,
    ) {
        self.state
            .update(cx, |state, cx| state.pretend_the_update_is(status, cx));
        cx.run_until_parked();
    }

    fn ask(&self, cx: &mut TestAppContext, about: About) {
        self.state
            .update(cx, |state, cx| state.ask_for_news(about, cx));
        cx.run_until_parked();
    }

    fn news_title(&self, cx: &mut TestAppContext) -> String {
        let pane = self.news_pane(cx).expect("the page");
        pane.read_with(cx, |pane, _| pane.words().title.to_string())
    }

    fn news_have_the_keys(&self, cx: &mut TestAppContext) -> bool {
        let pane = self.news_pane(cx).expect("the page");
        self.with(cx, |_, window, cx| pane.read(cx).title().is_focused(window))
    }
}

// --------------------------------------------------- there and back again --

/// A search stays while the page is open. The list with its match is not
/// there then, and no place is marked for it.
#[gpui::test]
fn the_page_leaves_no_mark_of_a_search(cx: &mut TestAppContext) {
    let app = updated(cx);
    app.keys(cx, "cmd-f n h q");
    let marked = |cx: &mut TestAppContext| {
        let rows = heard::again(&mut app.see(cx)).into_iter();
        rows.filter(|node| node.name.contains("contains the selected match"))
            .count()
    };
    assert_eq!(marked(cx), 1);
    app.click_on(cx, "fp-hint-line");
    assert!(app.shows_news(cx));
    assert_eq!(marked(cx), 0);
    app.keys(cx, "escape");
    assert!(!app.shows_news(cx));
    assert_eq!(marked(cx), 1);
}

/// The line opens the page and is the chosen place then. "Back" shows what was
/// there before, and the line does not come again.
#[gpui::test]
fn the_line_opens_the_page_and_back_leads_back(cx: &mut TestAppContext) {
    let app = updated(cx);
    let key = app.pick(cx, "NHQ 100");
    assert_eq!(app.line(cx).as_deref(), Some("New in version 1.0"));
    assert!(app.at(cx, "fp-hint-hide").is_some());

    app.click_on(cx, "fp-hint-line");
    assert!(app.shows_news(cx));
    assert!(app.news_have_the_keys(cx));
    assert_eq!(app.news_title(cx), "New in version 1.0");
    assert!(app.at(cx, "fp-hint-line").is_some(), "its place");
    let chosen = heard::again(&mut app.see(cx)).into_iter();
    let chosen: Vec<_> = chosen
        .filter(|node| node.selected == Some(true))
        .map(|node| node.value)
        .collect();
    assert_eq!(chosen, ["New in version 1.0"], "and no other");
    assert_eq!(app.at(cx, "fp-hint-hide"), None, "with nothing to hide");
    app.click_on(cx, "fp-hint-line");
    assert!(app.shows_news(cx), "a press there does nothing");

    app.keys(cx, "escape");
    assert!(!app.shows_news(cx));
    assert_eq!(app.shown(cx), Some(key), "the entry is there again");
    assert!(app.list_has_the_keys(cx));
    assert_eq!(app.line(cx), None);
    assert_eq!(app.at(cx, "fp-hint-line"), None);
}

/// It has the room of the list and of the entry, and stands in the middle.
#[gpui::test]
fn the_page_stands_in_the_middle(cx: &mut TestAppContext) {
    let app = updated(cx);
    app.dispatch(cx, &OpenWhatsNew);
    for width in [900., 1280., 1900.] {
        app.see(cx).simulate_resize(gpui::size(px(width), px(700.)));
        cx.run_until_parked();
        let mut place = |part| app.at(cx, part).expect("a part of the page");
        let (pane, body) = (place("fp-news-pane"), place("fp-news-body"));
        let (left, right) = (body.left() - pane.left(), pane.right() - body.right());
        assert!(
            (left - right).abs() < px(1.),
            "{width}: {left:?}, {right:?}"
        );
        assert!(body.size.width > px(580.), "{width}: {:?}", body.size.width);
    }
}

/// "What's New" in the menu always shows something. Without a line no place in
/// the sidebar is the chosen one.
#[gpui::test]
fn the_menu_opens_it_at_any_time(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    assert_eq!(app.line(cx), None);
    app.dispatch(cx, &OpenWhatsNew);
    assert!(app.shows_news(cx));
    assert_eq!(app.line(cx), None);
    app.keys(cx, "down");
    let is = |cx: &mut TestAppContext| {
        let pane = app.news_pane(cx).expect("the page");
        (
            pane.entity_id(),
            pane.read_with(cx, |pane, _| pane.at_now()),
        )
    };
    let before = is(cx);
    app.dispatch(cx, &OpenWhatsNew);
    assert_eq!(is(cx), before, "and again it is the same page");
    app.click_on(cx, "fp-news-back");
    assert!(!app.shows_news(cx));
}

/// The search is a place somebody was at as well. It is as it was.
#[gpui::test]
fn back_gives_the_search_back(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.keys(cx, "cmd-f");
    app.keys(cx, "n h q");
    let found = app.shown(cx);
    app.dispatch(cx, &OpenWhatsNew);
    assert!(app.shows_news(cx));
    // Another page in its place leads back to the same.
    app.update_is(cx, UpdateStatus::Available(fake::info("1.0.1")));
    app.ask(cx, offer("1.0.1"));
    assert_eq!(app.news_title(cx), "Version 1.0.1 is available");
    app.keys(cx, "escape");
    let (query, has_keys) = app.with(cx, |view, window, cx| {
        (
            view.vm.query().to_string(),
            view.search_has_focus(window, cx),
        )
    });
    assert_eq!(query, "nhq");
    assert!(has_keys);
    assert_eq!(app.shown(cx), found);
}

/// Whatever leads to something in the vault closes the page.
#[gpui::test]
fn a_way_into_the_vault_closes_it(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let id = app.id(cx, "NHP 100");
    let trash = app.place_row(cx, Zone::Foot, "Trash");
    let (vault, folder) = app.state.read_with(cx, |state, _| {
        let vault = state.open_vault().expect("an open vault");
        let folder = vault.snapshot().root.groups[0].id.clone();
        (vault.path().to_path_buf(), SharedString::from(folder))
    });
    type Way<'a> = &'a dyn Fn(&mut TestAppContext);
    let ways: [Way<'_>; 9] = [
        // A place, and the search.
        &|cx| app.click(cx, trash),
        &|cx| app.keys(cx, "cmd-f"),
        &|cx| {
            app.with(cx, |view, window, cx| view.open_security(window, cx));
        },
        // A link that leads to an entry.
        &|cx| {
            app.state.update(cx, |state, cx| {
                state.show_entry(id.as_str(), cx);
            });
            cx.run_until_parked();
        },
        // Words in the head of the list.
        &|cx| {
            app.with(cx, |view, _, cx| view.say("It did not work", cx));
        },
        // An entry, a link from one to another, and the vault that shows.
        &|cx| app.with(cx, |view, window, cx| view.pick(&id, window, cx)),
        &|cx| app.with(cx, |view, window, cx| view.show_entry(&id, window, cx)),
        &|cx| {
            app.with(cx, |view, window, cx| {
                view.open_vault(vault.clone(), window, cx);
            });
        },
        // A folder that goes into the trash: the way back is in that head.
        &|cx| {
            app.with(cx, |view, window, cx| {
                view.delete_folder(&folder, window, cx);
            });
        },
    ];
    for (number, way) in ways.into_iter().enumerate() {
        app.dispatch(cx, &OpenWhatsNew);
        assert!(app.shows_news(cx), "way {number}");
        way(cx);
        assert!(!app.shows_news(cx), "way {number}");
    }
}

/// Whatever takes the page away, its line in the sidebar can be pressed again
/// at once, and no place is chosen beside another one.
#[gpui::test]
fn every_way_out_gives_the_line_back(cx: &mut TestAppContext) {
    RUNS.set(Some((1, 0, 0)));
    fake::reset();
    let app = open(cx, consultant());
    let id = app.id(cx, "NHP 100");
    app.update_is(cx, UpdateStatus::Available(fake::info("1.0.1")));
    type Way<'a> = &'a dyn Fn(&mut MainView, &mut Window, &mut Context<MainView>);
    let ways: [Way<'_>; 6] = [
        &|view, window, cx| view.close_news(window, cx),
        &|view, _, cx| view.say("It did not work", cx),
        &|view, window, cx| view.focus_search(window, cx),
        &|view, window, cx| view.pick(&id, window, cx),
        &|view, window, cx| view.open_security(window, cx),
        // Any other one there may be.
        &|view, _, cx| {
            view.leave_news(cx);
        },
    ];
    for (number, way) in ways.into_iter().enumerate() {
        app.ask(cx, offer("1.0.1"));
        assert!(app.shows_news(cx), "way {number}");
        assert_eq!(app.line(cx).as_deref(), Some("Version 1.0.1 is available"));
        app.with(cx, way);
        assert!(!app.shows_news(cx), "way {number}");
        let line = app.line(cx);
        assert_eq!(
            line.as_deref(),
            Some("Install version 1.0.1"),
            "way {number}"
        );
    }
}

/// An update that was withdrawn has no page. The one that is there stays, and
/// so does the way back from it.
#[gpui::test]
fn what_was_withdrawn_takes_no_page_away(cx: &mut TestAppContext) {
    let app = updated(cx);
    app.keys(cx, "cmd-f");
    app.dispatch(cx, &OpenWhatsNew);
    app.with(cx, |view, window, cx| {
        view.open_news(offer("1.0.1"), window, cx);
    });
    assert!(app.shows_news(cx));
    assert_eq!(app.news_title(cx), "New in version 1.0");
    assert_eq!(app.line(cx).as_deref(), Some("New in version 1.0"));
    app.keys(cx, "escape");
    let searches = app.with(cx, |view, window, cx| view.search_has_focus(window, cx));
    assert!(searches);
}

/// The lock takes the page with it, and so does another vault. The line has
/// been read then.
#[gpui::test]
fn a_lock_closes_it(cx: &mut TestAppContext) {
    let app = updated(cx);
    app.click_on(cx, "fp-hint-line");
    app.lock(cx);
    assert_eq!(app.news_pane(cx), None);
    assert_eq!(app.overlay(cx), Overlay::None);
    app.unlock(cx, "Work", consultant());
    assert!(!app.shows_news(cx));
    assert_eq!(app.line(cx), None);

    app.dispatch(cx, &OpenWhatsNew);
    assert!(app.shows_news(cx));
    app.unlock(cx, "Other", consultant());
    assert!(!app.shows_news(cx));
}

// ------------------------------------------------------- the entry behind --

/// An entry is still selected behind the page, and no key means it.
#[gpui::test]
fn no_key_means_the_entry_behind_the_page(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.lock_screen_is_gone(cx);
    let key = app.pick(cx, "NHQ 100");
    app.dispatch(cx, &OpenWhatsNew);
    let pressed = [
        "cmd-c",
        "cmd-shift-c",
        "alt-cmd-c",
        "cmd-shift-l",
        "cmd-shift-u",
        "cmd-e",
        "cmd-d",
        "cmd-y",
        "cmd-backspace",
        "cmd-shift-t",
        "enter",
        "ctrl-enter",
        "x",
    ];
    for (number, keys) in pressed.into_iter().enumerate() {
        app.keys(cx, keys);
        assert!(app.shows_news(cx), "press {number}");
        assert!(app.copied().is_none(), "press {number}");
        assert_eq!(app.overlay(cx), Overlay::None, "press {number}");
        assert_eq!(app.in_trash(cx, &key), Some(false), "press {number}");
        assert!(!app.asks(cx), "press {number}");
    }
    assert_eq!(launches().len(), 0);
    app.keys(cx, "escape");
    assert_eq!(app.shown(cx), Some(key));
    app.keys(cx, "cmd-c");
    assert_eq!(app.copied().as_deref(), Some("NWEISS_TEST"));
}

/// The entry is on the screen again with the next frame, and a press that came
/// before it means nothing there.
#[gpui::test]
fn a_press_before_the_next_frame_means_nothing(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.lock_screen_is_gone(cx);
    app.pick(cx, "NHQ 100");
    app.keys(cx, "cmd-backspace");
    app.pick(cx, "NHP 100");
    let means = |cx: &mut TestAppContext, closes: bool| {
        app.with(cx, |view, window, cx| {
            if closes {
                view.close_news(window, cx);
            }
            let now = cx.background_executor().now();
            let entry = view.means_the_entry(now, window, cx);
            let buttons = view.means_the_buttons(now, window, cx);
            assert_eq!(entry, buttons, "its buttons go with it");
            (entry, view.means_the_undo(now, window, cx).is_some())
        })
    };
    app.wait(cx, Duration::from_secs(1));
    assert_eq!(means(cx, false), (true, true));
    app.dispatch(cx, &OpenWhatsNew);
    app.wait(cx, Duration::from_secs(1));
    assert_eq!(means(cx, false), (false, false));
    assert_eq!(means(cx, true), (false, false));
    app.wait(cx, Duration::from_secs(1));
    assert_eq!(means(cx, false), (true, true));
}

/// The large button of "Security" is behind the page as well, and Return is
/// not for it.
#[gpui::test]
fn the_large_button_behind_the_page_means_nothing(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.lock_screen_is_gone(cx);
    app.with(cx, |view, window, cx| view.open_security(window, cx));
    let means = |cx: &mut TestAppContext| {
        app.wait(cx, Duration::from_secs(1));
        app.with(cx, |view, window, cx| {
            let now = cx.background_executor().now();
            view.means_the_advice(now, window, cx).is_some()
        })
    };
    assert!(means(cx));
    app.dispatch(cx, &OpenWhatsNew);
    assert!(!means(cx));
    app.keys(cx, "escape");
    assert!(means(cx));
}

/// ⌘Z takes back what the head of the list says, and that is not there.
#[gpui::test]
fn nothing_is_taken_back_behind_the_page(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.lock_screen_is_gone(cx);
    let key = app.pick(cx, "NHQ 100");
    app.keys(cx, "cmd-backspace");
    assert_eq!(app.in_trash(cx, &key), Some(true));
    app.dispatch(cx, &OpenWhatsNew);
    app.keys(cx, "cmd-z");
    assert_eq!(app.in_trash(cx, &key), Some(true));
    app.keys(cx, "escape cmd-z");
    assert_eq!(app.in_trash(cx, &key), Some(false));
}

/// A password that shows, a question and an open menu end with the page. A
/// question that is asked again is asked where somebody sees it.
#[gpui::test]
fn what_was_open_is_closed_first(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.lock_screen_is_gone(cx);
    app.pick(cx, "NHP 100");
    app.keys(cx, "cmd-y");
    let shows = |cx: &mut TestAppContext| {
        app.view
            .read_with(cx, |view, _| view.vm.next_end().is_some())
    };
    assert!(shows(cx));
    app.dispatch(cx, &OpenWhatsNew);
    assert!(!shows(cx), "nothing of it comes back with the entry");
    app.keys(cx, "escape enter");
    assert!(app.asks(cx), "a production system");
    app.dispatch(cx, &OpenWhatsNew);
    assert!(!app.asks(cx));
    app.keys(cx, "enter");
    assert!(app.shows_news(cx));
    assert_eq!(launches().len(), 0);

    let key = app.id(cx, "NHQ 100");
    app.with(cx, |view, window, cx| view.pick(&key, window, cx));
    app.keys(cx, "cmd-backspace");
    app.with(cx, |view, window, cx| {
        view.go_to(Place::Trash, window, cx);
        view.pick(&key, window, cx);
        view.run(&key, VmDoes::DeleteForever, window, cx);
    });
    let asks =
        |cx: &mut TestAppContext| app.view.read_with(cx, |view, _| view.asks_to_delete(&key));
    assert!(asks(cx), "whether to delete it for good");
    app.dispatch(cx, &OpenWhatsNew);
    assert!(!asks(cx));
}

/// A menu is open for a moment only, so the page closes it, and Escape closes
/// one that came after the page before it closes the page.
#[gpui::test]
fn a_menu_and_the_page_go_one_after_the_other(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.lock_screen_is_gone(cx);
    let menu = |cx: &mut TestAppContext| app.view.read_with(cx, |view, _| view.menu.is_some());
    let opens = |cx: &mut TestAppContext| {
        app.with(cx, |view, window, cx| {
            let folder = view.state.read_with(cx, |state, _| {
                let vault = state.open_vault().expect("an open vault");
                vault.snapshot().root.groups[0].id.clone()
            });
            let about = Subject::Folder(folder.into());
            view.open_row_menu(about, point(px(20.), px(20.)), None, window, cx);
        });
        assert!(menu(cx));
    };
    opens(cx);
    app.with(cx, |view, window, cx| {
        view.open_news(About::Running, window, cx);
        assert!(
            view.menu.is_none(),
            "at once: a key can come before a frame"
        );
    });
    assert!(app.shows_news(cx));

    opens(cx);
    app.keys(cx, "escape");
    assert!(!menu(cx));
    assert!(app.shows_news(cx), "one thing at a time");
    app.keys(cx, "escape");
    assert!(!app.shows_news(cx));
}

/// The name of a new folder is kept, as it is wherever somebody goes from
/// there, also when the settings ask for the page.
#[gpui::test]
fn a_name_that_was_written_is_kept(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.lock_screen_is_gone(cx);
    app.keys(cx, "cmd-shift-n t w o");
    app.ask(cx, About::Running);
    assert!(app.shows_news(cx));
    assert!(app.news_have_the_keys(cx));
    assert!(app.view.read_with(cx, |view, _| view.naming.is_none()));
    assert!(app.folder(cx, "two").is_some());
}

/// Whether the keyboard is nowhere or in the window itself: a letter starts no
/// search behind the page, and an arrow key moves nothing there.
#[gpui::test]
fn no_key_reaches_the_list_behind_the_page(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.lock_screen_is_gone(cx);
    let key = app.pick(cx, "NHQ 100");
    app.dispatch(cx, &OpenWhatsNew);
    for nowhere in [true, false] {
        app.with(cx, |view, window, cx| {
            if nowhere {
                window.blur(cx);
            } else {
                window.focus(&view.host.focus, cx);
            }
            assert!(!view.keys_mean_the_list(window, cx));
        });
        app.keys(cx, "down n");
        assert!(app.shows_news(cx));
        assert_eq!(app.shown(cx).as_ref(), Some(&key));
        let query = app
            .view
            .read_with(cx, |view, _| view.vm.query().to_string());
        assert_eq!(query, "");
    }
}

/// A new entry from here goes where one without a folder goes. The folder and
/// the search behind the page are nothing somebody sees.
#[gpui::test]
fn a_new_entry_knows_nothing_of_what_is_behind(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.lock_screen_is_gone(cx);
    app.keys(cx, "cmd-f");
    app.keys(cx, "z z z");
    app.dispatch(cx, &OpenWhatsNew);
    let begins = app.with(cx, |view, window, cx| view.of_a_new_entry(window, cx));
    let (title, folder) = begins.expect("a new entry");
    assert_eq!((title.as_ref(), folder), ("", None));
    app.keys(cx, "escape escape");
    let folder = app.state.read_with(cx, |state, _| {
        let vault = state.open_vault().expect("an open vault");
        vault.snapshot().root.groups[0].id.clone()
    });
    let begins = |cx: &mut TestAppContext| {
        let begins = app.with(cx, |view, window, cx| view.of_a_new_entry(window, cx));
        begins.expect("a new entry").1
    };
    app.with(cx, |view, window, cx| {
        view.go_to(Place::Group(folder.clone()), window, cx);
    });
    assert_eq!(begins(cx), Some(folder));
    app.dispatch(cx, &OpenWhatsNew);
    assert_eq!(begins(cx), None);
    app.keys(cx, "cmd-n");
    assert!(app.is_editing(cx));
    app.keys(cx, "escape");
    assert!(!app.shows_news(cx), "the form has taken its place");
    assert!(app.list_has_the_keys(cx));
}

// ------------------------------------------------------------- the line --

/// After × nobody has to look for the keyboard, and the line stays away.
#[gpui::test]
fn the_cross_takes_the_line_away(cx: &mut TestAppContext) {
    let app = updated(cx);
    app.click_on(cx, "fp-hint-hide");
    assert_eq!(app.line(cx), None);
    assert!(!app.shows_news(cx), "it opened nothing");
    assert!(app.list_has_the_keys(cx));
}

/// Pressed with a key, the row below the line has the keyboard then.
#[gpui::test]
fn after_the_cross_the_keyboard_is_on_the_row_below(cx: &mut TestAppContext) {
    let app = updated(cx);
    app.with(cx, |view, window, cx| {
        let by_key = ClickEvent::Keyboard(gpui::KeyboardClickEvent::default());
        view.hide_the_line(&by_key, window, cx);
    });
    assert_eq!(app.line(cx), None);
    let foot = Zone::Foot as usize;
    let has_keys = app.with(cx, |view, window, _| {
        view.zone_focus[foot].is_focused(window)
    });
    assert!(has_keys, "the row under it has the keyboard");
}

/// The same after the page that the line leads to: the line is not there any
/// more when somebody comes back from it with the keyboard.
#[gpui::test]
fn after_the_page_the_keyboard_is_on_the_row_below(cx: &mut TestAppContext) {
    let app = updated(cx);
    let foot = Zone::Foot as usize;
    let on_the_row = |cx: &mut TestAppContext| {
        app.with(cx, |view, window, _| {
            view.zone_focus[foot].is_focused(window)
        })
    };
    app.with(cx, |view, window, cx| {
        window.focus(&view.zone_focus[foot], cx);
    });
    // Over the × to the line.
    app.keys(cx, "shift-tab shift-tab");
    app.tap(cx, "enter");
    assert!(app.shows_news(cx));
    assert!(app.news_have_the_keys(cx));
    app.keys(cx, "escape");
    assert!(!app.shows_news(cx));
    assert_eq!(app.line(cx), None);
    assert!(on_the_row(cx));

    let cursor = |cx: &mut TestAppContext| app.view.read_with(cx, |view, _| view.cursors[foot]);
    let before = cursor(cx);
    app.keys(cx, "down");
    assert!(
        on_the_row(cx) && cursor(cx) != before,
        "it moves on from there"
    );
    app.keys(cx, "tab");
    assert!(!on_the_row(cx));
    assert!(app.with(cx, |_, window, cx| window.focused(cx).is_some()));
}

/// One line at a time. While somebody reads the page nothing takes the place
/// of its line, not even an update.
#[gpui::test]
fn an_update_waits_until_the_page_is_read(cx: &mut TestAppContext) {
    let app = updated(cx);
    app.click_on(cx, "fp-hint-line");
    app.update_is(cx, UpdateStatus::Available(fake::info("1.0.1")));
    assert_eq!(app.line(cx).as_deref(), Some("New in version 1.0"));
    assert_eq!(app.news_title(cx), "New in version 1.0", "nor of the page");
    app.keys(cx, "escape");
    assert_eq!(app.line(cx).as_deref(), Some("Install version 1.0.1"));
}

// ------------------------------------------------------------ an update --

/// The page goes with the update: the button, the download, the restart. Its
/// line is the chosen place, and no button that installs.
#[gpui::test]
fn the_page_about_an_update_follows_it(cx: &mut TestAppContext) {
    RUNS.set(Some((1, 0, 0)));
    fake::reset();
    let app = open(cx, consultant());
    let info = fake::info("1.0.1");
    app.update_is(cx, UpdateStatus::Available(info.clone()));
    app.ask(cx, offer("1.0.1"));
    assert_eq!(app.news_title(cx), "Version 1.0.1 is available");
    assert_eq!(app.line(cx).as_deref(), Some("Version 1.0.1 is available"));
    app.click_on(cx, "fp-hint-line");
    assert_eq!(fake::installed().len(), 0, "the line does not install");

    app.update_is(
        cx,
        UpdateStatus::Downloading {
            info: info.clone(),
            progress: 0.4,
        },
    );
    assert!(app.at(cx, "fp-news-loads").is_some());
    app.update_is(cx, UpdateStatus::ReadyToRestart(info.clone()));
    assert_eq!(app.at(cx, "fp-news-loads"), None);
    assert!(app.at(cx, "fp-main-action").is_some());
    let failed = UpdateStatus::InstallFailed {
        info,
        trouble: Trouble::NotReached,
        reason: String::new(),
        release_changed: false,
    };
    app.update_is(cx, failed);
    assert_eq!(app.line(cx).as_deref(), Some("Update not installed"));

    // GitHub has withdrawn it.
    app.update_is(cx, UpdateStatus::Idle);
    assert!(!app.shows_news(cx));
    assert_eq!(app.line(cx), None);
}

/// What failed after somebody asked for it does not go without a word. A press
/// on the line leads to the page that says why, with another try on it. The
/// line stays: there is still something to do.
#[gpui::test]
fn what_was_not_installed_leads_to_its_page(cx: &mut TestAppContext) {
    RUNS.set(Some((1, 0, 0)));
    fake::reset();
    let app = open(cx, consultant());
    let key = app.pick(cx, "NHQ 100");
    let failed = UpdateStatus::InstallFailed {
        info: fake::info("1.0.1"),
        trouble: Trouble::WrongPlace,
        reason: "/Volumes/geheim".into(),
        release_changed: false,
    };
    app.update_is(cx, failed);
    let sign = "fp-hint-sign Failed";
    assert_eq!(app.line(cx).as_deref(), Some("Update not installed"));
    assert!(app.at(cx, sign).is_some());

    app.click_on(cx, "fp-hint-line");
    assert_eq!(app.overlay(cx), Overlay::None, "and not to the settings");
    assert!(app.shows_news(cx));
    assert!(app.news_have_the_keys(cx));
    assert_eq!(app.news_title(cx), "Version 1.0.1 could not be installed");
    let pane = app.news_pane(cx).expect("the page");
    pane.read_with(cx, |pane, _| {
        let sentence = pane.words().sentence.clone().expect("why");
        assert!(sentence.contains("Applications"));
        assert!(!sentence.contains("geheim"));
    });
    assert_eq!(app.line(cx).as_deref(), Some("Update not installed"));
    assert!(app.at(cx, sign).is_some(), "the same sign on its place");
    app.click_on(cx, "fp-main-action");
    assert_eq!(fake::installed().len(), 1, "another try");

    app.keys(cx, "escape");
    assert_eq!(app.shown(cx), Some(key));
    assert_eq!(app.line(cx).as_deref(), Some("Update not installed"));
}

/// Nobody knows which version is in its place: the page names the copy of the
/// app that was kept and shows it in Finder, as long as it is there. There is
/// no other try, which could take it away.
#[gpui::test]
fn the_copy_that_was_kept_can_be_found(cx: &mut TestAppContext) {
    RUNS.set(Some((1, 0, 0)));
    fake::reset();
    let app = open(cx, consultant());
    let kept = "/Applications/.ferrispass-update-Ab12Cd/FerrisPass.app";
    let failed = UpdateStatus::InstallFailed {
        info: fake::info("1.0.1"),
        trouble: Trouble::Unresolved { kept: kept.into() },
        reason: String::new(),
        release_changed: false,
    };
    app.update_is(cx, failed);
    shown::there_is(&[kept]);
    app.click_on(cx, "fp-hint-line");
    let pane = app.news_pane(cx).expect("the page");
    let act = |cx: &mut TestAppContext| {
        pane.read_with(cx, |pane, _| {
            let (_, words) = pane.words().act.clone()?;
            Some(words.to_string())
        })
    };
    let sentence =
        |cx: &mut TestAppContext| pane.read_with(cx, |pane, _| pane.words().sentence.clone());
    let put_back = "If FerrisPass no longer starts, drag this copy to its old place.";
    assert!(sentence(cx).is_some_and(|words| words.ends_with(put_back)));
    assert_eq!(act(cx).as_deref(), Some("Show in Finder"));
    app.tap(cx, "enter");
    assert_eq!(shown::take(), [] as [PathBuf; 0], "Return is not its key");
    app.click_on(cx, "fp-main-action");
    assert_eq!(shown::take(), [PathBuf::from(kept)]);

    // It was put back in its place, and nobody has come back to this window.
    shown::there_is(&[]);
    app.click_on(cx, "fp-main-action");
    assert_eq!(shown::take(), [] as [PathBuf; 0]);
    assert_eq!(act(cx), None);
    assert_eq!(app.at(cx, "fp-main-action"), None);
    assert!(sentence(cx).is_some_and(|words| words.ends_with(&format!("{kept}."))));

    shown::there_is(&[kept]);
    app.see(cx).deactivate_window();
    app.with(cx, |_, window, _| window.activate_window());
    cx.run_until_parked();
    assert_eq!(act(cx).as_deref(), Some("Show in Finder"));
    assert_eq!(fake::installed().len(), 0);
}

/// Return installs what the page shows, once, wherever the keyboard is on it
/// that is no button. A Return that is held down since before does nothing.
#[gpui::test]
fn return_installs_the_update(cx: &mut TestAppContext) {
    RUNS.set(Some((1, 0, 0)));
    fake::reset();
    let app = open(cx, consultant());
    app.update_is(cx, UpdateStatus::Available(fake::info("1.0.1")));
    app.ask(cx, offer("1.0.1"));
    app.wait(cx, QUESTION_RESTS);
    app.repeat(cx, "enter", 2);
    assert_eq!(fake::installed().len(), 0);
    app.down(cx, "enter");
    assert_eq!(fake::installed().len(), 1);
    app.up(cx, "enter");

    // After it could not be installed the button is a calm one, and Return is
    // not its key.
    assert!(app.shows_news(cx));
    app.tap(cx, "enter");
    assert_eq!(fake::installed().len(), 1);
    fake::next_install(Ok(()));
    app.click_on(cx, "fp-main-action");
    assert_eq!(fake::installed().len(), 2);
    app.wait(cx, Duration::from_secs(1));
    // The restart locks everything, so it is no matter of a key either.
    app.tap(cx, "enter");
    assert!(app.is_open(cx));
}

/// "What's new" in the settings opens the page. The second press of a Return
/// that came twice there is not for this page: nobody has seen it yet.
#[gpui::test]
fn return_twice_in_the_settings_only_opens_the_page(cx: &mut TestAppContext) {
    RUNS.set(Some((1, 0, 0)));
    fake::reset();
    let app = open(cx, consultant());
    app.update_is(cx, UpdateStatus::Available(fake::info("1.0.1")));
    app.ask(cx, offer("1.0.1"));
    app.tap(cx, "enter");
    assert_eq!(fake::installed().len(), 0);
    app.wait(cx, QUESTION_RESTS);
    app.tap(cx, "enter");
    assert_eq!(fake::installed().len(), 1);
}

/// The update could not be installed, and just as it is there again, before
/// anybody has seen the button for it, somebody presses Return.
#[gpui::test]
fn return_means_a_button_that_has_been_there_for_a_moment(cx: &mut TestAppContext) {
    RUNS.set(Some((1, 0, 0)));
    fake::reset();
    let app = open(cx, consultant());
    let info = fake::info("1.0.1");
    let failed = UpdateStatus::InstallFailed {
        info: info.clone(),
        trouble: Trouble::NotReached,
        reason: String::new(),
        release_changed: false,
    };
    app.update_is(cx, failed);
    app.ask(cx, offer("1.0.1"));
    app.tap(cx, "enter");
    app.update_is(cx, UpdateStatus::Available(info));
    app.tap(cx, "enter");
    assert_eq!(fake::installed().len(), 0);
    app.wait(cx, QUESTION_RESTS);
    app.tap(cx, "enter");
    assert_eq!(fake::installed().len(), 1);
}

/// Somebody was in the settings meanwhile, and Return comes twice on "What's
/// new" there. The page was open before, and the second one still means nothing
/// on it.
#[gpui::test]
fn return_waits_again_after_another_window(cx: &mut TestAppContext) {
    RUNS.set(Some((1, 0, 0)));
    fake::reset();
    let app = open(cx, consultant());
    app.update_is(cx, UpdateStatus::Available(fake::info("1.0.1")));
    app.ask(cx, offer("1.0.1"));
    app.wait(cx, QUESTION_RESTS);
    app.with(cx, |_, window, _| window.activate_window());
    cx.run_until_parked();
    let other = cx.add_empty_window();
    other.update(|window, _| window.activate_window());
    cx.run_until_parked();
    app.wait(cx, QUESTION_RESTS);
    app.ask(cx, offer("1.0.1"));
    app.with(cx, |_, window, _| window.activate_window());
    cx.run_until_parked();
    app.tap(cx, "enter");
    assert_eq!(fake::installed().len(), 0);
    app.wait(cx, QUESTION_RESTS);
    app.tap(cx, "enter");
    assert_eq!(fake::installed().len(), 1);
}

/// The same with something that lay over the page and went with a Return.
#[gpui::test]
fn return_waits_again_after_a_dialog(cx: &mut TestAppContext) {
    RUNS.set(Some((1, 0, 0)));
    fake::reset();
    let app = open(cx, consultant());
    app.update_is(cx, UpdateStatus::Available(fake::info("1.0.1")));
    app.ask(cx, offer("1.0.1"));
    app.wait(cx, QUESTION_RESTS);
    app.open_dialog(cx);
    assert!(app.shows_news(cx), "under the dialog");
    app.wait(cx, QUESTION_RESTS);
    app.close_dialog(cx);
    assert!(app.news_have_the_keys(cx));
    app.tap(cx, "enter");
    assert_eq!(fake::installed().len(), 0);
    app.wait(cx, QUESTION_RESTS);
    app.tap(cx, "enter");
    assert_eq!(fake::installed().len(), 1);
}

/// Return on another button is for that button.
#[gpui::test]
fn return_on_back_goes_back(cx: &mut TestAppContext) {
    RUNS.set(Some((1, 0, 0)));
    fake::reset();
    let app = open(cx, consultant());
    app.update_is(cx, UpdateStatus::Available(fake::info("1.0.1")));
    app.ask(cx, offer("1.0.1"));
    app.keys(cx, "shift-tab");
    assert!(!app.news_have_the_keys(cx));
    app.tap(cx, "enter");
    assert!(!app.shows_news(cx));
    assert_eq!(fake::installed().len(), 0);
}

/// VoiceOver hears what has become of the update, and a download not more
/// often than once for each quarter.
#[gpui::test]
fn a_download_is_said_in_quarters(cx: &mut TestAppContext) {
    RUNS.set(Some((1, 0, 0)));
    fake::reset();
    let app = open(cx, consultant());
    let info = fake::info("1.0.1");
    app.update_is(cx, UpdateStatus::Available(info.clone()));
    app.ask(cx, offer("1.0.1"));
    let pane = app.news_pane(cx).expect("the page");
    let mut said = Vec::new();
    for progress in [0., 0.1, 0.24, 0.26, 0.4, 0.6, 0.61, 0.99] {
        let info = info.clone();
        app.update_is(cx, UpdateStatus::Downloading { info, progress });
        said.push(pane.read_with(cx, |pane, _| pane.said()).expect("words"));
    }
    app.update_is(cx, UpdateStatus::ReadyToRestart(info));
    said.push(pane.read_with(cx, |pane, _| pane.said()).expect("words"));
    let title = |number: usize| said[number].clone();
    assert_eq!(said[..3], [title(0), title(0), title(0)]);
    assert!(said[3].contains("26%") && said[4] == said[3], "{said:?}");
    assert!(said[5].contains("60%") && said[6] == said[5], "{said:?}");
    assert!(said[7].contains("99%"), "{said:?}");
    assert_eq!(said[8], app.news_title(cx));
}

/// A press means the version whose words were on the page when it was drawn.
/// Another one came just before it.
#[gpui::test]
fn a_press_means_the_version_that_was_shown(cx: &mut TestAppContext) {
    RUNS.set(Some((1, 0, 0)));
    fake::reset();
    let app = open(cx, consultant());
    app.update_is(cx, UpdateStatus::Available(fake::info("1.0.1")));
    app.ask(cx, offer("1.0.1"));
    let pane = app.news_pane(cx).expect("the page");
    app.with(cx, |view, window, cx| {
        let newer = UpdateStatus::Available(fake::info("1.0.2"));
        view.state
            .update(cx, |state, cx| state.pretend_the_update_is(newer, cx));
        let install = Does::Act(Act::Install);
        pane.update(cx, |pane, cx| {
            pane.press(install, Some("1.0.1"), window, cx)
        });
    });
    assert_eq!(fake::installed().len(), 0);
    assert_eq!(app.news_title(cx), "Version 1.0.2 is available");
    // The page knows the newer one, and the last frame had the other words.
    app.with(cx, |_, window, cx| {
        let install = Does::Act(Act::Install);
        pane.update(cx, |pane, cx| {
            pane.press(install, Some("1.0.1"), window, cx)
        });
    });
    assert_eq!(fake::installed().len(), 0);
    app.wait(cx, QUESTION_RESTS);
    app.tap(cx, "enter");
    let installed = fake::installed();
    assert_eq!(installed.len(), 1);
    assert_eq!(installed[0].version, "1.0.2");
}

// ------------------------------------------------------ what it leads to --

#[gpui::test]
fn the_two_things_lead_where_they_say(cx: &mut TestAppContext) {
    let app = updated(cx);
    app.dispatch(cx, &OpenWhatsNew);
    app.with(cx, |view, window, cx| {
        let pane = view.whats_new.as_ref().expect("the page").pane.clone();
        let quick = Does::Try(ThingId::QuickAccess);
        pane.update(cx, |pane, cx| pane.press(quick, None, window, cx));
    });
    assert!(cx.update(|cx| panel::is_open(cx)), "over the window");
    assert!(app.news_pane(cx).is_some(), "and the page stays");
    cx.update(panel::close);
    cx.run_until_parked();

    app.with(cx, |view, window, cx| {
        let pane = view.whats_new.as_ref().expect("the page").pane.clone();
        let security = Does::Try(ThingId::Security);
        pane.update(cx, |pane, cx| pane.press(security, None, window, cx));
    });
    assert!(!app.shows_news(cx));
    let apart = app.view.read_with(cx, |view, _| view.vm.apart().is_some());
    assert!(apart, "on Security");
}

/// The one address of the page is the list of the versions, in the browser.
#[gpui::test]
fn every_version_is_on_the_web(cx: &mut TestAppContext) {
    let app = updated(cx);
    app.dispatch(cx, &OpenWhatsNew);
    assert_eq!(cx.opened_url(), None);
    app.with(cx, |view, window, cx| {
        let pane = view.whats_new.as_ref().expect("the page").pane.clone();
        pane.update(cx, |pane, cx| {
            pane.press(Does::AllVersions, None, window, cx)
        });
    });
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://github.com/elias-tilegant/ferrispass/releases")
    );
}

/// The arrow keys go from version to version and unfold them, one at a time.
/// Everywhere else they scroll.
#[gpui::test]
fn the_arrow_keys_mean_the_versions_or_the_page(cx: &mut TestAppContext) {
    let app = updated(cx);
    app.dispatch(cx, &OpenWhatsNew);
    let pane = app.news_pane(cx).expect("the page");
    let state = |cx: &mut TestAppContext| pane.read_with(cx, |pane, _| pane.at_now());
    assert_eq!(state(cx), (px(0.), None));
    app.keys(cx, "down");
    assert!(state(cx).0 > px(0.));
    app.keys(cx, "up");
    assert_eq!(state(cx).0, px(0.));
    app.keys(cx, "pagedown");
    let page = state(cx).0;
    app.keys(cx, "end");
    assert!(state(cx).0 > page);
    app.keys(cx, "home");
    assert_eq!(state(cx).0, px(0.));

    app.with(cx, |_, window, cx| {
        let first = pane.read(cx).first_version();
        window.focus(&first, cx);
    });
    app.keys(cx, "right");
    let first = state(cx).1;
    assert!(first.is_some());
    app.keys(cx, "right");
    assert_eq!(state(cx).1, first, "it is unfolded already");
    app.keys(cx, "down right");
    let second = state(cx).1;
    assert!(second.is_some() && second != first, "one at a time");
    app.keys(cx, "left");
    assert_eq!(state(cx).1, None);

    // What unfolds at the end of the page comes into the window.
    app.keys(cx, "end down down down right");
    assert!(state(cx).1.is_some());
    let texts = app.at(cx, "fp-older-texts").expect("what it says");
    let page = app.at(cx, "fp-news").expect("the page");
    assert!(texts.bottom() <= page.bottom(), "{texts:?} in {page:?}");
    app.keys(cx, "left");
    app.keys(cx, "up up up right");
    assert_eq!(state(cx).1, first, "the first one is the last stop");
    app.keys(cx, "escape");
    assert!(!app.shows_news(cx));
}

/// A version without details is a line to read. The keyboard would be nowhere
/// on it, so the arrow keys go on to the next one, or stay.
#[gpui::test]
fn the_arrow_keys_skip_a_version_without_details(cx: &mut TestAppContext) {
    let app = updated(cx);
    app.dispatch(cx, &OpenWhatsNew);
    let pane = app.news_pane(cx).expect("the page");
    let versions = pane.read_with(cx, |pane, _| {
        let earlier = pane.words().earlier.iter();
        earlier.map(|it| it.version.clone()).collect::<Vec<_>>()
    });
    assert_eq!(versions.len(), 3);
    app.with(cx, |_, window, cx| {
        pane.update(cx, |pane, cx| {
            pane.without_details(1);
            window.focus(&pane.first_version(), cx);
            cx.notify();
        });
    });
    let unfolds = |cx: &mut TestAppContext| {
        app.keys(cx, "right");
        let version = pane.read_with(cx, |pane, _| pane.at_now().1);
        app.keys(cx, "left");
        version
    };
    app.keys(cx, "down");
    assert_eq!(unfolds(cx).as_ref(), Some(&versions[2]));
    app.keys(cx, "up");
    assert_eq!(unfolds(cx).as_ref(), Some(&versions[0]));
    pane.update(cx, |pane, cx| {
        pane.without_details(2);
        cx.notify();
    });
    app.keys(cx, "down");
    assert_eq!(
        unfolds(cx).as_ref(),
        Some(&versions[0]),
        "there is no other"
    );
}

/// Another language in the settings is there with the next frame, and nobody
/// is told that the title is another one.
#[gpui::test]
fn it_speaks_the_language_that_is_set(cx: &mut TestAppContext) {
    let app = updated(cx);
    app.dispatch(cx, &OpenWhatsNew);
    shown_in::with(Language::German, || {
        app.with(cx, |_, window, _| window.refresh());
        assert_eq!(app.news_title(cx), "Neu in Version 1.0");
        let pane = app.news_pane(cx).expect("the page");
        assert_eq!(pane.read_with(cx, |pane, _| pane.said()), None);
        cx.run_until_parked();
        assert_eq!(actions::menu_titles(cx)[1], "Ablage", "the menus as well");
    });
}

/// A row about the trash is for somebody with a vault that has one.
#[gpui::test]
fn its_rows_go_with_the_vault_they_are_about(cx: &mut TestAppContext) {
    let app = updated(cx);
    app.unlock_as_well(cx, "Other", folders::folders_without_a_trash());
    app.dispatch(cx, &OpenWhatsNew);
    let pane = app.news_pane(cx).expect("the page");
    let has_it = |cx: &mut TestAppContext| {
        pane.read_with(cx, |pane, _| {
            pane.words().rows.iter().any(|row| row.label == "Deleting")
        })
    };
    assert!(has_it(cx), "the other vault is open too");
    app.state.update(cx, |state, cx| {
        state.remove_vault(&path("Work"), cx).expect("it goes");
    });
    cx.run_until_parked();
    assert!(app.shows_news(cx));
    assert!(!has_it(cx));
}

/// What the vaults say takes a look at all their entries. A download brings a
/// new state for every bit of it, and asks none of them again. A vault that
/// goes is a reason to ask.
#[gpui::test]
fn a_download_does_not_ask_the_vaults_again(cx: &mut TestAppContext) {
    RUNS.set(Some((1, 0, 0)));
    fake::reset();
    let app = open(cx, consultant());
    app.unlock_as_well(cx, "Other", folders::folders_without_a_trash());
    let info = fake::info("1.0.1");
    app.update_is(cx, UpdateStatus::Available(info.clone()));
    VAULTS_ASKED.take();
    app.ask(cx, offer("1.0.1"));
    assert_eq!(VAULTS_ASKED.take(), 1, "when it opens");
    let pane = app.news_pane(cx).expect("the page");
    for percent in 1..=99_u8 {
        let info = info.clone();
        let progress = (f32::from(percent) + 0.5) / 100.;
        app.update_is(cx, UpdateStatus::Downloading { info, progress });
        let shown = pane.read_with(cx, |pane, _| pane.words().loads.as_ref()?.percent);
        assert_eq!(shown, Some(percent), "and it follows");
    }
    app.update_is(cx, UpdateStatus::ReadyToRestart(info));
    app.with(cx, |_, window, _| window.refresh());
    assert_eq!(VAULTS_ASKED.take(), 0);

    app.state.update(cx, |state, cx| {
        state.remove_vault(&path("Work"), cx).expect("it goes");
    });
    cx.run_until_parked();
    assert!(app.shows_news(cx));
    assert_eq!(VAULTS_ASKED.take(), 1, "other vaults are open");
}

/// Settings and the menu ask for it from outside the window, also while
/// another program is in front.
#[gpui::test]
fn it_can_be_asked_for_from_outside(cx: &mut TestAppContext) {
    let app = updated(cx);
    app.see(cx).deactivate_window();
    cx.update(|cx| crate::ui::windows::news::show(About::Running, cx));
    cx.run_until_parked();
    assert!(app.shows_news(cx));
    assert!(app.news_have_the_keys(cx));

    // An update takes the place of the page, and the keyboard its way back.
    app.update_is(cx, UpdateStatus::Available(fake::info("1.0.1")));
    cx.update(|cx| crate::ui::windows::news::show(offer("1.0.1"), cx));
    cx.run_until_parked();
    assert_eq!(app.news_title(cx), "Version 1.0.1 is available");
    app.keys(cx, "escape");
    assert!(!app.shows_news(cx), "there are not two of them");
    assert!(app.list_has_the_keys(cx));
}

/// A FerrisPass that stays open for days takes the line away as well, the
/// next time somebody looks.
#[gpui::test]
fn a_line_nobody_wants_goes_after_a_week(cx: &mut TestAppContext) {
    wall_clock_for_test::reset();
    let app = updated(cx);
    wall_clock_for_test::move_forward(Duration::from_secs(8 * 24 * 60 * 60));
    app.see(cx).deactivate_window();
    assert!(app.line(cx).is_some(), "not under the pointer");
    let window = app.window;
    window
        .update(cx, |_, window, _| window.activate_window())
        .expect("the window");
    cx.run_until_parked();
    assert_eq!(app.line(cx), None);
    // It went for good: a clock that is put right does not bring it back.
    wall_clock_for_test::reset();
    app.state.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert_eq!(app.line(cx), None);
}

// --------------------------------------------------------------- Ferris --

impl App {
    /// The app starts as this version and finds this, and its page opens.
    fn starts(&self, cx: &mut TestAppContext, runs: (u64, u64, u64), found: Found) {
        RUNS.set(Some(runs));
        self.state.update(cx, |state, cx| {
            state.pretend_an_update_from(found);
            cx.notify();
        });
        cx.run_until_parked();
        self.dispatch(cx, &OpenWhatsNew);
        assert!(self.shows_news(cx));
    }

    /// The next frame of the display, a bit later: whether something moves.
    fn he_moves(&self, cx: &mut TestAppContext) -> bool {
        self.wait(cx, Duration::from_millis(100));
        let next = |window: &mut Window, cx: &mut gpui::App| window.simulate_next_frame(cx);
        let asked = self.see(cx).update(next);
        cx.run_until_parked();
        asked > 0
    }
}

fn unlocked_before(version: &str) -> Found {
    let record = serde_json::json!({
        "version": version, "before": "none", "first_unlock": 1, "over": true, "highest": version,
    });
    Found::Record(serde_json::from_value(record).expect("a record"))
}

/// He stands there when all is well, and each time as the page means it.
#[gpui::test]
fn ferris_is_there_when_all_is_well(cx: &mut TestAppContext) {
    let on_the_chest = || FerrisMoment::back_to_where_you_were("", Holds::Key);
    let carries_it = || FerrisMoment::moved_house("");
    let sweeps = || FerrisMoment::swept("");
    type Told = ((u64, u64, u64), Found, Option<fn() -> FerrisMoment>);
    let told: [Told; 6] = [
        (
            (1, 0, 0),
            Found::Nothing { used_before: false },
            Some(on_the_chest),
        ),
        ((1, 0, 0), unlocked_before("0.9.6"), Some(carries_it)),
        ((0, 9, 4), unlocked_before("0.9.3"), Some(sweeps)),
        // With a hole that is closed, and with something that could be lost.
        ((1, 0, 0), Found::Nothing { used_before: true }, None),
        ((0, 9, 5), unlocked_before("0.9.4"), None),
        ((0, 9, 6), unlocked_before("0.9.5"), None),
    ];
    let app = updated(cx);
    for (at, (runs, found, moment)) in told.into_iter().enumerate() {
        app.starts(cx, runs, found);
        let is_there = app.at(cx, "fp-ferris").is_some();
        assert_eq!(is_there, moment.is_some(), "{at}");
        assert!(moment.is_none_or(|moment| moment().rests_there()), "{at}");
        app.keys(cx, "escape");
    }
}

/// Beside an update that did not go through for a harmless reason he is there
/// as well, whole and below the first line of the window. Not where the release
/// was not the one that was signed, or where nobody knows which one is there.
#[gpui::test]
fn ferris_stands_beside_a_harmless_reason(cx: &mut TestAppContext) {
    RUNS.set(Some((1, 0, 0)));
    fake::reset();
    let app = open(cx, consultant());
    let kept = || Trouble::Unresolved {
        kept: "/Applications/.ferrispass-update-Ab12Cd/FerrisPass.app".into(),
    };
    let tries_the_plug = || FerrisMoment::beside("", Snag::NoConnection);
    type Told = (Trouble, Option<fn() -> FerrisMoment>);
    let told: [Told; 5] = [
        (Trouble::NotReached, Some(tries_the_plug)),
        (Trouble::WrongPlace, Some(|| FerrisMoment::moved_house(""))),
        (Trouble::NotReplaced, Some(|| FerrisMoment::swept(""))),
        (Trouble::NotVerified, None),
        (kept(), None),
    ];
    for (trouble, moment) in told {
        let failed = UpdateStatus::InstallFailed {
            info: fake::info("1.0.1"),
            trouble: trouble.clone(),
            reason: String::new(),
            release_changed: false,
        };
        app.update_is(cx, failed);
        if !app.shows_news(cx) {
            app.click_on(cx, "fp-hint-line");
        }
        let him = app.at(cx, "fp-ferris");
        assert_eq!(him.is_some(), moment.is_some(), "{trouble:?}");
        assert!(moment.is_none_or(|moment| moment().rests_there()));
        if let Some(him) = him.filter(|_| trouble == Trouble::NotReached) {
            // The letters of the tests are wide, and the title takes two lines.
            // In the app it has one, and he has to fit beside that.
            let [head, title] = ["fp-news-head", "fp-news-title"]
                .map(|part| app.at(cx, part).expect("the head").size.height);
            let least = px(8.) + head - title / 2.;
            assert!(him.size.height <= least, "{him:?} in {least:?}");
        }
    }
}

/// He moves after a click, and not under a dialog.
#[gpui::test]
fn ferris_keeps_still_under_a_dialog(cx: &mut TestAppContext) {
    let app = updated(cx);
    app.lock_screen_is_gone(cx);
    cx.update(|cx| cx.set_reduce_motion(false));
    app.starts(cx, (0, 9, 4), unlocked_before("0.9.3"));
    assert!(!app.he_moves(cx), "nothing by himself");
    app.click_on(cx, "fp-ferris");
    assert!(app.he_moves(cx) && !FerrisMoment::swept("").rests_there());

    app.state
        .update(cx, |state, cx| state.open_overlay(Overlay::NotSaved, cx));
    cx.run_until_parked();
    assert!(app.shows_news(cx), "under the dialog");
    app.he_moves(cx);
    assert!(FerrisMoment::swept("").rests_there());
}

// ---------------------------------------------------- what is in the way --

/// Nothing goes for the page: a draft in the editor, a decision.
#[gpui::test]
fn nothing_is_lost_for_the_page(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.lock_screen_is_gone(cx);
    app.state
        .update(cx, |state, cx| state.open_overlay(Overlay::NotSaved, cx));
    cx.run_until_parked();
    app.dispatch(cx, &OpenWhatsNew);
    assert_eq!(app.overlay(cx), Overlay::NotSaved);
    assert_eq!(app.news_pane(cx), None);
    // Nor does it come up under the dialog.
    app.with(cx, |view, window, cx| {
        view.open_news(About::Running, window, cx);
    });
    assert_eq!(app.news_pane(cx), None);
    app.close_dialog(cx);
    app.keys(cx, "cmd-n");
    app.keys(cx, "a b c");
    for _ in 0..3 {
        app.dispatch(cx, &OpenWhatsNew);
        assert!(app.asks_to_save(cx), "however often");
        assert_eq!(app.news_pane(cx), None);
    }
}

/// A dialog that only offers something makes room.
#[gpui::test]
fn a_dialog_without_anything_in_it_makes_room(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.lock_screen_is_gone(cx);
    app.open_dialog(cx);
    app.dispatch(cx, &OpenWhatsNew);
    assert_eq!(app.overlay(cx), Overlay::None);
    assert!(app.shows_news(cx));
    assert!(app.news_have_the_keys(cx));
    app.keys(cx, "escape");
    app.keys(cx, "cmd-n");
    app.dispatch(cx, &OpenWhatsNew);
    assert!(app.shows_news(cx), "an editor with nothing in it as well");
}

/// A failed save is said in the head of the list. While the page is there the
/// foot of the sidebar says it.
#[gpui::test]
fn a_failed_save_is_still_said(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.view.read_with(cx, |view, cx| {
        assert!(!view.says_what_failed(cx));
    });
    app.state.update(cx, |state, cx| {
        state.fail_save_for_test(SaveTrouble::NoRoom);
        cx.notify();
    });
    cx.run_until_parked();
    let says =
        |cx: &mut TestAppContext| app.view.read_with(cx, |view, cx| view.says_what_failed(cx));
    assert!(says(cx));
    app.dispatch(cx, &OpenWhatsNew);
    assert!(app.shows_news(cx));
    assert!(!says(cx), "so the foot of the sidebar does");
}

// ---------------------------------------------------------- while locked --

/// The menu shows the page over the lock screen, "Back" leads back there, and
/// a vault that opens meanwhile gets the page beside its sidebar.
#[gpui::test]
fn it_shows_while_everything_is_locked(cx: &mut TestAppContext) {
    RUNS.set(Some((1, 0, 0)));
    let app = open_locked(cx);
    app.dispatch(cx, &OpenWhatsNew);
    assert!(matches!(app.overlay(cx), Overlay::News(About::Running)));
    assert!(app.at(cx, "fp-news").is_some());
    app.keys(cx, "escape");
    assert_eq!(app.overlay(cx), Overlay::None);
    assert_eq!(app.at(cx, "fp-news"), None);

    app.dispatch(cx, &OpenWhatsNew);
    app.click_on(cx, "fp-news-back");
    assert_eq!(app.overlay(cx), Overlay::None);

    app.dispatch(cx, &OpenWhatsNew);
    app.unlock(cx, "Work", consultant());
    assert_eq!(app.overlay(cx), Overlay::None);
    assert!(app.shows_news(cx));
    app.lock(cx);
    assert_eq!(app.overlay(cx), Overlay::None, "locked, and no page");
    assert_eq!(app.news_pane(cx), None);
}
