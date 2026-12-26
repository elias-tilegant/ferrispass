//! The page for a first sync that has not worked. The tie holds, for a new copy as
//! for a file that was there before, so both say the same and offer the same.

use super::{Act, Block, Fact, Facts, Page, Stage, try_again};
use crate::app::{SyncFailure, SyncQuestion, SyncStage};
use crate::tr;
use crate::ui::vm::settings::vault::after_a_pause;

/// What only one of the two knows.
pub(super) struct Late {
    /// The way there, which is cut.
    pub stage: Stage,
    /// What the place is called that the copy is in.
    pub place: &'static str,
    pub file: Fact,
    /// What is in the file has come to this Mac. Of a new copy nothing has.
    pub has_come: bool,
}

/// `by_itself` says whether FerrisPass syncs now and then without being asked.
pub(super) fn page(late: Late, facts: &Facts, by_itself: bool) -> Page {
    let stage = facts.sync.as_ref().map(|sync| sync.stage);
    // Another try only helps where nobody has to do anything first.
    let (text, helps) = match stage {
        Some(SyncStage::Failed(SyncFailure::MayNotChange)) if late.has_come => {
            (tr!("connect.already.late.read_only"), Act::Settings)
        }
        Some(SyncStage::Failed(SyncFailure::MayNotChange)) => {
            (tr!("connect.again.worked.may_not_change"), Act::Settings)
        }
        Some(SyncStage::Failed(SyncFailure::NoRoom)) if late.has_come => {
            (tr!("connect.already.late.no_room"), Act::Settings)
        }
        Some(SyncStage::Failed(SyncFailure::NoRoom)) => {
            (tr!("connect.again.worked.no_room"), Act::Settings)
        }
        Some(SyncStage::Failed(SyncFailure::FileGone)) => {
            (tr!("connect.again.worked.file_gone"), Act::Settings)
        }
        Some(SyncStage::Failed(SyncFailure::NoAccess)) => {
            (tr!("connect.again.worked.no_access"), Act::Settings)
        }
        Some(SyncStage::Failed(SyncFailure::CopyUnreadable)) => {
            (tr!("connect.again.worked.copy_unreadable"), Act::Settings)
        }
        Some(SyncStage::Failed(SyncFailure::CannotMerge)) => {
            (tr!("connect.again.worked.cannot_merge"), Act::Settings)
        }
        Some(SyncStage::Question(SyncQuestion::OtherPassword)) => {
            (tr!("connect.again.worked.other_password"), Act::Settings)
        }
        Some(SyncStage::Question(_) | SyncStage::Conflict) => {
            (tr!("connect.again.worked.main_window"), Act::MainWindow)
        }
        // Another try would come too early.
        Some(SyncStage::Failed(SyncFailure::Paused)) => {
            let paused = tr!("vault_settings.sync.paused", place = late.place);
            let then = format!("{paused} {}", after_a_pause(by_itself));
            (tr!("connect.late.text", then = then), Act::Done)
        }
        _ => {
            let then = after_a_pause(by_itself);
            (tr!("connect.late.text", then = then), Act::TryAgain)
        }
    };
    let here = Fact::new(tr!("connect.here"), tr!("connect.late.here"));
    let page = Page::new(late.stage, tr!("connect.late.title"))
        .lead(text)
        .block(Block::Facts(vec![here, late.file]))
        .wrong();
    // A locked vault does not sync.
    let page = match helps {
        _ if !facts.is_open => return page.main(Act::Done, tr!("connect.done.close")),
        Act::Done => return page.main(helps, tr!("connect.done.close")),
        Act::Settings => page.main(helps, tr!("connect.again.settings")),
        Act::MainWindow => page.main(helps, tr!("connect.again.main_window")),
        _ => try_again(page),
    };
    page.other(Act::Done, tr!("connect.late.later"))
}
