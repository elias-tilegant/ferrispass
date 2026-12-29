use std::cell::Cell;
use std::rc::Rc;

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

/// The window draws the slip anew only if it hears that a notice has gone.
#[gpui::test]
fn a_notice_that_goes_by_itself_is_heard(cx: &mut TestAppContext) {
    let state = state(cx);
    let heard = Rc::new(Cell::new(0));
    let hears = heard.clone();
    cx.update(|cx| {
        cx.observe(&state, move |_, _| hears.set(hears.get() + 1))
            .detach();
    });
    state.update(cx, |state, _| {
        state.leave_notice("not written", About::Settings);
    });
    for _ in 0..2 {
        state.update(cx, |state, cx| state.settings_are_written_again(cx));
        assert_eq!(shown(&state, cx), None);
        assert_eq!(heard.get(), 1, "once, for the one that was there");
    }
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

    // One file can be in the way of both.
    let connected = |vault: &str, says: &'static str| About::StillConnected {
        vault: vault.into(),
        file: Some(InTheWay {
            file: "/settings.json".into(),
            without: says.into(),
        }),
    };
    leaves("still connected", connected("/a", "this one"), cx);
    leaves("connected as well", connected("/b", "that one"), cx);
    leaves("connected as before", connected("/a", "this one"), cx);
    assert_eq!(shown(&state, cx), is("not at all", 4));
}

fn number(state: &Entity<AppState>, cx: &mut TestAppContext) -> u64 {
    state.read_with(cx, |state, _| state.notice().expect("a notice").0.number)
}

/// Other words are another thing to read, in the same place of the row. The
/// same ones are not, unless somebody has pressed the button and hears them as
/// the answer.
#[gpui::test]
fn other_words_have_another_number(cx: &mut TestAppContext) {
    let state = state(cx);
    let leaves = |text: &'static str, cx: &mut TestAppContext| {
        state.update(cx, |state, _| state.leave_notice(text, still_listed("/a")));
    };
    leaves("one", cx);
    state.update(cx, |state, _| state.leave_pending_notice("behind it"));
    let first = number(&state, cx);
    leaves("one", cx);
    assert_eq!(number(&state, cx), first, "from the background");
    leaves("another", cx);
    assert_eq!(shown(&state, cx), is("another", 2));
    let second = number(&state, cx);
    assert!(second > first);
    state.update(cx, |state, _| {
        state.answer_in_the_notice("another", still_listed("/a"));
    });
    assert_eq!(shown(&state, cx), is("another", 2));
    assert!(number(&state, cx) > second);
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
/// to look at and nothing to say of it. The vault is still in the list, or
/// still connected.
#[gpui::test]
fn a_file_that_is_out_of_the_way_leaves_the_rest(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("settings.json");
    let state = state(cx);
    let look = |cx: &mut TestAppContext| {
        state.update(cx, |state, cx| state.look_after_notices(cx));
        state.read_with(cx, |state, _| {
            let notice = state.notice().expect("it is as before").0;
            (notice.text.clone(), notice.about.clone())
        })
    };
    let listed = |vault, file| About::StillListed { vault, file };
    let connected = |vault, file| About::StillConnected { vault, file };
    let kinds: [fn(PathBuf, Option<InTheWay>) -> About; 2] = [listed, connected];
    for about in kinds {
        std::fs::write(&path, "{").expect("a file");
        let file = InTheWay {
            file: path.clone(),
            without: "it is still there".into(),
        };
        let with = about("/a".into(), Some(file));
        state.update(cx, |state, _| {
            state.notices = Notices::default();
            state.leave_notice("a file cannot be read", with.clone());
        });
        assert_eq!(look(cx), ("a file cannot be read".into(), with));
        let before = number(&state, cx);
        std::fs::remove_file(&path).expect("it goes");
        assert_eq!(
            look(cx),
            ("it is still there".into(), about("/a".into(), None))
        );
        assert!(number(&state, cx) > before, "it is another thing to read");
    }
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
    EndsASync(u8),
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
        2 => (0..3u8).prop_map(|vault| About::StillConnected { vault: self::vault(vault), file: None }),
        2 => (0..3u8).prop_map(|vault| About::Waits(self::vault(vault))),
        1 => (0..3u8).prop_map(|file| About::File(self::vault(file))),
    ];
    prop_oneof![
        5 => (0..6u8, about).prop_map(|(text, about)| Do::Leaves(text, about)),
        2 => Just(Do::Closes),
        1 => (0..20u64).prop_map(Do::ClosesAnOldOne),
        1 => (0..3u8).prop_map(Do::Settles),
        1 => (0..3u8).prop_map(Do::Shows),
        1 => (0..3u8).prop_map(Do::EndsASync),
        1 => Just(Do::EndsALock),
    ]
}

proptest! {
    /// Whatever comes and goes: no sentence and no matter is there twice, a
    /// number means one notice with one text for good, what somebody reads does
    /// not change its place, and nothing goes without a reason.
    #[test]
    fn none_is_lost_and_none_is_there_twice(steps in prop::collection::vec(anything(), 0..40)) {
        let mut state = AppState::default();
        let mut seen = 0;
        let mut texts = std::collections::HashMap::new();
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
                Do::EndsASync(of) => {
                    state.sync_ends_again(&vault(of));
                    Box::new(move |it| {
                        let vault = vault(of);
                        it.about == About::StillConnected { vault, file: None }
                    })
                }
                Do::EndsALock => {
                    state.lock_has_ended();
                    Box::new(|it| it.about == About::Lock)
                }
            };
            let now = &state.notices.waiting;
            for (at, one) in now.iter().enumerate() {
                for other in &now[at + 1..] {
                    prop_assert!(one.number != other.number, "{step:?}");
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
                let said = texts.entry(one.number).or_insert_with(|| one.clone());
                prop_assert_eq!(&*said, one, "and one text");
            }
            // The others stay in the order they came in.
            let stay = |all: &[Notice], in_: &[Notice]| -> Vec<u64> {
                let numbers = all.iter().map(|it| it.number);
                numbers.filter(|it| in_.iter().any(|other| other.number == *it)).collect()
            };
            prop_assert_eq!(stay(&before, now), stay(now, &before), "{:?}", step);
            seen = seen.max(now.iter().map(|it| it.number).max().unwrap_or(0));
            for gone in before.iter().filter(|it| now.iter().all(|now| now.number != it.number)) {
                prop_assert!(may_go(gone), "{gone:?} went with {step:?}");
            }
        }
    }
}
