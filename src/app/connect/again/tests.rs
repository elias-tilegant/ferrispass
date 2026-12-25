use std::time::{Duration, SystemTime};

use proptest::prelude::*;

use super::*;

fn settings() -> SyncConfig {
    SyncConfig {
        provider: SyncProvider::SharePoint,
        account_email: "n.weiss@nordhafen.example".into(),
        ..SyncConfig::new_icloud("/v.kdbx".into(), "/".into(), String::new(), String::new())
    }
}

fn code() -> Code {
    Code {
        code: "KTRW4HPQ".into(),
        address: "https://microsoft.com/devicelogin".into(),
        valid_until: SystemTime::now() + Duration::from_secs(900),
    }
}

/// Signing in again at every page. The account is called `account`.
pub(crate) fn every_page(account: &str) -> Vec<Again> {
    let mut all = vec![Again::new("/v.kdbx".into())];
    let mut at = |what: &dyn Fn(&mut Again)| {
        let mut again = Again::new("/v.kdbx".into());
        let settings = SyncConfig {
            account_email: account.into(),
            ..settings()
        };
        again.found(Some(settings), vec!["/w.kdbx".into()]);
        again.code_came(code());
        what(&mut again);
        all.push(again);
    };
    at(&|_| {});
    at(&|again| {
        again.to_the_browser();
    });
    at(&|again| {
        again.to_the_browser();
        again.browser_says_no();
    });
    for stop in [
        Stop::CodeExpired,
        Stop::Offline,
        Stop::Blocked,
        Stop::NoAccess,
        Stop::Other,
    ] {
        at(&|again| {
            let _ = again.failed(stop);
        });
    }
    let mismatch = ServiceError::AccountMismatch {
        expected: account.into(),
        got: format!("private {account}"),
    };
    let same = ServiceError::AccountOfTheSameAddress(account.into());
    for why in [mismatch, same, ServiceError::SettingsChanged] {
        at(&|again| {
            let _ = again.not_stored(&why);
        });
    }
    at(&|again| again.stored());
    all
}

fn at_the_code() -> Again {
    let mut again = Again::new("/v.kdbx".into());
    assert!(again.found(Some(settings()), vec!["/w.kdbx".into()]));
    again.code_came(code());
    again
}

#[test]
fn one_click_and_the_browser() {
    let code = code();
    let mut again = Again::new("/v.kdbx".into());
    assert_eq!(again.page(), Page::Wait);
    assert!(again.found(Some(settings()), vec!["/w.kdbx".into()]));
    assert_eq!(again.page(), Page::Wait, "until the code is there");
    assert_eq!(again.others(), [PathBuf::from("/w.kdbx")]);
    assert_eq!(again.settings(), Some(&settings()));
    again.code_came(code.clone());
    assert_eq!(again.page(), Page::Code);
    let asked = again.question();
    for _ in 0..2 {
        assert_eq!(again.to_the_browser(), Some(&code));
        assert_eq!(again.page(), Page::Browser);
    }
    assert_eq!(again.question(), asked, "the same code is waited for");
    again.stored();
    assert_eq!((again.page(), again.code()), (Page::Done, None));
    assert!(again.to_the_browser().is_none() && !again.once_more());
}

#[test]
fn a_vault_without_microsoft_has_nothing_to_sign_in_for() {
    let icloud = SyncConfig {
        provider: SyncProvider::ICloudDrive,
        ..settings()
    };
    for found in [None, Some(icloud)] {
        let mut again = Again::new("/v.kdbx".into());
        assert!(!again.found(found, Vec::new()));
        assert_eq!((again.page(), again.settings()), (Page::NotSynced, None));
    }
}

#[test]
fn what_goes_wrong_has_a_page_of_its_own() {
    let address = || String::from("private@nordhafen.example");
    let other = |again: &Again| again.other() == Some("private@nordhafen.example");
    let mismatch = ServiceError::AccountMismatch {
        expected: settings().account_email,
        got: address(),
    };
    for (why, page) in [
        (mismatch, Page::Other),
        (
            ServiceError::AccountOfTheSameAddress(address()),
            Page::Other,
        ),
        (ServiceError::FileRefused(address()), Page::NoAccess),
        (ServiceError::SettingsChanged, Page::NotSynced),
        (ServiceError::LocalVault("gone".into()), Page::Failed),
    ] {
        let mut again = at_the_code();
        again.to_the_browser();
        assert!(!again.not_stored(&why));
        assert_eq!(again.page(), page, "expected {page:?}");
        assert_eq!(other(&again), page == Page::Other);
        assert!(again.once_more());
        assert_eq!((again.page(), again.other()), (Page::Wait, None));
    }
    for (stop, page) in [
        (Stop::CodeExpired, Page::Expired),
        (Stop::Offline, Page::Offline),
        (Stop::Blocked, Page::Blocked),
        (Stop::NoAccess, Page::NoAccess),
        (Stop::NoVault, Page::Failed),
        (Stop::Busy, Page::Failed),
        (Stop::Other, Page::Failed),
    ] {
        let mut again = at_the_code();
        assert!(!again.failed(stop));
        assert_eq!(again.page(), page, "{stop:?}");
    }
    // Whoever pressed "Cancel" in the browser gets a new code.
    let mut again = at_the_code();
    assert!(again.failed(Stop::Declined));
    assert_eq!(again.page(), Page::Wait);
}

#[test]
fn a_refusal_says_where_it_comes_from() {
    let mut again = at_the_code();
    again.browser_says_no();
    assert_eq!(again.page(), Page::Code, "nobody was there yet");
    again.to_the_browser();
    again.browser_says_no();
    assert_eq!(again.refusal(), Some(Refusal::InTheBrowser));
    let mut again = at_the_code();
    assert!(!again.failed(Stop::Blocked));
    assert_eq!(again.refusal(), Some(Refusal::ForTheAdministrator));
}

proptest! {
    /// What a page shows is there, and nothing is left of the page before. A
    /// question ends whenever the page does, but for the way to the browser.
    #[test]
    fn nothing_stays_from_the_page_before(steps in prop::collection::vec(0u8..9, 1..40)) {
        let mut again = Again::new("/v.kdbx".into());
        for step in steps {
            let (page, asked) = (again.page(), again.question());
            match step {
                0 => again.code_came(code()),
                1 => { again.to_the_browser(); }
                2 => again.browser_says_no(),
                3 => { let _ = again.once_more(); }
                4 => { let _ = again.failed(Stop::Blocked); }
                5 => { let _ = again.failed(Stop::Declined); }
                6 => { let _ = again.not_stored(&ServiceError::AccountOfTheSameAddress("x".into())); }
                7 => again.stored(),
                _ => { again.found(None, Vec::new()); }
            }
            let now = again.page();
            prop_assert_eq!(again.code().is_some(), matches!(now, Page::Code | Page::Browser));
            prop_assert_eq!(again.other().is_some(), now == Page::Other);
            prop_assert_eq!(again.refusal().is_some(), now == Page::Blocked);
            if !matches!(now, Page::Code | Page::Browser) && now != page {
                prop_assert!(again.question() > asked);
            }
        }
    }
}
