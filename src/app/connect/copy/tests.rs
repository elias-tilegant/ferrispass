use std::io;
use std::time::{Duration, SystemTime};

use proptest::prelude::*;

use super::*;
use crate::sync::config::SyncConfig;
use crate::sync::graph::GraphError;
use crate::sync::icloud::ICloudError;

fn vault() -> FirstCopy {
    FirstCopy::new("/Users/n/FerrisPass/Haus.kdbx".into())
}

fn drive() -> Option<PathBuf> {
    Some("/drive/FerrisPass".into())
}

fn code() -> Code {
    Code {
        code: "KTRW4HPQ".into(),
        address: "https://microsoft.com/devicelogin".into(),
        valid_until: SystemTime::now() + Duration::from_secs(900),
    }
}

fn in_icloud() -> FirstCopy {
    let mut copy = vault();
    copy.icloud(drive());
    copy
}

fn in_onedrive() -> FirstCopy {
    let mut copy = vault();
    assert_eq!(copy.one_drive(), Some(Ask::Known));
    copy.signed_in("n.weiss@nordhafen.example".into());
    copy
}

/// A copy at every page, in both clouds where the page has them. The vault and
/// the account are called `name`.
pub(crate) fn every_page(name: &str) -> Vec<FirstCopy> {
    every_page_of(Path::new(&format!("/Users/n/{name}.kdbx")), name)
}

/// The same for the vault at `vault`.
pub(crate) fn every_page_of(vault: &Path, name: &str) -> Vec<FirstCopy> {
    type Step<'a> = &'a dyn Fn(&mut FirstCopy);
    let mut all = Vec::new();
    let mut at = |steps: &[Step]| {
        let mut copy = FirstCopy::new(vault.to_path_buf());
        steps.iter().for_each(|step| step(&mut copy));
        all.push(copy);
    };
    let one_drive: Step = &|copy| {
        copy.one_drive();
    };
    let nobody: Step = &|copy| copy.nobody_is_known();
    let sign_in: Step = &|copy| {
        copy.sign_in();
    };
    let has_code: Step = &|copy| copy.code_came(code());
    let browser: Step = &|copy| {
        copy.to_the_browser();
    };
    let in_the_browser = [one_drive, nobody, sign_in, has_code, browser];
    for steps in 0..=in_the_browser.len() {
        at(&in_the_browser[..steps]);
    }
    for stop in [Stop::CodeExpired, Stop::Blocked, Stop::Offline, Stop::Other] {
        let ends: Step = &|copy| {
            copy.not_signed_in(stop);
        };
        at(&[one_drive, nobody, sign_in, has_code, browser, ends]);
    }
    let says_no: Step = &|copy| copy.browser_says_no();
    at(&[one_drive, nobody, sign_in, has_code, browser, says_no]);
    at(&[&|copy| copy.icloud(None)]);

    let second = || Some(format!("{name} 2.kdbx"));
    let icloud: Step = &|copy| copy.icloud(drive());
    let signed_in: Step = &|copy| {
        copy.one_drive();
        copy.signed_in(name.into());
    };
    let create: Step = &|copy| {
        copy.create();
    };
    let taken: Step = &|copy| copy.not_made(&NotMade::NameIsTaken.into(), second());
    for cloud in [icloud, signed_in] {
        at(&[cloud]);
        at(&[cloud, create]);
        at(&[cloud, create, taken]);
        at(&[cloud, create, taken, &|copy| copy.take_second()]);
        at(&[cloud, create, &|copy| copy.not_made(&stays(), None)]);
        let made: Step = &|copy| copy.made();
        at(&[cloud, create, made]);
        at(&[cloud, create, made, &|copy| copy.synced(true)]);
        at(&[cloud, create, made, &|copy| copy.synced(false)]);
    }
    at(&[icloud, &|copy| {
        copy.elsewhere(Path::new("/Users/n/Haus.kdbx"), false)
    }]);
    at(&[icloud, create, &|copy| copy.made(), &|copy| copy.in_use()]);
    for kind in [io::ErrorKind::StorageFull, io::ErrorKind::PermissionDenied] {
        at(&[icloud, create, &|copy| copy.not_made(&io_error(kind), None)]);
    }
    let made = || {
        let there = SyncConfig::new_icloud("/v".into(), "/t".into(), String::new(), String::new());
        NotCopied::WithoutSignIn {
            why: ServiceError::SettingsChanged,
            made: Box::new(there),
        }
    };
    let failures: [&dyn Fn() -> NotCopied; 6] = [
        &|| NotMade::NoRoom.into(),
        &|| NotMade::FolderIsTaken.into(),
        &|| NotMade::NobodyKnows.into(),
        &|| status(403),
        &|| status(500),
        &made,
    ];
    for why in failures {
        at(&[signed_in, create, &|copy| copy.not_made(&why(), None)]);
    }
    all
}

