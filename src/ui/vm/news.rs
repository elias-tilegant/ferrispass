//! The page about a version in words: the one that runs, or one that is there
//! to install. And the line in the sidebar that leads to it.
//!
//! What one person gets to read is decided in `crate::news`. Here it becomes
//! the text on the screen. Both pages have the same shape, so one view draws
//! them.

use std::path::Path;

use gpui::SharedString;

use super::main::UpdateHint;
use super::settings::general::what_went_wrong;
use crate::app::shortcuts::shift_key;
use crate::i18n::fmt;
use crate::news::{self, Act, Brings, Greeting, Head, Offer, Open, Page, ThingId};
use crate::news::{shown, shown_text};
use crate::update::{Trouble, UpdateInfo, UpdateStatus};
use crate::{tp, tr};

/// The page, from its head down.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewsPage {
    pub title: SharedString,
    pub sentence: Option<SharedString>,
    /// Where the copy of the app is that the sentence names.
    pub path: Option<SharedString>,
    pub ferris: Option<Ferris>,
    pub act: Option<(Act, SharedString)>,
    pub loads: Option<Loads>,
    pub notices: Vec<Notice>,
    pub to_do: Option<Row>,
    /// The label, and what works differently. `None` when nothing does.
    pub changed: Option<(SharedString, Vec<Changed>)>,
    pub things: Vec<Thing>,
    pub rows: Vec<Row>,
    pub earlier: Vec<Earlier>,
}

/// What Ferris does in the head. He is there when all is well, and beside an
/// update that did not go through for a harmless reason, see
/// [`Ferris::beside`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ferris {
    /// He sits on the closed chest and holds the key.
    OnTheChest,
    /// He carries the chest over his head.
    CarriesTheChest,
    /// He holds a broom.
    Sweeps,
    /// He looks at a plug that is in no socket.
    TriesThePlug,
}

impl Ferris {
    /// Beside what went wrong with an update. Not where the release that came is
    /// not the one that was signed, or where nobody knows which version is on
    /// the disk: that is no matter for a smile, and neither is a release that
    /// closes a hole.
    fn beside(trouble: &Trouble) -> Option<Self> {
        match trouble {
            Trouble::NotReached => Some(Self::TriesThePlug),
            // The app has to move first.
            Trouble::WrongPlace => Some(Self::CarriesTheChest),
            // It is as it was, and he sweeps up.
            Trouble::NotReplaced => Some(Self::Sweeps),
            Trouble::NotVerified | Trouble::Unresolved { .. } => None,
        }
    }
}

/// A download. `percent` is missing while nobody knows how much there is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loads {
    pub percent: Option<u8>,
    pub words: SharedString,
}

/// A security hole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    /// It is not closed here yet: the sign is another one.
    pub is_open: bool,
    pub title: SharedString,
    pub texts: Vec<SharedString>,
    pub to_do: Option<SharedString>,
}

/// Something that works differently, such as what a shortcut does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changed {
    /// One sign for each key, in the order macOS writes them. Without any the
    /// sentence stands alone.
    pub keys: Vec<SharedString>,
    pub text: SharedString,
    /// The keys by their names and the sentence, for VoiceOver.
    pub says: SharedString,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thing {
    pub id: Option<ThingId>,
    pub name: SharedString,
    pub text: SharedString,
    pub button: Option<Button>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub label: SharedString,
    pub text: SharedString,
    pub open: Option<(Open, Button)>,
}

/// The words on a button, and the whole of it for VoiceOver, which reads it
/// without the row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Button {
    pub words: SharedString,
    pub name: SharedString,
}

/// One of the updates before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Earlier {
    pub version: SharedString,
    pub headline: SharedString,
    pub date: Option<SharedString>,
    /// Without any it does not unfold.
    pub texts: Vec<SharedString>,
}

impl NewsPage {
    /// The page about the version that runs.
    pub fn of(page: Page) -> Self {
        let (sentence, ferris) = match page.head {
            Head::Started => (Some(tr!("news.under.started")), Some(Ferris::OnTheChest)),
            Head::Moved(sentence) => (Some(sentence.into()), Some(Ferris::CarriesTheChest)),
            Head::Swept => (Some(tr!("news.under.swept")), Some(Ferris::Sweeps)),
            Head::Plain(sentence) => (Some(sentence.into()), None),
            Head::SecurityFirst => (Some(tr!("news.under.security")), None),
            Head::Since(version) => {
                let sentence = tr!("news.under.since", version = shown(&version));
                (Some(sentence), None)
            }
            Head::Bare => (None, None),
        };
        let changed: Vec<_> = page.changed.into_iter().map(Changed::of).collect();
        Self {
            sentence,
            ferris,
            notices: page
                .notices
                .into_iter()
                .map(|notice| Notice {
                    is_open: false,
                    title: notice
                        .title
                        .map_or_else(|| tr!("news.hole.closed"), Into::into),
                    texts: notice.text.into_iter().map(Into::into).collect(),
                    to_do: one_text(&notice.to_do),
                })
                .collect(),
            to_do: to_do(&page.to_do),
            changed: (!changed.is_empty()).then(|| (tr!("news.label.changed"), changed)),
            things: page.things.into_iter().map(Thing::of).collect(),
            rows: page.rows.into_iter().map(Row::of).collect(),
            earlier: page.earlier.into_iter().map(Earlier::of).collect(),
            ..Self::empty(tr!("news.title", version = shown(&page.version)))
        }
    }

