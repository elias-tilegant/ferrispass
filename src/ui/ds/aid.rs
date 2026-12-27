//! What an accessibility aid does with an element: VoiceOver, Voice Control or
//! Switch Control presses it, opens it or sets it one step on.
//!
//! GPUI hands that to the listener of the element. It makes no click and no key
//! press of it, so a window does not see it among its input
//! (`src/ui/windows/input.rs`), and whoever works in FerrisPass this way would
//! find the vault locked in the middle of it. So every such listener is added
//! here and nowhere else, and counts as input to FerrisPass.
//! `only_one_place_listens_to_accessibility_aids` in `tests/architecture.rs`
//! holds that.
//!
//! An element with a click handler and no such listener gets a click from GPUI
//! instead, in its middle, and the window counts that one.

use gpui::{App, StatefulInteractiveElement, Window, accesskit};

use crate::app::services::activity::{self, ActivitySource};

/// The listener for accessibility aids, on every element that can have one.
pub trait AidAction: StatefulInteractiveElement {
    /// Does `act` when an accessibility aid asks for `action`.
    fn on_aid_action(
        self,
        action: accesskit::Action,
        act: impl FnMut(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_a11y_action(action, as_input(act))
    }
}

impl<E: StatefulInteractiveElement> AidAction for E {}

/// `act`, counted as input for the auto-lock.
pub(crate) fn as_input(
    mut act: impl FnMut(&mut Window, &mut App) + 'static,
) -> impl FnMut(Option<&accesskit::ActionData>, &mut Window, &mut App) + 'static {
    move |_, window, cx| {
        activity::touch(ActivitySource::Aid);
        act(window, cx);
    }
}
