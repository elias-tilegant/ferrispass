//! "Security" and "When someone leaves" in the window: what the keys and the
//! buttons do there, and which vault is shown.

use super::*;
use crate::ui::vm::main::{Apart, ListItem, SidebarItem};

/// Long and not a word.
const STRONG: [&str; 2] = ["kGx7#pQ!v2Lm9Rt", "Wz4%tB8&nH1@yCe"];

fn two_weak_ones() -> VaultDocument {
    vault(|root| {
        new("Garden").login("nora", "monkey12").add(root);
        new("Mail")
            .login("nora@example.org", "monkey13")
            .url("https://mail.example.org")
            .add(root);
        new("Bank").login("nora", STRONG[0]).add(root);
    })
}

fn click() -> ClickEvent {
    ClickEvent::default()
}

impl App {
    /// Goes to the page as a press on its row in the sidebar does.
    fn go_to_security(&self, cx: &mut TestAppContext) {
        self.with(cx, |view, window, cx| {
            view.open_row(&SidebarItem::Security, &click(), window, cx);
        });
        assert_eq!(self.apart(cx), Some(Apart::Security));
    }

    fn apart(&self, cx: &mut TestAppContext) -> Option<Apart> {
        self.view.read_with(cx, |view, _| view.vm.apart())
    }

    /// The list: heads in brackets, a check mark as a plus.
    fn lines(&self, cx: &mut TestAppContext) -> Vec<String> {
        self.view.read_with(cx, |view, _| {
            let list = view.vm.list().expect("a list");
            let line = |item: &ListItem| match item {
                ListItem::Head(name) => format!("[{name}]"),
                ListItem::Entry(row) => {
                    let done = row.apart.as_ref().is_some_and(|apart| apart.done);
                    format!("{}{}", row.title, if done { " +" } else { "" })
                }
                ListItem::End(end) => format!("> {}", end.words),
            };
            list.items.iter().map(line).collect()
        })
    }

    fn title(&self, cx: &mut TestAppContext) -> Option<String> {
        self.view.read_with(cx, |view, _| {
            let page = view.vm.page()?.entry()?;
            Some(page.title.to_string())
        })
    }

    fn headline(&self, cx: &mut TestAppContext) -> Option<String> {
        self.view
            .read_with(cx, |view, _| Some(view.vm.advice()?.headline.to_string()))
    }

    /// Another vault is unlocked and shown. The first one stays open.
    fn unlock_as_well(&self, cx: &mut TestAppContext, name: &str, document: VaultDocument) {
        self.state
            .update(cx, |state, cx| state.request_password(path(name), cx));
        cx.run_until_parked();
        self.unlock(cx, name, document);
        self.lock_screen_is_gone(cx);
    }

    fn vault_name(&self, cx: &mut TestAppContext) -> String {
        self.view
            .read_with(cx, |view, _| view.vault_name().to_string())
    }
}

#[gpui::test]
fn the_overview_begins_and_return_goes_through_the_list(cx: &mut TestAppContext) {
    let app = open(cx, two_weak_ones());
    app.pick(cx, "Bank");
    app.go_to_security(cx);
    assert_eq!(app.lines(cx), ["[Easy to guess]", "Garden", "Mail"]);
    assert_eq!(
        app.shown(cx),
        None,
        "the overview, and not the entry before"
    );
    assert!(app.at(cx, "fp-page-head").is_some());
    assert!(app.at(cx, "fp-side-note").is_some(), "to its end");

    app.keys(cx, "enter");
    assert_eq!(app.title(cx).as_deref(), Some("Garden"));
    assert!(app.at(cx, "fp-advice").is_some(), "with its notice");
    assert_eq!(app.headline(cx).as_deref(), Some("Easy to guess"));
    app.wait(cx, Duration::from_secs(2));
    app.keys(cx, "enter");
    let id = app.shown(cx).expect("an entry").as_str().to_string();
    assert_eq!(app.overlay(cx), Overlay::EditEntry { entry_id: id });
}

