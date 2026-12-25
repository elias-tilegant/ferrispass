//! The copy keys of the main window, pressed as a user presses them, and its
//! one-time code: masked wherever it stands, copied without being shown, and
//! never copied in its last five seconds.
use super::*;
use crate::app::services::one_time_code::test_clock;
use crate::app::services::settings::change_in_memory;
use crate::app::{LibrarySelection, Overlay, VaultStatus};
use crate::clipboard::{AccessBehavior, fake::FakePasteboard};
use crate::keepass::repository::snapshot_from_database;
use crate::keepass::{OtpDisplay, VaultDocument};
use crate::ui::legacy::screens::vault::code_texts;
use ::keepass::db::fields;
use gpui::{Modifiers, TestAppContext, VisualTestContext, WindowHandle};
use gpui_component::Root;

const USERNAME: &str = "alice";
const PASSWORD: &str = "correct horse";
const OTP: &str = "otpauth://totp/X?secret=JBSWY3DPEHPK3PXP";

struct Shown {
    pasteboard: FakePasteboard,
    state: Entity<AppState>,
    shell: Entity<AppShell>,
    window: WindowHandle<Root>,
    /// Webmail, with a user name, a password and a one-time code.
    webmail: String,
    /// Files, with a user name and a password only.
    files: String,
}

/// The main window with a vault of two entries, Webmail picked, and the
/// keyboard on the window itself, as after a click on the row.
fn open(cx: &mut TestAppContext) -> Shown {
    OLD_SHAPE.set(true);
    let pasteboard = FakePasteboard::new(AccessBehavior::Default);
    cx.update(|cx| {
        gpui_component::init(cx);
        crate::app::actions::init(cx);
        ClipboardService::install_for_test(cx, Box::new(pasteboard.clone()));
    });
    let mut database = ::keepass::db::Database::new();
    {
        let mut root = database.root_mut();
        let mut entry = root.add_entry();
        entry.set_unprotected(fields::TITLE, "Webmail");
        entry.set_unprotected(fields::USERNAME, USERNAME);
        entry.set_protected(fields::PASSWORD, PASSWORD);
        entry.set_protected(fields::OTP, OTP);
        let mut entry = root.add_entry();
        entry.set_unprotected(fields::TITLE, "Files");
        entry.set_unprotected(fields::USERNAME, "bob");
        entry.set_protected(fields::PASSWORD, "sp-files");
    }
    let snapshot = snapshot_from_database(&database);
    let state = cx.new(|_| {
        let mut state = AppState::default();
        state.open_for_test(
            PathBuf::from("/tmp/copy-keys.kdbx"),
            VaultDocument::new(database, snapshot, "pw".to_string(), None),
        );
        state
    });
    let mut shell = None;
    let window = cx.add_window(|window, cx| {
        let view = cx.new(|cx| {
            change_in_memory(cx, |settings| settings.clipboard_clear_secs = Some(10));
            AppShell::new(state.clone(), window, cx)
        });
        shell = Some(view.clone());
        Root::new(view, window, cx)
    });
    cx.run_until_parked();
    let id = |cx: &mut TestAppContext, title: &str| {
        state.read_with(cx, |state, _| {
            let VaultStatus::Open { document, .. } = state.vault_status() else {
                panic!("the vault has to be open");
            };
            document
                .snapshot()
                .live_entries()
                .into_iter()
                .find(|entry| entry.title == title)
                .map(|entry| entry.id.clone())
                .expect("the entry")
        })
    };
    let (webmail, files) = (id(cx, "Webmail"), id(cx, "Files"));
    let shown = Shown {
        pasteboard,
        state,
        shell: shell.expect("shell view"),
        window,
        webmail,
        files,
    };
    // The list is built when the view changes; it starts empty here.
    shown.state.update(cx, |state, cx| {
        state.select_library(LibrarySelection::Favorites, cx);
        state.select_library(LibrarySelection::AllItems, cx);
    });
    shown.pick(cx, &shown.webmail);
    shown
}

