//! What the pages say, and what can be pressed on them.

use std::collections::BTreeSet;
use std::time::Duration;

use chrono::TimeZone as _;

use super::*;
use crate::app::connect::again::{Again, Page as AgainPage, tests as again_steps};
use crate::app::connect::copy::{Cloud, FirstCopy, Page as CopyPage, tests as copy_steps};
use crate::app::connect::there::tests as there_steps;
use crate::app::{SyncFailure, SyncQuestion, SyncStage};
use crate::i18n::shown_in::with;
use crate::i18n::{Language, fmt};
use crate::ui::vm::start::whole::{STRANGE, STRANGE_SHOWN, Texts, whole};

mod late;
mod there;

const ONE_DRIVE: &str = "https://nordhafen-my.sharepoint.com/personal/n_weiss/Documents/Haus.kdbx";
const LIBRARY: &str = "https://nordhafen.sharepoint.com/sites/Beratung/Dokumente/Haus.kdbx";

fn now() -> DateTime<Local> {
    Local.with_ymd_and_hms(2026, 12, 23, 10, 49, 0).unwrap()
}

/// "Haus" is open with a password and syncs with nothing.
fn facts() -> Facts {
    Facts {
        name: "Haus".into(),
        file: "/Users/n/FerrisPass/Haus.kdbx".into(),
        is_listed: true,
        in_icloud: false,
        is_open: true,
        has_the_last_save: true,
        has_password: true,
        key_file: None,
        sync: None,
        settings: None,
        others: Vec::new(),
        size: Some(312_000),
        now: now(),
    }
}

fn settings(provider: SyncProvider, address: &str) -> SyncConfig {
    SyncConfig {
        provider,
        remote_url: address.into(),
        account_email: "n.weiss@nordhafen.example".into(),
        ..SyncConfig::new_icloud("/v".into(), "/there".into(), String::new(), String::new())
    }
}

fn syncs(provider: SyncProvider, address: &str, stage: SyncStage) -> Facts {
    let settings = settings(provider, address);
    Facts {
        sync: Some(VaultSync {
            place: Some((provider, settings.account_email.clone())),
            stage,
            exactly: None,
            last: Some(now()),
            ahead: false,
            old_password: false,
        }),
        settings: Some(settings),
        ..facts()
    }
}

/// With each of what can open a vault.
fn ways_to_open(facts: Facts) -> [Facts; 3] {
    let key_file = Some(PathBuf::from(format!("/Users/n/{STRANGE}.keyx")));
    [
        facts.clone(),
        Facts {
            key_file: key_file.clone(),
            ..facts.clone()
        },
        Facts {
            key_file,
            has_password: false,
            ..facts
        },
    ]
}

fn german<R>(what: impl FnOnce() -> R) -> R {
    with(Language::German, what)
}

fn of_a_copy(copy: &FirstCopy, facts: &Facts) -> Page {
    copy::page(copy, facts, copy::Shown::default(), SystemTime::now())
}

fn of_again(again: &Again, facts: &Facts) -> Page {
    again::page(again, facts, again::Shown::default(), SystemTime::now())
}

/// Everything on the page. A whole sentence ends like one.
fn texts(page: &Page) -> Texts {
    let mut all = Texts::default();
    let mut put = |text: &SharedString| {
        match text.ends_with(['.', '?', ':']) {
            true => all.say([text]),
            false => all.show([text]),
        };
    };
    put(&page.title);
    page.lead.iter().for_each(&mut put);
    for block in &page.blocks {
        match block {
            Block::Heading(words) | Block::Small(words) | Block::Attention(words) => put(words),
            Block::Ways(ways) => ways.iter().for_each(|way| {
                put(&way.name);
                put(&way.about);
            }),
            Block::Facts(facts) => facts.iter().for_each(|fact| {
                put(&fact.name);
                put(&fact.says);
                fact.second.iter().for_each(&mut put);
            }),
            Block::Steps(steps) => steps.iter().for_each(|step| {
                put(&step.says);
                step.second.iter().for_each(&mut put);
                step.does.iter().for_each(|(_, label)| put(label));
            }),
            Block::Doing(steps, _) => steps.iter().for_each(&mut put),
            Block::Waiting(waits, left) => [waits, left].into_iter().for_each(&mut put),
            Block::Letter(letter) => put(&letter.text),
            Block::Password(wrong) => wrong.iter().for_each(&mut put),
            Block::Link(says) => match says {
                LinkSays::Nothing => {}
                LinkSays::PointsTo(says) | LinkSays::Trouble(says) => put(says),
                LinkSays::Odd { said, what_helps } => {
                    [said, what_helps].into_iter().for_each(&mut put);
                }
            },
            // The same name can stand in more than one line.
            Block::List(rows) => rows.iter().take(1).for_each(|row| {
                put(&row.vault);
                row.place.iter().chain(&row.saved).for_each(&mut put);
            }),
        }
    }
    page.main.iter().for_each(|main| put(&main.label));
    page.others.iter().for_each(|(_, label)| put(label));
    if let Stage::Route(route) = &page.stage {
        put(&route.says());
    }
    all
}