fn io_error(kind: io::ErrorKind) -> NotCopied {
    let error = ICloudError::Io {
        path: "/drive".into(),
        source: kind.into(),
    };
    ServiceError::ICloud(error).into()
}

fn status(status: u16) -> NotCopied {
    // What Microsoft says about a permission. Without that it can be anything.
    let code = (status == 403).then(|| "accessDenied".into());
    NotMade::Nothing(GraphError::Status { status, code }).into()
}

fn stays() -> NotCopied {
    NotCopied::CopyStays {
        why: Box::new(ServiceError::SettingsChanged),
        place: "https://nordhafen.example/Haus.kdbx".into(),
    }
}

#[test]
fn a_copy_in_icloud_drive() {
    let mut copy = vault();
    assert_eq!(copy.page(), Page::Where);
    copy.icloud(None);
    assert_eq!(copy.page(), Page::ICloudOff);
    copy.icloud(None);
    assert_eq!(copy.page(), Page::ICloudOff, "it is still off");
    copy.icloud(drive());
    assert_eq!(copy.page(), Page::Plan);
    assert_eq!((copy.name(), copy.is_second()), ("Haus.kdbx", false));
    assert_eq!(copy.folder(), Some(Path::new("/drive/FerrisPass")));
    assert_eq!(copy.create(), Some(Ask::Make));
    assert_eq!(copy.page(), Page::Making);
    assert_eq!(copy.create(), None, "one press is enough");
    copy.made();
    assert_eq!(copy.page(), Page::Syncing, "no check before the first sync");
    copy.synced(true);
    assert_eq!(copy.page(), Page::Done);
}

#[test]
fn a_folder_that_is_not_in_icloud_drive_changes_nothing() {
    let mut copy = in_icloud();
    copy.elsewhere(Path::new("/drive/Familie/Unser: Haus.kdbx"), true);
    assert_eq!(copy.folder(), Some(Path::new("/drive/Familie")));
    assert_eq!(copy.name(), "Unser- Haus.kdbx");
    copy.elsewhere(Path::new("/Users/n/Haus.kdbx"), false);
    assert!(copy.is_outside());
    assert_eq!(copy.folder(), Some(Path::new("/drive/Familie")));
    assert_eq!((copy.page(), copy.name()), (Page::Plan, "Unser- Haus.kdbx"));
    copy.create();
    assert!(!copy.is_outside());
    // There is no dialog for a folder in OneDrive.
    let mut copy = in_onedrive();
    copy.elsewhere(Path::new("/drive/Familie/Haus.kdbx"), true);
    assert_eq!(copy.folder(), None);
}

#[test]
fn an_account_that_is_known_needs_no_code() {
    let mut copy = in_onedrive();
    assert_eq!(copy.page(), Page::Plan);
    assert_eq!(copy.account(), Some("n.weiss@nordhafen.example"));
    // There and back, and nobody is asked again.
    assert!(copy.back());
    assert_eq!(copy.page(), Page::Where);
    assert_eq!(copy.one_drive(), None);
    assert_eq!(copy.page(), Page::Plan);
    // It is the wrong one.
    copy.another_account();
    assert_eq!((copy.page(), copy.account()), (Page::SignIn, None));
}

