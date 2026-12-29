//! A file from the Finder that is held over the window with an open vault.

use gpui::{ExternalPaths, FileDropEvent, InputEvent as _};

use super::*;
use crate::i18n::{Language, shown_in};
use crate::tr;
use crate::ui::ds::components::main_window::heard;
use crate::ui::vm::start::no_vault;

const VAULT: &str = "/nonexistent/ferrispass-held-file-tests/Haushalt.kdbx";
const PICTURE: &str = "/nonexistent/ferrispass-held-file-tests/Foto.png";
const AREA: &str = "fp-drop-area";

impl App {
    /// Whether the area is there while these files are over the window.
    fn hold_files(&self, cx: &mut TestAppContext, files: &[&str]) -> bool {
        let position = point(px(600.), px(300.));
        let paths = ExternalPaths(files.iter().map(PathBuf::from).collect());
        let mut window = self.see(cx);
        window.simulate_event(FileDropEvent::Entered { position, paths });
        window.simulate_event(FileDropEvent::Pending { position });
        window.run_until_parked();
        window.debug_bounds(AREA).is_some()
    }

    fn files_leave(&self, cx: &mut TestAppContext) {
        self.see(cx).simulate_event(FileDropEvent::Exited);
        cx.run_until_parked();
    }

    fn drop_files(&self, cx: &mut TestAppContext) {
        let position = point(px(600.), px(300.));
        self.see(cx)
            .simulate_event(FileDropEvent::Submit { position });
        cx.run_until_parked();
    }

    /// What the area says.
    fn area_says(&self, cx: &mut TestAppContext) -> Vec<String> {
        let heard = heard::again(&mut self.see(cx));
        let area = heard
            .into_iter()
            .filter(|node| node.key == Some("start-drop".into()));
        area.map(|node| node.value).collect()
    }

    fn head_says(&self, cx: &mut TestAppContext) -> Option<SharedString> {
        self.view.read_with(cx, |view, _| view.news.clone())
    }

    fn asks_for_a_password(&self, cx: &mut TestAppContext) -> Option<PathBuf> {
        self.state
            .read_with(cx, |state, _| state.pending_unlock_path())
    }
}

/// It lies over the sheet, up to every edge, and takes nothing away from what
/// is there.
#[gpui::test]
fn the_area_covers_the_sheet(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let entry = app.pick(cx, "NHP 100");
    for language in [Language::German, Language::English] {
        shown_in::with(language, || {
            assert!(app.hold_files(cx, &[VAULT]), "{language:?}");
            assert_eq!(app.at(cx, AREA), app.at(cx, "fp-sheet"));
            let says = format!("{}. Haushalt.kdbx", tr!("start.let_go"));
            assert_eq!(app.area_says(cx), [says]);
        });
        app.files_leave(cx);
        assert!(app.at(cx, AREA).is_none());
        assert_eq!(app.shown(cx).as_ref(), Some(&entry));
    }
    assert!(app.hold_files(cx, &[VAULT]));
    app.drop_files(cx);
    assert!(app.at(cx, AREA).is_none());
    assert_eq!(app.asks_for_a_password(cx), Some(PathBuf::from(VAULT)));
}

/// Whoever holds a picture reads why it does not open before they let go, in
/// the words that stand there afterwards.
#[gpui::test]
fn a_file_that_is_no_vault_is_refused_in_the_air(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let words = no_vault("Foto.png");
    assert!(app.hold_files(cx, &[PICTURE]));
    assert_eq!(app.area_says(cx), [words.to_string()]);
    assert_eq!(app.head_says(cx), None);
    app.drop_files(cx);
    assert!(app.at(cx, AREA).is_none());
    assert_eq!(app.head_says(cx), Some(words));
    assert_eq!(app.asks_for_a_password(cx), None);
}

/// Of several files the area names the one that opens.
#[gpui::test]
fn the_vault_among_several_files_is_the_one(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    assert!(app.hold_files(cx, &[PICTURE, VAULT]));
    assert!(app.area_says(cx)[0].contains("Haushalt.kdbx"));
    app.drop_files(cx);
    assert_eq!(app.asks_for_a_password(cx), Some(PathBuf::from(VAULT)));
}

/// Beside a form and under a dialog letting go asks something first, or does
/// nothing, so nothing promises that it opens.
#[gpui::test]
fn there_is_no_area_where_something_comes_first(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    app.pick(cx, "NHP 100");
    app.keys(cx, "cmd-e");
    assert!(app.is_editing(cx));
    for file in [VAULT, PICTURE] {
        assert!(!app.hold_files(cx, &[file]), "{file} beside the form");
        app.files_leave(cx);
    }
    app.keys(cx, "escape");
    app.open_dialog(cx);
    assert!(!app.hold_files(cx, &[VAULT]), "under the dialog");
    app.files_leave(cx);
    app.close_dialog(cx);

    // Both may come up while there is a file in the air already.
    assert!(app.hold_files(cx, &[VAULT]));
    app.open_dialog(cx);
    assert!(app.at(cx, AREA).is_none());
    app.close_dialog(cx);
    assert!(app.at(cx, AREA).is_none(), "until it moves again");
    assert!(app.hold_files(cx, &[VAULT]));
}

/// Straight from this window over another one of FerrisPass there is a file in
/// the air all the time.
#[gpui::test]
fn a_file_that_left_the_window_is_not_over_it(cx: &mut TestAppContext) {
    let app = open(cx, consultant());
    let other: gpui::AnyWindowHandle = cx.add_window(|_, _| gpui::Empty).into();
    assert!(app.hold_files(cx, &[VAULT]));
    // Nothing is drawn in between.
    cx.update(|cx| {
        let of = |window: gpui::AnyWindowHandle, event: FileDropEvent, cx: &mut gpui::App| {
            let gives = |_: gpui::AnyView, window: &mut Window, cx: &mut gpui::App| {
                window.dispatch_event(event.to_platform_input(), cx);
            };
            window.update(cx, gives).unwrap();
        };
        of(app.window, FileDropEvent::Exited, cx);
        let position = point(px(10.), px(10.));
        let paths = ExternalPaths([PathBuf::from(VAULT)].into_iter().collect());
        of(other, FileDropEvent::Entered { position, paths }, cx);
        assert!(cx.has_active_drag());
    });
    cx.run_until_parked();
    assert!(app.at(cx, AREA).is_none());
}