/// What has to be so on every page, whatever leads there.
fn holds(page: &Page, is_over: bool) {
    assert!(
        !matches!(page.stage, Stage::Beside(_)),
        "a page about the vault of somebody, its file or its password: {:?}",
        page.title
    );
    is_whole(page, is_over);
}

fn is_whole(page: &Page, is_over: bool) {
    let title = &page.title;
    let acts = page.acts();
    let different: BTreeSet<_> = acts.iter().map(|act| format!("{act:?}")).collect();
    assert_eq!(different.len(), acts.len(), "twice the same on {title:?}");
    // One can always go on or away, but for what is about to be done.
    let runs = page.blocks.iter().any(|it| matches!(it, Block::Doing(..)));
    assert!(
        !acts.is_empty() || page.way_out.is_some() || runs,
        "no way on from {title:?}"
    );
    assert_eq!(page.way_out.is_none() && !runs, is_over, "{title:?}");
    // Return is for one button, and never for a choice.
    let chooses = page.blocks.iter().any(|it| matches!(it, Block::Ways(_)));
    assert!(!(chooses && page.main.is_some()), "{title:?}");
    // The sign of what went wrong stands beside a way that is cut.
    if let Stage::Route(route) = &page.stage {
        let is_cut = route.first == Leg::Interrupted;
        assert_eq!(is_cut, page.is_wrong, "{title:?}");
        if route.first == Leg::Connected {
            assert!(route.is_there, "{title:?}");
        }
        // The window asks only a page with a button whether the picture of the
        // way takes the room of its steps.
        assert!(page.main.is_some() || !page.has_steps(), "{title:?}");
    }
    if let Some(strong) = &page.strong {
        let lead = page.lead.as_ref().expect("a lead");
        assert!(lead.contains(strong.as_ref()), "{title:?}");
    }
}

#[test]
fn every_page_of_a_copy_is_whole() {
    let strange = Facts {
        name: display_untrusted(STRANGE),
        ..facts()
    };
    let mut seen = BTreeSet::new();
    for copy in copy_steps::every_page(STRANGE) {
        let is_over = matches!(
            copy.page(),
            CopyPage::Done | CopyPage::Late | CopyPage::NotSignedIn
        );
        for facts in ways_to_open(strange.clone()) {
            for is_open in [true, false] {
                let facts = Facts {
                    is_open,
                    ..facts.clone()
                };
                let page = || of_a_copy(&copy, &facts);
                whole(&[STRANGE_SHOWN], || texts(&page()));
                holds(&page(), is_over);
            }
        }
        seen.insert(format!("{:?}", copy.page()));
    }
    assert_eq!(seen.len(), 22, "a page that no test sees");
}

#[test]
fn every_page_of_signing_in_again_is_whole() {
    let of_microsoft = syncs(SyncProvider::SharePoint, LIBRARY, SyncStage::SignInNeeded);
    let facts = Facts {
        name: display_untrusted(STRANGE),
        others: vec!["Hafen".into(), display_untrusted(STRANGE)],
        ..of_microsoft
    };
    let mut seen = BTreeSet::new();
    for again in again_steps::every_page(STRANGE) {
        let is_over = matches!(again.page(), AgainPage::Done | AgainPage::NotSynced);
        let page = || of_again(&again, &facts);
        whole(&[STRANGE_SHOWN], || texts(&page()));
        holds(&page(), is_over);
        seen.insert(format!("{:?}", again.page()));
    }
    assert_eq!(seen.len(), 11, "a page that no test sees");
}