impl Shown {
    fn pick(&self, cx: &mut TestAppContext, entry: &str) {
        self.state.update(cx, |state, cx| {
            state.select_entry(entry.to_string(), cx);
        });
        cx.run_until_parked();
    }

    /// Puts the keyboard on the window itself, where a click on a row leaves
    /// it.
    fn focus_window(&self, cx: &mut TestAppContext) {
        self.window
            .update(cx, |_, window, cx| {
                let focus = self.shell.read(cx).focus_handle.clone();
                window.focus(&focus, cx);
            })
            .expect("the window");
        cx.run_until_parked();
    }

    fn keys(&self, cx: &mut TestAppContext, keystrokes: &str) {
        cx.simulate_keystrokes(self.window.into(), keystrokes);
        cx.run_until_parked();
    }

    /// How often something was copied, and what is there now.
    fn copied(&self) -> (usize, Option<String>) {
        let ledger = self.pasteboard.ledger();
        (ledger.writes, ledger.text.clone())
    }

    /// The digits of Webmail's one-time code at this moment.
    fn code(&self, cx: &mut TestAppContext) -> String {
        cx.update(|cx| {
            let now = one_time_code::now(cx);
            self.state
                .read(cx)
                .totp_for_entry(&self.webmail, now)
                .expect("a code")
                .code
                .chars()
                .filter(char::is_ascii_digit)
                .collect()
        })
    }

    fn waits(&self, cx: &mut TestAppContext) -> bool {
        self.shell
            .read_with(cx, |shell, _| shell.waiting_code.is_some())
    }
}

fn advance(cx: &mut TestAppContext, millis: u64) {
    cx.executor().advance_clock(Duration::from_millis(millis));
    cx.run_until_parked();
}

/// Cmd+C copies the user name, Shift+Cmd+C the password and Option+Cmd+C the
/// one-time code of the entry in the detail panel. Shift+Cmd+U, the key of
/// the user name before, still copies it.
#[gpui::test]
fn each_copy_key_copies_its_own_value_in_the_main_window(cx: &mut TestAppContext) {
    let app = open(cx);
    let code = app.code(cx);
    for (at, (key, value)) in [
        ("cmd-c", USERNAME),
        ("cmd-shift-c", PASSWORD),
        ("alt-cmd-c", code.as_str()),
        ("cmd-shift-u", USERNAME),
    ]
    .into_iter()
    .enumerate()
    {
        app.keys(cx, key);
        assert_eq!(app.copied(), (at + 1, Some(value.to_string())), "{key}");
    }
    assert_eq!(cx.read_from_clipboard(), None, "past the clipboard service");
}

/// While the entry editor or the settings lie over the entry, no copy key
/// reaches it: Shift+Cmd+C in the editor's password field would otherwise
/// copy the password of the entry behind it.
#[gpui::test]
fn no_copy_key_reaches_an_entry_behind_a_dialog(cx: &mut TestAppContext) {
    let app = open(cx);
    for overlay in [Overlay::AddEntry, Overlay::Settings] {
        app.state
            .update(cx, |state, cx| state.open_overlay(overlay.clone(), cx));
        cx.run_until_parked();
        assert!(
            app.state
                .read_with(cx, |state, _| state.overlay().is_active())
        );
        for key in ["cmd-c", "cmd-shift-c", "alt-cmd-c", "cmd-shift-u"] {
            app.keys(cx, key);
            assert_eq!(app.copied(), (0, None), "{key} over {overlay:?}");
            assert!(!app.waits(cx), "{key} over {overlay:?}");
        }
        app.state.update(cx, |state, cx| {
            state.close_overlay(cx);
        });
        cx.run_until_parked();
    }
    app.focus_window(cx);
    app.keys(cx, "cmd-shift-c");
    assert_eq!(app.copied(), (1, Some(PASSWORD.to_string())));
}

