//! A search that finds nothing goes on in another vault that is unlocked. The
//! main window shows that vault then too, and never while it has an entry that
//! is not saved yet.

use gpui::Pixels;

use super::a_sync::remove;
use super::apps::{bounds, click, click_at_once, drawn, sales};
use super::*;
use crate::i18n::{Language, shown_in};
use crate::ui::vm::panel::{PanelError, Value};

/// See [`run_in_own_home`]. A vault that comes to the front is the first in the
/// list of recent vaults, which is a file.
fn own_home(test: &str) -> bool {
    run_in_own_home(module_path!(), test)
}

pub(super) fn place(vault: &str) -> PathBuf {
    format!("/nonexistent/ferrispass-panel-tests/{vault}.kdbx").into()
}

/// The app with all of these unlocked, and the last one shown.
pub(super) fn unlocked(cx: &mut TestAppContext, vaults: &[(&str, &[Fixture])]) -> Harness {
    let [(first, entries), others @ ..] = vaults else {
        panic!("at least one vault");
    };
    let app = open_app_at(cx, &place(first).to_string_lossy(), entries);
    for (vault, entries) in others {
        unlock(&app, cx, vault, entries);
    }
    app
}

fn unlock(app: &Harness, cx: &mut TestAppContext, vault: &str, entries: &[Fixture]) {
    app.state.update(cx, |state, cx| {
        state.park_for_test();
        state.open_for_test(place(vault), document(entries));
        cx.notify();
    });
    cx.run_until_parked();
}

/// "Work" is shown, "Club" and "Home" are unlocked besides, and only "Home" has
/// a router.
fn three(cx: &mut TestAppContext) -> Harness {
    let router = [entry("Router").user("admin").password("sp-router")];
    unlocked(
        cx,
        &[
            ("Home", &router),
            ("Club", &[entry("Bank").password("sp-bank")]),
            ("Work", &[sales()]),
        ],
    )
}

/// The panel with `search` typed, which finds nothing in "Work".
pub(super) fn finds_nothing(
    app: &Harness,
    cx: &mut TestAppContext,
    search: &str,
) -> AnyWindowHandle {
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, search);
    assert!(app.titles(cx).is_empty());
    panel
}

/// The vault the main window shows.
pub(super) fn shown(app: &Harness, cx: &mut TestAppContext) -> String {
    let path = app.state.read_with(cx, |state, _| {
        let VaultStatus::Open { path, .. } = state.vault_status() else {
            panic!("no vault is open");
        };
        path.clone()
    });
    path.file_stem().expect("a name").to_string_lossy().into()
}

fn search_in(vault: &str) -> SharedString {
    tr!("quick.no_match.search_in", vault = vault)
}

/// What the empty search field says.
fn invites(cx: &mut TestAppContext) -> SharedString {
    let view = cx.update(|cx| view_for_test(cx)).expect("the view");
    view.read_with(cx, |view, cx| {
        view.search.read(cx).presentation().placeholder().clone()
    })
}

/// Return on and on: through every vault with the same search, until something
/// is found. The panel stays, with the keyboard in its field.
#[gpui::test]
fn return_goes_on_in_the_other_vaults(cx: &mut TestAppContext) {
    if !own_home("return_goes_on_in_the_other_vaults") {
        return;
    }
    let app = three(cx);
    let panel = finds_nothing(&app, cx, "router");
    assert_eq!(invites(cx), tr!("quick.search.in_vault", vault = "Work"));
    for vault in ["Club", "Home"] {
        assert_eq!(words(cx), Some(search_in(vault)));
        keys(cx, panel, "enter");
        assert_eq!(shown(&app, cx), vault);
        assert_eq!(invites(cx), tr!("quick.search.in_vault", vault = vault));
        assert!(panel_is_open(cx));
        assert_eq!(app.query(cx), "router");
    }
    assert_eq!(app.titles(cx), ["Router"]);
    assert_eq!(app.copied().0, 0);

    // The keyboard is where it was, and what is typed searches here.
    type_into(cx, panel, "zzz");
    assert_eq!(app.query(cx), "routerzzz");
    assert!(app.titles(cx).is_empty());
}

