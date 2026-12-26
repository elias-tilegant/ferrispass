//! A file that is in the cloud already: from the name that is taken, or from the list
//! somebody has chosen it from, to both being the same.

use gpui::WeakEntity;
use gpui_component::input::InputState;
use keepass::{Database, DatabaseKey};

use super::*;
use crate::app::Held;
use crate::app::connect::there::Found;
use crate::platform::minimized;
use crate::platform::secure_input as keys;

const OLDER: &str = "an older one";

fn key(password: &str) -> DatabaseKey {
    DatabaseKey::new().with_password(password)
}

/// The names of the folders at the top of the vault at `file`.
pub(super) fn folders(file: &Path, password: &str) -> Vec<String> {
    let file = &mut fs::File::open(file).unwrap();
    let vault = Database::open(file, key(password)).expect("it opens");
    let folders = vault.root();
    folders.groups().map(|folder| folder.name.clone()).collect()
}

/// The vault is in iCloud Drive already, with a folder more and that password.
pub(super) fn is_there(app: &copies::Bench, password: &str) -> PathBuf {
    let folder = icloud_drive().join("FerrisPass");
    fs::create_dir_all(&folder).unwrap();
    let mut vault = fs::File::open(app.vault()).unwrap();
    let mut vault = Database::open(&mut vault, key("pw")).unwrap();
    vault.root_mut().add_group().name = "From there".into();
    let mut bytes = Vec::new();
    vault.save(&mut bytes, key(password)).unwrap();
    let file = folder.join("Haus.kdbx");
    fs::write(&file, bytes).unwrap();
    file
}

/// "Create the copy" in iCloud Drive, where the name is taken.
pub(super) fn meets_the_file(cx: &mut TestAppContext) {
    tap(cx, "1");
    assert_eq!(at(cx), At::Copy(CopyPage::Plan));
    read(cx);
    tap(cx, "enter");
    read(cx);
}

fn types(cx: &mut TestAppContext, text: &str) {
    see(cx).simulate_input(text);
    cx.run_until_parked();
}

pub(super) fn typed(cx: &mut TestAppContext) -> String {
    with(cx, |view, _, cx| {
        view.fields.password.read(cx).value().to_string()
    })
}

pub(super) fn is_held(app: &copies::Bench, cx: &TestAppContext) -> bool {
    (app.state).read_with(cx, |state, _| state.is_held(Held::ForTheFileThere))
}

pub(super) fn keeps_the_keys(cx: &mut TestAppContext) -> bool {
    cx.update(|cx| keys::held(cx))
}

fn says_what_is_wrong(cx: &mut TestAppContext) -> bool {
    let page = page(cx);
    let is_wrong = |block: &Block| matches!(block, Block::Password(Some(_)));
    page.blocks.iter().any(is_wrong)
}

#[gpui::test]
fn a_name_that_is_taken_leads_to_the_file(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "a_name_that_is_taken_leads_to_the_file") {
        return;
    }
    let app = haus("there", cx);
    let there = is_there(&app, "pw");
    let before = fs::read(&there).unwrap();
    meets_the_file(cx);
    assert_eq!(at(cx), At::There(TherePage::Same));
    assert_eq!(page(cx).ways(), [Act::SyncWithIt, Act::SecondCopy]);
    // Return is for nobody: the choice is somebody's own.
    tap(cx, "enter");
    assert_eq!(at(cx), At::There(TherePage::Same));
    tap(cx, "escape");
    assert_eq!(at(cx), At::Copy(CopyPage::Plan));
    read(cx);
    tap(cx, "enter");
    read(cx);
    tap(cx, "2");
    assert_eq!(at(cx), At::Copy(CopyPage::Plan));
    let second = with(cx, |view, _, cx| {
        let copy = view.copy().expect("a copy").read(cx).copy();
        copy.name().to_owned()
    });
    assert_eq!(second, "Haus 2.kdbx");
    assert!(app.settings().is_none());
    assert!(fs::read(&there).unwrap() == before, "nothing is written");

    tap(cx, "escape");
    ask_for(About::Copy, app.vault(), cx);
    meets_the_file(cx);
    tap(cx, "1");
    assert_eq!(at(cx), At::There(TherePage::Done));
    assert_eq!(folders(&app.vault(), "pw"), ["From there"]);
    assert_eq!(folders(&there, "pw"), ["From there"]);
    read(cx);
    tap(cx, "enter");
    assert_eq!(handle(cx), None);
    app.end();
}

