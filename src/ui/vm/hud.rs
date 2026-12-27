//! What became of typing into another app, or what is left to do in it, in the
//! words of the small display that floats over that app.
//!
//! 1. Somebody may be sharing the screen. [`Said`] has no room for the name of
//!    an entry, a user name, a value or the title of a window. The one thing
//!    it takes from outside is an [`AppName`], and only [`Said::of`] makes one,
//!    from the app that came to the front.
//! 2. Every way typing can end has its words. The two matches here name each
//!    one, so a new one does not compile until it has some. A run that was
//!    called off, as by a lock, ends without a word.
//! 3. A failure offers what helps, if there is something: quick access, which
//!    also unlocks, or the settings. Where neither helps there is only "OK".

use gpui::SharedString;

use crate::autotype::{ForegroundInfo, Outcome};
use crate::{tp, tr};

/// How much of the name of an app is shown. Apps name themselves.
const NAME_CHARS: usize = 32;

/// What the display says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    /// Typing begins in so many seconds.
    Starts(u64),
    Typed,
    /// SAP GUI comes to the front and asks for a password it could not be
    /// handed. That is on the clipboard.
    PasswordToPaste,
    /// Nothing was typed, or not all of it.
    Not(Why),
}

/// Why nothing was typed, or not all of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// macOS has not given the permission.
    NotAllowed,
    NoWindow,
    OwnWindow,
    QuickAccessIsOpen,
    Locked,
    /// There is no vault and no main window yet.
    NotSetUp,
    NoneFits,
    NoTitle,
    InABrowser,
    NotUsedInABrowser,
    SeveralFit,
    EntryGone,
    NoPassword,
    TurnedOff,
    OrderNotUnderstood,
    Failed,
    /// Another app came to the front, or another window FerrisPass knows no
    /// app of.
    Stopped(Option<AppName>),
}

/// The name of an app: one line, and not a page of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppName(SharedString);

impl AppName {
    fn of(name: &str) -> Option<Self> {
        let letters = |c: char| c.is_whitespace() || c.is_control();
        let words = name.split(letters).filter(|word| !word.is_empty());
        let mut name = String::new();
        for word in words {
            if !name.is_empty() {
                name.push(' ');
            }
            name.push_str(word);
            if let Some((end, _)) = name.char_indices().nth(NAME_CHARS) {
                name.truncate(end);
                name.push('…');
                break;
            }
        }
        (!name.is_empty()).then(|| Self(name.into()))
    }

    /// Two for the design gallery, the second one too long to be shown whole.
    pub fn samples() -> [Self; 2] {
        ["Mail", "Remote Desktop Manager Enterprise Edition"]
            .map(|name| Self::of(name).expect("a name"))
    }
}

/// What a button of a failure does, besides "OK".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Help {
    QuickAccess,
    /// The page of the settings with the permission and the order.
    Settings,
}

impl Help {
    pub fn label(self) -> SharedString {
        match self {
            Self::QuickAccess => tr!("hud.open_quick_access"),
            Self::Settings => tr!("hud.open_settings"),
        }
    }
}

impl Said {
    /// What the display says about the end of a run. `foreground` is asked
    /// whether it is a browser and whether its window has a title, and gives
    /// neither away.
    pub fn of(outcome: &Outcome, foreground: &ForegroundInfo) -> Option<Self> {
        Some(Self::Not(match outcome {
            Outcome::Cancelled => return None,
            Outcome::Typed { entry_title: _ } => return Some(Self::Typed),
            Outcome::NoForeground => Why::NoWindow,
            Outcome::SelfForeground => Why::OwnWindow,
            Outcome::NotTrusted => Why::NotAllowed,
            Outcome::VaultLocked => Why::Locked,
            Outcome::NoMatch if foreground.browser => Why::InABrowser,
            Outcome::NoMatch if foreground.window_title.trim().is_empty() => Why::NoTitle,
            Outcome::NoMatch => Why::NoneFits,
            Outcome::HeldBackInBrowser => Why::NotUsedInABrowser,
            Outcome::SeveralMatches => Why::SeveralFit,
            Outcome::EntryGone => Why::EntryGone,
            Outcome::NoPassword => Why::NoPassword,
            Outcome::AutoTypeDisabled { entry_title: _ } => Why::TurnedOff,
            Outcome::BadSequence(_) => Why::OrderNotUnderstood,
            Outcome::TypingFailed(_) => Why::Failed,
            Outcome::FocusChanged { app_name } => Why::Stopped(AppName::of(app_name)),
        }))
    }

