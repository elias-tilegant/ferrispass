//! Where the icons of a changed file are decoded: in the background while the
//! file is read, on every way they get into the vault. The answer to a
//! question goes in at once, and it finds them decoded.

use super::*;
use crate::custom_icon::decodes::{self, Decodes};
use crate::custom_icon::{decode, tests::png};
use crate::domain::FaviconImage;

fn in_background(icons: usize) -> Decodes {
    Decodes {
        on_main: 0,
        in_background: icons,
    }
}

impl File {
    /// The other program adds "Theirs" with an icon this wide.
    fn add_theirs(&self, side: u32) -> Vec<u8> {
        self.change(|theirs| {
            let theirs_id = add_entry(theirs, "Theirs");
            let mut entry = theirs.entry_mut(theirs_id).expect("the entry");
            entry.set_icon_custom_new(png(side, side));
        })
    }
}

/// The icon the entry titled `title` shows.
pub(super) fn icon(document: &VaultDocument, title: &str) -> Option<FaviconImage> {
    let entries = document.snapshot().live_entries();
    let entry = entries.into_iter().find(|entry| entry.title == title);
    entry.expect("the entry").favicon.image.clone()
}

/// A save finds a new icon in the file, with its vault in front, behind
/// another one, or behind the lock.
#[gpui::test]
fn a_merge_with_the_file_decodes_new_icons_in_the_background(cx: &mut TestAppContext) {
    let app = bench(cx);
    for place in ["in front", "behind another one", "locked"] {
        let file = app.open(&format!("{place}.kdbx"), cx);
        file.add_theirs(48);
        decodes::watch(cx.executor());
        app.start_edit(file.bank, "ours", cx);
        match place {
            "in front" => {}
            "locked" => {
                cx.update(|cx| lock_all(LockReason::Key, cx));
            }
            _ => app.state.update(cx, |state, _| state.park_active()),
        }
        cx.run_until_parked();

        assert_eq!(decodes::take(), in_background(1), "{place}");
        assert!(titles(&file.saved()).contains("Theirs"), "{place}");
        app.state.update(cx, |state, _| {
            let document = match place {
                "in front" => state.document_for_test(),
                "locked" => return,
                _ => &mut state.parked.get_mut(&file.path).expect("parked").document,
            };
            assert_eq!(icon(document, "Theirs"), decode(&png(48, 48)), "{place}");
            state.parked.clear();
        });
    }
}

/// Somebody goes on working at any point of it. The merge starts over then,
/// and still leaves nothing to decode for the vault that takes it.
#[gpui::test]
fn an_edit_during_a_merge_decodes_nothing_on_the_main_thread(cx: &mut TestAppContext) {
    let app = bench(cx);
    for step in 0..STEPS {
        let file = app.open(&format!("{step}.kdbx"), cx);
        file.add_theirs(48);
        decodes::watch(cx.executor());
        app.start_edit(file.bank, "ours", cx);
        for _ in 0..step {
            cx.executor().tick();
        }
        app.edit(file.mail, "ours", cx);

        let seen = decodes::take();
        assert_eq!(seen.on_main, 0, "step {step}");
        assert!(seen.in_background > 0, "step {step}");
        app.is_saved(&file, cx);
        let theirs = app
            .state
            .update(cx, |state, _| icon(state.document_for_test(), "Theirs"));
        assert_eq!(theirs, decode(&png(48, 48)), "step {step}");
    }
}

/// The answer is in the vault before it is saved, with every icon it brings:
/// the one that was picked and the one nobody was asked about. They were
/// decoded when the question came up.
#[gpui::test]
fn an_answer_shows_its_icons_at_once(cx: &mut TestAppContext) {
    let app = bench(cx);
    for side in [Side::Local, Side::Remote] {
        let file = app.open(&format!("{side:?}.kdbx"), cx);
        app.change_the_same_thing(&file, cx);
        // An icon only one side has changed is not up to the answer.
        app.state.update(cx, |state, _| {
            let document = state.document_for_test();
            let mut ours = document.database().clone();
            let mut bank = ours.entry_mut(file.bank).expect("the entry");
            bank.set_icon_builtin(1);
            let ours = DecodedDatabase::new(ours, document.known_icons());
            document.replace_database(ours);
        });
        file.change(|theirs| {
            let mut bank = theirs.entry_mut(file.bank).expect("the entry");
            bank.set_icon_custom_new(png(32, 32));
        });
        file.add_theirs(48);
        let picked = decode(&png(32, 32)).filter(|_| side == Side::Remote);
        let brought = decode(&png(48, 48));
        decodes::watch(cx.executor());
        app.save(cx);
        assert!(app.asks(cx));
        let shown = app.state.update(cx, |state, cx| {
            state.set_all_conflict_picks(side, cx);
            state.apply_file_conflict(cx);
            assert!(state.saves_in_flight.contains_key(&file.path));
            let document = state.document_for_test();
            ["Bank", "Theirs"].map(|title| icon(document, title))
        });
        assert_eq!(shown, [picked, brought], "{side:?}");
        cx.run_until_parked();
        app.edit(file.mail, "later", cx);

        assert_eq!(decodes::take(), in_background(2), "{side:?}");
        app.is_saved(&file, cx);
    }
}

