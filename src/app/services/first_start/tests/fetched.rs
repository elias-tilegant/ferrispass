//! A vault from iCloud Drive beside the main window, as far as no window is
//! needed.

use super::another::beside;
use super::places::drive;
use super::*;
use crate::app::start::flow::FileTrouble;
use crate::app::start::purpose::Way;
use crate::keepass::create::create_vault;
use crate::sync::config;

/// A real vault in iCloud Drive. Every test needs a name of its own.
fn in_the_cloud(drive: &Path, name: &str) -> PathBuf {
    let vault = drive.join(format!("{name}.kdbx"));
    drop(create_vault(&vault, name, String::from("sein Passwort").into()).expect("a vault"));
    vault
}

fn fetch(app: &Bench, vault: &Path, cx: &mut TestAppContext) {
    app.act(cx, |service, cx| service.fetch(vault.to_path_buf(), cx));
}

fn is_here(app: &Bench, cx: &mut TestAppContext) -> bool {
    app.service.read_with(cx, |service, cx| service.is_here(cx))
}

#[gpui::test]
async fn it_is_fetched_unlocked_and_shown(cx: &mut TestAppContext) {
    let drive = drive("Drive zum Holen");
    let vault = in_the_cloud(&drive, "Geholt");
    let copy = file("Geholt");
    let app = beside(Way::File, cx);
    fetch(&app, &vault, cx);
    assert_eq!(app.step(cx), Step::Unlock);
    assert!(!is_here(&app, cx), "on its way");
    let asks = |cx: &mut TestAppContext| {
        let prompt = app.service.read_with(cx, |service, cx| service.prompt(cx));
        prompt.map(|prompt| prompt.path)
    };
    assert_eq!(asks(cx), None);
    cx.run_until_parked();
    assert!(is_here(&app, cx) && copy.exists());
    assert_eq!(asks(cx), Some(copy.clone()));
    assert!(
        config::is_on_record(&copy),
        "it stays in step with the file"
    );
    assert!(app.knows(&copy, cx) && !app.knows(&vault, cx));
    app.front_is_as_it_was(cx);

    let wrong = app.unlock("nein", cx);
    cx.run_until_parked();
    assert!(wrong.await && app.failure(cx).is_some());
    app.front_is_as_it_was(cx);
    let _opens = app.unlock("sein Passwort", cx);
    cx.run_until_parked();
    assert_eq!(app.step(cx), Step::Over);
    assert_eq!(app.to_show(cx), Some(copy.clone()));
    assert!((app.state).read_with(cx, |state, _| state.is_unlocked_path(&copy)));
    app.front_is_as_it_was(cx);
}

/// Nobody waits for it any more, so nothing of it is written.
#[gpui::test]
fn one_that_nobody_waits_for_does_not_come(cx: &mut TestAppContext) {
    let drive = drive("Drive ohne Warten");
    type Leave = fn(&Bench, &mut TestAppContext);
    let ways: [(&str, Leave); 3] = [
        ("Weg A", |_, cx| {
            cx.update(end);
        }),
        ("Weg B", |app, cx| {
            assert!(app.act(cx, FirstStartService::back));
            assert_eq!(app.step(cx), Step::Over, "there is no page before it");
        }),
        ("Weg C", |_, cx| {
            cx.update(|cx| lock_all(LockReason::Session, cx));
        }),
    ];
    for (name, leave) in ways {
        let vault = in_the_cloud(&drive, name);
        let app = beside(Way::File, cx);
        fetch(&app, &vault, cx);
        leave(&app, cx);
        cx.run_until_parked();
        assert!(
            !file(name).exists() && !app.knows(&file(name), cx),
            "{name}"
        );
        assert!(!config::is_on_record(&file(name)), "{name}");
        assert_eq!(cx.update(end), None, "{name}");
    }
}

/// The second one counts, whether the first is still on its way or waits for
/// its password.
#[gpui::test]
fn another_file_takes_its_place(cx: &mut TestAppContext) {
    let drive = drive("Drive mit dreien");
    let [first, second, third] = ["Der erste geholt", "Der zweite geholt", "Der dritte geholt"]
        .map(|name| in_the_cloud(&drive, name));
    let app = beside(Way::File, cx);
    let opened = |cx: &mut TestAppContext| {
        app.service
            .read_with(cx, |service, _| service.opened().map(Path::to_path_buf))
    };
    fetch(&app, &first, cx);
    fetch(&app, &second, cx);
    cx.run_until_parked();
    assert!(!file("Der erste geholt").exists() && is_here(&app, cx));
    assert_eq!(opened(cx), Some(file("Der zweite geholt")));

    fetch(&app, &third, cx);
    assert!(!is_here(&app, cx));
    cx.run_until_parked();
    assert!(is_here(&app, cx) && app.knows(&file("Der zweite geholt"), cx));
    assert_eq!(opened(cx), Some(file("Der dritte geholt")));
    app.front_is_as_it_was(cx);
}

