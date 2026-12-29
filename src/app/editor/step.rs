//! After a new password was made: it is new only here, and has to be changed
//! where somebody signs in with it, too.
//!
//! There is one order that locks nobody out: copy the new one, change it there,
//! and save it here last. Until then the vault has the one that counts there. So
//! the editor says it before saving, and the entry asks afterwards. Only for a
//! password FerrisPass made in place of another one: one that somebody typed or
//! pasted may already be the one that counts there.
//!
//! A new entry has no other password, but there may be an account on its
//! website that has one. So the editor asks, and nothing is left to be done
//! after saving.

use super::layout::{host_as_typed, server_name, system_name};
use super::{EditKind, EditSession};
use crate::app::registry::UrlKind;
use crate::domain::can_be_read;
use crate::keepass::EntryDraft;
use crate::tr;

#[cfg(test)]
mod tests;

/// What to say under a new password about the place it is for.
#[derive(Clone, PartialEq, Eq)]
pub enum AfterRoll {
    /// The old one stays in the vault.
    Kept {
        where_it_stays: String,
        /// The same where there is little room.
        short: String,
        /// What is still to be done elsewhere.
        next: String,
    },
    /// The vault keeps no earlier versions. This has a consequence, so it is
    /// said instead of everything else.
    Lost(String),
    /// The entry had no password until now, and there may be an account on its
    /// website already.
    New(String),
}

/// A new password that was saved and is not marked as changed elsewhere.
#[derive(Clone, PartialEq, Eq)]
pub struct OpenStep {
    /// Whether it is changed there too, in one or two sentences.
    pub text: String,
    /// What signing in to an SAP system needs first. `None` for every other
    /// entry.
    pub signing_in: Option<String>,
    /// Whether there is a button that copies the previous password.
    pub has_previous: bool,
}

/// The sentences name the server or the entry, so they are not printed.
impl std::fmt::Debug for AfterRoll {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Kept { .. } => "Kept",
            Self::Lost(_) => "Lost",
            Self::New(_) => "New",
        })
    }
}

impl std::fmt::Debug for OpenStep {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("OpenStep")
            .field("is_a_system", &self.signing_in.is_some())
            .field("has_previous", &self.has_previous)
            .finish_non_exhaustive()
    }
}

impl EditSession {
    /// Whether the password in the form was made here and replaces another one
    /// that the file has. That of a copy replaces none: the other entry keeps
    /// its own.
    pub(in crate::app) fn replaces_password(&self) -> bool {
        let in_file = &self.fields_in_file().password;
        let is_another = self.fields().password != *in_file;
        self.rolled().is_some() && !self.is_new() && !in_file.is_empty() && is_another
    }

    /// The address in the form, if that is where the new password has to be changed
    /// and it opens as a website. Then the form says "on the website".
    pub fn website(&self) -> Option<&str> {
        let is_there = matches!(Elsewhere::of(&self.to_save()), Elsewhere::Website);
        is_there.then_some(self.fields().url.as_str())
    }

    /// What to say under the password after a roll, below how strong it is.
    /// `keeps_versions` is [`crate::app::AppState::keeps_earlier_versions`].
    /// `None` if there is nothing to change anywhere else.
    pub fn after_roll(&self, keeps_versions: bool) -> Option<AfterRoll> {
        let had_none = self.is_new() || self.fields_in_file().password.is_empty();
        let is_first = had_none && self.rolled().is_some();
        if !is_first && !self.replaces_password() {
            return None;
        }
        // As it is told once this is saved, see [`open_step`].
        let elsewhere = Elsewhere::of(&self.to_save());
        if is_first {
            let on_a_website = matches!(elsewhere, Elsewhere::Website);
            return on_a_website.then(|| AfterRoll::New(tr!("editor.step.new").to_string()));
        }
        if !keeps_versions {
            let text = tr!("editor.step.lost", place = elsewhere.place());
            return Some(AfterRoll::Lost(text.to_string()));
        }
        Some(AfterRoll::Kept {
            where_it_stays: tr!("editor.step.kept").to_string(),
            short: tr!("editor.step.kept_short").to_string(),
            next: tr!("editor.step.before", place = elsewhere.place()).to_string(),
        })
    }
}

/// What the entry says once the new password is saved.
pub(in crate::app) fn open_step(entry: &EntryDraft, has_previous: bool) -> OpenStep {
    let elsewhere = Elsewhere::of(entry);
    match &elsewhere {
        Elsewhere::System(name) => OpenStep {
            text: match name {
                Some(name) => tr!("editor.step.after_system", system = name),
                None => tr!("editor.step.after_system_unnamed"),
            }
            .to_string(),
            signing_in: Some(tr!("editor.step.signing_in").to_string()),
            has_previous,
        },
        _ => OpenStep {
            text: match &elsewhere {
                Elsewhere::Unknown => tr!("editor.step.after_unknown"),
                _ => tr!("editor.step.after", place = elsewhere.place()),
            }
            .to_string(),
            signing_in: None,
            has_previous,
        },
    }
}

/// Where the password has to be changed as well.
enum Elsewhere {
    Website,
    /// The network has its password there.
    Router,
    /// A server or a portal, by its name.
    Host(String),
    /// An SAP system, by its name if it has one.
    System(Option<String>),
    Unknown,
}

impl Elsewhere {
    fn of(entry: &EntryDraft) -> Self {
        let host = match EditKind::of(entry) {
            EditKind::Sap => {
                let title = Some(entry.title.trim()).filter(|title| can_be_read(title));
                let name = system_name(entry).or_else(|| title.map(str::to_string));
                return Self::System(name);
            }
            EditKind::Server => server_name(&entry.url),
            EditKind::Remote => host_as_typed(&entry.url).map(str::to_string),
            EditKind::Wifi => return Self::Router,
            EditKind::Login | EditKind::Note | EditKind::Card => {
                let is_website = UrlKind::of(&entry.url) == UrlKind::Web;
                return if is_website {
                    Self::Website
                } else {
                    Self::Unknown
                };
            }
        };
        host.map_or(Self::Unknown, Self::Host)
    }

    fn place(&self) -> String {
        match self {
            Self::Website => tr!("editor.step.place.website"),
            Self::Router => tr!("editor.step.place.router"),
            Self::Host(name) => tr!("editor.step.place.host", name = name),
            Self::System(Some(name)) => tr!("editor.step.place.system", name = name),
            Self::System(None) => tr!("editor.step.place.system_unnamed"),
            Self::Unknown => tr!("editor.step.place.unknown"),
        }
        .to_string()
    }
}
