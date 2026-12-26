//! Keys, locks, waits and other windows in any order. There is one window or
//! none, the keyboard is always on something, the browser opens for a press and
//! for nothing else, and at the end there is a copy with settings or neither. A file
//! that was there before stays, and nobody has written into it without a tie. What
//! somebody types for it is kept only while its page asks for that.

use gpui::App;
use gpui_component::Root;
use rand::rngs::StdRng;
use rand::{Rng as _, SeedableRng as _};

use super::there::{is_held, is_there, keeps_the_keys, meets_the_file, typed};
use super::*;
use crate::sync::config::SyncProvider;

const SEEDS: u64 = 40;
const STEPS: usize = 60;
const KEYS: [&str; 17] = [
    "1", "2", "enter", "enter", "enter", "enter", "escape", "up", "down", "tab", "tab", "space",
    "p", "p", "w", "cmd-c", "cmd-w",
];

/// The address the browser was sent to since the last time.
fn opened(cx: &mut TestAppContext) -> Option<String> {
    let address = cx.opened_url().filter(|address| !address.is_empty());
    cx.update(|cx| cx.open_url(""));
    address
}

/// How many of these windows there are. The last page can also open the settings.
fn windows(cx: &mut TestAppContext) -> usize {
    let all = cx.windows();
    let is_one = |window: &AnyWindowHandle, cx: &mut App| {
        let root = window.downcast::<Root>().expect("a window of the app");
        let view = root.read_with(cx, |root, _| root.view().clone());
        view.is_ok_and(|view| view.downcast::<ConnectView>().is_ok())
    };
    cx.update(|cx| all.iter().filter(|window| is_one(window, cx)).count())
}

