//! Where the window says that there is something to decide, beside the page
//! for it: the row in the sidebar and the page of the entry.

use uuid::Uuid;

use super::super::differences::Other;
use super::differences::{details, one_of_each, one_password, two_passwords};
use super::differences_list::asked;
use super::*;
use crate::app::differences::Phase;
use crate::app::read::VaultStanding;
use crate::keepass::merge::Side;
use crate::keepass::merge::question::{Question, Thing, What};
use crate::sync::config::CloudPlace;

/// The rows at the foot of the sidebar.
fn foot(window: &Window) -> Vec<String> {
    let rows = window.vm.sidebar().expect("a sidebar").rows.iter();
    rows.filter(|row| row.zone == Zone::Foot)
        .map(|row| {
            let words = row.words.as_ref().map(|words| format!(", {words}"));
            let shown = if row.current { " *" } else { "" };
            format!("{}{}{shown}", row.name, words.unwrap_or_default())
        })
        .collect()
}

/// The row is there as long as there is something to decide, and counts what
/// nobody has answered.
#[test]
fn the_sidebar_counts_what_is_open() {
    let (document, questions) = one_of_each();
    let mut window = open(document);
    let before = foot(&window);
    assert_eq!(before.len(), 2);
    window.is_asked(questions);
    window.refresh();
    assert_eq!(foot(&window)[0], "Differences, 7 open");
    assert_eq!(foot(&window)[1..], before);
    assert!(!window.refresh().any(), "nothing is worked out twice");

    window.go_to_differences();
    assert_eq!(foot(&window)[0], "Differences, 7 open *");
    let current = window.vm.sidebar().expect("a sidebar").rows.iter();
    let current: Vec<_> = current.filter(|row| row.current).collect();
    assert!(matches!(current[..], [row] if row.item == SidebarItem::Differences));

    window.decide(|all| {
        let first = all.questions[0].thing.clone();
        all.answers.insert(first, Side::Local);
    });
    assert_eq!(foot(&window)[0], "Differences, 6 open *");
    window.decide(|all| {
        let things = all
            .questions
            .iter()
            .map(|one| (one.thing.clone(), Side::Local));
        all.answers = things.collect();
        all.phase = Phase::Saving;
    });
    assert_eq!(foot(&window)[0], "Differences *", "until it is saved");
    window.state.made_up_is_saved(window.shown_vault());
    window.refresh();
    assert_eq!(foot(&window), before);
}

/// The save that met the questions counts as failed until the next one has
/// ended. If nothing is asked any more by then, there is nothing to choose, and
/// nothing is wrong unless that save fails too.
#[test]
fn an_answer_that_waited_is_saved_without_a_question() {
    let mut window = asked();
    window.go_to_differences();
    window.state.fail_save_for_test(SaveTrouble::BothChanged);
    window.refresh();
    let sync = |window: &Window| window.vm.sidebar().expect("a sidebar").sync;
    assert_eq!(sync(&window), SyncState::NotSaved);

    let vault = window.shown_vault();
    window.state.only_an_answer_is_saved(vault);
    window.refresh();
    assert!(window.vm.apart().is_none() && window.vm.all_decided().is_none());
    assert_eq!(sync(&window), SyncState::Saving);
    assert!(window.vm.unsaved().is_none());
    assert!(!window.refresh().any());

    window.state.fail_save_for_test(SaveTrouble::NoRoom);
    window.refresh();
    assert_eq!(sync(&window), SyncState::NotSaved);
    let why = window.vm.unsaved().map(|unsaved| unsaved.trouble);
    assert_eq!(why, Some(SaveTrouble::NoRoom));
}

/// The same question about this entry.
pub(super) fn about(question: &Question, entry: &EntryKey) -> Question {
    let mut question = question.clone();
    question.thing = Thing::Entry(Uuid::parse_str(entry.as_str()).expect("an id"));
    question
}

const SHOP: &str = "Haushalt/Buchladen";

/// What the page of an entry says while this is asked about it.
fn says_of(question: &Question, other: Other, is_answered: bool) -> [String; 2] {
    let mut window = asked();
    let question = about(question, &window.key(SHOP));
    window.decide(|all| {
        let answer = (question.thing.clone(), Side::Remote);
        all.other = other;
        all.answers.extend(is_answered.then_some(answer));
        all.questions = vec![question];
    });
    window.pick(SHOP);
    let says = window.entry().undecided.as_ref().expect("it is asked");
    [says.headline.to_string(), says.says.join(" ")]
}

