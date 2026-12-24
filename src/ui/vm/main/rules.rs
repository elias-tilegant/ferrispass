//! What Esc does, and where a copy is said.

/// What is open in the window when Esc is pressed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EscState {
    /// A copy waits for the next one-time code.
    pub waiting_for_code: bool,
    /// The menu or the question that is open was opened after that.
    pub opened_since: bool,
    /// A menu, a list or a page over the window.
    pub popover: bool,
    /// A folder gets its name.
    pub naming: bool,
    /// "Save first?", or the question before a production system.
    pub question: bool,
    pub editing: bool,
    /// Something in the editor differs from the entry.
    pub changed: bool,
    /// The earlier versions of the entry are in the place of its page, and
    /// the keyboard is not in the search.
    pub versions: bool,
    pub searching: bool,
    /// The list has the keyboard.
    pub in_list: bool,
}

/// What one press of Esc does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EscStep {
    StopWaiting,
    ClosePopover,
    /// The folder keeps the name it has, or is not made.
    DropName,
    /// Takes the harmless answer: go on editing, or do not sign in.
    AnswerNo,
    LeaveEditor,
    /// Asks "Save first?" rather than leaving.
    AskToSave,
    /// From a version to the list of them, or from there to the entry.
    LeaveVersions,
    ClearSearch,
    GoToList,
    Nothing,
}

/// One press of Esc takes back one thing, the one opened last first. It never
/// throws a change away: with one in the editor it asks, and a second press
/// answers "keep editing".
pub fn esc(state: EscState) -> EscStep {
    if state.waiting_for_code && !state.opened_since {
        EscStep::StopWaiting
    } else if state.popover {
        EscStep::ClosePopover
    } else if state.naming {
        EscStep::DropName
    } else if state.question {
        EscStep::AnswerNo
    } else if state.waiting_for_code {
        EscStep::StopWaiting
    } else if state.editing && state.changed {
        EscStep::AskToSave
    } else if state.editing {
        EscStep::LeaveEditor
    } else if state.versions {
        EscStep::LeaveVersions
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
