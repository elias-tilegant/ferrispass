//! What macOS keeps about FerrisPass and the settings show: whether FerrisPass
//! opens at login, and whether it may type into other apps.
//!
//! The rules:
//!
//! 1. macOS is asked, nothing is written down here. People change the same
//!    things in System Settings, so the answer from before is only good until
//!    FerrisPass is in front again. A page that shows it calls [`follow`].
//! 2. A switch shows what macOS says after the request, not what was asked
//!    for. If the two differ, [`SystemState::login_refused`] says which one
//!    was wanted, until the next request or until macOS says it after all.
//! 3. Nothing is asked for but on a click, or on a key that somebody pressed
//!    for something that needs it. Reading asks nobody, and neither does the
//!    start of FerrisPass.

use gpui::{App, AppContext as _, Context, Entity, Global, Subscription, Window};

#[cfg(not(test))]
use crate::autotype::permissions as accessibility;
use crate::platform::login_item::{self, LoginItem};
#[cfg(test)]
use fake as accessibility;

use super::terminal_command;

pub struct SystemState {
    login_item: LoginItem,
    login_refused: Option<bool>,
    may_type: bool,
}

struct Shared(Entity<SystemState>);

impl Global for Shared {}

impl SystemState {
    /// The one state, read from macOS on first use. It notifies when anything
    /// in it changes.
    pub fn handle(cx: &mut App) -> Entity<Self> {
        if let Some(shared) = cx.try_global::<Shared>() {
            return shared.0.clone();
        }
        let state = cx.new(|_| Self {
            login_item: login_item::status(),
            login_refused: None,
            may_type: accessibility::is_trusted(),
        });
        cx.set_global(Shared(state.clone()));
        state
    }

    /// Whether macOS opens FerrisPass at login.
    pub fn login_item(&self) -> LoginItem {
        self.login_item
    }

    /// What was asked for last, if macOS did not do it: `Some(true)` when
    /// FerrisPass was to open at login and does not.
    pub fn login_refused(&self) -> Option<bool> {
        self.login_refused
    }

    /// Whether FerrisPass is switched on under "Accessibility". Without that,
    /// macOS drops what Auto-Type types.
    pub fn may_type(&self) -> bool {
        self.may_type
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        let (now, wanted) = (login_item::status(), self.login_refused);
        self.heard(now, wanted, accessibility::is_trusted(), cx);
    }

    /// `wanted` is what was asked for last, if macOS had not done it before.
    fn heard(
        &mut self,
        now: LoginItem,
        wanted: Option<bool>,
        may_type: bool,
        cx: &mut Context<Self>,
    ) {
        let refused = wanted.filter(|wanted| *wanted != is_registered(now));
        if (self.login_item, self.login_refused, self.may_type) != (now, refused, may_type) {
            self.login_item = now;
            self.login_refused = refused;
            self.may_type = may_type;
            cx.notify();
        }
    }
}

/// One that waits for an approval is registered: switching it off takes it
/// back, and macOS lists it under the login items.
fn is_registered(item: LoginItem) -> bool {
    matches!(item, LoginItem::On | LoginItem::NeedsApproval)
}

/// Asks macOS again.
pub fn look_again(cx: &mut App) {
    SystemState::handle(cx).update(cx, SystemState::look);
}

/// Asks macOS now, and again whenever `window` comes back to the front, for as
/// long as the subscription lives: the person may come from System Settings.
/// For a page that shows any of this. The command for Terminal is looked at
/// along with it.
pub fn follow(window: &mut Window, cx: &mut App) -> Subscription {
    SystemState::handle(cx).update(cx, |state, cx| {
        state.look(cx);
        terminal_command::look_again(cx);
        cx.observe_window_activation(window, |state, window, cx| {
            if window.is_window_active() {
                state.look(cx);
                terminal_command::look_again(cx);
            }
        })
    })
}