const STAGES: [SyncStage; 17] = [
    SyncStage::UpToDate,
    SyncStage::Ready,
    SyncStage::Connecting,
    SyncStage::Running,
    SyncStage::SignInNeeded,
    SyncStage::Conflict,
    SyncStage::Question(SyncQuestion::OtherPassword),
    SyncStage::Waiting,
    SyncStage::Failed(SyncFailure::Offline),
    SyncStage::Failed(SyncFailure::FileGone),
    SyncStage::Failed(SyncFailure::NoAccess),
    SyncStage::Failed(SyncFailure::MayNotChange),
    SyncStage::Failed(SyncFailure::NoRoom),
    SyncStage::Failed(SyncFailure::Paused),
    SyncStage::Failed(SyncFailure::CopyUnreadable),
    SyncStage::Failed(SyncFailure::CannotMerge),
    SyncStage::Failed(SyncFailure::Other),
];

/// The check is the promise that both files are the same.
#[test]
fn the_check_stands_only_where_both_are_the_same() {
    for copy in copy_steps::every_page("Haus") {
        let Stage::Route(route) = of_a_copy(&copy, &facts()).stage else {
            continue;
        };
        let is_done = copy.page() == CopyPage::Done;
        assert_eq!(route.first == Leg::Connected, is_done, "{:?}", copy.page());
        // Nobody knows what another Mac has fetched.
        assert_ne!(route.second, Some(Leg::Connected));
    }
    for stage in STAGES {
        let facts = syncs(SyncProvider::ICloudDrive, "/drive/Haus.kdbx", stage);
        let Stage::Route(route) = elsewhere::page(&facts).stage else {
            panic!("the way");
        };
        let is_the_same = stage == SyncStage::UpToDate;
        assert_eq!(route.first == Leg::Connected, is_the_same, "{stage:?}");
    }
}

#[test]
fn a_page_that_can_be_cancelled_says_so() {
    for copy in copy_steps::every_page("Haus") {
        let way_out = of_a_copy(&copy, &facts()).way_out;
        let at = copy.page();
        // The window turns to the file that has the name.
        if at == CopyPage::Taken {
            continue;
        }
        let runs = matches!(at, CopyPage::Making | CopyPage::Syncing);
        let cancels = at == CopyPage::Where || runs && copy.can_cancel();
        assert_eq!(way_out == Some(WayOut::Cancel), cancels, "{at:?}");
        // What it does with the copy is said only where it can be done.
        let says = german(|| texts(&of_a_copy(&copy, &facts())));
        let takes_it_back = says.has("räumt FerrisPass die neue Kopie wieder weg");
        assert_eq!(takes_it_back, runs && copy.can_cancel(), "{at:?}");
        assert_eq!(
            says.has("macht das trotzdem fertig"),
            runs && !copy.can_cancel()
        );
    }
}

/// The page says when the copy was made. Every sync after it has a time of its
/// own.
#[test]
fn the_time_on_the_last_page_is_the_one_of_the_first_sync() {
    let copies = copy_steps::every_page("Haus");
    let mut done = copies.iter().filter(|copy| copy.page() == CopyPage::Done);
    let done = done.find(|copy| copy.cloud() == Cloud::OneDrive).unwrap();
    let facts = syncs(SyncProvider::SharePoint, ONE_DRIVE, SyncStage::UpToDate);
    let first = now() - chrono::Duration::minutes(7);
    let shown = copy::Shown {
        synced_at: Some(first),
        ..Default::default()
    };
    let says = german(|| texts(&copy::page(done, &facts, shown, SystemTime::now())));
    assert!(says.has(&fmt::time(&first)) && !says.has(&fmt::time(&now())));
}

#[test]
fn the_place_somebody_points_at_shows_itself() {
    let copy = FirstCopy::new("/Users/n/Haus.kdbx".into());
    let place = |points_at| {
        let shown = copy::Shown {
            points_at,
            ..Default::default()
        };
        match copy::page(&copy, &facts(), shown, SystemTime::now()).stage {
            Stage::Route(route) => route.place,
            _ => panic!("the way"),
        }
    };
    assert_eq!(place(None), None);
    assert_eq!(place(Some(Act::ICloudDrive)), Some(ICLOUD.into()));
    assert_eq!(place(Some(Act::OneDrive)), Some(ONEDRIVE.into()));
}

/// Microsoft usually answers before anybody could read the page.
#[test]
fn a_short_question_changes_nothing_on_the_page() {
    let mut copy = FirstCopy::new("/Users/n/Haus.kdbx".into());
    let before = of_a_copy(&copy, &facts());
    copy.one_drive();
    let shown = |has_just_asked| copy::Shown {
        has_just_asked,
        ..Default::default()
    };
    let page = |shown| copy::page(&copy, &facts(), shown, SystemTime::now());
    assert!(page(shown(true)) == before);
    let after = page(shown(false));
    assert!(after != before && after.way_out == Some(WayOut::Back));
}

