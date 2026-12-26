//! The page for a first sync that has not worked: of a new copy, and of a file that
//! was there before.

use super::*;
use crate::app::connect::there::{Page as TherePage, There, tests as there_steps};
use crate::keepass::limits::{Argon2Variant, KdfCost};
use crate::ui::vm::connect::there;

const TIED: &str = "Die Kopie ist da und der Abgleich eingerichtet. ";

struct Both {
    copy: FirstCopy,
    there: There,
}

impl Both {
    fn new() -> Self {
        let copies = copy_steps::every_page("Haus").into_iter();
        let files = there_steps::every_page(Cloud::OneDrive, true, "Haus").into_iter();
        let is_it =
            |copy: &FirstCopy| copy.page() == CopyPage::Late && copy.cloud() == Cloud::OneDrive;
        Self {
            copy: { copies }.find(is_it).expect("a new copy"),
            there: { files }
                .find(|there| there.page() == TherePage::Late)
                .expect("a file"),
        }
    }

    /// Of the new copy, and of the file that was there.
    fn pages(&self, facts: &Facts, by_itself: bool) -> [Page; 2] {
        let of_the_copy = copy::Shown {
            by_itself,
            ..Default::default()
        };
        let of_the_file = there::Shown {
            by_itself,
            ..Default::default()
        };
        [
            copy::page(&self.copy, facts, of_the_copy, SystemTime::now()),
            there::page(&self.there, facts, &of_the_file, None),
        ]
    }
}

fn every_stage() -> Vec<SyncStage> {
    let there = KdfCost {
        variant: Argon2Variant::Argon2id,
        memory: 1024 * 1024 * 1024,
        iterations: 40,
        parallelism: 4,
    };
    let cost = SyncQuestion::Cost {
        here: None,
        there,
        put_off: false,
    };
    let mut all = STAGES.to_vec();
    all.push(SyncStage::Question(cost));
    all
}

fn stopped_at(stage: SyncStage) -> Facts {
    syncs(SyncProvider::SharePoint, ONE_DRIVE, stage)
}

/// How the two begin to say it, and what helps.
fn expected(stage: SyncStage) -> ([&'static str; 2], Act) {
    use SyncFailure::*;
    let settings = |says| ([says, says], Act::Settings);
    match stage {
        // Of a new copy nothing has come to this Mac.
        SyncStage::Failed(MayNotChange) => (
            [
                "Mit diesem Konto darfst du die Datei nicht ändern. Was hilft, steht",
                "Dieses Konto darf die Datei dort nur lesen. Was von dort kam, hast du schon.",
            ],
            Act::Settings,
        ),
        SyncStage::Failed(NoRoom) => (
            [
                "Dort, wo die Kopie liegt, ist kein Platz mehr. Was hilft, steht",
                "Dort fehlt Platz. Was von dort kam, hast du schon.",
            ],
            Act::Settings,
        ),
        SyncStage::Failed(FileGone) => settings("Die Kopie liegt nicht mehr dort."),
        SyncStage::Failed(NoAccess) => settings("Dieses Konto kommt an die Datei nicht heran."),
        SyncStage::Failed(CopyUnreadable) => settings("Die Kopie ist nicht lesbar."),
        SyncStage::Failed(CannotMerge) => {
            settings("Kopie und Tresor lassen sich nicht zusammenführen.")
        }
        SyncStage::Question(SyncQuestion::OtherPassword) => {
            settings("Die Kopie hat ein anderes Passwort oder eine andere Schlüsseldatei")
        }
        SyncStage::Question(SyncQuestion::Cost { .. }) | SyncStage::Conflict => (
            ["Für den Abgleich braucht FerrisPass deine Entscheidung."; 2],
            Act::MainWindow,
        ),
        SyncStage::SignInNeeded => (
            ["Die Kopie ist da und der Abgleich eingerichtet. Für den ersten Abgleich fragt Microsoft";
                2],
            Act::SignInForIt,
        ),
        // It goes on with the next save, and not with another try.
        SyncStage::Waiting => (
            ["Der Abgleich geht beim nächsten Sichern weiter."; 2],
            Act::Done,
        ),
        // Another try would come too early.
        SyncStage::Failed(Paused) => (
            ["Die Kopie ist da und der Abgleich eingerichtet. OneDrive bittet um eine Pause. "; 2],
            Act::Done,
        ),
        SyncStage::Failed(Offline | Other)
        | SyncStage::Connecting
        | SyncStage::Running
        | SyncStage::Ready
        | SyncStage::UpToDate => ([TIED; 2], Act::TryAgain),
    }
}

/// The tie stays, whatever has stopped the first sync. Another try is offered where
/// nobody has to do anything first. What somebody changes is in the file on this Mac
/// only if the last save is.
#[test]
fn each_reason_says_what_helps() {
    let both = Both::new();
    let every_case = every_stage().into_iter();
    for (stage, is_saved) in every_case.flat_map(|stage| [(stage, true), (stage, false)]) {
        let facts = Facts {
            has_the_last_save: is_saved,
            ..stopped_at(stage)
        };
        let (says, helps) = expected(stage);
        let acts = match helps {
            Act::Done => vec![Act::Done],
            helps => vec![helps, Act::Done],
        };
        let is_in_the_file = is_saved && stage != SyncStage::SignInNeeded;
        for (n, says) in says.into_iter().enumerate() {
            let page = || both.pages(&facts, true)[n].clone();
            whole(&[], || texts(&page()));
            holds(&page(), true);
            assert_eq!(page().acts(), acts, "{stage:?} on {n}");
            let lead = german(|| page().lead).expect("a sentence");
            assert!(lead.starts_with(says), "{stage:?} on {n}: {lead}");
            let is_said = german(|| texts(&page())).has("steht in der Datei auf diesem Mac");
            assert_eq!(is_said, is_in_the_file, "{stage:?} {is_saved} on {n}");
        }
    }
}

/// Whether FerrisPass goes on by itself is a setting. It does not where somebody has to
/// do something first.
#[test]
fn only_what_goes_on_by_itself_says_so() {
    let both = Both::new();
    for stage in every_stage() {
        let facts = stopped_at(stage);
        let paused = SyncStage::Failed(SyncFailure::Paused);
        let can_go_on = stage == paused || expected(stage).1 == Act::TryAgain;
        for (language, goes_on, is_asked) in [
            (Language::English, "by itself", "Sync again later."),
            (
                Language::German,
                "von selbst",
                "Gleiche später noch einmal ab.",
            ),
        ] {
            for by_itself in [true, false] {
                for page in with(language, || both.pages(&facts, by_itself)) {
                    let lead = page.lead.expect("a sentence");
                    let case = format!("{stage:?} {language:?} {by_itself}: {lead}");
                    assert_eq!(lead.contains(goes_on), can_go_on && by_itself, "{case}");
                    assert_eq!(lead.contains(is_asked), can_go_on && !by_itself, "{case}");
                }
            }
        }
    }
}

/// A locked vault does not sync. Somebody can sign in for it all the same.
#[test]
fn a_locked_vault_is_only_closed() {
    let both = Both::new();
    for stage in every_stage() {
        let facts = Facts {
            is_open: false,
            ..stopped_at(stage)
        };
        let acts = match stage {
            SyncStage::SignInNeeded => vec![Act::SignInForIt, Act::Done],
            _ => vec![Act::Done],
        };
        for page in both.pages(&facts, true) {
            assert_eq!(page.acts(), acts, "{stage:?}");
        }
    }
}
