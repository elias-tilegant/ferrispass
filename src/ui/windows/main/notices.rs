//! What came by itself and that somebody has to know, on a slip of paper under
//! the sheet and at the foot of the lock screen. The state keeps the notices;
//! this is how one of them is shown, and what its buttons do.
//!
//! It never takes the keyboard. Escape closes it only while the keyboard is on
//! it, and in both places Escape means something else otherwise.

use std::path::Path;

use gpui::{
    App, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, Styled as _, Window, div, px,
};

use super::MainView;
use crate::app::actions::{CancelUnlock, MainEscape, notify_main_window};
use crate::app::{About, AppState};
use crate::platform::finder;
use crate::tr;
use crate::ui::ds::ActiveTokens as _;
use crate::ui::ds::components::main_window::{
    GROUND_MARGIN, LiesOn, QuietVerb, Slip, Tool, sidebar_width,
};
use crate::ui::ds::icons::FpIcon;
use crate::ui::vm::settings::vault::not_removed;

/// The slip of the main window, on whichever of its screens.
pub(crate) struct Notices {
    state: Entity<AppState>,
    /// Tells whether the keyboard is on it. It is never given to it.
    focus: FocusHandle,
    /// The number of the notice that is shown, and the screen it came on.
    came: Option<(u64, LiesOn)>,
}

/// The slip as it lies there, with its margins.
pub(crate) struct Laid {
    slip: gpui::AnyElement,
    height: Pixels,
}

impl Laid {
    /// How much of the window it takes, with the margin under it.
    pub(crate) fn height(&self) -> Pixels {
        self.height
    }

    pub(crate) fn into_element(self) -> gpui::AnyElement {
        self.slip
    }
}

impl Notices {
    pub(crate) fn new(state: Entity<AppState>, cx: &mut Context<Self>) -> Self {
        Self {
            state,
            focus: cx.focus_handle(),
            came: None,
        }
    }

    /// After every change of the state, while the window shows `on`. Whether
    /// the keyboard was on a slip that is gone now, and needs another place.
    pub(crate) fn follow(&mut self, on: LiesOn, window: &Window, cx: &mut Context<Self>) -> bool {
        let number = self
            .state
            .read(cx)
            .notice()
            .map(|(notice, _)| notice.number);
        if self.came.map(|(number, _)| number) != number {
            self.came = number.map(|number| (number, on));
        }
        number.is_none() && self.has_the_keyboard(window, cx)
    }

    pub(crate) fn has_the_keyboard(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx)
    }

    /// The slip in a room that is `wide`, or nothing if there is nothing to
    /// say.
    pub(crate) fn laid(
        this: &Entity<Self>,
        on: LiesOn,
        wide: Pixels,
        window: &Window,
        cx: &App,
    ) -> Option<Laid> {
        let notices = this.read(cx);
        let (notice, waiting) = notices.state.read(cx).notice()?;
        let number = notice.number;
        let closes = notices.state.clone();
        let close = move |cx: &mut App| {
            closes.update(cx, |state, cx| state.close_notice(number, cx));
        };
        let cross = close.clone();
        let tool = Tool::new("notice-close", FpIcon::Close, tr!("notice.close"))
            .on_click(move |_, _, cx| cross(cx));
        let slip = Slip::new("notice", on, tr!("notice.name"), notice.text.clone(), tool)
            .read_out(notices.came == Some((number, on)))
            .verb(verb(&notices.state, &notice.about))
            .count((waiting > 1).then(|| tr!("notice.count", count = waiting)))
            .track_focus(&notices.focus);
        let height = slip.height(wide, window) + px(GROUND_MARGIN);
        let escape = close.clone();
        let slip = div()
            .w_full()
            .on_action(move |_: &MainEscape, _, cx| escape(cx))
            .on_action(move |_: &CancelUnlock, _, cx| close(cx))
            .child(slip)
            .into_any_element();
        Some(Laid { slip, height })
    }
}

/// The one thing to do about it, if there is one.
fn verb(state: &Entity<AppState>, about: &About) -> Option<QuietVerb> {
    let state = state.clone();
    match about {
        About::Nothing | About::Waits(_) | About::Lock | About::Settings => None,
        About::File(file)
        | About::StillListed {
            file: Some(file), ..
        } => {
            let file = file.clone();
            let shows = QuietVerb::new("notice-show", tr!("vault_settings.file.show"));
            Some(shows.on_click(move |_, window, cx| show(&state, &file, window, cx)))
        }
        About::StillListed { vault, file: None } => {
            let vault = vault.clone();
            let again = QuietVerb::new("notice-again", tr!("vault_settings.remove.again"));
            Some(again.on_click(move |_, _, cx| remove_again(&state, &vault, cx)))
        }
    }
}

/// Without the file there is nothing to say any more. If its whole folder is
/// not there, such as one on a stick, that is said where answers stand.
fn show(state: &Entity<AppState>, file: &Path, window: &mut Window, cx: &mut App) {
    if finder::can_show(file) {
        return finder::show(file, cx);
    }
    let is_settled = state.update(cx, |state, cx| state.look_after_notices(cx));
    if !is_settled {
        notify_main_window(Some(window), tr!("start.existing.not_reached"), cx);
    }
}

/// The same as in the settings of the vault, where somebody has said yes to it
/// already. If it does not even begin, the slip says why.
fn remove_again(state: &Entity<AppState>, vault: &Path, cx: &mut App) {
    state.update(cx, |state, cx| {
        let Err(why) = state.remove_vault(vault, cx) else {
            return;
        };
        let name = state.name_in_the_list(vault);
        let not_now = tr!("vault_settings.remove.not_now", vault = name);
        let (vault, file) = (vault.to_path_buf(), None);
        let says = format!("{not_now} {}", not_removed(why));
        state.leave_notice(says, About::StillListed { vault, file });
        cx.notify();
    });
}

impl MainView {
    /// The slip under the sheet, as wide as the sheet.
    pub(super) fn slip(&self, window: &Window, cx: &App) -> Option<Laid> {
        let window_width = window.viewport_size().width;
        let before = match self.has_sidebar() {
            true => sidebar_width(window_width, px(cx.ds().text_size)),
            false => px(GROUND_MARGIN),
        };
        let wide = window_width - before - px(GROUND_MARGIN);
        Notices::laid(&self.host.notices, LiesOn::Ground, wide, window, cx)
    }
}

#[cfg(test)]
mod tests;