#[test]
fn what_leads_into_another_program_has_no_return() {
    let mut copy = FirstCopy::new("/Users/n/Haus.kdbx".into());
    copy.icloud(None);
    let main = of_a_copy(&copy, &facts()).main.expect("a button");
    assert_eq!(
        (main.act, main.has_return),
        (Some(Act::SystemSettings), false)
    );
}

/// The page may not say that nothing is there while something can be.
#[test]
fn a_copy_that_may_be_there_is_named() {
    let mut said = BTreeSet::new();
    for copy in copy_steps::every_page("Haus") {
        if copy.page() != CopyPage::MayBeThere {
            continue;
        }
        let page = german(|| of_a_copy(&copy, &facts()));
        let is_known = copy.left_at().is_some();
        assert_eq!(texts(&page).has("nicht wieder wegräumen"), is_known);
        assert_eq!(texts(&page).has("keine Antwort"), !is_known);
        assert!(texts(&page).has("Sieh erst dort nach."));
        said.insert(is_known);
    }
    assert_eq!(said.len(), 2);
}

#[test]
fn the_account_that_has_to_be_used_stands_out() {
    let facts = syncs(SyncProvider::SharePoint, LIBRARY, SyncStage::SignInNeeded);
    for again in again_steps::every_page("n.weiss@nordhafen.example") {
        let page = of_again(&again, &facts);
        if again.page() == AgainPage::Browser {
            assert_eq!(page.strong, Some("n.weiss@nordhafen.example".into()));
        }
    }
}

/// The sign-in has worked, and that says nothing yet about the vault.
#[test]
fn up_to_date_is_said_only_when_it_is() {
    let again = again_steps::every_page("n.weiss@nordhafen.example");
    let done = again.iter().find(|it| it.page() == AgainPage::Done);
    let done = done.expect("the last page");
    for stage in STAGES {
        let facts = syncs(SyncProvider::SharePoint, LIBRARY, stage);
        let page = || of_again(done, &facts);
        whole(&[STRANGE_SHOWN], || texts(&page()));
        holds(
            &page(),
            !matches!(stage, SyncStage::Connecting | SyncStage::Running),
        );
        let title = german(page).title;
        assert_eq!(
            title == "Wieder aktuell",
            stage == SyncStage::UpToDate,
            "{stage:?}"
        );
        // The check stands between two files that are the same.
        if let Stage::Route(route) = page().stage {
            let is_checked = route.first == Leg::Connected;
            assert_eq!(is_checked, stage == SyncStage::UpToDate, "{stage:?}");
        }
        // Trying again is offered where it can help. Where it cannot, the settings
        // of the vault say what does.
        let acts = page().acts();
        let can_help = [SyncFailure::Offline, SyncFailure::Other];
        let can_help = can_help.map(SyncStage::Failed).contains(&stage);
        assert_eq!(acts.contains(&Act::TryAgain), can_help, "{stage:?}");
        let never = [
            SyncStage::Question(SyncQuestion::OtherPassword),
            SyncStage::Failed(SyncFailure::FileGone),
            SyncStage::Failed(SyncFailure::NoAccess),
            SyncStage::Failed(SyncFailure::MayNotChange),
            SyncStage::Failed(SyncFailure::NoRoom),
            SyncStage::Failed(SyncFailure::CopyUnreadable),
            SyncStage::Failed(SyncFailure::CannotMerge),
        ];
        if never.contains(&stage) {
            assert_eq!(acts, [Act::Settings, Act::Done], "{stage:?}");
        }
        // What only somebody can decide is asked in the main window.
        let asks = matches!(stage, SyncStage::Conflict | SyncStage::Question(_));
        if asks && !never.contains(&stage) {
            assert_eq!(acts, [Act::MainWindow, Act::Done], "{stage:?}");
        }
    }
    let locked = Facts {
        is_open: false,
        ..syncs(SyncProvider::SharePoint, LIBRARY, SyncStage::Ready)
    };
    let page = of_again(done, &locked);
    assert!(matches!(page.stage, Stage::Asleep));
    assert_eq!(page.acts(), [Act::Unlock, Act::Done]);
}