/// The button next to the permission. macOS shows its own dialog, which puts
/// FerrisPass on the list and leads to it. Only for a click or a key.
pub fn ask_for_typing(cx: &mut App) {
    let _ = accessibility::request_trust();
    look_again(cx);
}

/// Whether FerrisPass may type now, for a command that types. Without the
/// permission it does what the button does: whoever wants something typed has
/// to give it, and macOS leads there.
pub fn may_type_or_asks(cx: &mut App) -> bool {
    let may_type = accessibility::is_trusted();
    if !may_type {
        ask_for_typing(cx);
    }
    may_type
}

/// The switch "Open at login".
pub fn set_login_item(on: bool, cx: &mut App) {
    SystemState::handle(cx).update(cx, |state, cx| {
        // Nothing to ask for where macOS has it like that already.
        let mut now = login_item::status();
        if is_registered(now) != on {
            now = login_item::set(on);
        }
        state.heard(now, Some(on), state.may_type, cx);
    });
}

/// The list under "Accessibility" in a test, for each thread its own.
/// FerrisPass is on it, and a test about a Mac where it is not begins with
/// [`fake::reset`].
#[cfg(test)]
pub(crate) mod fake {
    use std::cell::Cell;

    thread_local! {
        static TRUSTED: Cell<bool> = const { Cell::new(true) };
        static ASKED: Cell<usize> = const { Cell::new(0) };
    }

    pub(crate) fn reset() {
        TRUSTED.set(false);
        ASKED.set(0);
    }

    pub(crate) fn trust(trusted: bool) {
        TRUSTED.set(trusted);
    }

    /// How often macOS showed its dialog.
    pub(crate) fn asked() -> usize {
        ASKED.get()
    }

    pub(super) fn is_trusted() -> bool {
        TRUSTED.get()
    }

