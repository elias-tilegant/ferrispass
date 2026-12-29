//! Each button that a page draws changes something or leads somewhere.

use std::collections::BTreeSet;

use super::turning::ends_with;
use super::*;
use crate::app::connect::{again, copy};
use crate::app::start::join::tests as joins;
use crate::app::{SyncFailure, SyncStatus};
use crate::sync::config::SyncProvider;

/// Presses what the page has, one button after the other, each on a page of its
/// own.
fn press_all(
    app: &copies::Bench,
    about: About,
    what: &str,
    show: &dyn Fn(&mut TestAppContext),
    cx: &mut TestAppContext,
) -> BTreeSet<String> {
    let mut pressed = BTreeSet::new();
    let mut at = 0;
    loop {
        // Nothing is left of the one before.
        if handle(cx).is_some() {
            with(cx, |view, window, cx| view.close(window, cx));
        }
        // Nobody offers a sync to a vault that has one.
        if about == About::Copy {
            app.state.update(cx, |state, cx| {
                let done = state.disconnect_sync_for(&app.vault(), cx);
                done.expect("nothing else goes on");
            });
            cx.run_until_parked();
        }
        ask_for(about, app.vault(), cx);
        show(cx);
        read(cx);
        let (at_first, page_now) = (self::at(cx), page(cx));
        let Some(act) = page_now.acts().get(at).copied() else {
            return pressed;
        };
        at += 1;
        // Under the field it says already what is wrong with the link.
        let is_said = act == Act::WithTheLink
            && page_now
                .blocks
                .iter()
                .any(|it| matches!(it, Block::Link(_)));
        cx.write_to_clipboard(ClipboardItem::new_string("before".into()));
        cx.update(|cx| cx.open_url(""));
        finder::shown::take();
        let has_turned = with(cx, |view, window, cx| {
            let before = (view.at, view.page(None, cx));
            view.run(act, window, cx);
            before != (view.at, view.page(None, cx))
        });
        let is_now = handle(cx).map(|_| (self::at(cx), page(cx)));
        let has_turned = has_turned || is_now != Some((at_first, page_now));
        let copied = cx.read_from_clipboard().and_then(|item| item.text());
        let has_a_dialog = cx.did_prompt_for_new_path();
        if has_a_dialog {
            cx.simulate_new_path_selection(|_| None);
        }
        let is_noticed = has_turned
            || is_said
            || copied.as_deref() != Some("before")
            || cx.opened_url().is_some_and(|address| !address.is_empty())
            || !finder::shown::take().is_empty()
            || has_a_dialog
            || handle(cx).is_none();
        assert!(is_noticed, "{act:?} on {what} does nothing");
        pressed.insert(format!("{act:?}"));
    }
}

#[gpui::test]
fn every_button_of_a_copy_does_something(cx: &mut TestAppContext) {
    if !run_in_own_home(module_path!(), "every_button_of_a_copy_does_something") {
        return;
    }
    prepare(cx);
    let app = copies::without_a_window("window-buttons", cx);
    let mut pressed = BTreeSet::new();
    let every_page = || copy::tests::every_page_of(&app.vault(), "nora");
    for number in 0..every_page().len() {
        let copy = || every_page().remove(number);
        let show = |cx: &mut TestAppContext| {
            with(cx, |view, _, cx| {
                let Steps::Copy(service) = &view.steps else {
                    panic!("a copy");
                };
                service.update(cx, |service, cx| service.show_for_test(copy(), cx));
            });
        };
        let what = format!("{:?} {:?}", copy().page(), copy().cloud());
        pressed.extend(press_all(&app, About::Copy, &what, &show, cx));
    }
    for act in [
        "Create",
        "TryAgain",
        "OtherFolder",
        "SignInForIt",
        "SystemSettings",
    ] {
        assert!(pressed.contains(act), "never {act}: {pressed:?}");
    }
    app.end();
}

