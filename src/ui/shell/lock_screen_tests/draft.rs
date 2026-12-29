//! An entry that waits for its vault behind the lock: what the screen says about
//! it, and that every way of unlocking brings it back.

use super::*;
use crate::tr;
use crate::ui::vm::lock_waits;
use crate::ui::windows::main::tests::unsaved;

/// The vault is unlocked, and somebody has begun an entry in it.
pub(super) fn with_a_draft(cx: &mut TestAppContext, touch_id: TouchId) -> Lock {
    let lock = lock(cx, touch_id, true);
    cx.update(|cx| crate::app::share_shell(lock.shell.downgrade(), cx));
    lock.send(cx, "pw", Input::Keyboard);
    assert!(lock.is_open(cx));
    unsaved::begin(cx, lock.handle());
    cx.run_until_parked();
    lock
}

impl Lock {
    fn has_it_back(&self, cx: &mut TestAppContext) -> bool {
        cx.run_until_parked();
        assert!(self.is_open(cx), "{:?}", self.stage(cx));
        unsaved::is_there(cx) && !cx.read(|cx| self.state.read(cx).a_draft_waits())
    }
}

/// The screen says that something waits, calmly and without its name. With a
/// wrong password the error is what counts.
#[gpui::test]
fn the_password_brings_it_back(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("draft::the_password_brings_it_back") {
        return;
    }
    app(cx);
    for language in [Language::English, Language::German] {
        shown_in::with(language, || {
            let cx = &mut cx.new_app();
            app(cx);
            let lock = with_a_draft(cx, TouchId::NoSensor);
            lock.key(cx, "cmd-l");
            assert!(!lock.is_open(cx));
            let ask = lock.ask(cx);
            assert_eq!(ask.note, Some(tr!("lock.draft_waits")));
            let figure = |cx: &mut TestAppContext| {
                lock.in_window(cx, |shell, window, cx| {
                    shell.lock_screen(window, cx).expect("the screen").figure
                })
            };
            assert_eq!(figure(cx), Figure::Asleep, "nothing is lost");
            lock.state.update(cx, |state, _| state.warns_of_drafts());
            assert_eq!(figure(cx), Figure::Away, "quitting would lose it");

            lock.type_and_return(cx, "wrong");
            assert_eq!(lock.ask(cx).note, None);
            assert!(lock.ask(cx).error.is_some());
            lock.type_and_return(cx, "pw");
            assert!(lock.has_it_back(cx));
        });
    }
}

#[gpui::test]
fn a_finger_brings_it_back(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("draft::a_finger_brings_it_back") {
        return;
    }
    app(cx);
    let lock = with_a_draft(cx, TouchId::Ready);
    lock.key(cx, "cmd-l");
    assert!(!lock.is_open(cx));
    assert_eq!(lock.ask(cx).way, Way::TouchId);
    assert_eq!(lock.ask(cx).note, Some(tr!("lock.draft_waits")));
    lock.in_window(cx, |shell, window, cx| {
        shell.submit_biometric_unlock(window, cx);
    });
    cx.run_until_parked();
    assert!(lock.has_it_back(cx));
}

/// Another vault has nothing to do with it. Its screen says nothing, and
/// unlocking it leaves the entry where it is.
#[gpui::test]
fn the_screen_of_another_vault_says_nothing(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("draft::the_screen_of_another_vault_says_nothing") {
        return;
    }
    app(cx);
    let lock = with_a_draft(cx, TouchId::NoSensor);
    lock.key(cx, "cmd-l");
    let other = lock.path.with_file_name("other.kdbx");
    write_vault(&other);
    lock.state
        .update(cx, |state, cx| state.request_password(other, cx));
    cx.run_until_parked();
    assert_eq!(lock.ask(cx).note, None);
    lock.type_and_return(cx, "pw");
    cx.run_until_parked();
    assert!(lock.is_open(cx) && !unsaved::is_there(cx));
    let path = lock.path.clone();
    lock.state
        .update(cx, |state, cx| state.request_password(path, cx));
    cx.run_until_parked();
    assert_eq!(lock.ask(cx).note, Some(tr!("lock.draft_waits")));
    lock.type_and_return(cx, "pw");
    assert!(lock.has_it_back(cx));
}

/// The vault waits as well, with changes that did not get into its file. The
/// screen that says so is the first one, and it speaks of nothing else. Behind
/// "Unlock…" the entry is mentioned, and one key brings back both.
#[gpui::test]
fn it_waits_beside_a_vault_that_is_not_saved(cx: &mut TestAppContext) {
    if !in_a_home_of_its_own("draft::it_waits_beside_a_vault_that_is_not_saved") {
        return;
    }
    app(cx);
    let lock = with_a_draft(cx, TouchId::NoSensor);
    let folder = lock.path.parent().expect("a folder").to_path_buf();
    let away = folder.with_extension("away");
    std::fs::rename(&folder, &away).expect("the disk goes");
    lock.state.update(cx, |state, cx| {
        let root = state.document_for_test().database().root().id().to_string();
        let made = crate::keepass::EntryDraft {
            title: "In memory".into(),
            ..Default::default()
        };
        let document = state.document_for_test();
        document.create_entry(&root, &made).expect("an entry");
        state.save_async(cx);
    });
    cx.run_until_parked();
    lock.key(cx, "cmd-l");
    let waits = lock.in_window(cx, |shell, _, cx| {
        shell.waiting_lock(cx).map(|screen| screen.facts.stage())
    });
    assert!(
        matches!(waits, Some(lock_waits::Stage::Failed { .. })),
        "{waits:?}"
    );
    lock.press(cx, "Unlock…");
    // The disk is what somebody has to look after first.
    assert_eq!(lock.ask(cx).note, Some(tr!("lock.changes_without_file")));
    std::fs::rename(&away, &folder).expect("the disk is back");
    lock.type_and_return(cx, "pw");
    assert!(lock.has_it_back(cx));
    let titles = lock.state.update(cx, |state, _| {
        let database = state.document_for_test().database();
        let titles = database.iter_all_entries();
        titles
            .filter_map(|entry| entry.get_title().map(str::to_string))
            .collect::<Vec<_>>()
    });
    assert_eq!(titles, ["In memory"]);
}