    pub(super) fn request_trust() -> bool {
        ASKED.set(ASKED.get() + 1);
        TRUSTED.get()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui::TestAppContext;

    use super::*;
    use crate::platform::login_item::fake::{self, Answer};

    fn says(cx: &mut TestAppContext) -> (LoginItem, Option<bool>) {
        let state = cx.update(SystemState::handle);
        state.read_with(cx, |state, _| (state.login_item(), state.login_refused()))
    }

    #[gpui::test]
    fn the_switch_shows_what_macos_says(cx: &mut TestAppContext) {
        fake::reset();
        assert_eq!(says(cx), (LoginItem::Off, None));
        assert!(fake::asked().is_empty(), "looking registered something");

        cx.update(|cx| set_login_item(true, cx));
        assert_eq!(says(cx), (LoginItem::On, None));
        cx.update(|cx| set_login_item(false, cx));
        assert_eq!(says(cx), (LoginItem::Off, None));
        assert_eq!(fake::asked(), [true, false]);
    }

    /// The first start asks for both, whatever holds already.
    #[gpui::test]
    fn what_macos_has_already_is_not_asked_for(cx: &mut TestAppContext) {
        fake::reset();
        assert!(login_item::is_available());
        cx.update(|cx| set_login_item(false, cx));
        assert_eq!(says(cx), (LoginItem::Off, None));
        fake::change(LoginItem::NeedsApproval);
        cx.update(|cx| set_login_item(true, cx));
        assert_eq!(says(cx), (LoginItem::NeedsApproval, None));
        assert!(fake::asked().is_empty());
        cx.update(|cx| set_login_item(false, cx));
        assert_eq!(says(cx), (LoginItem::Off, None));
        assert_eq!(fake::asked(), [false]);
    }

    #[gpui::test]
    fn an_approval_that_is_missing_is_no_refusal(cx: &mut TestAppContext) {
        fake::reset();
        fake::answer(Answer::WantsApproval);
        cx.update(|cx| set_login_item(true, cx));
        assert_eq!(says(cx), (LoginItem::NeedsApproval, None));

        // Allowed in System Settings, and back.
        fake::change(LoginItem::On);
        assert_eq!(says(cx).0, LoginItem::NeedsApproval, "nobody looked yet");
        cx.update(look_again);
        assert_eq!(says(cx), (LoginItem::On, None));
    }

    #[gpui::test]
    fn a_request_macos_does_not_follow_is_said(cx: &mut TestAppContext) {
        fake::reset();
        fake::answer(Answer::Refuses);
        cx.update(|cx| set_login_item(true, cx));
        assert_eq!(says(cx), (LoginItem::Off, Some(true)));
        cx.update(look_again);
        assert_eq!(says(cx), (LoginItem::Off, Some(true)), "it still is so");
        fake::change(LoginItem::On);
        cx.update(look_again);
        assert_eq!(says(cx), (LoginItem::On, None));
        cx.update(|cx| set_login_item(false, cx));
        assert_eq!(says(cx), (LoginItem::On, Some(false)));
        assert_eq!(fake::settings_opened(), 0, "nobody asked for them");
    }

    /// Back from System Settings, without a click in FerrisPass.
    #[gpui::test]
    fn a_window_in_front_again_learns_what_changed(cx: &mut TestAppContext) {
        use crate::app::services::terminal_command::fake as command;
        use crate::app::services::terminal_command::{CommandService, TerminalCommand};

        fake::reset();
        super::fake::reset();
        command::reset(command::Disk::Free);
        let cx = cx.add_empty_window();
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        let state = cx.update(|_, cx| SystemState::handle(cx));
        let service = cx.update(|_, cx| CommandService::handle(cx));
        let following = cx.update(follow);
        assert!(!state.read_with(cx, |state, _| state.may_type()));
        cx.update(|_, cx| ask_for_typing(cx));
        assert_eq!(super::fake::asked(), 1);

        cx.deactivate_window();
        super::fake::trust(true);
        fake::change(LoginItem::On);
        command::put(command::Disk::Ours);
        cx.run_until_parked();
        assert!(!state.read_with(cx, |state, _| state.may_type()));
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        state.read_with(cx, |state, _| {
            assert!(state.may_type());
            assert_eq!(state.login_item(), LoginItem::On);
        });
        service.read_with(cx, |service, _| {
            assert_eq!(*service.now(), TerminalCommand::Installed);
        });
        assert_eq!(super::fake::asked(), 1, "looking asked for the permission");

        drop(following);
        cx.deactivate_window();
        super::fake::trust(false);
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        assert!(state.read_with(cx, |state, _| state.may_type()));
    }

    #[gpui::test]
    fn looking_again_without_news_draws_nothing(cx: &mut TestAppContext) {
        fake::reset();
        let state = cx.update(SystemState::handle);
        let told = Rc::new(Cell::new(0));
        let count = told.clone();
        cx.update(|cx| {
            cx.observe(&state, move |_, _| count.set(count.get() + 1))
                .detach()
        });
        cx.update(look_again);
        assert_eq!(told.get(), 0);
        fake::change(LoginItem::On);
        cx.update(look_again);
        assert_eq!(told.get(), 1);
    }

    /// The switch does not move then, so the sentence below it is all there is
    /// to see.
    #[gpui::test]
    fn a_refusal_draws_the_page_again(cx: &mut TestAppContext) {
        for (is, wanted) in [(LoginItem::Off, true), (LoginItem::On, false)] {
            fake::reset();
            fake::change(is);
            fake::answer(Answer::Refuses);
            let state = cx.update(SystemState::handle);
            cx.update(look_again);
            let told = Rc::new(Cell::new(0));
            let count = told.clone();
            let watching =
                cx.update(|cx| cx.observe(&state, move |_, _| count.set(count.get() + 1)));
            cx.update(|cx| set_login_item(wanted, cx));
            assert_eq!(says(cx), (is, Some(wanted)));
            assert_eq!(told.get(), 1, "nobody heard that macOS refused {wanted}");
            drop(watching);
        }
    }
}