/// The page shows the values of this side. So it says that the other one has
/// something else, and never that this one is right.
#[test]
fn the_entry_says_whose_values_it_shows() {
    let cloud = Other::Cloud(CloudPlace::ICloudDrive);
    let (_, each) = one_of_each();
    let mut moved = two_passwords();
    moved.differences[0].what = What::Folder;
    for (question, in_the_cloud, in_the_file) in [
        (
            &two_passwords(),
            [
                "iCloud Drive has a different password",
                "What you see here is the one from this Mac. Which one stays is up to you.",
            ],
            "The file has a different password by now. Which one stays is up to you.",
        ),
        (
            &details(&["user", "notes"]),
            [
                "iCloud Drive has different details",
                "What you see here are the details from this Mac. Which ones stay is up to you.",
            ],
            "The file has different details by now. Which ones stay is up to you.",
        ),
        (
            &one_password(Side::Remote),
            [
                "iCloud Drive has different details",
                "What you see here are the details from this Mac. Which ones stay is up to you.",
            ],
            "The file has different details by now. Which ones stay is up to you.",
        ),
        (
            &moved,
            [
                "iCloud Drive has the entry in a different folder",
                "Which one is right is up to you.",
            ],
            "The file has the entry in a different folder by now. Which one is right is up to you.",
        ),
        (
            &each[1],
            [
                "Deleted here, changed in iCloud Drive",
                "Whether it stays is up to you.",
            ],
            "The entry is still in the file. Whether it stays is up to you.",
        ),
        (
            &each[2],
            [
                "Changed here, deleted in iCloud Drive",
                "Whether it stays is up to you.",
            ],
            "The entry was deleted in the file. Whether it stays is up to you.",
        ),
    ] {
        assert_eq!(says_of(question, cloud, false), in_the_cloud);
        let not_saved = ["Not saved yet", in_the_file];
        assert_eq!(says_of(question, Other::File, false), not_saved);
    }
}

/// A question about the copy in the cloud holds up the sync. Nothing is wrong
/// with the vault, and the row in the sidebar says how many are open.
#[test]
fn the_sync_waits_for_the_answers() {
    let mut window = asked();
    let sync = |window: &mut Window| {
        window.refresh();
        window.vm.sidebar().expect("a sidebar").sync
    };
    window
        .state
        .set_status_for_test(SaveStatus::Saved, SyncStatus::Waiting);
    assert_eq!(sync(&mut window), SyncState::Undecided);
    assert_eq!(window.at_the_foot().as_deref(), Some("Sync is waiting"));
    let sidebar = window.vm.sidebar().expect("a sidebar");
    assert!(
        sidebar
            .rows
            .iter()
            .all(|row| row.end != Some(EndSign::Attention))
    );
    window.decide(|all| all.questions.clear());
    assert_eq!(sync(&mut window), SyncState::Waiting);
}

/// The questions of a vault that is set aside show in its row, until somebody
/// goes there.
#[test]
fn another_vault_says_that_somebody_has_to_decide() {
    let mut window = open(one_of_each().0);
    window.is_asked(vec![two_passwords()]);
    window.state.park_for_test();
    window
        .state
        .open_for_test(PathBuf::from(OTHER_VAULT), consultant());
    window.refresh();
    let sidebar = window.vm.sidebar().expect("a sidebar");
    let vaults = sidebar.rows.iter().filter_map(|row| match &row.item {
        SidebarItem::Vault { standing, .. } => Some((*standing, row.end)),
        _ => None,
    });
    let mut vaults: Vec<_> = vaults.collect();
    vaults.sort_by_key(|(standing, _)| *standing != VaultStanding::Shown);
    assert_eq!(
        vaults,
        [
            (VaultStanding::Shown, None),
            (VaultStanding::Unlocked, Some(EndSign::Attention)),
        ]
    );
}

/// An answer is not in the vault before all of them are given. Until then the
/// page goes on showing this side, whichever was taken.
#[test]
fn an_answered_entry_says_that_nothing_has_changed_yet() {
    let cloud = Other::Cloud(CloudPlace::ICloudDrive);
    for (other, here) in [(cloud, "from this Mac"), (Other::File, "from FerrisPass")] {
        let until_then = format!(
            "All answers are saved after the last one. Until then you see the entry {here} here."
        );
        assert_eq!(
            says_of(&two_passwords(), other, true),
            ["Answered, not saved yet", &until_then]
        );
    }
}

/// Only the entry it is about says it, and only as long as it is asked.
#[test]
fn no_other_entry_says_it() {
    let mut window = asked();
    window.decide(|all| all.questions.truncate(2));
    window.pick(SHOP);
    assert!(window.entry().undecided.is_some());
    window.pick("Haushalt/Mail");
    assert!(window.entry().undecided.is_none());
    window.pick(SHOP);
    let refreshed = window.decide(|all| all.questions.clear());
    assert!(refreshed.page);
    assert!(window.entry().undecided.is_none());
}

/// It takes the place of the date of a password, which may be the one that
/// goes. That nothing can be saved is worse, unless this question is why.
#[test]
fn the_entry_says_one_thing_at_a_time() {
    let mut window = open(vault(|root| {
        let yesterday = now() - Duration::days(1);
        new("WLAN").password("pw").expires(yesterday).add(root);
        new("Mail").password("pw").add(root);
    }));
    let says = |window: &mut Window, path: &str| {
        window.pick(path);
        let entry = window.entry();
        (entry.notice.is_some(), entry.undecided.is_some())
    };
    assert_eq!(says(&mut window, "WLAN"), (true, false), "the date");
    let wlan = about(&two_passwords(), &window.key("WLAN"));
    window.is_asked(vec![wlan]);
    window.decide(|all| all.other = Other::File);
    assert_eq!(says(&mut window, "WLAN"), (false, true));
    assert_eq!(says(&mut window, "Mail"), (false, false));
    for (trouble, is_why) in [
        (SaveTrouble::NoRoom, false),
        (SaveTrouble::BothChanged, true),
    ] {
        window.state.fail_save_for_test(trouble);
        assert_eq!(says(&mut window, "WLAN"), (!is_why, is_why), "{trouble:?}");
        assert_eq!(says(&mut window, "Mail"), (true, false), "{trouble:?}");
    }
}