/// Another try would come too early. Whether FerrisPass goes on by itself is a
/// setting, and nothing has gone wrong.
#[test]
fn a_pause_after_signing_in_says_who_goes_on() {
    let again = again_steps::every_page("n.weiss@nordhafen.example");
    let done = again.iter().find(|it| it.page() == AgainPage::Done);
    let done = done.expect("the last page");
    let paused = SyncStage::Failed(SyncFailure::Paused);
    let facts = syncs(SyncProvider::SharePoint, LIBRARY, paused);
    for (by_itself, then) in [
        (true, "FerrisPass versucht es von selbst wieder."),
        (false, "Versuch es später noch einmal."),
    ] {
        let shown = again::Shown {
            by_itself,
            ..Default::default()
        };
        let page = || again::page(done, &facts, shown, SystemTime::now());
        let says = german(page).lead.expect("a sentence");
        assert_eq!(says, format!("SharePoint bittet um eine Pause. {then}"));
        assert_eq!(page().acts(), [Act::Done]);
        let Stage::Route(route) = page().stage else {
            panic!("no way to the copy");
        };
        assert_eq!(route.first, Leg::Plain);
    }
}

/// Where the changes are is said only if the last save is in the file. One behind the
/// lock can have failed too, and a locked vault does not say what the copy lacks.
#[test]
fn changes_are_called_safe_only_once_they_are_saved() {
    let steps = again_steps::every_page("n.weiss@nordhafen.example");
    let cases = [
        (Some((false, true)), "Was du bis zur Anmeldung änderst"),
        (Some((true, true)), "Was du seitdem geändert hast"),
        (Some((true, false)), "Deine letzten Änderungen"),
        (None, "Was du bis zur Anmeldung änderst"),
    ];
    for (n, (sync, says)) in cases.into_iter().enumerate() {
        for is_saved in [true, false] {
            let mut facts = Facts {
                has_the_last_save: is_saved,
                is_open: sync.is_some(),
                ..syncs(SyncProvider::SharePoint, LIBRARY, SyncStage::SignInNeeded)
            };
            facts.sync = facts
                .sync
                .zip(sync)
                .map(|(now, (ahead, has_synced))| VaultSync {
                    ahead,
                    last: now.last.filter(|_| has_synced),
                    ..now
                });
            let mut said = Vec::new();
            for again in &steps {
                let page = || of_again(again, &facts);
                whole(&[], || texts(&page()));
                let all = german(|| texts(&page()));
                let is_safe = all.has("Deine Daten sind sicher.");
                assert_eq!(all.has(says), is_safe, "case {n} on {:?}", again.page());
                assert_eq!(all.has("nur auf diesem Mac"), is_safe, "case {n}");
                if is_safe {
                    said.push(again.page());
                }
            }
            let expected: &[_] = match is_saved {
                true => &[AgainPage::Wait, AgainPage::Code, AgainPage::Offline],
                false => &[],
            };
            said.dedup();
            assert_eq!(said, expected, "case {n}");
        }
    }
}

/// Nobody hears that the vault works as always while its changes do not get into the
/// file. What was not changed stands there all the same.
#[test]
fn a_vault_works_as_always_only_if_it_can_be_saved() {
    let steps = again_steps::every_page("n.weiss@nordhafen.example");
    let copies = copy_steps::every_page("Haus");
    let files = there_steps::every_page(Cloud::OneDrive, true, "Haus");
    let shown = super::there::Shown::default();
    let every_page = |facts: &Facts| -> [Vec<Page>; 3] {
        let of_a_file = |it| super::there::page(it, facts, &shown, None);
        [
            steps.iter().map(|it| of_again(it, facts)).collect(),
            copies.iter().map(|it| of_a_copy(it, facts)).collect(),
            files.iter().map(of_a_file).collect(),
        ]
    };
    let count = |is_saved: bool, says: &str| {
        let facts = Facts {
            has_the_last_save: is_saved,
            ..facts()
        };
        let pages = german(|| every_page(&facts).map(|all| all.iter().map(texts).collect()));
        pages.map(|all: Vec<_>| all.iter().filter(|page| page.has(says)).count())
    };
    let works = "Dein Tresor funktioniert wie immer.";
    let not_signed_in = "Die Anmeldung wurde nicht übernommen.";
    let nothing_changed = "Geändert wurde nichts.";
    for (n, says) in [not_signed_in, nothing_changed, nothing_changed]
        .into_iter()
        .enumerate()
    {
        assert!(count(true, &format!("{says} {works}"))[n] > 0, "{n}");
        assert_eq!(count(true, says)[n], count(false, says)[n], "{n}");
        assert_eq!(count(false, works)[n], 0, "{n}");
    }
}

