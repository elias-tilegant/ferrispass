use proptest::prelude::*;

use super::*;
use crate::sync::config::SyncConfig;

fn sides() -> Sides {
    opened(false)
}

/// The file opens with what somebody has typed, or with what the vault has.
fn opened(is_typed: bool) -> Sides {
    let version = |entries| Version {
        entries,
        saved: None,
    };
    Sides {
        here: version(48),
        there: version(46),
        is_typed,
    }
}

fn there() -> There {
    There::new(Cloud::ICloudDrive, "Haus.kdbx".into(), false)
}

/// Somebody looks for the first time, and finds this.
fn found(found: Found) -> There {
    let mut there = there();
    assert_eq!(there.look(), Some(Ask::Look));
    there.found(found);
    there
}

fn joining() -> There {
    let mut there = found(Found::Same(sides()));
    assert_eq!(there.tie(), Some(Ask::Tie));
    there
}

fn without_sign_in() -> NotCopied {
    NotCopied::WithoutSignIn {
        why: ServiceError::SettingsChanged,
        made: Box::new(SyncConfig::new_icloud(
            "/v".into(),
            "/t".into(),
            String::new(),
            String::new(),
        )),
    }
}

/// The file at every page. It is called `name`, and so is the other vault on this
/// Mac that it can belong to.
pub(crate) fn every_page(cloud: Cloud, is_chosen: bool, name: &str) -> Vec<There> {
    type Step<'a> = &'a dyn Fn(&mut There);
    let mut all = Vec::new();
    let mut at = |steps: &[Step]| {
        let mut there = There::new(cloud, format!("{name}.kdbx"), is_chosen);
        there.look();
        steps.iter().for_each(|step| step(&mut there));
        all.push(there);
    };
    let same: Step = &|there| there.found(Found::Same(sides()));
    let shut: Step = &|there| there.found(Found::DoesNotOpen);
    let tries: Step = &|there| {
        there.try_it();
    };
    let ties: Step = &|there| {
        there.tie();
    };
    at(&[]);
    at(&[same]);
    at(&[
        same,
        ties,
        &|there| {
            there.not_tied(&NotCopied::IsAnotherNow);
        },
        same,
    ]);
    at(&[shut]);
    at(&[shut, tries]);
    at(&[shut, tries, &|there| there.found(Found::Same(opened(true)))]);
    for answer in [
        Found::DoesNotOpen,
        Found::KeyFileDoesNotFit,
        Found::Not(NotThis::AnotherVault),
    ] {
        at(&[shut, tries, &|there| there.found(answer.clone())]);
    }
    for why in [
        NotThis::AnotherVault,
        NotThis::BelongsTo(format!("/Users/n/{name}.kdbx").into()),
        NotThis::NotReadable,
        NotThis::TooLarge,
        NotThis::TakesTooLong,
    ] {
        at(&[&|there| there.found(Found::Not(why.clone()))]);
    }
    for stop in [Stop::Offline, Stop::NoAccess, Stop::NoVault, Stop::Other] {
        at(&[&|there| there.found(Found::Stopped(stop))]);
    }
    at(&[same, ties, &|there| {
        there.not_tied(&ServiceError::SettingsChanged.into());
    }]);
    for doing in [
        PutTogether::Compares,
        PutTogether::SavesHere,
        PutTogether::SavesThere,
    ] {
        at(&[same, ties, &|there| there.goes_on(doing)]);
    }
    for came in [0, 1, 3] {
        at(&[same, ties, &|there| there.synced(came)]);
    }
    for open in [1, 2] {
        at(&[same, ties, &|there| there.asks(open)]);
    }
    at(&[same, ties, &|there| there.late()]);
    at(&[same, ties, &|there| {
        there.not_tied(&without_sign_in());
    }]);
    all
}

#[test]
fn a_file_that_is_this_vault() {
    let mut there = found(Found::Same(sides()));
    assert_eq!((there.page(), there.is_typed()), (Page::Same, false));
    assert_eq!(there.sides(), Some(sides()));
    assert_eq!(there.tie(), Some(Ask::Tie));
    assert_eq!(there.tie(), None, "one press is enough");
    assert_eq!(there.page(), Page::Joining);
    assert!(there.can_cancel(), "nothing is written yet");
    for doing in [PutTogether::SavesHere, PutTogether::SavesThere] {
        there.goes_on(doing);
        assert!(!there.can_cancel());
    }
    there.synced(3);
    assert_eq!((there.page(), there.came()), (Page::Done, 3));
}