#[test]
fn whatever_is_pressed_the_window_keeps_its_promises() {
    if !run_in_own_home(
        module_path!(),
        "whatever_is_pressed_the_window_keeps_its_promises",
    ) {
        return;
    }
    let drive = icloud_drive().join("FerrisPass");
    let mut reached = std::collections::BTreeSet::new();
    // The rounds with a file that was there, and those that tied it.
    let (mut met, mut tied) = (0, 0);
    for seed in 0..SEEDS {
        let mut random = StdRng::seed_from_u64(seed);
        let cx = &mut TestAppContext::single();
        let _ = fs::remove_dir_all(&drive);
        let app = haus(&format!("any-{seed}"), cx);
        // Every other vault has a copy in OneDrive, and signs in again for it.
        let has_a_copy = seed % 2 == 1;
        if has_a_copy {
            let none = String::new();
            let settings = SyncConfig::new_icloud(app.vault(), "/".into(), none.clone(), none);
            crate::sync::config::save(&SyncConfig {
                provider: SyncProvider::SharePoint,
                account_email: format!("first-copy-window-any-{seed}@nordhafen.example"),
                drive_id: "drive".into(),
                item_id: "file".into(),
                ..settings
            })
            .unwrap();
        }
        // The others find their name taken in every second one. The file is this vault,
        // and opens with its password or with another one.
        let was_there = (seed % 4 == 2).then(|| {
            let file = is_there(&app, if seed % 8 == 2 { "pw" } else { "p" });
            let before = fs::read(&file).unwrap();
            (file, before)
        });
        opened(cx);
        if was_there.is_some() {
            meets_the_file(cx);
        }
        let mut done: Vec<String> = Vec::new();
        for _ in 0..STEPS {
            let mut is_locked = false;
            let step = match random.random_range(0..20) {
                0 => {
                    cx.update(|cx| lock_all(LockReason::Session, cx));
                    is_locked = true;
                    "lock"
                }
                1 => {
                    app.unlock(cx);
                    "unlock"
                }
                2 | 3 => {
                    let is_there = !app.microsoft.has_signed_in.get();
                    app.microsoft.has_signed_in.set(is_there);
                    "browser"
                }
                4..=6 => {
                    wait(cx);
                    "wait"
                }
                7 if handle(cx).is_some() => {
                    see(cx).deactivate_window();
                    see(cx).update(|window, _| window.activate_window());
                    "another app"
                }
                8 if cx.did_prompt_for_new_path() => {
                    let there = drive.join("Woanders.kdbx");
                    cx.simulate_new_path_selection(|_| Some(there));
                    "a folder"
                }
                9 | 10 => {
                    let abouts = [About::Copy, About::SignInAgain, About::Elsewhere];
                    let about = abouts[random.random_range(0..3)];
                    ask_for(about, app.vault(), cx);
                    "ask"
                }
                _ if handle(cx).is_some() => {
                    let key = KEYS[random.random_range(0..KEYS.len())];
                    if random.random_ratio(4, 5) {
                        read(cx);
                    }
                    tap(cx, key);
                    key
                }
                _ => {
                    let about = match has_a_copy {
                        true => About::SignInAgain,
                        false => About::Copy,
                    };
                    ask_for(about, app.vault(), cx);
                    "ask"
                }
            };
            cx.run_until_parked();
            let now = handle(cx).map(|_| at(cx));
            done.push(format!("{step} {now:?}"));
            let is_a_press = ["enter", "space"].contains(&step);
            if let Some(address) = opened(cx) {
                assert!(is_a_press, "{seed}: {done:?}");
                assert_eq!(address, DEVICE_LOGIN, "{seed}: {done:?}");
            }
            assert!(windows(cx) <= 1, "{seed}: {done:?}");
            let Some(now) = now else {
                continue;
            };
            reached.insert(format!("{now:?}"));
            let stays = matches!(now, At::Again(_));
            assert!(stays || !is_locked, "{seed}: {done:?}");
            let has_the_keyboard = with(cx, |_, window, cx| window.focused(cx).is_some());
            assert!(has_the_keyboard, "{seed}: {done:?}");
            let asks = now == At::There(TherePage::DoesNotOpen);
            assert!(asks || typed(cx).is_empty(), "{seed}: {done:?}");
            assert_eq!(is_held(&app, cx), !typed(cx).is_empty(), "{seed}: {done:?}");
            let has_the_caret = with(cx, |view, window, cx| {
                ConnectView::has_the_caret(&view.fields.password, window, cx)
            });
            let types = asks && has_the_caret;
            assert_eq!(keeps_the_keys(cx), types, "{seed}: {done:?}");
        }
        // The copy is there with its settings, or neither of them.
        if handle(cx).is_some() {
            with(cx, |view, window, cx| view.close(window, cx));
        }
        wait(cx);
        wait(cx);
        assert!(
            !is_held(&app, cx) && !keeps_the_keys(cx),
            "{seed}: {done:?}"
        );
        let files = fs::read_dir(&drive).map_or(0, |files| files.count());
        let in_the_drive = app
            .settings()
            .filter(|it| it.provider == SyncProvider::ICloudDrive)
            .map(|it| PathBuf::from(it.remote_url));
        let real = |file: &PathBuf| fs::canonicalize(file).unwrap();
        let is_tied_to_it =
            |file: &PathBuf| (in_the_drive.as_ref()).is_some_and(|tied| real(tied) == real(file));
        let expected = match &was_there {
            Some((file, _)) if is_tied_to_it(file) => 1,
            Some(_) => 1 + usize::from(in_the_drive.is_some()),
            None => usize::from(in_the_drive.is_some()),
        };
        assert_eq!(files, expected, "{seed}: {done:?}");
        if let Some((file, before)) = &was_there {
            let is_as_before = fs::read(file).unwrap() == *before;
            assert!(is_as_before || is_tied_to_it(file), "{seed}: {done:?}");
            met += 1;
            tied += usize::from(is_tied_to_it(file));
        }
        app.end();
        cx.quit();
    }
    // Often enough for what the test is about.
    assert!(met == 10 && tied >= 4, "met {met}, tied {tied}");
    for page in [
        "Copy(Where)",
        "Copy(SignIn)",
        "Copy(Browser)",
        "Copy(Plan)",
        "Copy(Done)",
        "There(Same)",
        "There(DoesNotOpen)",
        "There(Done)",
        "Again(Browser)",
        "Again(Done)",
        "Elsewhere",
    ] {
        assert!(reached.contains(page), "never at {page}: {reached:?}");
    }
}