    /// What happened, in one sentence.
    pub fn what(&self) -> SharedString {
        let why = match self {
            Self::Starts(seconds) => return tp!("hud.starts", *seconds as usize),
            Self::Typed => return tr!("hud.typed"),
            Self::PasswordToPaste => return tr!("hud.password_to_paste.what"),
            Self::Not(why) => why,
        };
        match why {
            Why::NotAllowed => tr!("hud.needs_permission.what"),
            Why::NoWindow => tr!("hud.no_window.what"),
            Why::OwnWindow => tr!("hud.own_window.what"),
            Why::QuickAccessIsOpen => tr!("hud.quick_access_is_open.what"),
            Why::Locked => tr!("hud.locked.what"),
            Why::NotSetUp => tr!("hud.not_set_up.what"),
            Why::NoneFits => tr!("hud.none_fits.what"),
            Why::NoTitle => tr!("hud.no_title.what"),
            Why::InABrowser => tr!("hud.in_a_browser.what"),
            Why::NotUsedInABrowser => tr!("hud.not_used_in_a_browser.what"),
            Why::SeveralFit => tr!("hud.several_fit.what"),
            Why::EntryGone => tr!("hud.entry_gone.what"),
            Why::NoPassword => tr!("hud.no_password.what"),
            Why::TurnedOff => tr!("hud.turned_off.what"),
            Why::OrderNotUnderstood => tr!("hud.order_not_understood.what"),
            Why::Failed => tr!("hud.failed.what"),
            Why::Stopped(Some(app)) => tr!("hud.stopped_by", app = app.0),
            Why::Stopped(None) => tr!("hud.stopped"),
        }
    }

    /// What helps, or what to do now. Once all is typed there is nothing.
    pub fn helps(&self) -> Option<SharedString> {
        let why = match self {
            Self::Starts(_) => return Some(tr!("hud.starts_helps")),
            Self::Typed => return None,
            Self::PasswordToPaste => return Some(tr!("hud.password_to_paste.helps")),
            Self::Not(why) => why,
        };
        Some(match why {
            Why::NotAllowed => tr!("hud.needs_permission.helps"),
            Why::NoWindow | Why::OwnWindow => tr!("hud.switch_window"),
            Why::QuickAccessIsOpen => tr!("hud.quick_access_is_open.helps"),
            Why::Locked => tr!("hud.locked.helps"),
            Why::NotSetUp => tr!("hud.not_set_up.helps"),
            Why::NoneFits | Why::NoTitle => tr!("hud.search"),
            Why::InABrowser | Why::NotUsedInABrowser => tr!("hud.check_address"),
            Why::SeveralFit => tr!("hud.several_fit.helps"),
            Why::EntryGone => tr!("hud.entry_gone.helps"),
            Why::NoPassword => tr!("hud.no_password.helps"),
            Why::TurnedOff => tr!("hud.turned_off.helps"),
            Why::OrderNotUnderstood => tr!("hud.order_not_understood.helps"),
            Why::Failed => tr!("hud.failed.helps"),
            Why::Stopped(_) => tr!("hud.stopped_helps"),
        })
    }

    /// Both sentences, as VoiceOver reads them.
    pub fn whole(&self) -> SharedString {
        match self.helps() {
            Some(helps) => format!("{} {helps}", self.what()).into(),
            None => self.what(),
        }
    }

    /// What the button beside "OK" opens.
    pub fn help(&self) -> Option<Help> {
        let Self::Not(why) = self else {
            return None;
        };
        match why {
            Why::NotAllowed | Why::OrderNotUnderstood => Some(Help::Settings),
            // A window has to come to the front or go away. Whoever sits there
            // does that.
            Why::NoWindow | Why::OwnWindow | Why::QuickAccessIsOpen | Why::NotSetUp => None,
            Why::Locked
            | Why::NoneFits
            | Why::NoTitle
            | Why::InABrowser
            | Why::NotUsedInABrowser
            | Why::SeveralFit
            | Why::EntryGone
            | Why::NoPassword
            | Why::TurnedOff
            | Why::Failed
            | Why::Stopped(_) => Some(Help::QuickAccess),
        }
    }

    pub fn is_a_failure(&self) -> bool {
        matches!(self, Self::Not(_))
    }
}

#[cfg(test)]
mod tests;
