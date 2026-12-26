//! The pages for a first sync that has not worked, or that waits for a sign-in. The tie
//! holds, for a new copy as for a file that was there before, so both say the same and
//! offer the same.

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
        // Until then nothing syncs, neither by itself nor with another try.
        Some(SyncStage::SignInNeeded) => return not_signed_in(late),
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
        // Another program has written the file on this Mac. Another try would only find
        // that again.
        Some(SyncStage::Waiting) => {
            let then = tr!("save.sync_waits");
            (tr!("connect.again.worked.waiting", then = then), Act::Done)
        }
        // The next one can run already. The page turns once that has worked.
        Some(
            SyncStage::Failed(SyncFailure::Offline | SyncFailure::Other)
            | SyncStage::Connecting
            | SyncStage::Running
            | SyncStage::Ready
            | SyncStage::UpToDate,
        )
        | None => {
            let then = after_a_pause(by_itself);
            (tr!("connect.late.text", then = then), Act::TryAgain)
        }
    };
    // Another program can have written the file on this Mac. A save of ours waits for an
    // answer then, and nobody can say that the file has it.
    let can_wait = matches!(stage, Some(SyncStage::Waiting | SyncStage::Conflict));
    let here = Fact::new(tr!("connect.here"), tr!("connect.late.here"));
    let here = (!can_wait).then_some(here);
    let page = Page::new(late.stage, tr!("connect.late.title"))
        .lead(text)
        .block(Block::Facts(here.into_iter().chain([late.file]).collect()))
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

/// Microsoft wants somebody to sign in once more before the first sync.
pub(super) fn not_signed_in(late: Late) -> Page {
    let then = tr!("connect.not_signed_in.then");
    Page::new(late.stage, tr!("connect.not_signed_in.title"))
        .lead(tr!("connect.late.text", then = then))
        .block(Block::Facts(vec![late.file]))
        .main(Act::SignInForIt, tr!("join.blocked.sign_in_again"))
        .other(Act::Done, tr!("connect.late.later"))
        .wrong()
}