/// The page says that it did not come, and takes the next file.
#[gpui::test]
fn after_one_that_does_not_come_another_can_be_chosen(cx: &mut TestAppContext) {
    let drive = drive("Drive mit Luecke");
    let gone = drive.join("Geloescht.kdbx");
    let trouble =
        |app: &Bench, cx: &mut TestAppContext| app.flow(cx, |flow| flow.file_trouble().cloned());
    let without_one = |cx: &mut TestAppContext| {
        let app = beside(Way::File, cx);
        fetch(&app, &gone, cx);
        cx.run_until_parked();
        assert_eq!(app.step(cx), Step::Open);
        assert!(matches!(
            trouble(&app, cx),
            Some(FileTrouble::NotFetched { .. })
        ));
        assert!(!file("Geloescht").exists() && !app.knows(&file("Geloescht"), cx));
        app.front_is_as_it_was(cx);
        app
    };
    let take = |app: &Bench, file: &Path, cx: &mut TestAppContext| {
        app.act(cx, |service, cx| service.take_file(file.to_path_buf(), cx))
    };

    let app = without_one(cx);
    assert!(take(&app, Path::new("/a/Foto.png"), cx));
    let not_a_vault = Some(FileTrouble::NotKeePass("Foto.png".into()));
    assert_eq!(trouble(&app, cx), not_a_vault);
    let there = in_the_cloud(&drive, "Doch noch da");
    assert!(take(&app, &there, cx));
    cx.run_until_parked();
    assert!(app.step(cx) == Step::Unlock && is_here(&app, cx));
    // Every other page leaves a file to the main window.
    assert!(!take(&app, Path::new("/a/Foto.png"), cx));
    cx.update(end);

    // One that is on this Mac is for the main window, which asks for its
    // password.
    let app = without_one(cx);
    let local = home().join("Auf diesem Mac.kdbx");
    assert!(take(&app, &local, cx));
    assert_eq!(app.step(cx), Step::Over);
    assert_eq!(app.to_show(cx), Some(local));
}

/// One that was opened before has its copy here already, and that is what the
/// main window goes to. The file in iCloud Drive on the list of vaults would be
/// opened there from then on, also by another Mac at the same time.
#[gpui::test]
fn one_that_has_a_copy_here_goes_on_with_the_copy(cx: &mut TestAppContext) {
    let drive = drive("Drive mit Kopie");
    // As the Finder spells it. A bookmark leads to that.
    let vault = in_the_cloud(&drive, "Schon einmal da");
    let vault = vault.canonicalize().expect("it is there");
    let copy = file("Schon einmal da");
    let app = beside(Way::File, cx);
    fetch(&app, &vault, cx);
    cx.run_until_parked();
    assert!(copy.exists() && app.knows(&copy, cx));
    cx.update(end);

    let app = beside(Way::File, cx);
    fetch(&app, &drive.join("Gibt es nicht.kdbx"), cx);
    cx.run_until_parked();
    assert_eq!(app.step(cx), Step::Open);
    let took = app.act(cx, |service, cx| service.take_file(vault.clone(), cx));
    cx.run_until_parked();
    assert!(took && app.step(cx) == Step::Over);
    assert_eq!(app.to_show(cx), Some(copy.clone()));
    assert!(app.knows(&copy, cx) && !app.knows(&vault, cx));
    app.front_is_as_it_was(cx);
}

/// The last vault is removed while the file is on its way, and the main window
/// goes. The file comes to the lock screen of the app, and only once.
#[gpui::test]
fn one_on_its_way_is_the_first_one_then(cx: &mut TestAppContext) {
    let drive = drive("Drive ohne Fenster");
    let vault = in_the_cloud(&drive, "Der erste geholt nun");
    let copy = file("Der erste geholt nun");
    let app = beside(Way::File, cx);
    app.has_nothing_open(cx);
    fetch(&app, &vault, cx);
    app.act(cx, FirstStartService::becomes_the_first);
    cx.run_until_parked();
    assert_eq!(app.step(cx), Step::Unlock);
    app.state.read_with(cx, |state, _| {
        assert_eq!(state.pending_unlock_path(), Some(copy.clone()));
    });
    assert!(is_here(&app, cx) && copy.exists());
    assert!(!file("Der erste geholt nun 2").exists());
    assert!(app.act(cx, FirstStartService::back));
    assert_eq!(app.step(cx), Step::Open, "as in every first start");
}

/// The pages of something else stay as they are.
#[gpui::test]
fn it_takes_no_page_from_anything_else(cx: &mut TestAppContext) {
    let drive = drive("Drive nebenbei");
    let vault = in_the_cloud(&drive, "Nebenbei");
    for way in [Way::New, Way::Join] {
        let app = beside(way, cx);
        let step = app.step(cx);
        fetch(&app, &vault, cx);
        cx.run_until_parked();
        assert_eq!(app.step(cx), step);
        assert!(!file("Nebenbei").exists());
        cx.update(end);
    }
}