/// The button does nothing until something is typed, a wrong password stays to be
/// corrected, and the right one is gone with the page.
#[gpui::test]
fn somebody_knows_the_password_of_the_file(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "somebody_knows_the_password_of_the_file") {
        return;
    }
    let app = haus("there-password", cx);
    let there = is_there(&app, OLDER);
    let is_calm = |cx: &mut TestAppContext| page(cx).main.is_some_and(|main| !main.has_return);
    meets_the_file(cx);
    assert_eq!(at(cx), At::There(TherePage::DoesNotOpen));
    assert!(is_calm(cx) && keeps_the_keys(cx) && !is_held(&app, cx));
    read(cx);
    tap(cx, "enter");
    assert!(!says_what_is_wrong(cx));

    types(cx, "a guess");
    assert!(!is_calm(cx) && is_held(&app, cx));
    tap(cx, "enter");
    assert_eq!(at(cx), At::There(TherePage::DoesNotOpen));
    assert!(says_what_is_wrong(cx));
    assert!(typed(cx) == "a guess", "what was typed stays");
    tap(cx, "cmd-a");
    types(cx, OLDER);
    assert!(!says_what_is_wrong(cx), "that was about the one before");
    assert!(keeps_the_keys(cx) && is_held(&app, cx));

    read(cx);
    tap(cx, "enter");
    assert_eq!(at(cx), At::There(TherePage::Same));
    assert!(typed(cx).is_empty() && !is_held(&app, cx) && !keeps_the_keys(cx));
    assert_eq!(folders(&there, OLDER).len(), 1, "nothing is written");
    read(cx);
    tap(cx, "1");
    assert_eq!(at(cx), At::There(TherePage::Done));
    assert_eq!(folders(&there, "pw"), ["From there"]);
    app.end();
}

/// A try takes as long as an unlock. Whoever does not wait for it is where they were.
#[gpui::test]
fn cancel_ends_only_the_check(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "cancel_ends_only_the_check") {
        return;
    }
    let app = haus("there-cancel", cx);
    is_there(&app, OLDER);
    meets_the_file(cx);
    types(cx, OLDER);
    with(cx, |view, window, cx| {
        view.run(Act::Check, window, cx);
        assert!(view.is_checking(cx));
        let page = view.page(None, cx);
        assert_eq!(page.way_out, Some(WayOut::Cancel));
        assert_eq!(page.main.and_then(|main| main.act), None, "one at a time");
        view.goes_out(WayOut::Cancel, window, cx);
        assert!(!view.is_checking(cx));
    });
    assert_eq!(at(cx), At::There(TherePage::DoesNotOpen), "no late answer");
    assert!(typed(cx) == OLDER && !says_what_is_wrong(cx));
    tap(cx, "escape");
    assert_eq!(at(cx), At::Copy(CopyPage::Plan));
    assert!(typed(cx).is_empty() && !is_held(&app, cx) && !keeps_the_keys(cx));
    app.end();
}

