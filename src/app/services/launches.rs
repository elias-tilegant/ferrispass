//! The files that carry a sign-in to SAP GUI, from the moment it was started
//! until the cleanup time from the settings has passed. The main window and
//! the quick access panel both hand theirs over here, so that a lock finds
//! them in one place.

use std::time::Duration;

use gpui::{App, AppContext as _, Global, Task};

use super::settings::SettingsStore;
use crate::launch::{LaunchHandle, sweeper};

/// How old a file is that an earlier run has left. Another instance may be in
/// the middle of a sign-in, and no file is needed for longer than this.
const LEFT_BEHIND: Duration = Duration::from_secs(60);

/// When the second look comes. Whoever starts FerrisPass right after a crash
/// has a file that is too young for the first one.
const SECOND_LOOK: Duration = Duration::from_secs(120);

/// Deletes the files that a crash has left, now and once more a little later.
/// There is a password in them, so this must not wait for the main window:
/// without a vault there is none.
pub(crate) fn install(cx: &mut App) {
    sweeper::sweep_stale(LEFT_BEHIND);
    let later = cx.background_executor().timer(SECOND_LOOK);
    cx.background_spawn(async move {
        later.await;
        sweeper::sweep_stale(LEFT_BEHIND);
    })
    .detach();
}

/// One task for each file, which owns it: the file is deleted when the task
/// ends or is dropped. Each has its own time, so a cleanup time made shorter
/// between two sign-ins doesn't take the first one's file away early. The
/// next sign-in takes finished tasks off the list.
#[derive(Default)]
struct Launches(Vec<Task<()>>);

impl Global for Launches {}

/// Keeps `launch`'s file until the cleanup time has passed.
pub(crate) fn keep(launch: LaunchHandle, cx: &mut App) {
    let settings = SettingsStore::handle(cx).read(cx).get();
    let cleanup = Duration::from_secs(settings.launch_cleanup_secs_clamped().into());
    let wait = cx.background_executor().timer(cleanup);
    let task = cx.spawn(async move |_| {
        wait.await;
        drop(launch);
    });
    let tasks = &mut cx.default_global::<Launches>().0;
    // Dropping a task that still waits would delete its file.
    tasks.retain(|task| !task.is_ready());
    tasks.push(task);
}

/// How many tasks are on the list, finished ones included.
#[cfg(test)]
pub(crate) fn listed(cx: &App) -> usize {
    cx.try_global::<Launches>()
        .map_or(0, |launches| launches.0.len())
}

/// Deletes every launch file now, and with them the folder, which also takes
/// what another instance or an earlier run left there.
pub(crate) fn delete_all(cx: &mut App) {
    cx.default_global::<Launches>().0.clear();
    sweeper::purge_all();
}