/// A sync takes the entry away for which somebody is about to press Return, and
/// nothing else is found. Then Return means the next vault, but not before somebody
/// can have read that.
#[gpui::test]
fn return_for_an_entry_that_is_gone_goes_nowhere(cx: &mut TestAppContext) {
    if !own_home("return_for_an_entry_that_is_gone_goes_nowhere") {
        return;
    }
    let app = three(cx);
    let panel = app.open_panel(cx);
    type_into(cx, panel, "sales");
    look(cx, panel);
    app.sync_brings(cx, |database| remove(database, "Salesforce"));
    assert!(app.titles(cx).is_empty() && panel_is_open(cx));
    keys_at_once(cx, panel, "enter");
    assert_eq!(shown(&app, cx), "Work");
    keys(cx, panel, "enter");
    assert_eq!(shown(&app, cx), "Club");
}

/// The arrows go through the rows and stop at both ends, as in the results.
/// Return and a click take a row, and VoiceOver hears which one is selected.
#[gpui::test]
fn the_arrows_and_a_click_choose_the_vault(cx: &mut TestAppContext) {
    if !own_home("the_arrows_and_a_click_choose_the_vault") {
        return;
    }
    let app = three(cx);
    let panel = finds_nothing(&app, cx, "zzz");
    for (key, vault) in [
        ("down", "Home"),
        ("down", "Home"),
        ("up", "Club"),
        ("up", "Club"),
        ("down", "Home"),
    ] {
        keys(cx, panel, key);
        assert_eq!(words(cx), Some(search_in(vault)), "{key}");
    }
    keys(cx, panel, "enter");
    assert_eq!(shown(&app, cx), "Home");

    // By name: "Club" and "Work", and "Work" was searched already.
    assert_eq!(words(cx), Some(search_in("Club")));
    click(cx, panel, "fp-page-row-1");
    assert_eq!(shown(&app, cx), "Work");
    assert_eq!(app.query(cx), "zzz");
    assert!(panel_is_open(cx));
}

/// Nobody goes on by a press that was meant for something else: Return right
/// after the last letter, Return that is held, and a double click.
#[gpui::test]
fn one_press_goes_one_vault_further(cx: &mut TestAppContext) {
    if !own_home("one_press_goes_one_vault_further") {
        return;
    }
    let app = three(cx);
    let panel = finds_nothing(&app, cx, "router");
    keys_at_once(cx, panel, "enter");
    assert_eq!(shown(&app, cx), "Work");
    assert_eq!(status(cx), Some(tr!("quick.footer.press_again")));

    keys(cx, panel, "enter");
    hold(cx, panel, "enter", 12);
    assert_eq!(shown(&app, cx), "Club");

    look(cx, panel);
    click_at_once(cx, panel, "fp-page-row-0");
    assert_eq!(shown(&app, cx), "Home");
    // The router is there. The second press is not for it.
    keys_at_once(cx, panel, "enter");
    assert_eq!(app.copied().0, 0);
    assert!(panel_is_open(cx));

    empty_the_search(cx, panel);
    type_into(cx, panel, "zzz");
    look(cx, panel);
    click_at_once(cx, panel, "fp-page-row-0");
    click_at_once(cx, panel, "fp-page-row-0");
    assert_eq!(shown(&app, cx), "Club");
}