#[test]
fn nobody_goes_to_the_browser_without_a_press() {
    let mut copy = vault();
    copy.one_drive();
    assert_eq!(copy.page(), Page::Known);
    copy.nobody_is_known();
    assert_eq!(copy.page(), Page::SignIn);
    assert_eq!(copy.sign_in(), Some(Ask::Code));
    assert_eq!(copy.page(), Page::Wait);
    let asked = copy.question();
    let code = code();
    copy.code_came(code.clone());
    assert_eq!(copy.page(), Page::Code);
    for _ in 0..2 {
        assert_eq!(copy.to_the_browser(), Some(&code));
        assert_eq!(copy.page(), Page::Browser);
    }
    assert_eq!(copy.question(), asked, "the same code is waited for");
    copy.signed_in("n.weiss@nordhafen.example".into());
    assert_eq!((copy.page(), copy.code()), (Page::Plan, None));
}

#[test]
fn every_way_a_sign_in_ends_has_a_way_on() {
    let waits = || {
        let mut copy = vault();
        copy.one_drive();
        copy.nobody_is_known();
        copy.sign_in();
        copy.code_came(code());
        copy.to_the_browser();
        copy
    };
    // "Cancel" there has used up the code.
    let mut copy = waits();
    assert_eq!(copy.not_signed_in(Stop::Declined), Some(Ask::Code));
    assert_eq!((copy.page(), copy.code()), (Page::Wait, None));
    for (stop, page) in [
        (Stop::CodeExpired, Page::Expired),
        (Stop::Blocked, Page::Blocked),
        (Stop::Offline, Page::Offline),
        (Stop::Busy, Page::Failed),
        (Stop::Other, Page::Failed),
    ] {
        let mut copy = waits();
        assert_eq!(copy.not_signed_in(stop), None);
        assert_eq!((copy.page(), copy.code()), (page, None));
        let is_for_the_it = copy.refusal() == Some(Refusal::ForTheAdministrator);
        assert_eq!(is_for_the_it, page == Page::Blocked);
        let again = match page {
            Page::Expired | Page::Blocked => copy.sign_in(),
            _ => copy.once_more(),
        };
        assert_eq!(again, Some(Ask::Code), "{page:?}");
        assert_eq!(copy.page(), Page::Wait);
    }
    let mut copy = waits();
    copy.browser_says_no();
    assert_eq!(copy.refusal(), Some(Refusal::InTheBrowser));
    assert!(copy.back());
    assert_eq!(copy.page(), Page::SignIn);
}

#[test]
fn a_name_that_is_taken_is_never_written_over() {
    let taken: [NotCopied; 2] = [
        NotMade::NameIsTaken.into(),
        io_error(io::ErrorKind::AlreadyExists),
    ];
    for why in taken {
        // Where FerrisPass can look, the next one is free for certain.
        let mut copy = in_icloud();
        copy.create();
        copy.not_made(&why, Some("Haus 4.kdbx".into()));
        assert_eq!((copy.page(), copy.name()), (Page::Taken, "Haus.kdbx"));
        assert_eq!(copy.second(), Some("Haus 4.kdbx"));
        assert_eq!(copy.create(), None);
        assert_eq!(copy.once_more(), None, "the same name again");
        copy.take_second();
        assert_eq!((copy.page(), copy.name()), (Page::Plan, "Haus 4.kdbx"));
        assert!(copy.is_second());
        assert_eq!(copy.create(), Some(Ask::Make));
    }
    // OneDrive says it name by name.
    let mut copy = in_onedrive();
    for name in ["Haus 2.kdbx", "Haus 3.kdbx", "Haus 4.kdbx"] {
        copy.create();
        copy.not_made(&NotMade::NameIsTaken.into(), None);
        copy.take_second();
        assert_eq!((copy.name(), copy.first_name()), (name, "Haus.kdbx"));
    }
    // Another folder has room for the first one.
    let mut copy = in_icloud();
    copy.create();
    copy.not_made(&NotMade::NameIsTaken.into(), Some("Haus 2.kdbx".into()));
    copy.elsewhere(Path::new("/drive/Familie/Haus.kdbx"), true);
    assert_eq!((copy.page(), copy.name()), (Page::Plan, "Haus.kdbx"));
    assert!(!copy.is_second());
}