    /// The page about a version that is not installed. `shown` is the one it
    /// was about until now. `None` when there is none any more. `can_show` says
    /// whether the copy of the app that was kept is still in its place.
    pub fn about_an_update(
        status: &UpdateStatus,
        shown: &UpdateInfo,
        can_show: impl FnOnce(&Path) -> bool,
        brings: impl FnOnce(&UpdateInfo) -> Brings,
    ) -> Option<Self> {
        let (info, offer) = Offer::of(status, shown)?;
        let Brings {
            holes,
            about_the_holes,
            to_do: left,
            rows,
        } = brings(info);
        let notice = (holes > 0).then(|| Notice {
            is_open: true,
            title: tp!("news.hole.closes", holes),
            texts: about_the_holes.into_iter().map(Into::into).collect(),
            to_do: one_text(&left),
        });
        let has_copy = status.kept().is_some_and(can_show);
        let head = Self::head_of(&offer, &shown_text(&info.version), has_copy);
        // What is known of a release that has changed is about the one before it.
        // After a look that failed nobody knows whether there is still one.
        let ferris = match status {
            UpdateStatus::InstallFailed {
                trouble,
                release_changed: false,
                ..
            } => Ferris::beside(trouble),
            _ => None,
        };
        Some(Self {
            ferris: ferris.filter(|_| holes == 0 && left.is_empty()),
            to_do: if notice.is_some() { None } else { to_do(&left) },
            notices: notice.into_iter().collect(),
            rows: rows.into_iter().map(Row::of).collect(),
            ..head
        })
    }

    fn head_of(offer: &Offer, version: &str, has_copy: bool) -> Self {
        let running = shown(&news::running());
        let title = match offer {
            Offer::There | Offer::Asks | Offer::NotSure(_) => {
                tr!("app_settings.updates.found", version = version)
            }
            Offer::Loads(_) => tr!("main.update.loads", version = version),
            Offer::Ready => tr!("app_settings.updates.ready", version = version),
            Offer::Failed(_) => tr!("app_settings.updates.failed", version = version),
        };
        let mut page = Self::empty(title);
        page.sentence = Some(match offer {
            Offer::There => tr!("app_settings.updates.found_about", version = running),
            Offer::Asks => tr!("app_settings.updates.asking"),
            Offer::Loads(_) => tr!("app_settings.updates.loading_about"),
            Offer::Ready => tr!("app_settings.updates.ready_about"),
            Offer::NotSure(trouble) | Offer::Failed(trouble) => what_went_wrong(trouble, has_copy),
        });
        if let Offer::Failed(Trouble::Unresolved { kept }) = offer {
            page.path = Some(kept.display().to_string().into());
        }
        if let Offer::Loads(percent) = offer {
            page.loads = Some(Loads {
                percent: *percent,
                words: match percent {
                    Some(percent) => tr!("app_settings.updates.percent", percent = percent),
                    None => tr!("news.loads"),
                },
            });
        }
        let act = offer.act().filter(|act| *act != Act::ShowCopy || has_copy);
        page.act = act.map(|act| {
            let words = match act {
                Act::Install => tr!("app_settings.updates.install"),
                Act::Restart => tr!("app_settings.updates.restart"),
                Act::Again => tr!("app_settings.updates.again"),
                Act::ShowCopy => tr!("vault_settings.file.show"),
            };
            (act, words)
        });
        page
    }

    fn empty(title: SharedString) -> Self {
        Self {
            title,
            sentence: None,
            path: None,
            ferris: None,
            act: None,
            loads: None,
            notices: Vec::new(),
            to_do: None,
            changed: None,
            things: Vec::new(),
            rows: Vec::new(),
            earlier: Vec::new(),
        }
    }
}

fn one_text(sentences: &[String]) -> Option<SharedString> {
    (!sentences.is_empty()).then(|| sentences.join(" ").into())
}

