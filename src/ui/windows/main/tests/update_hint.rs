//! The line about a new version of FerrisPass over the foot of the sidebar.

use super::*;
use crate::ui::vm::main::Zone;
use crate::update::{Trouble, UpdateInfo, UpdateStatus};

fn info() -> UpdateInfo {
    serde_json::from_value(serde_json::json!({
        "version": "1.1.0", "notes": "", "pub_date": null
    }))
    .expect("what an update says of itself")
}

/// The line is there only while there is something to do or a download runs,
/// and the foot stays where it is when it comes. What runs is no button.
#[gpui::test]
fn a_new_version_takes_one_line_over_the_foot(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let trash = |cx: &mut TestAppContext| app.place_row(cx, Zone::Foot, "Trash");
    let hint = |cx: &mut TestAppContext| app.at(cx, "fp-hint-line");
    let becomes = |cx: &mut TestAppContext, status: UpdateStatus| {
        app.state
            .update(cx, |state, cx| state.pretend_the_update_is(status, cx));
        cx.run_until_parked();
        app.view.read_with(cx, |view, _| {
            let update = &view.vm.sidebar().expect("the sidebar").update;
            update.as_ref().map(|update| update.words().to_string())
        })
    };
    let before = trash(cx);
    for quiet in [
        UpdateStatus::Idle,
        UpdateStatus::Checking,
        UpdateStatus::LookFailed {
            trouble: Trouble::NotReached,
            reason: "no answer".into(),
        },
    ] {
        assert_eq!(becomes(cx, quiet), None);
        assert_eq!(hint(cx), None);
    }
    let words = becomes(cx, UpdateStatus::Available(info()));
    assert_eq!(words.as_deref(), Some("Install version 1.1"));
    let hole = serde_json::json!([{"version": "1.1.0", "security": {}}]);
    let secure = UpdateInfo {
        news: crate::news::from_manifest(hole),
        ..info()
    };
    let words = becomes(cx, UpdateStatus::Available(secure));
    assert_eq!(words.as_deref(), Some("Install security update 1.1"));
    let line = hint(cx).expect("the line");
    assert!(line.bottom() < before.y);
    assert_eq!(trash(cx), before, "the foot does not move");

    let words = becomes(
        cx,
        UpdateStatus::Downloading {
            info: info(),
            progress: 0.4,
        },
    );
    assert_eq!(words.as_deref(), Some("Downloading version 1.1"));
    assert_eq!(hint(cx), Some(line), "it stays where it is");
    let words = becomes(cx, UpdateStatus::ReadyToRestart(info()));
    assert_eq!(words.as_deref(), Some("Restart for version 1.1"));
}

/// What failed after somebody asked for it does not go without a word. Why it
/// did stands in the settings, and a press leads there.
#[gpui::test]
fn a_version_that_was_not_installed_leads_to_the_settings(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.state.update(cx, |state, cx| {
        let failed = UpdateStatus::InstallFailed {
            info: info(),
            trouble: Trouble::WrongPlace,
            reason: "/Volumes/geheim".into(),
            release_changed: false,
        };
        state.pretend_the_update_is(failed, cx);
    });
    cx.run_until_parked();
    app.view.read_with(cx, |view, _| {
        let update = &view.vm.sidebar().expect("the sidebar").update;
        let words = update.as_ref().map(|update| update.words().to_string());
        assert_eq!(words.as_deref(), Some("Version 1.1 not installed"));
    });
    let line = app.at(cx, "fp-hint-line").expect("the line");
    app.click(cx, line.center());
    assert_eq!(app.overlay(cx), Overlay::Settings);
}