#[test]
fn what_went_wrong_has_a_page_of_its_own() {
    let offline = GraphError::Network {
        kind: crate::sync::http::NetworkErrorKind::Connect,
        detail: String::new(),
    };
    let run_out = ServiceError::Auth(AuthError::InvalidGrant(None));
    let ways: [(NotCopied, Page, Option<Ask>); 13] = [
        (NotMade::NoRoom.into(), Page::NoRoom, Some(Ask::Make)),
        (
            io_error(io::ErrorKind::StorageFull),
            Page::NoRoom,
            Some(Ask::Make),
        ),
        // Once what is there has another name.
        (
            NotMade::FolderIsTaken.into(),
            Page::FolderTaken,
            Some(Ask::Make),
        ),
        (status(403), Page::NoAccess, Some(Ask::Make)),
        (
            NotMade::Nothing(GraphError::Status {
                status: 403,
                code: None,
            })
            .into(),
            Page::Failed,
            Some(Ask::Make),
        ),
        // The account has no OneDrive.
        (status(404), Page::NoAccess, Some(Ask::Make)),
        (status(500), Page::Failed, Some(Ask::Make)),
        (
            NotMade::Nothing(offline).into(),
            Page::Offline,
            Some(Ask::Make),
        ),
        (
            ServiceError::SettingsChanged.into(),
            Page::Failed,
            Some(Ask::Make),
        ),
        (
            NotMade::NobodyKnows.into(),
            Page::MayBeThere,
            Some(Ask::Make),
        ),
        (stays(), Page::MayBeThere, Some(Ask::Make)),
        // The vault is tied to it, and needs a sign-in.
        (
            NotCopied::WithoutSignIn {
                why: ServiceError::SettingsChanged,
                made: Box::new(SyncConfig::new_icloud(
                    "/v".into(),
                    "/there".into(),
                    String::new(),
                    String::new(),
                )),
            },
            Page::NotSignedIn,
            None,
        ),
        (run_out.into(), Page::SignIn, None),
    ];
    for (why, page, again) in ways {
        let mut copy = in_onedrive();
        copy.create();
        copy.not_made(&why, None);
        assert_eq!(copy.page(), page, "{page:?}");
        assert_eq!(copy.account().is_none(), page == Page::SignIn);
        assert_eq!(
            copy.left_at().is_some(),
            matches!(why, NotCopied::CopyStays { .. })
        );
        assert_eq!(copy.once_more(), again, "{page:?}");
    }
}

#[test]
fn a_first_sync_that_fails_is_tried_again_and_no_copy_is_made() {
    let mut copy = in_onedrive();
    copy.create();
    copy.made();
    copy.synced(false);
    assert_eq!(copy.page(), Page::Late);
    assert!(!copy.back());
    assert_eq!(copy.once_more(), Some(Ask::Sync));
    assert_eq!(copy.page(), Page::Syncing);
}

#[test]
fn only_a_copy_in_icloud_drive_goes_again() {
    for (mut copy, is_icloud) in [(in_icloud(), true), (in_onedrive(), false)] {
        assert!(copy.can_cancel(), "nothing is there yet");
        copy.create();
        assert_eq!(copy.can_cancel(), is_icloud);
        assert!(!copy.back());
        copy.made();
        assert_eq!(copy.can_cancel(), is_icloud);
        copy.synced(true);
        assert!(!copy.back());
    }
}

/// Another Mac has changed the copy before the first sync has worked. That holds
/// for this copy only.
#[test]
fn a_copy_that_somebody_uses_does_not_go_again() {
    let mut copy = in_icloud();
    copy.create();
    copy.made();
    copy.in_use();
    assert!(!copy.can_cancel());
    assert_eq!(copy.page(), Page::Syncing);
    copy.forget();
    assert!(copy.can_cancel());
}

