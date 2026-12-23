//! What the keys may do.

use gpui::SharedString;

use crate::tr;

/// Why a key does not act on the selected entry yet. It holds for every key
/// that signs in, copies, shows a secret or removes the entry. A click is
/// not held: it is on the thing it means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    /// A search put a production system first and nobody chose it.
    Production,
    /// The entry that was selected is gone, and this is the one next to it.
    /// The hand that was about to press meant the other one.
    Neighbor,
}

impl Hold {
    pub fn reason(self) -> SharedString {
        match self {
            Self::Production => tr!("main.action.pick_production"),
            Self::Neighbor => tr!("main.action.pick_neighbor"),
        }
    }
}

/// What is open in the window when Esc is pressed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EscState {
    /// A copy waits for the next one-time code.
    pub waiting_for_code: bool,
    /// A menu, a list or a page over the window.
    pub popover: bool,
    /// "Save first?", or the question before a production system.
    pub question: bool,
    pub editing: bool,
    /// Something in the editor differs from the entry.
    pub changed: bool,
    pub searching: bool,
    /// The list has the keyboard.
    pub in_list: bool,
}

/// What one press of Esc does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EscStep {
    StopWaiting,
    ClosePopover,
    /// Takes the harmless answer: go on editing, or do not sign in.
    AnswerNo,
    LeaveEditor,
    /// Asks "Save first?" rather than leaving.
    AskToSave,
    ClearSearch,
    GoToList,
    Nothing,
}

/// One press of Esc takes back one thing, the one opened last first. It never
/// throws a change away: with one in the editor it asks, and a second press
/// answers "keep editing".
pub fn esc(state: EscState) -> EscStep {
    if state.waiting_for_code {
        EscStep::StopWaiting
    } else if state.popover {
        EscStep::ClosePopover
    } else if state.question {
        EscStep::AnswerNo
    } else if state.editing && state.changed {
        EscStep::AskToSave
    } else if state.editing {
        EscStep::LeaveEditor
    } else if state.searching {
        EscStep::ClearSearch
    } else if !state.in_list {
        EscStep::GoToList
    } else {
        EscStep::Nothing
    }
}

/// Where the window says that something was copied. Never in both places.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyShown {
    /// At the field it was copied from.
    AtTheField,
    /// In the head of the list, since another entry is shown by now.
    InTheListHead,
}
