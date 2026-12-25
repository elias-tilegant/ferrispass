use gpui::{AppContext as _, Entity, TestAppContext};
use proptest::prelude::*;

use super::*;

fn state(cx: &mut TestAppContext) -> Entity<AppState> {
    cx.new(|_| AppState::default())
}

fn shown(state: &Entity<AppState>, cx: &mut TestAppContext) -> Option<(String, usize)> {
    state.read_with(cx, |state, _| {
        let (notice, waiting) = state.notice()?;
        Some((notice.text.to_string(), waiting))
    })
}

fn is(text: &str, waiting: usize) -> Option<(String, usize)> {
    Some((text.to_string(), waiting))
}

fn still_listed(vault: &str) -> About {
    About::StillListed {
        vault: vault.into(),
        file: None,
    }
}

/// The oldest shows first, and closing it brings the next one.
#[gpui::test]
fn they_come_one_after_the_other(cx: &mut TestAppContext) {
    let state = state(cx);
    state.update(cx, |state, _| {
        state.leave_pending_notice("one");
        state.leave_notice("two", still_listed("/a"));
        state.leave_pending_notice("three");
    });
    for (text, waiting) in [("one", 3), ("two", 2), ("three", 1)] {
        assert_eq!(shown(&state, cx), is(text, waiting));
        state.update(cx, |state, cx| {
            let number = state.notice().expect("a notice").0.number;
            state.close_notice(number, cx);
        });
    }
    assert_eq!(shown(&state, cx), None);
}

/// The same sentence twice is one notice, and so are two about one matter, of
/// which the later one is right.
#[gpui::test]
fn one_matter_is_one_notice(cx: &mut TestAppContext) {
    let state = state(cx);
    let leaves = |text: &'static str, about: About, cx: &mut TestAppContext| {
        state.update(cx, |state, _| state.leave_notice(text, about));
    };
    leaves("the same", About::Nothing, cx);
    leaves("the same", About::Nothing, cx);
    assert_eq!(shown(&state, cx), is("the same", 1));
    leaves("another", About::Nothing, cx);
    assert_eq!(shown(&state, cx), is("the same", 2), "nobody knows of what");

    state.update(cx, |state, _| state.notices = Notices::default());
    leaves("not quite", still_listed("/a"), cx);
    leaves("not at all", still_listed("/a"), cx);
    assert_eq!(shown(&state, cx), is("not at all", 1));
    leaves("not at all either", still_listed("/b"), cx);
    assert_eq!(shown(&state, cx), is("not at all", 2));
}

/// A lock takes no notice along: nobody has read it yet.
#[gpui::test]
fn a_lock_takes_none_away(cx: &mut TestAppContext) {
    let state = state(cx);
    state.update(cx, |state, cx| {
        state.leave_pending_notice("one");
        state.leave_notice("two", still_listed("/a"));
        let _ = state.lock_vault(cx);
        state.lock_vault_now();
    });
    assert_eq!(shown(&state, cx), is("one", 2));
}

/// What says that a lock waits for a save goes with the end of that lock.
#[gpui::test]
fn the_end_of_a_lock_takes_the_word_about_it(cx: &mut TestAppContext) {
    let state = state(cx);
    state.update(cx, |state, _| {
        state.leave_notice("not saved", About::Lock);
        state.lock_vault_now();
    });
    assert_eq!(shown(&state, cx), None);
}

/// Somebody deletes the copy in Finder. A folder that is not there, such as one
/// on a stick, says nothing about what is in it.
#[gpui::test]
fn a_file_that_is_gone_takes_its_notice_along(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().expect("a folder");
    let copy = folder.path().join("Vaults").join("Copy.kdbx");
    let state = state(cx);
    let look = |cx: &mut TestAppContext| {
        state.update(cx, |state, cx| state.look_after_notices(cx));
        shown(&state, cx).is_some()
    };
    state.update(cx, |state, _| {
        state.leave_notice("a copy", About::File(copy.clone()));
    });
    assert!(look(cx), "the folder is not there");
    std::fs::create_dir(copy.parent().expect("its folder")).expect("a folder");
    std::fs::write(&copy, "a copy").expect("a file");
    assert!(look(cx));
    std::fs::remove_file(&copy).expect("it goes");
    assert!(!look(cx));
}

/// The file that could not be read is no longer in the way, so there is nothing
/// to look at. What is left to do is to remove the vault again.
#[gpui::test]
fn a_file_that_is_out_of_the_way_leaves_the_removal(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().expect("a folder");
    let file = folder.path().join("settings.json");
    std::fs::write(&file, "{").expect("a file");
    let state = state(cx);
    let look = |cx: &mut TestAppContext| {
        state.update(cx, |state, cx| {
            state.look_after_notices(cx);
            state.notice().expect("it is still listed").0.about.clone()
        })
    };
    let about = About::StillListed {
        vault: "/a".into(),
        file: Some(file.clone()),
    };
    state.update(cx, |state, _| {
        state.leave_notice("still there", about.clone());
    });
    assert_eq!(look(cx), about);
    std::fs::remove_file(&file).expect("it goes");
    assert_eq!(look(cx), still_listed("/a"));
}