fn to_do(sentences: &[String]) -> Option<Row> {
    Some(Row {
        label: tr!("news.label.to_do"),
        text: one_text(sentences)?,
        open: None,
    })
}

impl Changed {
    fn of(change: news::Change) -> Self {
        let binding = change.keys.unwrap_or_default();
        let mut parts: Vec<&str> = binding.split('-').collect();
        let last = parts.pop().unwrap_or_default().to_uppercase();
        let shift = shift_key();
        let held = [
            ("ctrl", "⌃", "Control"),
            ("alt", "⌥", "Option"),
            ("shift", "⇧", &*shift),
            ("cmd", "⌘", "Command"),
        ]
        .into_iter()
        .filter(|(held, ..)| parts.contains(held));
        let (signs, names): (Vec<_>, Vec<_>) = held
            .map(|(_, sign, name)| (sign, name))
            .chain((!last.is_empty()).then_some((&*last, &*last)))
            .unzip();
        Self {
            keys: signs
                .iter()
                .map(|sign| SharedString::from(sign.to_string()))
                .collect(),
            says: [&*names.join(" "), &*change.text]
                .join(" ")
                .trim()
                .to_owned()
                .into(),
            text: change.text.into(),
        }
    }
}

impl Thing {
    fn of(thing: news::BigThing) -> Self {
        let button = thing.id.filter(|_| thing.has_button).map(|id| match id {
            ThingId::QuickAccess => Button {
                words: tr!("news.try_it"),
                name: tr!("news.try_quick_access"),
            },
            ThingId::Security => Button {
                words: tr!("news.open"),
                name: tr!("news.open_security"),
            },
        });
        Self {
            id: thing.id,
            name: thing.name.into(),
            text: thing.text.into(),
            button,
        }
    }
}

impl Row {
    fn of(row: news::Line) -> Self {
        let name = |open| match open {
            Open::EmergencySheet => tr!("news.open_emergency_sheet"),
            Open::TextSize => tr!("news.open_text_size"),
        };
        Self {
            label: row.label.into(),
            text: row.text.into(),
            open: row.open.map(|open| {
                let button = Button {
                    words: tr!("news.open"),
                    name: name(open),
                };
                (open, button)
            }),
        }
    }
}

impl Earlier {
    fn of(update: news::Earlier) -> Self {
        let title = || tr!("news.title", version = shown(&update.version));
        Self {
            headline: update.headline.map_or_else(title, Into::into),
            version: shown(&update.version).into(),
            date: update.date.map(|day| fmt::short_day_and_year(day).into()),
            texts: update
                .texts
                .into_iter()
                .map(|text| match text.label {
                    Some(label) => format!("{label}: {}", text.text).into(),
                    None => text.text.into(),
                })
                .collect(),
        }
    }
}

/// The one line above the foot of the sidebar that is about FerrisPass itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NewsLine {
    /// An update that waits for somebody, or runs.
    Update(UpdateHint),
    /// The page about that update is open, and this is its place. The words
    /// are not those of its button. `failed` when it could not be installed.
    OfferIsOpen { words: SharedString, failed: bool },
    /// "New in version 1.0". While its page is open it is the chosen place and
    /// has no ×.
    Greeting { words: SharedString, is_open: bool },
}

impl NewsLine {
    /// `is_greeted` is whether the greeting is there, and `offered` the update
    /// whose page is open.
    pub fn of(
        status: &UpdateStatus,
        greeting: &Greeting,
        is_greeted: bool,
        offered: Option<&UpdateInfo>,
    ) -> Option<Self> {
        let greets = |is_open| Self::Greeting {
            words: tr!("news.title", version = shown(&news::running())),
            is_open,
        };
        if let Some((info, offer)) = offered.and_then(|shown| Offer::of(status, shown)) {
            let failed = matches!(offer, Offer::Failed(_));
            let words = if failed {
                tr!("main.update.failed")
            } else {
                NewsPage::head_of(&offer, &shown_text(&info.version), false).title
            };
            return Some(Self::OfferIsOpen { words, failed });
        }
        // Nothing takes its place while somebody reads its page, not even an
        // update: the line would become a button under the pointer.
        if is_greeted && greeting.leads_to_the_page() {
            return Some(greets(true));
        }
        let update = UpdateHint::of(status).map(Self::Update);
        update.or_else(|| is_greeted.then(|| greets(false)))
    }

    pub fn words(&self) -> SharedString {
        match self {
            Self::Update(update) => update.words(),
            Self::OfferIsOpen { words, .. } | Self::Greeting { words, .. } => words.clone(),
        }
    }
}

#[cfg(test)]
#[path = "news_tests.rs"]
mod tests;
