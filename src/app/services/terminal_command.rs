//! The command `ferrispass-cli` for Terminal: whether it is installed, and
//! installing and removing it.
//!
//! `crate::cli_install` does the work and keeps it safe: it touches nothing
//! that is not its own link, and checks that once more with the rights of an
//! administrator. This service runs it off the main thread, because macOS asks
//! for a password meanwhile, and says how it went:
//!
//! 1. One request at a time. A second one while macOS still asks does nothing.
//! 2. Whatever a request reports, the state is read again afterwards.
//! 3. Whoever cancels in the dialog of macOS knows it and reads nothing.
//! 4. Installing comes from the app menu and has no place of its own, so its
//!    outcome is a notice in the main window. Removing comes from a row in the
//!    settings, which shows [`CommandService::failed`].

use std::path::PathBuf;

use gpui::{App, AppContext as _, Context, Entity, Global, SharedString};

use crate::app::actions;
use crate::cli_install::{InstallError, InstallStatus};
use crate::tr;

#[cfg(not(test))]
use crate::cli_install as system;
#[cfg(test)]
use fake as system;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalCommand {
    /// This copy of FerrisPass does not have it, as in a build folder.
    Unavailable,
    NotInstalled,
    Installed,
    /// Something that is not ours is in its place and stays there.
    Taken(PathBuf),
}

/// What did not work, last time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    Taken(PathBuf),
    NotInstalled,
    NotRemoved,
}

pub struct CommandService {
    now: TerminalCommand,
    busy: bool,
    failed: Option<Failure>,
}

struct Shared(Entity<CommandService>);

impl Global for Shared {}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Request {
    Install,
    Remove,
}

impl CommandService {
    /// The one service, which looks at the disk on first use. It notifies when
    /// anything in it changes.
    pub fn handle(cx: &mut App) -> Entity<Self> {
        if let Some(shared) = cx.try_global::<Shared>() {
            return shared.0.clone();
        }
        let service = cx.new(|_| Self {
            now: look(),
            busy: false,
            failed: None,
        });
        cx.set_global(Shared(service.clone()));
        service
    }

    pub fn now(&self) -> &TerminalCommand {
        &self.now
    }

    /// macOS is asking for the password.
    pub fn is_busy(&self) -> bool {
        self.busy
    }

    pub fn failed(&self) -> Option<&Failure> {
        self.failed.as_ref()
    }

    /// Whether the app menu offers to install it. Where something else is in
    /// the way it does, since the answer says so.
    pub fn is_on_offer(&self) -> bool {
        matches!(
            self.now,
            TerminalCommand::NotInstalled | TerminalCommand::Taken(_)
        )
    }

    fn heard(&mut self, now: TerminalCommand, cx: &mut Context<Self>) {
        if self.now != now {
            self.now = now;
            self.failed = None;
            cx.notify();
        }
    }

    fn done(
        &mut self,
        request: Request,
        result: Result<PathBuf, InstallError>,
        cx: &mut Context<Self>,
    ) {
        self.busy = false;
        self.now = look();
        let cancelled = result.as_ref().is_err_and(InstallError::is_cancelled);
        let wanted = match request {
            Request::Install => self.now == TerminalCommand::Installed,
            Request::Remove => self.now != TerminalCommand::Installed,
        };
        self.failed = match (&self.now, request) {
            _ if wanted || cancelled => None,
            (TerminalCommand::Taken(path), _) => Some(Failure::Taken(path.clone())),
            (_, Request::Install) => Some(Failure::NotInstalled),
            (_, Request::Remove) => Some(Failure::NotRemoved),
        };
        cx.notify();
        if request == Request::Install && !cancelled {
            let text = notice(self.failed.as_ref());
            // The handler of a menu item can still hold the main window.
            cx.defer(move |cx| actions::notify_main_window(None, text, cx));
        }
    }
}

fn look() -> TerminalCommand {
    match system::status() {
        InstallStatus::Available { .. } => TerminalCommand::NotInstalled,
        InstallStatus::Installed { .. } => TerminalCommand::Installed,
        InstallStatus::Conflict { target, .. } => TerminalCommand::Taken(target),
        InstallStatus::Unavailable(_) => TerminalCommand::Unavailable,
    }
}

fn notice(failed: Option<&Failure>) -> SharedString {
    match failed {
        None => tr!("app_settings.terminal.installed"),
        Some(Failure::Taken(path)) => {
            tr!("app_settings.terminal.taken", path = path.display())
        }
        Some(_) => tr!("app_settings.terminal.not_installed"),
    }
}

/// Looks at the disk again: the link may have come or gone in Terminal.
pub fn look_again(cx: &mut App) {
    CommandService::handle(cx).update(cx, |service, cx| {
        if !service.busy {
            service.heard(look(), cx);
        }
    });
}

/// "Install Command ferrispass-cli …" in the app menu. macOS asks for the
/// password of an administrator.
pub fn install(cx: &mut App) {
    start(Request::Install, cx);
}

/// "Remove …" in the settings. macOS asks here as well.
pub fn remove(cx: &mut App) {
    start(Request::Remove, cx);
}

fn start(request: Request, cx: &mut App) {
    CommandService::handle(cx).update(cx, |service, cx| {
        if service.busy {
            return;
        }
        service.busy = true;
        service.failed = None;
        cx.notify();
        let work = cx.background_spawn(async move {
            match request {
                Request::Install => system::install(),
                Request::Remove => system::uninstall(),
            }
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |service, cx| service.done(request, result, cx));
        })
        .detach();
    });
}