/// What was typed stays where it is, and the page as well, until it opens the file.
#[test]
fn a_password_is_tried_one_at_a_time() {
    let mut there = found(Found::DoesNotOpen);
    assert_eq!(
        (there.page(), there.check()),
        (Page::DoesNotOpen, Check::None)
    );
    for (answer, check) in [
        (Found::DoesNotOpen, Check::Wrong),
        (Found::KeyFileDoesNotFit, Check::KeyFileDoesNotFit),
        (Found::Not(NotThis::AnotherVault), Check::AnotherVault),
    ] {
        assert!(there.try_it());
        assert!(!there.try_it(), "the first one still runs");
        there.found(answer);
        assert_eq!((there.page(), there.check()), (Page::DoesNotOpen, check));
        there.no_check();
        assert_eq!(there.check(), Check::None, "somebody types another one");
    }
    there.try_it();
    there.found(Found::Same(opened(true)));
    assert_eq!((there.page(), there.is_typed()), (Page::Same, true));
}

#[test]
fn nobody_has_to_wait_for_an_answer() {
    let mut there = found(Found::DoesNotOpen);
    there.try_it();
    let asked = there.question();
    there.no_check();
    assert_ne!(there.question(), asked, "the answer comes late");
    assert_eq!(
        (there.page(), there.check()),
        (Page::DoesNotOpen, Check::None)
    );
    // Typing without a question changes nothing about the others.
    let asked = there.question();
    there.no_check();
    assert_eq!(there.question(), asked);
}

/// Somebody has saved the file since the look. What was seen is not true any more.
#[test]
fn a_file_that_has_changed_is_looked_at_again() {
    let mut there = joining();
    assert_eq!(there.not_tied(&NotCopied::IsAnotherNow), Some(Ask::Look));
    assert_eq!(there.page(), Page::Looking);
    there.found(Found::Same(sides()));
    assert!(there.is_again());
    assert_eq!(there.tie(), Some(Ask::Tie), "somebody has to say so again");
    // It still opens with what was typed before, or by now with the password of the
    // vault here. Then nothing changes for the other Macs.
    for is_typed in [true, false] {
        let mut there = found(Found::DoesNotOpen);
        there.try_it();
        there.found(Found::Same(opened(true)));
        there.tie();
        there.not_tied(&NotCopied::IsAnotherNow);
        there.found(Found::Same(opened(is_typed)));
        assert_eq!(there.is_typed(), is_typed);
    }
    // Whoever types its password has read that it is another one.
    let mut there = joining();
    there.not_tied(&NotCopied::IsAnotherNow);
    there.found(Found::DoesNotOpen);
    assert!(there.is_again());
    there.try_it();
    there.found(Found::Same(opened(true)));
    assert!(!there.is_again());
}

#[test]
fn what_stands_in_the_way_has_a_page_of_its_own() {
    let run_out = || ServiceError::Auth(AuthError::InvalidGrant(None));
    let ways: [(NotCopied, Page, Option<Ask>); 4] = [
        (run_out().into(), Page::SignedOut, None),
        (without_sign_in(), Page::NotSignedIn, None),
        (
            ServiceError::SettingsChanged.into(),
            Page::Stopped,
            Some(Ask::Look),
        ),
        (NotCopied::IsAnotherNow, Page::Looking, None),
    ];
    for (why, page, again) in ways {
        let mut there = joining();
        there.not_tied(&why);
        assert_eq!(there.page(), page);
        assert_eq!(there.stop().is_some(), page == Page::Stopped);
        assert_eq!(there.was_the_tie(), page == Page::Stopped);
        assert_eq!(there.look(), again, "{page:?}");
        assert!(!there.was_the_tie(), "that was about the one before");
    }
    let there = found(Found::Stopped(Stop::Other));
    assert_eq!((there.page(), there.was_the_tie()), (Page::Stopped, false));
    let mut there = found(NoLook::SignedOut.into());
    assert_eq!((there.page(), there.look()), (Page::SignedOut, None));
    let mut there = found(NoLook::TooLarge.into());
    assert_eq!(there.why_not(), Some(&NotThis::TooLarge));
    assert_eq!(there.look(), None, "it is as large as before");
}