/// Everything the detail panel says about a one-time code, which is also all
/// that assistive technology gets of it, holds none of its digits: with time
/// left, in the last five seconds and while a copy waits for the next code.
/// The window's screens never read the digits either, so no other text can
/// show them; only the function that copies does.
#[test]
fn the_code_is_masked_in_the_main_window() {
    let otp = |millis: u64| OtpDisplay {
        code: "739 114".to_string(),
        remaining: Duration::from_millis(millis),
        period: Duration::from_secs(30),
    };
    for (millis, waits, label, shown) in [
        (12_000, false, "One-time code · 12 s", "••• •••"),
        (12_000, true, "One-time code · 12 s", "••• •••"),
        (2_400, false, "One-time code · expires in 3 s", "••• •••"),
        (
            2_400,
            true,
            "One-time code",
            "New code in 3 s · Esc cancels",
        ),
    ] {
        let texts = code_texts(Some(&otp(millis)), waits);
        assert_eq!(
            (texts.label.as_str(), texts.shown.as_str()),
            (label, shown),
            "{millis} ms left, waits: {waits}"
        );
    }
    assert_eq!(code_texts(None, false).shown, "-");

    let ui = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/ui/legacy");
    let mut files = vec![ui];
    let mut reads = Vec::new();
    let mut read = 0;
    while let Some(path) = files.pop() {
        if path.is_dir() {
            files.extend(std::fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
            continue;
        }
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if !name.ends_with(".rs") || name.ends_with("tests.rs") {
            continue;
        }
        read += 1;
        let source = std::fs::read_to_string(&path).unwrap();
        for line in source.lines().map(str::trim) {
            if !line.starts_with("//")
                && (line.contains("totp_for_")
                    || line.contains("otp.code")
                    || line.contains("o.code"))
            {
                reads.push(format!("{name}: {line}"));
            }
        }
    }
    reads.sort();
    assert!(read > 20, "the screens and the shell were read");
    assert_eq!(
        reads,
        [
            "secrets.rs: let Some(otp) = self.state.read(cx).totp_for_entry(entry_id, now) else {",
            "vault.rs: let otp = state_entity.read(cx).totp_for_selected_entry(now);",
        ],
        "who reads a one-time code"
    );
}

/// In its last five seconds the key does not copy the code: the next one is
/// copied when it starts. Escape, another entry, another copy, here or in
/// another app, and a lock end the wait, and no code is copied after that.
#[gpui::test]
fn a_code_about_to_end_waits_in_the_main_window(cx: &mut TestAppContext) {
    let app = open(cx);
    cx.update(|cx| test_clock::start_with(Duration::from_secs(5), cx));
    let old = app.code(cx);
    app.keys(cx, "alt-cmd-c");
    assert_eq!(app.copied(), (1, Some(old.clone())), "five seconds left");

    advance(cx, 2_500);
    app.keys(cx, "alt-cmd-c");
    assert_eq!(app.copied().0, 1, "the old code was copied");
    assert!(app.waits(cx));
    advance(cx, 2_400);
    assert_eq!(app.copied().0, 1, "0.1 s before the next code");
    advance(cx, 200);
    let new = app.code(cx);
    assert_ne!(new, old, "the test needs two codes");
    assert_eq!(app.copied(), (2, Some(new)), "the next code");
    assert!(!app.waits(cx));

    for end in [
        "escape",
        "another entry",
        "another copy",
        "a copy in another app",
        "a lock",
    ] {
        cx.update(|cx| test_clock::start_with(Duration::from_secs(3), cx));
        app.focus_window(cx);
        app.keys(cx, "alt-cmd-c");
        assert!(app.waits(cx), "{end}: the test needs a wait");
        let mut copies = app.copied().0;
        match end {
            "escape" => app.keys(cx, "escape"),
            "another entry" => app.pick(cx, &app.files),
            "another copy" => {
                app.keys(cx, "cmd-c");
                copies += 1;
            }
            // Text selected in the window's own search field goes this way
            // too: the field copies it without telling the window.
            "a copy in another app" => {
                app.pasteboard.foreign_write("a note");
                advance(cx, 300);
            }
            _ => {
                app.state.update(cx, |state, cx| {
                    let _ = state.lock_vault(cx);
                });
                cx.run_until_parked();
            }
        }
        assert!(!app.waits(cx), "{end} left the wait");
        advance(cx, 5_000);
        assert_eq!(app.copied().0, copies, "{end}: a code was copied later");
        if end != "a lock" {
            app.pick(cx, &app.webmail);
        }
    }
}

/// A password copied before is cleared when its time is over. Nobody copied
/// anything then, so a wait for the next code goes on.
#[gpui::test]
fn clearing_an_earlier_copy_leaves_the_main_window_waiting(cx: &mut TestAppContext) {
    let app = open(cx);
    cx.update(|cx| test_clock::start_with(Duration::from_secs(12), cx));
    app.keys(cx, "cmd-shift-c");
    advance(cx, 9_000);
    app.keys(cx, "alt-cmd-c");
    advance(cx, 1_300);
    assert_eq!(app.copied(), (1, None), "the password is cleared");
    assert!(app.waits(cx), "the clear ended the wait");
    advance(cx, 1_800);
    assert_eq!(app.copied(), (2, Some(app.code(cx))));
}

/// A dialog that opens over the entry ends the wait: its countdown is
/// covered, and behind a dialog nothing is copied. Escape then closes the
/// dialog, at the first press.
#[gpui::test]
fn a_dialog_over_the_entry_ends_the_wait(cx: &mut TestAppContext) {
    let app = open(cx);
    cx.update(|cx| test_clock::start_with(Duration::from_secs(4), cx));
    app.keys(cx, "alt-cmd-c");
    assert!(app.waits(cx), "the test needs a wait");
    app.keys(cx, "cmd-,");
    let covered = |cx: &mut TestAppContext| {
        app.state
            .read_with(cx, |state, _| state.overlay().is_active())
    };
    assert!(covered(cx), "the settings are open");
    assert!(!app.waits(cx), "the wait goes on behind the settings");
    app.keys(cx, "escape");
    assert!(!covered(cx), "one Escape closes the settings");
    advance(cx, 5_000);
    assert_eq!(app.copied(), (0, None));
}

/// A copied code goes when it ends, before the time from the settings and
/// also with "Never"; a password keeps that time.
#[gpui::test]
fn a_code_copied_in_the_main_window_never_outlives_itself(cx: &mut TestAppContext) {
    let app = open(cx);
    for setting in [Some(10), None] {
        cx.update(|cx| change_in_memory(cx, |settings| settings.clipboard_clear_secs = setting));
        cx.update(|cx| test_clock::start_with(Duration::from_secs(8), cx));
        app.keys(cx, "alt-cmd-c");
        advance(cx, 7_900);
        assert!(app.copied().1.is_some(), "{setting:?}: cleared early");
        advance(cx, 100);
        assert_eq!(app.copied().1, None, "{setting:?}: outlived its time");
    }
    app.keys(cx, "cmd-shift-c");
    advance(cx, 60_000);
    assert_eq!(app.copied().1.as_deref(), Some(PASSWORD), "with Never");
}

/// A click on the masked code copies it.
#[gpui::test]
fn a_click_on_the_masked_code_copies_it(cx: &mut TestAppContext) {
    let app = open(cx);
    let mut window = VisualTestContext::from_window(app.window.into(), cx);
    window.run_until_parked();
    let row = window
        .debug_bounds("fp-detail-code")
        .expect("the code's row");
    window.simulate_click(row.center(), Modifiers::none());
    cx.run_until_parked();
    let code = app.code(cx);
    assert_eq!(app.copied(), (1, Some(code)));
}