#[test]
fn a_lock_makes_every_answer_late() {
    for mut copy in [in_icloud(), in_onedrive()] {
        copy.create();
        let asked = copy.question();
        copy.forget();
        assert_ne!(copy.question(), asked);
        assert_eq!((copy.page(), copy.account()), (Page::Where, None));
    }
}

#[test]
fn the_name_is_one_that_every_cloud_takes() {
    for (file, name) in [
        ("Haus.kdbx", "Haus.kdbx"),
        ("~$Haus.kdbx", "$Haus.kdbx"),
        ("a|b<c>.kdbx", "a-b-c-.kdbx"),
        ("CON.kdbx", "FerrisPass.kdbx"),
        ("_vti_Haus.kdbx", "FerrisPass.kdbx"),
        ("....kdbx", "FerrisPass.kdbx"),
    ] {
        let copy = FirstCopy::new(Path::new("/v").join(file));
        assert_eq!(copy.name(), name);
        assert!(is_name_allowed(copy.name()));
    }
}

proptest! {
    /// Whatever somebody presses and whatever comes back: a copy is made only
    /// after the page that says so, a code is only on its two pages, and there is
    /// a way on from everywhere.
    #[test]
    fn no_order_of_things_makes_a_copy_by_itself(steps in prop::collection::vec(0..24u8, 0..60)) {
        let mut copy = vault();
        for step in steps {
            let before = copy.page();
            let ask = match step {
                0 => { copy.icloud(drive()); None }
                1 => { copy.icloud(None); None }
                2 => copy.one_drive(),
                3 => copy.sign_in(),
                4 => { copy.code_came(code()); None }
                5 => { copy.to_the_browser(); None }
                6 => { copy.browser_says_no(); None }
                7 => copy.create(),
                8 => copy.once_more(),
                9 => { copy.take_second(); None }
                10 => { copy.back(); None }
                11 => { copy.another_account(); None }
                12 => { copy.elsewhere(Path::new("/drive/x/y.kdbx"), true); None }
                13 => { copy.elsewhere(Path::new("/x/y.kdbx"), false); None }
                // The answers, each to its question.
                14 if before == Page::Known => { copy.nobody_is_known(); None }
                15 if matches!(before, Page::Known | Page::Code | Page::Browser) => {
                    copy.signed_in("n@nordhafen.example".into());
                    None
                }
                16 if before == Page::Browser => copy.not_signed_in(Stop::Offline),
                17 if before == Page::Wait => copy.not_signed_in(Stop::Other),
                18 if before == Page::Making => { copy.made(); None }
                19 if before == Page::Making => { copy.not_made(&NotMade::NameIsTaken.into(), None); None }
                20 if before == Page::Making => { copy.not_made(&stays(), None); None }
                21 if before == Page::Syncing => { copy.synced(false); None }
                22 if before == Page::Syncing => { copy.synced(true); None }
                23 => { copy.forget(); None }
                _ => None,
            };
            if ask == Some(Ask::Make) {
                let can = matches!(before, Page::Plan | Page::NoRoom | Page::FolderTaken
                    | Page::NoAccess | Page::Offline | Page::Failed | Page::MayBeThere);
                prop_assert!(can, "{before:?}");
                prop_assert!(copy.cloud() == Cloud::ICloudDrive || copy.account().is_some());
                prop_assert!(copy.cloud() == Cloud::OneDrive || copy.folder().is_some());
            }
            prop_assert_eq!(copy.page() == Page::Making, ask == Some(Ask::Make)
                || before == Page::Making && copy.page() == before);
            let has_code = matches!(copy.page(), Page::Code | Page::Browser);
            prop_assert_eq!(copy.code().is_some(), has_code);
            prop_assert_eq!(copy.second().is_some() , copy.page() == Page::Taken);
            prop_assert!(is_name_allowed(copy.name()));
        }
    }
}
