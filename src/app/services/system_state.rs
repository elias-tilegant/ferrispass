//! What macOS keeps about FerrisPass and the settings show: whether FerrisPass
//! opens at login.
//!
//! The rules:
//!
//! 1. macOS is asked, nothing is written down here. People change the same
//!    things in System Settings, so the answer from before is only good until
//!    FerrisPass is in front again ([`look_again`]).
//! 2. A switch shows what macOS says after the request, not what was asked
//!    for. If the two differ, [`SystemState::login_refused`] says which one
//!    was wanted, until the next request or until macOS says it after all.
//! 3. Nothing is asked for but on a click. Reading asks nobody.

use gpui::{App, AppContext as _, Context, Entity, Global};

use crate::platform::login_item::{self, LoginItem};

pub struct SystemState {
    login_item: LoginItem,
    login_refused: Option<bool>,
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

    fn heard(&mut self, now: LoginItem, cx: &mut Context<Self>) {
        let refused = self
            .login_refused
            .filter(|wanted| *wanted != is_registered(now));
        if (self.login_item, self.login_refused) != (now, refused) {
            self.login_item = now;
            self.login_refused = refused;
            cx.notify();
        }
    }
}

/// One that waits for an approval is registered: switching it off takes it
/// back, and macOS lists it under the login items.
fn is_registered(item: LoginItem) -> bool {
    matches!(item, LoginItem::On | LoginItem::NeedsApproval)
}

/// Asks macOS again, for a page that opens and a window that comes back to
/// the front: the person may come from System Settings.
pub fn look_again(cx: &mut App) {
    SystemState::handle(cx).update(cx, |state, cx| state.heard(login_item::status(), cx));
}

/// The switch "Open at login".
pub fn set_login_item(on: bool, cx: &mut App) {
    SystemState::handle(cx).update(cx, |state, cx| {
        let now = login_item::set(on);
        state.login_refused = Some(on);
        state.heard(now, cx);
    });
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
}