/// A website named in full opens with Return at once in the vault it was typed
/// for. In the next one it came after the words, and the press may be the
/// second half of the one that went on there, so it waits like any other.
#[gpui::test]
fn a_website_in_the_next_vault_has_to_be_seen_first(cx: &mut TestAppContext) {
    if !own_home("a_website_in_the_next_vault_has_to_be_seen_first") {
        return;
    }
    let router = [entry("Router").user("admin").password("sp-router")];
    let app = unlocked(cx, &[("Home", &[sales()]), ("Work", &router)]);
    let panel = finds_nothing(&app, cx, "salesforce");
    keys(cx, panel, "enter");
    assert_eq!(app.titles(cx), ["Salesforce"]);
    let vm = app.vm(cx);
    assert!(vm.read_with(cx, |vm, _| vm.selected().is_some_and(|hit| hit.exact)));
    keys_at_once(cx, panel, "enter");
    assert_eq!(cx.opened_url(), None, "the second press opened it");
    keys(cx, panel, "enter");
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://login.salesforce.com/")
    );
}

/// A vault that is unlocked while the page is on the screen gets a row, and
/// Return waits until somebody can have seen which one it takes now.
#[gpui::test]
fn another_row_has_to_be_seen_first(cx: &mut TestAppContext) {
    if !own_home("another_row_has_to_be_seen_first") {
        return;
    }
    let app = three(cx);
    let panel = finds_nothing(&app, cx, "router");
    look(cx, panel);
    app.state.update(cx, |state, cx| {
        state.park_for_test();
        state.open_for_test(place("Allotment"), document(&[]));
        state.switch_to_unlocked(&place("Work"), cx);
    });
    cx.run_until_parked();
    assert_eq!(words(cx), Some(search_in("Allotment")));
    keys_at_once(cx, panel, "enter");
    assert_eq!(shown(&app, cx), "Work");
    keys(cx, panel, "enter");
    assert_eq!(shown(&app, cx), "Allotment");
}

/// While the main window has an entry that is not saved yet, no key, no click
/// and no row takes it away, and nobody is asked in a window they do not see.
/// The page says what has to be done and leads there.
#[gpui::test]
fn an_entry_that_is_not_saved_is_never_lost(cx: &mut TestAppContext) {
    if !own_home("an_entry_that_is_not_saved_is_never_lost") {
        return;
    }
    let app = three(cx);
    unsaved::begin(cx, app.main);
    let panel = finds_nothing(&app, cx, "router");
    assert!(!drawn(cx, panel, "fp-page-rows"));
    assert_eq!(words(cx), None, "the bar promises another vault");
    let page = |cx: &mut TestAppContext, waits| {
        let page = app
            .vm(cx)
            .read_with(cx, |vm, _| missing(vm, &"Work".into(), waits));
        let page = page.expect("the page");
        (page.text, page.goes_on, page.open_app.is_some())
    };
    let waits = tr!("quick.no_match.entry_waits");
    assert_eq!(page(cx, true), (waits, false, true));
    assert_eq!(page(cx, false), (tr!("quick.no_match.hint"), true, false));

    for key in ["enter", "down", "enter"] {
        keys(cx, panel, key);
        assert_eq!(shown(&app, cx), "Work", "{key}");
        assert!(
            unsaved::is_there(cx) && !unsaved::is_asked_about(cx),
            "{key}"
        );
    }
    keys(cx, panel, "tab");
    keys(cx, panel, "enter");
    assert!(!panel_is_open(cx), "the button leads to the main window");
    assert_eq!(cx.update(|cx| cx.active_window()), Some(app.main));
    assert!(unsaved::is_there(cx));

    // Once it is saved or given up, the rows are there.
    unsaved::leave(cx, app.main);
    let panel = app.open_panel(cx);
    assert_eq!(app.query(cx), "router");
    keys(cx, panel, "enter");
    assert_eq!(shown(&app, cx), "Club");
}