/// The sync takes what is in the file. A change that is not in it yet has not gone
/// along.
#[test]
fn changes_have_arrived_only_if_they_were_saved() {
    let steps = again_steps::every_page("n.weiss@nordhafen.example");
    let done = steps.iter().find(|it| it.page() == AgainPage::Done);
    let done = done.expect("the last page");
    let shown = again::Shown {
        was_ahead: true,
        ..Default::default()
    };
    for is_saved in [true, false] {
        let facts = Facts {
            has_the_last_save: is_saved,
            ..syncs(SyncProvider::SharePoint, LIBRARY, SyncStage::UpToDate)
        };
        let page = || again::page(done, &facts, shown, SystemTime::now());
        whole(&[], || texts(&page()));
        let lead = german(|| page().lead).expect("a sentence");
        assert!(lead.starts_with("Abgeglichen um "), "{lead}");
        let have_arrived = lead.contains("Deine letzten Änderungen liegen jetzt auch in");
        assert_eq!(have_arrived, is_saved, "{lead}");
    }
}

/// Nobody can read the settings any more, or not yet. Then the pages have what
/// somebody has signed in for, and leave out what nobody knows.
#[test]
fn an_unknown_place_is_not_an_empty_name() {
    let steps = again_steps::every_page("n.weiss@nordhafen.example");
    for stage in [SyncStage::UpToDate, SyncStage::Ready, SyncStage::Waiting] {
        let facts = Facts {
            settings: None,
            ..syncs(SyncProvider::SharePoint, LIBRARY, stage)
        };
        for again in &steps {
            let shown = again::Shown {
                was_ahead: true,
                ..Default::default()
            };
            let page = || again::page(again, &facts, shown, SystemTime::now());
            whole(&[], || texts(&page()));
            let place = match page().stage {
                Stage::Route(route) => route.place,
                _ => continue,
            };
            let knows = again.settings().map(|it| it.place().name().into());
            assert_eq!(place, knows, "{:?}", again.page());
            if again.page() == AgainPage::Done && stage == SyncStage::UpToDate {
                let says = german(|| texts(&page()));
                assert!(says.has("Änderungen liegen jetzt auch in SharePoint"));
                let account = page().blocks.into_iter().find_map(|block| match block {
                    Block::Facts(facts) => facts.into_iter().next(),
                    _ => None,
                });
                let account = account.expect("the account").says;
                assert_eq!(account, "n.weiss@nordhafen.example");
            }
        }
    }
    let nobody_knows = Again::new("/v.kdbx".into());
    let page = || of_again(&nobody_knows, &facts());
    whole(&[], || texts(&page()));
    assert!(!matches!(page().stage, Stage::Route(route) if route.place.is_some()));
}

/// The settings of the vault are read while a page is drawn, and nobody who writes
/// them holds that up. What cannot be read is as it was the last time.
#[test]
fn the_facts_wait_for_nobody() {
    use crate::sync::{config, lock};
    let folder = tempfile::tempdir().unwrap();
    let vault = folder.path().join("Haus.kdbx");
    let state = AppState::default();
    let read = |known: Option<&SyncConfig>| Facts::read(&vault, &[], known, &state).settings;
    config::save(&SyncConfig {
        local_path: vault.clone(),
        ..settings(SyncProvider::SharePoint, LIBRARY)
    })
    .unwrap();
    let before = lock::holds();
    let there = read(None);
    assert_eq!(
        there.as_ref().map(|it| it.remote_url.as_str()),
        Some(LIBRARY)
    );
    assert_eq!(lock::holds(), before);
    std::fs::write(config::config_path_for(&vault).unwrap(), "{").unwrap();
    assert!(read(None).is_none());
    let kept = read(there.as_ref());
    assert_eq!(kept.map(|it| it.remote_url).as_deref(), Some(LIBRARY));
    config::delete(&vault).unwrap();
    assert!(read(there.as_ref()).is_none(), "there are none any more");
}

/// "In iCloud Drive itself" is said of a file that is there, and so is that somebody's
/// changes are in it.
#[test]
fn a_vault_without_a_copy_is_not_in_icloud_drive_by_itself() {
    let folder = tempfile::tempdir().unwrap();
    crate::sync::icloud::fake_drive::add(folder.path());
    let state = AppState::default();
    let vault = folder.path().join("Haus.kdbx");
    let read = || Facts::read(&vault, &[], None, &state);
    assert_eq!((read().in_icloud, read().tie()), (false, Tie::Nothing));
    assert!(!read().has_the_last_save);
    std::fs::write(&vault, "").unwrap();
    assert_eq!((read().in_icloud, read().tie()), (true, Tie::ItsOwnFile));
    assert!(read().has_the_last_save);

    let page = || elsewhere::page(&facts());
    holds(&page(), true);
    whole(&[], || texts(&page()));
    assert!(!page().has_steps());
    assert!(!german(|| texts(&page())).has(ICLOUD));
    assert_eq!(page().acts(), [Act::Done]);
}