/// A master password is not kept by anything that ends the page.
#[gpui::test]
fn what_was_typed_goes_with_the_window(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "what_was_typed_goes_with_the_window") {
        return;
    }
    let app = haus("there-goes", cx);
    is_there(&app, OLDER);
    let ends: [fn(&mut TestAppContext); 3] = [
        |cx| tap(cx, "cmd-w"),
        |cx| tap(cx, "cmd-l"),
        |cx| cx.update(|cx| lock_all(LockReason::Session, cx)),
    ];
    for (n, end) in ends.into_iter().enumerate() {
        if handle(cx).is_none() {
            ask_for(About::Copy, app.vault(), cx);
        }
        meets_the_file(cx);
        types(cx, OLDER);
        assert!(is_held(&app, cx) && keeps_the_keys(cx), "{n}");
        let field: WeakEntity<InputState> = with(cx, |view, _, _| view.fields.password.downgrade());
        end(cx);
        cx.run_until_parked();
        assert_eq!(handle(cx), None, "{n}");
        assert!(!is_held(&app, cx) && !keeps_the_keys(cx), "{n}");
        let left = field
            .upgrade()
            .map(|field| field.read_with(cx, |it, _| it.value()));
        assert!(left.is_none_or(|left| left.is_empty()), "{n}");
        assert!(app.settings().is_none(), "{n}");
        app.unlock(cx);
    }
    app.end();
}

/// The Dock keeps a picture of the window.
#[gpui::test]
fn the_picture_in_the_dock_covers_the_password(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "the_picture_in_the_dock_covers_the_password",
    ) {
        return;
    }
    let app = haus("there-dock", cx);
    is_there(&app, OLDER);
    meets_the_file(cx);
    types(cx, OLDER);
    with(cx, |view, window, cx| {
        let field = view.fields.password.clone();
        field.update(cx, |field, cx| field.set_masked(false, window, cx));
    });
    minimized::fake::take();
    tap(cx, "cmd-m");
    assert_eq!(minimized::fake::take(), (1, 0));
    let is_covered = with(cx, |view, _, cx| {
        let field = view.fields.password.read(cx);
        field.presentation().is_masked()
    });
    assert!(is_covered && typed(cx) == OLDER);
    app.end();
}

/// While the window is behind another app, that one needs the keys.
#[gpui::test]
fn the_keys_are_kept_only_in_front(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "the_keys_are_kept_only_in_front") {
        return;
    }
    let app = haus("there-keys", cx);
    is_there(&app, OLDER);
    meets_the_file(cx);
    assert!(keeps_the_keys(cx));
    see(cx).deactivate_window();
    cx.run_until_parked();
    assert!(!keeps_the_keys(cx));
    see(cx).update(|window, _| window.activate_window());
    cx.run_until_parked();
    assert!(keeps_the_keys(cx));
    app.end();
}

// Somebody chooses it.

/// The list with twelve files, as after "It is there already…".
fn at_the_list(cx: &mut TestAppContext) {
    let list = joins::every_page_to_choose("nora").remove(1);
    assert_eq!(list.page(), JoinPage::Which);
    shows_a_choice(list, "nora", cx);
    assert_eq!(at(cx), At::Which(JoinPage::Which));
    read(cx);
}

fn chosen(cx: &mut TestAppContext) -> usize {
    with(cx, |view, _, cx| view.join(cx).expect("the list").chosen())
}

/// The caret is in the search, and the arrows go through the list all the same.
#[gpui::test]
fn the_list_is_chosen_from_by_the_keys(cx: &mut TestAppContext) {
    let app = haus("there-list", cx);
    at_the_list(cx);
    for (key, now) in [("up", 0), ("down", 1), ("down", 2), ("up", 1)] {
        press(cx, key);
        assert_eq!(chosen(cx), now, "{key}");
    }
    let rows =
        |cx: &mut TestAppContext| with(cx, |view, _, cx| view.join(cx).unwrap().choices().len());
    assert_eq!(rows(cx), 12);
    types(cx, "nobody has it");
    assert_eq!(rows(cx), 0);
    tap(cx, "enter");
    assert_eq!(at(cx), At::Which(JoinPage::Which), "there is none to take");
    tap(cx, "cmd-a");
    tap(cx, "backspace");
    assert_eq!(rows(cx), 12);

    // The file that this Microsoft has is no vault.
    tap(cx, "down");
    let before = chosen(cx);
    tap(cx, "enter");
    assert_eq!(at(cx), At::There(TherePage::NotThis));
    read(cx);
    tap(cx, "enter");
    assert_eq!(at(cx), At::Which(JoinPage::Which));
    assert_eq!(chosen(cx), before, "it is where somebody chose it");
    tap(cx, "escape");
    assert_eq!(at(cx), At::Copy(CopyPage::Plan));
    app.end();
}