/// With one vault nothing names it in the field, and there are no rows.
#[gpui::test]
fn with_one_vault_nothing_changes(cx: &mut TestAppContext) {
    let app = unlocked(cx, &[("Work", &[sales()])]);
    let panel = finds_nothing(&app, cx, "zzz");
    assert_eq!(invites(cx), tr!("quick.search.placeholder"));
    assert_eq!(words(cx), None);
    assert!(!drawn(cx, panel, "fp-page-rows"));
    keys(cx, panel, "down");
    keys(cx, panel, "enter");
    assert!(panel_is_open(cx));
    assert_eq!(shown(&app, cx), "Work");
}

/// Five rows, and the page says how many vaults there are besides. All of it
/// is in view, at both text sizes, and the rows have one width.
#[gpui::test]
fn many_vaults_fit_the_page(cx: &mut TestAppContext, large: &mut TestAppContext) {
    for (cx, size) in [(cx, TextSize::Standard), (large, TextSize::Large)] {
        let mut vaults: Vec<(&str, &[Fixture])> = Vec::new();
        for vault in ["A", "B", "C", "D", "E", "F", "G", "Work"] {
            vaults.push((vault, &[]));
        }
        let app = unlocked(cx, &vaults);
        cx.update(|cx| crate::ui::ds::init(crate::app::settings::ThemeChoice::Light, size, cx));
        let panel = finds_nothing(&app, cx, "zzz");
        let page = app
            .vm(cx)
            .read_with(cx, |vm, _| missing(vm, &"Work".into(), false));
        let text = page.expect("the page").text;
        assert_eq!(text, crate::tp!("quick.no_match.more_vaults", 2));
        assert!(!drawn(cx, panel, "fp-page-row-5"));

        let page = bounds(cx, panel, "fp-panel-page");
        let buttons = bounds(cx, panel, "fp-panel-page-buttons");
        assert_eq!(buttons.intersect(&page), buttons, "{size:?}");
        let rows: Vec<_> = ["0", "1", "2", "3", "4"]
            .iter()
            .map(|at| {
                let selector = match *at {
                    "0" => "fp-page-row-0",
                    "1" => "fp-page-row-1",
                    "2" => "fp-page-row-2",
                    "3" => "fp-page-row-3",
                    _ => "fp-page-row-4",
                };
                bounds(cx, panel, selector)
            })
            .collect();
        let middle = |of: gpui::Bounds<Pixels>| of.center().x;
        assert!((middle(rows[0]) - middle(page)).abs() < gpui::px(1.));
        for (above, below) in rows.iter().zip(&rows[1..]) {
            assert_eq!(above.bottom(), below.top());
            assert_eq!([above.left(), above.right()], [below.left(), below.right()]);
        }
    }
}

/// VoiceOver reads the row Return takes: what it does, and then what the page
/// says and what just happened. The vaults without a row are in that too. The
/// group around the rows does not say the same again, and no other row does.
#[gpui::test]
fn the_row_that_is_selected_says_what_the_page_says(
    cx: &mut TestAppContext,
    many: &mut TestAppContext,
) {
    let router = [entry("Router").password("sp-router")];
    let all: Vec<(&str, &[Fixture])> = ["A", "B", "C", "D", "E", "F", "G", "Work"]
        .into_iter()
        .map(|vault| (vault, &router[..]))
        .collect();
    let text = [
        tr!("quick.no_match.hint"),
        crate::tp!("quick.no_match.more_vaults", 2),
    ];
    for (cx, vaults, text) in [(cx, &all[5..], &text[0]), (many, &all[..], &text[1])] {
        let app = unlocked(cx, vaults);
        let panel = finds_nothing(&app, cx, "zzz");
        keys(cx, panel, "down");
        let rows = |cx: &mut TestAppContext| {
            let model = app.vm(cx).read_with(cx, |vm, _| vm.clone());
            probe::in_frame(cx, move |_, cx| {
                let missing = missing(&model, &"Work".into(), false).expect("the page");
                let bar = model.bar(Default::default());
                let rows = vault_rows(&model, &missing, &bar, |_, _, _, _| {});
                let nodes = rows.nodes(cx).into_iter();
                let said = nodes.map(|node| node.description().map(str::to_string));
                said.collect::<Vec<_>>()
            })
        };
        let page = format!("{}. {text}", tr!("quick.no_match.text", vault = "Work"));
        let said = rows(cx);
        assert!(said.len() > 1);
        for (at, said) in said.into_iter().enumerate() {
            assert_eq!(said, (at == 1).then(|| page.clone()), "row {at}");
        }
        assert_eq!(described_by_the_group(&app, cx), None);

        app.vm(cx).update(cx, |vm, _| vm.note(BarNote::PressAgain));
        let again = tr!("quick.footer.press_again");
        assert_eq!(rows(cx)[1], Some(format!("{page} {again}")));
        assert_eq!(described_by_the_group(&app, cx), None);
    }
}