/// A copy that somebody moves in iCloud Drive is the one it was.
#[test]
fn a_tie_does_not_go_by_the_path() {
    let tie = |provider, address| syncs(provider, address, SyncStage::UpToDate).tie();
    let here = tie(SyncProvider::ICloudDrive, "/drive/FerrisPass/Haus.kdbx");
    assert_eq!(here, tie(SyncProvider::ICloudDrive, "/drive/Haus.kdbx"));
    assert_ne!(here, tie(SyncProvider::SharePoint, ONE_DRIVE));
}

#[test]
fn what_only_this_mac_has_is_said() {
    let again = again_steps::every_page("n.weiss@nordhafen.example");
    let code = again.iter().find(|it| it.page() == AgainPage::Code);
    let code = code.expect("the page with the code");
    let with_sync = |ahead, last| {
        let mut facts = syncs(SyncProvider::SharePoint, LIBRARY, SyncStage::SignInNeeded);
        let sync = facts.sync.as_mut().expect("a sync");
        (sync.ahead, sync.last) = (ahead, last);
        german(|| texts(&of_again(code, &facts)))
    };
    let earlier = now() - chrono::Duration::minutes(7);
    let time = fmt::time(&earlier);
    let says = format!("Letzter Abgleich: heute, {time}. Was du seitdem geändert hast");
    assert!(with_sync(true, Some(earlier)).has(&says));
    assert!(with_sync(true, None).has("Deine letzten Änderungen liegen nur auf diesem Mac."));
    assert!(with_sync(false, Some(earlier)).has("Was du bis zur Anmeldung änderst"));
}

#[test]
fn another_mac_needs_what_opens_the_vault() {
    let up_to_date = SyncStage::UpToDate;
    let in_icloud = Facts {
        in_icloud: true,
        ..facts()
    };
    let all = [
        (in_icloud, 4),
        (
            syncs(
                SyncProvider::ICloudDrive,
                "/drive/FerrisPass/Haus.kdbx",
                up_to_date,
            ),
            4,
        ),
        (syncs(SyncProvider::SharePoint, ONE_DRIVE, up_to_date), 4),
        (syncs(SyncProvider::SharePoint, LIBRARY, up_to_date), 4),
        (syncs(SyncProvider::SharePoint, "not a link", up_to_date), 3),
    ];
    for (facts, steps_with_a_password) in all {
        for facts in ways_to_open(facts) {
            let page = elsewhere::page(&facts);
            whole(&[STRANGE_SHOWN], || texts(&elsewhere::page(&facts)));
            holds(&page, true);
            let steps = page.blocks.iter().find_map(|block| match block {
                Block::Steps(steps) => Some(steps.len()),
                _ => None,
            });
            let one_more = usize::from(facts.key_file.is_some());
            assert_eq!(steps, Some(steps_with_a_password + one_more));
            let says = german(|| texts(&elsewhere::page(&facts)));
            assert_eq!(says.has("Master-Passwort"), facts.has_password);
            assert_eq!(says.has(STRANGE_SHOWN), facts.key_file.is_some());
            // The other Mac may be a new one.
            let address = crate::app::start::sheet::address();
            let get_it = format!("Hol dir dort FerrisPass ({address})");
            assert!(says.has(&get_it), "{:?}", page.blocks.len());
        }
    }
}

/// The master password from here opens the copy only once the copy has it.
#[test]
fn another_mac_is_told_which_password_the_copy_has() {
    let own = SyncStage::Question(SyncQuestion::OtherPassword);
    for (stage, old_password, says) in [
        (
            SyncStage::UpToDate,
            false,
            &["dasselbe Master-Passwort"][..],
        ),
        (
            SyncStage::SignInNeeded,
            true,
            &["dasselbe Master-Passwort", "noch das bisherige"],
        ),
        (own, false, &["Master-Passwort der Kopie"]),
        (own, true, &["Master-Passwort der Kopie"]),
    ] {
        let mut facts = syncs(SyncProvider::SharePoint, ONE_DRIVE, stage);
        facts.sync.as_mut().expect("a sync").old_password = old_password;
        for facts in ways_to_open(facts) {
            let page = german(|| texts(&elsewhere::page(&facts)));
            for words in [
                "dasselbe Master-Passwort",
                "noch das bisherige",
                "Master-Passwort der Kopie",
            ] {
                let is_said = facts.has_password && says.contains(&words);
                assert_eq!(page.has(words), is_said, "{stage:?} {old_password} {words}");
            }
        }
    }
}