/// The answer to the question of a sync is in the vault before anybody has
/// decoded what it brings: until then that shows as none. The save decodes
/// it, or the next one if somebody changes the vault in the meantime.
#[cfg(target_os = "macos")]
#[gpui::test]
fn the_icons_of_an_answer_to_the_sync_follow_it(cx: &mut TestAppContext) {
    if !run_in_own_home(
        module_path!(),
        "the_icons_of_an_answer_to_the_sync_follow_it",
    ) {
        return;
    }
    let app = bench(cx);
    let drive = tempfile::tempdir().expect("a folder for the cloud");
    for step in 0..STEPS {
        let file = app.open(&format!("{step}.kdbx"), cx);
        let cloud = app.connect(&file, drive.path(), cx);
        app.change_the_same_thing(&cloud, cx);
        cloud.change(|theirs| {
            let mut bank = theirs.entry_mut(file.bank).expect("the entry");
            bank.set_icon_custom_new(png(48, 48));
        });
        app.save(cx);
        decodes::watch(cx.executor());
        app.state.update(cx, |state, cx| {
            assert_eq!(state.overlay(), &Overlay::Conflict);
            state.set_all_conflict_picks(Side::Remote, cx);
            state.apply_conflict_resolution(cx);
            let vault = state.document_for_test();
            assert_eq!(
                username(vault.database(), file.bank).as_deref(),
                Some("theirs")
            );
            assert_eq!(icon(vault, "Bank"), None, "step {step}");
        });
        for _ in 0..step {
            cx.executor().tick();
        }
        app.edit(file.mail, "ours", cx);

        let seen = decodes::take();
        assert_eq!(seen.on_main, 0, "step {step}");
        assert!(seen.in_background > 0, "step {step}");
        app.is_saved(&file, cx);
        let bank = app
            .state
            .update(cx, |state, _| icon(state.document_for_test(), "Bank"));
        assert_eq!(bank, decode(&png(48, 48)), "step {step}");
    }
}

/// "Discard changes and lock" before the icons of the file are decoded, or at
/// the first of three. That one is finished and no other is begun, and the
/// file stays as the other program wrote it.
#[gpui::test]
fn a_discard_stops_decoding_the_icons_of_the_file(cx: &mut TestAppContext) {
    let app = bench(cx);
    for decoded in [0, 1] {
        let (file, _) = app.lock_over_a_merge(&format!("{decoded}.kdbx"), cx);
        let theirs = [48, 49, 50].map(|side| file.add_theirs(side));
        let (state, app_cx) = (app.state.clone(), cx.clone());
        let discard = move || {
            state.update(&mut app_cx.clone(), |state, _| {
                state.discard_deferred_saves_and_lock_now();
            });
        };
        if decoded == 0 {
            discard();
            decodes::watch(cx.executor());
        } else {
            decodes::watch_each(cx.executor(), discard);
        }
        cx.run_until_parked();

        assert_eq!(decodes::take(), in_background(decoded));
        assert_eq!(Some(&file.read()), theirs.last(), "{decoded}");
        app.state.read_with(cx, |state, _| {
            assert!(matches!(state.vault, VaultStatus::Empty), "{decoded}");
            assert!(state.saves_in_flight.is_empty());
            assert!(state.deferred_lock_sessions.is_empty());
        });
    }
}

/// Another vault is being written at that moment, so nothing can be discarded
/// yet and this one is still held back. A file that was only read halfway is
/// not merged with.
#[gpui::test]
fn a_file_whose_icons_were_given_up_is_not_merged_with(cx: &mut TestAppContext) {
    let app = bench(cx);
    let (file, _) = app.lock_over_a_merge("work.kdbx", cx);
    file.add_theirs(48);
    let theirs = file.add_theirs(49);
    app.state.update(cx, |state, _| {
        let other = QueuedSave::new(VaultSessionId::next());
        assert!(other.abort.try_begin_publish());
        let path = PathBuf::from("/nonexistent/other.kdbx");
        state.saves_in_flight.insert(path, other);
        // Long enough for "Discard changes and lock" to be offered.
        state.deferred_lock_since =
            std::time::Instant::now().checked_sub(DEFERRED_LOCK_STUCK_AFTER);
    });
    let (state, app_cx) = (app.state.clone(), cx.clone());
    decodes::watch_each(cx.executor(), move || {
        state.update(&mut app_cx.clone(), |state, _| {
            state.discard_deferred_saves_and_lock_now();
        });
    });
    cx.run_until_parked();

    assert_eq!(decodes::take(), in_background(1));
    assert_eq!(file.read(), theirs);
    app.state.read_with(cx, |state, _| {
        assert!(matches!(state.vault, VaultStatus::LockedPendingSave));
        assert!(matches!(state.save_status, SaveStatus::Failed(_)));
        let mut held = state.deferred_lock_sessions.values();
        let held = held.next().expect("the vault is held");
        assert!(!titles(held.document.database()).contains("Theirs"));
    });
}