/// The entry stays with a check mark, and the next one is a key away.
#[gpui::test]
fn after_a_new_password_it_goes_on(cx: &mut TestAppContext) {
    let app = open(cx, two_weak_ones());
    app.go_to_security(cx);
    let garden = app.pick(cx, "Garden");
    app.view
        .update(cx, |view, cx| view.password_saved(garden.as_str(), cx));
    app.edit(cx, &garden, |draft| {
        draft.password = zeroize::Zeroizing::new(STRONG[1].into());
    });
    // These vaults have no file, so the first save fails.
    assert_eq!(app.lines(cx), ["[Easy to guess]", "Garden", "Mail"]);
    app.wait(cx, Duration::from_secs(2));
    app.keys(cx, "enter");
    assert_eq!(
        app.shown(cx),
        Some(garden.clone()),
        "there is no way on yet"
    );
    app.state.update(cx, |state, cx| {
        let vault = garden.in_vault().expect("open").vault;
        state.save_for_test(vault);
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(app.lines(cx), ["[Easy to guess]", "Garden +", "Mail"]);
    assert_eq!(app.shown(cx), Some(garden));
    app.wait(cx, Duration::from_secs(2));
    app.keys(cx, "enter");
    assert_eq!(app.title(cx).as_deref(), Some("Mail"));
    assert_eq!(app.overlay(cx), Overlay::None);
}

/// Return means the large button of the page, which is never "Sign in" here.
/// The button of the step signs in, and asks before a production system.
#[gpui::test]
fn return_signs_in_to_nothing_and_the_button_of_the_step_does(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.go_to_security(cx);
    for title in ["NHQ 100", "NHP 100", "Ticket portal"] {
        app.pick(cx, title);
        app.wait(cx, Duration::from_secs(2));
        app.keys(cx, "enter");
        assert!(launches().is_empty(), "{title}");
        assert!(matches!(app.overlay(cx), Overlay::EditEntry { .. }));
        app.close_dialog(cx);
    }

    app.pick(cx, "NHQ 100");
    app.wait(cx, Duration::from_secs(2));
    app.click_on(cx, "fp-quiet-verb");
    assert_eq!(launches().len(), 1);

    app.pick(cx, "NHP 100");
    app.wait(cx, Duration::from_secs(2));
    app.click_on(cx, "fp-quiet-verb");
    assert!(app.asks(cx), "it is a production system");
    app.wait(cx, Duration::from_secs(2));
    app.keys(cx, "enter");
    assert_eq!(launches().len(), 1, "Return is no answer here");
    assert!(app.asks(cx), "and takes no question away");
    assert_eq!(app.overlay(cx), Overlay::None);
    app.keys(cx, "escape");
    assert!(!app.asks(cx));
    assert_eq!(app.title(cx).as_deref(), Some("NHP 100"));
}

/// The vault changed and nothing is drawn yet: the button on the screen is
/// about an entry that is gone.
#[gpui::test]
fn return_means_what_was_on_the_screen(cx: &mut TestAppContext) {
    let app = open(cx, two_weak_ones());
    app.go_to_security(cx);
    let garden = app.pick(cx, "Garden");
    app.wait(cx, Duration::from_secs(2));
    app.with(cx, |view, window, cx| {
        view.state.update(cx, |state, _| {
            let deleted = state.document_for_test().delete_entry(garden.as_str());
            deleted.expect("deleted");
        });
        view.press_return_apart(window, cx);
    });
    assert_eq!(app.shown(cx), None, "the overview, and no neighbor");
    assert_eq!(app.lines(cx), ["[Easy to guess]", "Mail"]);
}

/// The button of the next page comes up under the mouse. The second half of a
/// double click does not mean that one.
#[gpui::test]
fn a_double_click_goes_one_step(cx: &mut TestAppContext) {
    let app = open(cx, two_weak_ones());
    app.go_to_security(cx);
    app.wait(cx, Duration::from_secs(2));
    app.click_on(cx, "fp-main-action");
    assert_eq!(app.title(cx).as_deref(), Some("Garden"));
    app.wait(cx, Duration::from_millis(150));
    app.click_on(cx, "fp-main-action");
    assert_eq!(app.overlay(cx), Overlay::None);
    app.wait(cx, Duration::from_secs(2));
    app.click_on(cx, "fp-main-action");
    assert!(matches!(app.overlay(cx), Overlay::EditEntry { .. }));
}

#[gpui::test]
fn escape_takes_one_step_back_at_a_time(cx: &mut TestAppContext) {
    let app = open(cx, two_weak_ones());
    app.go_to_security(cx);
    app.pick(cx, "Mail");
    app.keys(cx, "escape");
    assert_eq!(
        (app.shown(cx), app.apart(cx)),
        (None, Some(Apart::Security))
    );
    app.keys(cx, "escape");
    assert_eq!(
        app.apart(cx),
        Some(Apart::Security),
        "there is no step left"
    );

    app.pick(cx, "Mail");
    app.keys(cx, "cmd-f b a n k");
    assert_eq!(app.apart(cx), None, "a search goes through the vault");
    assert_eq!(app.lines(cx), ["Bank"]);
    app.keys(cx, "escape");
    assert_eq!(app.apart(cx), Some(Apart::Security));
    assert_eq!(app.title(cx).as_deref(), Some("Mail"), "as it was before");
}

/// The menu of the entry hides its notice, and the end of the list shows it
/// again.
#[gpui::test]
fn a_notice_is_hidden_from_the_menu(cx: &mut TestAppContext) {
    let app = open(cx, two_weak_ones());
    app.pick(cx, "Garden");
    let offers = |cx: &mut TestAppContext| {
        app.with(cx, |view, _, _| {
            let rows = view.menu_rows(menu::MenuKind::Entry);
            rows.iter()
                .any(|row| row.label == tr!("security.hidden.hide"))
        })
    };
    assert!(!offers(cx), "it is about this page");
    app.go_to_security(cx);
    app.pick(cx, "Garden");
    assert!(offers(cx));
    app.with(cx, |view, window, cx| {
        view.hide_shown_notice(true, window, cx);
    });
    assert_eq!(app.lines(cx), ["[Easy to guess]", "Mail", "> 1 hidden"]);
    assert_eq!(app.shown(cx), None, "it goes back to the overview");
    app.click_on(cx, "fp-list-end");
    assert!(app.lines(cx).contains(&"Garden".to_string()));
}

/// The list goes through all open vaults and the window shows one. To see an
/// entry of another one is to see that vault.
#[gpui::test]
fn an_entry_of_another_vault_brings_that_vault(cx: &mut TestAppContext) {
    let app = open(cx, two_weak_ones());
    let mail = app.id(cx, "Mail");
    app.unlock_as_well(
        cx,
        "Second",
        vault(|root| {
            new("Radio").login("nora", "monkey14").add(root);
        }),
    );
    app.go_to_security(cx);
    let lines = app.lines(cx);
    assert_eq!(lines, ["[Easy to guess]", "Garden", "Mail", "Radio"]);
    app.with(cx, |view, window, cx| view.pick(&mail, window, cx));
    assert_eq!(app.vault_name(cx), "Work");
    assert_eq!(app.apart(cx), Some(Apart::Security));
    assert_eq!(app.shown(cx), Some(mail));
    assert_eq!(app.lines(cx), lines);
    // The arrow keys go on in the same list, into the other vault.
    app.keys(cx, "down");
    assert_eq!(app.vault_name(cx), "Second");
    assert_eq!(app.title(cx).as_deref(), Some("Radio"));
    app.keys(cx, "up up");
    assert_eq!(app.title(cx).as_deref(), Some("Garden"));
    // Somebody chose it, so there is nothing to wait for.
    app.keys(cx, "down down enter");
    let radio = app.shown(cx).expect("an entry").as_str().to_string();
    assert_eq!(app.vault_name(cx), "Second");
    assert_eq!(app.overlay(cx), Overlay::EditEntry { entry_id: radio });
    app.close_dialog(cx);
    app.keys(cx, "up up");
    assert_eq!(app.vault_name(cx), "Work");

    // Another vault for its own sake is not a visit to this page, also when
    // somebody was about to unlock a third one from it.
    app.with(cx, |view, window, cx| {
        view.vm.unlocks_a_vault();
        let rows = view.vm.sidebar().expect("a sidebar").rows.clone();
        let other = rows.iter().find(|row| {
            matches!(&row.item, SidebarItem::Vault { path, .. } if path.ends_with("Second.kdbx"))
        });
        let other = other.expect("the other vault").item.clone();
        view.open_row(&other, &click(), window, cx);
    });
    assert_eq!(app.vault_name(cx), "Second");
    assert_eq!(app.apart(cx), None);
}

#[gpui::test]
fn nothing_of_the_page_stays_after_a_lock(cx: &mut TestAppContext) {
    let app = open(cx, two_weak_ones());
    app.go_to_security(cx);
    app.pick(cx, "Garden");
    app.lock(cx);
    app.view.read_with(cx, |view, _| {
        assert!(view.vm.security().is_none());
        assert!(view.vm.advice().is_none());
        assert_eq!(view.vm.apart(), None);
    });
    app.unlock(cx, "Work", two_weak_ones());
    assert_eq!(app.apart(cx), None, "it begins like every time");
}

/// The page goes only to a vault other people read, and the day is chosen
/// with the keyboard alone.
#[gpui::test]
fn the_last_day_comes_from_the_calendar(cx: &mut TestAppContext) {
    AppState::share_for_test(&path("Shared"));
    let app = open_locked(cx);
    app.unlock(cx, "Shared", two_weak_ones());
    app.go_to_security(cx);
    let lines = app.lines(cx);
    assert_eq!(
        lines.last().map(String::as_str),
        Some("> When someone leaves the team")
    );
    app.click_on(cx, "fp-list-end");
    assert!(matches!(app.apart(cx), Some(Apart::Leaving(_))));
    assert_eq!(app.shown(cx), None);
    let day = |cx: &mut TestAppContext| {
        app.view.read_with(cx, |view, _| {
            view.vm.leaving().expect("the page").day.chosen
        })
    };
    assert_eq!(day(cx), None);

    app.click_on(cx, "fp-day-field");
    assert!(app.at(cx, "fp-calendar").is_some());
    app.keys(cx, "left enter");
    let yesterday = chrono::Local::now().date_naive().pred_opt();
    assert_eq!(day(cx), yesterday, "the arrows were the calendar's");
    assert!(app.at(cx, "fp-calendar").is_none());

    // It closes with the page and does not come up with the next visit.
    app.click_on(cx, "fp-day-field");
    app.with(cx, |view, window, cx| view.go_back(window, cx));
    assert_eq!(app.apart(cx), Some(Apart::Security));
    app.click_on(cx, "fp-list-end");
    assert!(app.at(cx, "fp-calendar").is_none());
    app.keys(cx, "escape");
    assert_eq!(app.apart(cx), Some(Apart::Security));
    app.keys(cx, "down");
    assert!(app.shown(cx).is_some(), "the list has the keyboard");
}

/// The page has no folder, also when one was open before it.
#[gpui::test]
fn a_new_entry_from_the_page_goes_to_no_folder(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.with(cx, |view, window, cx| {
        let folder = view.vm.sidebar().and_then(|sidebar| {
            let mut rows = sidebar.rows.iter();
            rows.find_map(|row| match &row.item {
                SidebarItem::Place(place @ Place::Group(_)) => Some(place.clone()),
                _ => None,
            })
        });
        view.go_to(folder.expect("a folder"), window, cx);
        assert!(view.of_a_new_entry().1.is_some());
    });
    app.go_to_security(cx);
    app.view
        .read_with(cx, |view, _| assert_eq!(view.of_a_new_entry().1, None));
}