/// The disk and the dialog of macOS in a test, for each thread its own. GPUI's
/// test executor runs background work on the thread of the test.
#[cfg(test)]
pub(crate) mod fake {
    use std::cell::{Cell, RefCell};
    use std::path::PathBuf;

    use super::{InstallError, InstallStatus};

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(crate) enum Disk {
        /// The test build has no command next to it.
        #[default]
        Unavailable,
        Free,
        Ours,
        SomethingElse,
    }

    thread_local! {
        static DISK: Cell<Disk> = const { Cell::new(Disk::Unavailable) };
        static ANSWER: RefCell<Option<&'static str>> = const { RefCell::new(None) };
        static ASKED: Cell<usize> = const { Cell::new(0) };
    }

    pub(crate) const TARGET: &str = "/usr/local/bin/ferrispass-cli";

    pub(crate) fn reset(disk: Disk) {
        DISK.set(disk);
        ANSWER.set(None);
        ASKED.set(0);
    }

    pub(crate) fn put(disk: Disk) {
        DISK.set(disk);
    }

    /// The next request ends with this error of `osascript`.
    pub(crate) fn fail_with(detail: &'static str) {
        ANSWER.set(Some(detail));
    }

    /// How often macOS asked for a password.
    pub(crate) fn asked() -> usize {
        ASKED.get()
    }

    pub(super) fn status() -> InstallStatus {
        let target = PathBuf::from(TARGET);
        match DISK.get() {
            Disk::Unavailable => InstallStatus::Unavailable("not in an app".into()),
            Disk::Free => InstallStatus::Available { target },
            Disk::Ours => InstallStatus::Installed {
                source: PathBuf::from("/Applications/FerrisPass.app"),
                target,
            },
            Disk::SomethingElse => InstallStatus::Conflict {
                target,
                detail: "taken".into(),
            },
        }
    }

    pub(super) fn install() -> Result<PathBuf, InstallError> {
        request(Disk::Free, Disk::Ours)
    }

    pub(super) fn uninstall() -> Result<PathBuf, InstallError> {
        request(Disk::Ours, Disk::Free)
    }

    fn request(from: Disk, to: Disk) -> Result<PathBuf, InstallError> {
        if DISK.get() == Disk::SomethingElse {
            return Err(InstallError::Conflict("taken".into()));
        }
        assert_eq!(DISK.get(), from);
        ASKED.set(ASKED.get() + 1);
        if let Some(detail) = ANSWER.take() {
            return Err(InstallError::Authorization(detail.into()));
        }
        DISK.set(to);
        Ok(PathBuf::from(TARGET))
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::fake::Disk;
    use super::*;

    const CANCELLED: &str = "0:94: execution error: Der Benutzer hat abgebrochen. (-128)";

    fn says(cx: &mut TestAppContext) -> (TerminalCommand, bool, Option<Failure>) {
        let service = cx.update(CommandService::handle);
        service.read_with(cx, |service, _| {
            (
                service.now().clone(),
                service.is_busy(),
                service.failed().cloned(),
            )
        })
    }

    #[gpui::test]
    fn it_is_installed_once_and_removed_again(cx: &mut TestAppContext) {
        fake::reset(Disk::Free);
        cx.update(install);
        assert_eq!(says(cx), (TerminalCommand::NotInstalled, true, None));
        cx.update(install);
        cx.update(remove);
        cx.run_until_parked();
        assert_eq!(says(cx), (TerminalCommand::Installed, false, None));
        assert_eq!(fake::asked(), 1, "a second dialog came up");

        cx.update(remove);
        cx.run_until_parked();
        assert_eq!(says(cx), (TerminalCommand::NotInstalled, false, None));
    }

    #[gpui::test]
    fn cancelling_is_no_failure_and_a_failure_names_what_failed(cx: &mut TestAppContext) {
        fake::reset(Disk::Free);
        fake::fail_with(CANCELLED);
        cx.update(install);
        cx.run_until_parked();
        assert_eq!(says(cx), (TerminalCommand::NotInstalled, false, None));

        fake::fail_with("ln: Read-only file system");
        cx.update(install);
        cx.run_until_parked();
        assert_eq!(says(cx).2, Some(Failure::NotInstalled));

        fake::put(Disk::Ours);
        cx.update(look_again);
        assert_eq!(says(cx), (TerminalCommand::Installed, false, None));
        fake::fail_with("rm: Operation not permitted");
        cx.update(remove);
        cx.run_until_parked();
        assert_eq!(
            says(cx),
            (TerminalCommand::Installed, false, Some(Failure::NotRemoved))
        );
    }

    #[gpui::test]
    fn something_else_in_its_place_stays_and_is_named(cx: &mut TestAppContext) {
        fake::reset(Disk::SomethingElse);
        cx.update(install);
        cx.run_until_parked();
        let taken = PathBuf::from(fake::TARGET);
        assert_eq!(
            says(cx),
            (
                TerminalCommand::Taken(taken.clone()),
                false,
                Some(Failure::Taken(taken.clone()))
            )
        );
        assert_eq!(fake::asked(), 0);
        assert!(notice(Some(&Failure::Taken(taken))).contains(fake::TARGET));
    }
}