/// A place is named by its folder and never by a path.
#[test]
fn a_place_is_no_path() {
    let drive = Folders::here().icloud_drive().to_path_buf();
    let home = crate::app::start::home();
    let says = |place: PathBuf| where_it_is(place.to_str().expect("text"));
    for (place, words) in [
        (
            drive.join("FerrisPass/Home.kdbx"),
            "in the folder “FerrisPass” in iCloud Drive",
        ),
        (drive.join("Home.kdbx"), "in iCloud Drive"),
        (home.join("Vaults/Home.kdbx"), "in the folder “Vaults”"),
        (home.join("Home.kdbx"), "in your home folder"),
        (
            drive.join("Ferris\u{202e}Pass/Home.kdbx"),
            "in the folder “FerrisPass” in iCloud Drive",
        ),
        ("https://example.invalid/Home.kdbx".into(), "in OneDrive"),
    ] {
        assert_eq!(says(place), words);
    }
    assert_eq!(
        about_the_copy("https://example.invalid/Home.kdbx"),
        About::Nothing
    );
    assert_eq!(
        about_the_copy("/a/Home.kdbx"),
        About::File("/a/Home.kdbx".into())
    );
}

#[derive(Clone, Debug)]
enum Do {
    Leaves(u8, About),
    Closes,
    ClosesAnOldOne(u64),
    Settles(u8),
    Shows(u8),
    EndsALock,
}

fn vault(number: u8) -> PathBuf {
    format!("/nowhere/{number}.kdbx").into()
}

fn anything() -> impl Strategy<Value = Do> {
    let about = prop_oneof![
        2 => Just(About::Nothing),
        1 => Just(About::Lock),
        3 => (0..3u8).prop_map(|vault| About::StillListed { vault: self::vault(vault), file: None }),
        2 => (0..3u8).prop_map(|vault| About::Waits(self::vault(vault))),
        1 => (0..3u8).prop_map(|file| About::File(self::vault(file))),
    ];
    prop_oneof![
        5 => (0..6u8, about).prop_map(|(text, about)| Do::Leaves(text, about)),
        2 => Just(Do::Closes),
        1 => (0..20u64).prop_map(Do::ClosesAnOldOne),
        1 => (0..3u8).prop_map(Do::Settles),
        1 => (0..3u8).prop_map(Do::Shows),
        1 => Just(Do::EndsALock),
    ]
}

proptest! {
    /// Whatever comes and goes: no sentence and no matter is there twice, a
    /// number means one notice for good, what somebody reads does not change
    /// its place, and nothing goes without a reason.
    #[test]
    fn none_is_lost_and_none_is_there_twice(steps in prop::collection::vec(anything(), 0..40)) {
        let mut state = AppState::default();
        let mut seen = 0;
        for step in steps {
            let before = state.notices.waiting.clone();
            let may_go: Box<dyn Fn(&Notice) -> bool> = match step.clone() {
                Do::Leaves(text, about) => {
                    let text = format!("sentence {text}");
                    state.leave_notice(text.clone(), about.clone());
                    Box::new(move |it| it.text == text || it.about.is_the_same_matter(&about))
                }
                Do::Closes => {
                    let first = before.first().map(|it| it.number);
                    state.notices.waiting.retain(|it| Some(it.number) != first);
                    Box::new(move |it| Some(it.number) == first)
                }
                Do::ClosesAnOldOne(number) => {
                    state.notices.waiting.retain(|it| it.number != number);
                    Box::new(move |it| it.number == number)
                }
                Do::Settles(of) => {
                    state.vault_is_settled(&vault(of));
                    Box::new(move |it| match &it.about {
                        About::StillListed { vault: it, .. } | About::Waits(it) => *it == vault(of),
                        _ => false,
                    })
                }
                Do::Shows(of) => {
                    state.vault_is_shown(&vault(of));
                    Box::new(move |it| it.about == About::Waits(vault(of)))
                }
                Do::EndsALock => {
                    state.lock_has_ended();
                    Box::new(|it| it.about == About::Lock)
                }
            };
            let now = &state.notices.waiting;
            for (at, one) in now.iter().enumerate() {
                for other in &now[at + 1..] {
                    prop_assert!(one.number < other.number, "the oldest first");
                    prop_assert!(!one.about.is_the_same_matter(&other.about), "{step:?}");
                    prop_assert!(one.text != other.text, "{step:?}");
                }
                if let Do::Leaves(text, about) = &step {
                    let is_it = one.text == format!("sentence {text}");
                    let is_there = now.iter().any(|it| it.about == *about);
                    prop_assert!(!is_it || one.about == *about, "the later one is right");
                    prop_assert!(is_there, "{step:?}");
                }
                let is_known = before.iter().any(|it| it.number == one.number);
                prop_assert!(is_known || one.number > seen, "a number means one notice");
            }
            seen = seen.max(now.iter().map(|it| it.number).max().unwrap_or(0));
            for gone in before.iter().filter(|it| now.iter().all(|now| now.number != it.number)) {
                prop_assert!(may_go(gone), "{gone:?} went with {step:?}");
            }
        }
    }
}