/// One vault without a row is "one more", in both languages, and no number.
#[gpui::test]
fn one_vault_without_a_row_is_said_in_words(cx: &mut TestAppContext) {
    let vaults: Vec<(&str, &[Fixture])> = ["A", "B", "C", "D", "E", "F", "Work"]
        .into_iter()
        .map(|vault| (vault, &[][..]))
        .collect();
    let app = unlocked(cx, &vaults);
    finds_nothing(&app, cx, "zzz");
    app.vm(cx).read_with(cx, |vm, _| {
        assert_eq!(vm.other_vaults().more(), 1);
        for language in Language::ALL {
            shown_in::with(language, || {
                let page = missing(vm, &"Work".into(), false).expect("the page");
                assert_ne!(page.text, tr!("quick.no_match.hint"));
                assert!(!page.text.contains(char::is_numeric), "{}", page.text);
            });
        }
    });
}

/// What failed was about an entry. When a sync takes that away and nothing is
/// found any more, the bar says what Return does now, and Return does it.
#[gpui::test]
fn what_failed_goes_with_its_entry(cx: &mut TestAppContext) {
    if !own_home("what_failed_goes_with_its_entry") {
        return;
    }
    let router = entry("Router").user("admin").password("sp-router");
    let app = unlocked(cx, &[("Home", &[]), ("Work", &[router, sales()])]);
    let panel = app.open_panel(cx);
    activate(cx, panel);
    type_into(cx, panel, "router");
    keys(cx, panel, "cmd-shift-l");
    let nothing = PanelError::NothingToCopy(Value::Address);
    assert_eq!(bar(cx).notice, Some(BarNotice::Failed(nothing.text())));

    let id = app.id(cx, "Router");
    let gone = app
        .state
        .update(cx, |state, cx| state.delete_entry(&id, cx));
    assert!(gone.is_ok());
    cx.run_until_parked();
    assert!(app.titles(cx).is_empty());
    assert_eq!(bar(cx).notice, None);
    assert_eq!(words(cx), Some(search_in("Home")));
    keys(cx, panel, "enter");
    assert_eq!(shown(&app, cx), "Home");
}

/// The action list lies over the rows, which are gone while it is open, and
/// nothing moves. Return is the list's then.
#[gpui::test]
fn the_action_list_has_the_keys_while_it_is_open(cx: &mut TestAppContext) {
    let app = three(cx);
    let panel = finds_nothing(&app, cx, "zzz");
    let title = bounds(cx, panel, "fp-panel-page-title");
    let rows = bounds(cx, panel, "fp-page-rows");
    keys(cx, panel, "cmd-k");
    assert!(!drawn(cx, panel, "fp-page-row-0"));
    assert_eq!(bounds(cx, panel, "fp-panel-page-title"), title);
    assert_eq!(bounds(cx, panel, "fp-page-rows"), rows);
    assert_ne!(words(cx), Some(search_in("Club")));
    keys(cx, panel, "escape");
    assert!(drawn(cx, panel, "fp-page-row-0"));
    assert_eq!(words(cx), Some(search_in("Club")));
    assert_eq!(shown(&app, cx), "Work");
}