/// The address of the copy is copied only if FerrisPass there can do something
/// with it.
#[test]
fn a_link_is_offered_only_if_there_is_one() {
    for (provider, address, has_one) in [
        (SyncProvider::SharePoint, ONE_DRIVE, true),
        (SyncProvider::SharePoint, LIBRARY, true),
        (SyncProvider::SharePoint, "", false),
        (SyncProvider::SharePoint, "javascript:alert(1)", false),
        (SyncProvider::ICloudDrive, ONE_DRIVE, false),
    ] {
        let facts = syncs(provider, address, SyncStage::UpToDate);
        let offers = elsewhere::page(&facts).acts().contains(&Act::CopyLink);
        let case = (provider, address);
        assert_eq!(
            (facts.link().is_some(), offers),
            (has_one, has_one),
            "{case:?}"
        );
    }
}

#[test]
fn the_place_has_the_name_somebody_knows() {
    for (provider, address, name) in [
        (SyncProvider::ICloudDrive, "/drive/Haus.kdbx", ICLOUD),
        (SyncProvider::SharePoint, ONE_DRIVE, ONEDRIVE),
        (SyncProvider::SharePoint, LIBRARY, "SharePoint"),
        (SyncProvider::SharePoint, "", "SharePoint"),
    ] {
        assert_eq!(settings(provider, address).place().name(), name);
    }
}

/// A new copy goes to any account. One that is there needs the one that can
/// get to it.
#[test]
fn a_refusal_speaks_of_the_account_only_if_there_is_a_copy() {
    let says = "das auf den Tresor Zugriff hat";
    let copies = copy_steps::every_page("Haus").into_iter();
    let refused = copies.filter(|copy| copy.page() == CopyPage::Blocked);
    let pages: Vec<_> = refused
        .map(|copy| german(|| texts(&of_a_copy(&copy, &facts()))))
        .collect();
    assert!(!pages.is_empty());
    assert!(pages.iter().all(|page| !page.has(says)));
    let again = again_steps::every_page("n.weiss@nordhafen.example");
    let refused = again
        .iter()
        .find(|again| again.page() == AgainPage::Blocked);
    let refused = refused.expect("a refusal");
    assert!(german(|| texts(&of_again(refused, &facts()))).has(says));
    // The text for the IT leads back to the page it belongs to.
    for (asks_the_it, way_out) in [(false, WayOut::Cancel), (true, WayOut::Back)] {
        let shown = again::Shown {
            asks_the_it,
            ..Default::default()
        };
        let page = again::page(refused, &facts(), shown, SystemTime::now());
        assert_eq!(page.way_out, Some(way_out));
    }
}

#[test]
fn the_text_for_the_it_comes_when_somebody_asks_for_it() {
    let copies = copy_steps::every_page("Haus");
    let blocked = copies
        .iter()
        .filter(|copy| copy.page() == CopyPage::Blocked);
    let mut without = 0;
    for copy in blocked {
        let page = |asks_the_it| {
            let shown = copy::Shown {
                asks_the_it,
                ..Default::default()
            };
            copy::page(copy, &facts(), shown, SystemTime::now()).acts()
        };
        assert!(page(true).contains(&Act::CopyLetter));
        if page(false).contains(&Act::AskTheIt) {
            without += 1;
            assert!(!page(false).contains(&Act::CopyLetter));
        }
        assert!(page(false).contains(&Act::NewCode));
    }
    assert!(without > 0, "nobody knows of an organization");
}

#[test]
fn the_code_says_how_long_it_is_good() {
    let code = Code {
        code: "KTRW4HPQ".into(),
        address: "https://microsoft.com/devicelogin".into(),
        valid_until: SystemTime::UNIX_EPOCH + Duration::from_secs(900),
    };
    let at = |seconds| SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
    let page = german(|| code_page(&code, true, None, at(60)));
    assert!(matches!(&page.blocks[..], [Block::Waiting(_, left)] if left.contains("14")));
    assert_eq!(page.acts(), [Act::CopyCode, Act::OpenThePage, Act::SaysNo]);
    // Before the browser there is one press for both.
    let page = code_page(&code, false, None, at(60));
    assert_eq!(page.acts(), [Act::ToTheBrowser]);
}