#[gpui::test]
fn every_button_about_a_file_that_is_there_does_something(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "every_button_about_a_file_that_is_there_does_something",
    ) {
        return;
    }
    prepare(cx);
    let app = copies::without_a_window("window-buttons-there", cx);
    let mut pressed = BTreeSet::new();
    let files = [
        (Cloud::ICloudDrive, false),
        (Cloud::OneDrive, false),
        (Cloud::OneDrive, true),
    ];
    for (cloud, is_chosen) in files {
        let every_page = || files::tests::every_page(cloud, is_chosen, "nora");
        for number in 0..every_page().len() {
            let there = || every_page().remove(number);
            let what = format!("{number} {:?} {cloud:?} {is_chosen}", there().page());
            let show = |cx: &mut TestAppContext| shows_a_file(there(), "nora", cx);
            pressed.extend(press_all(&app, About::Copy, &what, &show, cx));
        }
    }
    for number in 0..joins::every_page_to_choose("nora").len() {
        let join = || joins::every_page_to_choose("nora").remove(number);
        let what = format!("{number} {:?}", join().page());
        let show = |cx: &mut TestAppContext| shows_a_choice(join(), "nora", cx);
        pressed.extend(press_all(&app, About::Copy, &what, &show, cx));
    }
    for act in [
        "SyncWithIt",
        "SecondCopy",
        "OtherFolder",
        "AnotherFile",
        "TryAgain",
        "TakeIt",
        "PasteLink",
        "WithTheLink",
        "WithoutLink",
        "OtherAccount",
        "SignIn",
        "NewCode",
        "OtherMac",
        "MainWindow",
    ] {
        assert!(pressed.contains(act), "never {act}: {pressed:?}");
    }
    app.end();
}

#[gpui::test]
fn every_button_of_signing_in_again_does_something(cx: &mut TestAppContext) {
    prepare(cx);
    let app = copies::without_a_window("window-buttons-again", cx);
    let mut pressed = BTreeSet::new();
    let how = [
        SyncStatus::Idle,
        SyncStatus::Waiting,
        SyncStatus::Failed(SyncFailure::Offline.into()),
    ];
    for number in 0..again::tests::every_page("nora").len() {
        let again = || again::tests::every_page("nora").remove(number);
        for how in &how {
            let show = |cx: &mut TestAppContext| {
                ends_with(how.clone(), &app, cx);
                with(cx, |view, _, cx| {
                    let Steps::Again(service) = &view.steps else {
                        panic!("signing in again");
                    };
                    service.update(cx, |service, cx| service.show_for_test(again(), cx));
                });
            };
            let what = format!("{:?}", again().page());
            pressed.extend(press_all(&app, About::SignInAgain, &what, &show, cx));
        }
    }
    for act in ["TryAgain", "NewCode", "ToTheBrowser", "AskTheIt", "Done"] {
        assert!(pressed.contains(act), "never {act}: {pressed:?}");
    }
    app.end();
}

#[gpui::test]
fn every_button_of_the_way_to_another_mac_does_something(cx: &mut TestAppContext) {
    prepare(cx);
    let app = copies::without_a_window("window-buttons-elsewhere", cx);
    let mut pressed = BTreeSet::new();
    let address = "https://nordhafen.sharepoint.com/sites/Beratung/Dokumente/Haus.kdbx";
    for provider in [SyncProvider::ICloudDrive, SyncProvider::SharePoint] {
        let none = String::new();
        let settings = SyncConfig {
            provider,
            ..SyncConfig::new_icloud(app.vault(), address.into(), none.clone(), none)
        };
        crate::sync::config::save(&settings).unwrap();
        let what = format!("{provider:?}");
        pressed.extend(press_all(&app, About::Elsewhere, &what, &|_| {}, cx));
    }
    let all = ["CopyLink", "Done", "ShowTheCopy"].map(String::from);
    assert_eq!(pressed, BTreeSet::from(all));
    app.end();
}