#[gpui::test]
fn a_link_leads_to_the_file(cx: &mut TestAppContext) {
    let app = haus("there-link", cx);
    at_the_list(cx);
    with(cx, |view, window, cx| view.run(Act::PasteLink, window, cx));
    assert_eq!(at(cx), At::Which(JoinPage::Link));
    read(cx);
    tap(cx, "enter");
    assert_eq!(at(cx), At::Which(JoinPage::Link), "nothing is typed");
    types(
        cx,
        "https://nordhafen.sharepoint.com/:u:/s/Beratung/EaBcD?e=x",
    );
    tap(cx, "enter");
    let trouble = with(cx, |view, _, cx| {
        view.join(cx).and_then(|join| join.trouble())
    });
    assert_eq!((at(cx), trouble), (At::There(TherePage::NotThis), None));
    // Back to where the link still stands, and from there to the list.
    read(cx);
    tap(cx, "escape");
    assert_eq!(at(cx), At::Which(JoinPage::Link));
    let link = with(cx, |view, _, cx| view.fields.link.read(cx).value());
    assert!(link.starts_with("https://nordhafen"));
    tap(cx, "escape");
    assert_eq!(at(cx), At::Which(JoinPage::Which));
    app.end();
}

/// The pages for a sign-in are where the file was chosen, or where the copy is made.
#[gpui::test]
fn a_sign_in_that_has_run_out_is_asked_for_again(cx: &mut TestAppContext) {
    let app = haus("there-signed-out", cx);
    for is_chosen in [true, false] {
        let there = files::tests::every_page(Cloud::OneDrive, is_chosen, "nora").remove(0);
        assert_eq!(there.page(), TherePage::Looking);
        shows_a_file(there, "nora", cx);
        with(cx, |view, _, cx| {
            view.there_act(cx, |there| {
                there.found(Found::SignedOut);
                None
            });
        });
        let next = match is_chosen {
            true => At::Which(JoinPage::SignIn),
            false => At::Copy(CopyPage::SignIn),
        };
        assert_eq!(at(cx), next);
        with(cx, |view, window, cx| {
            view.begin(About::Copy, false, window, cx)
        });
        read(cx);
    }
    app.end();
}

/// Whoever is slower than the answer never sees that FerrisPass looks.
/// The address of the file says whether it is in a OneDrive or on a site.
#[gpui::test]
fn the_page_names_the_place_of_the_file(cx: &mut TestAppContext) {
    let app = haus("place-of-it", cx);
    for (cloud, is_chosen, name) in [
        (Cloud::OneDrive, true, "SharePoint"),
        (Cloud::OneDrive, false, "OneDrive"),
        (Cloud::ICloudDrive, false, "iCloud Drive"),
    ] {
        let there = files::tests::every_page(cloud, is_chosen, "Haus").remove(1);
        shows_a_file(there, "Haus", cx);
        let vm::Stage::Route(route) = page(cx).stage else {
            panic!("the way");
        };
        assert_eq!(route.place.as_deref(), Some(name));
    }
    app.end();
}

#[gpui::test]
fn a_short_look_does_not_flash_up(cx: &mut TestAppContext) {
    let app = haus("there-quiet", cx);
    shows_the_plan("nora", cx);
    read(cx);
    let plan = page(cx).title;
    let looks = files::tests::every_page(Cloud::OneDrive, true, "nora").remove(0);
    shows_a_file(looks, "nora", cx);
    let drawn =
        |cx: &mut TestAppContext| with(cx, |view, _, _| view.drawn.clone().expect("a page").title);
    assert_ne!(drawn(cx), page(cx).title);
    assert_ne!(plan, page(cx).title);
    cx.executor().advance_clock(SOON);
    cx.run_until_parked();
    assert_eq!(drawn(cx), page(cx).title);
    app.end();
}