#[test]
fn a_question_comes_before_the_end() {
    let mut there = joining();
    there.asks(2);
    assert_eq!((there.page(), there.open()), (Page::Decide, 2));
    there.asks(1);
    assert_eq!((there.page(), there.open()), (Page::Decide, 1));
    there.goes_on(PutTogether::SavesHere);
    assert_eq!((there.page(), there.can_cancel()), (Page::Joining, false));
    there.synced(0);
    assert_eq!((there.page(), there.came()), (Page::Done, 0));
}

/// Somebody disconnects the vault in the settings while this window is open.
#[test]
fn a_vault_that_is_not_tied_any_more_is_looked_at_again() {
    let ends: [fn(&mut There); 3] = [|_| {}, |there| there.asks(1), |there| there.late()];
    for end in ends {
        let mut there = joining();
        end(&mut there);
        assert_eq!(there.given_up(), Some(Ask::Look));
        assert_eq!((there.page(), there.is_again()), (Page::Looking, false));
    }
    let mut there = joining();
    there.synced(1);
    assert_eq!(there.given_up(), None);
    assert_eq!(there.page(), Page::Done);
}

#[test]
fn a_first_sync_that_fails_is_tried_again() {
    let mut there = joining();
    there.late();
    assert_eq!(there.page(), Page::Late);
    assert!(!there.can_cancel());
    assert_eq!(there.look(), None);
    assert_eq!(there.sync_again(), Some(Ask::Sync));
    assert_eq!(there.page(), Page::Joining);
}

proptest! {
    /// Whatever somebody presses and whatever comes back: the vault is tied only
    /// after the page that says what that means, nobody can cancel once something is
    /// written, and one password is tried at a time.
    #[test]
    fn no_order_of_things_ties_a_vault_by_itself(steps in prop::collection::vec(0..24u8, 0..60)) {
        let mut there = there();
        let mut checks = false;
        for step in steps {
            let before = there.page();
            let asked = there.question();
            let ask = match step {
                0 | 1 => there.look(),
                2 => {
                    let begins = there.try_it();
                    prop_assert!(!(begins && checks));
                    None
                }
                3 => { there.no_check(); None }
                4..=6 => there.tie(),
                7 => there.sync_again(),
                8 => { there.forget(); None }
                // The answers, also some that nobody waits for.
                9..=12 => { there.found(Found::Same(sides())); None }
                13 | 14 => { there.found(Found::DoesNotOpen); None }
                15 => { there.found(Found::Not(NotThis::AnotherVault)); None }
                16 => { there.found(Found::Stopped(Stop::Offline)); None }
                17 => there.not_tied(&NotCopied::IsAnotherNow),
                18 => there.given_up(),
                19 => { there.goes_on(PutTogether::SavesHere); None }
                20 => { there.goes_on(PutTogether::SavesThere); None }
                21 => { there.synced(1); None }
                22 => { there.asks(1); None }
                _ => { there.late(); None }
            };
            let now = there.page();
            if ask == Some(Ask::Tie) {
                prop_assert_eq!(before, Page::Same);
            }
            if now.is_tied() && !before.is_tied() {
                prop_assert_eq!(ask, Some(Ask::Tie));
            }
            checks = there.check() == Check::Runs;
            prop_assert!(!checks || now == Page::DoesNotOpen);
            // An answer to what was asked before counts for nothing on another page.
            prop_assert!(now == before || there.question() != asked);
            prop_assert_eq!(there.sides().is_some(), now == Page::Same);
            prop_assert_eq!(there.why_not().is_some(), now == Page::NotThis);
            prop_assert_eq!(there.stop().is_some(), now == Page::Stopped);
            prop_assert!(there.open() == 0 || now == Page::Decide);
            let is_writing = there.doing() != PutTogether::Compares;
            prop_assert!(!is_writing || now == Page::Joining && !there.can_cancel());
        }
    }
}
