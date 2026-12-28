//! What stands above the fields of an entry that needs care: why, and what to
//! do in the order in which nothing is lost. The new password is accepted
//! where it is used first, and saved here after that.

use gpui::SharedString;

use super::Around;
use super::list::{Progress, name, why};
use super::names::{Names, title};
use crate::app::health::{Due, Finding, Reason, Shared};
use crate::app::kinds::{EntryKind, SapSystem, classify};
use crate::app::{AppState, EntryInVault, VaultHealth};
use crate::ui::vm::panel::web_url;
use crate::ui::vm::save::not_saved;
use crate::{tp, tr};

#[derive(Clone, PartialEq, Eq)]
pub struct Notice {
    pub tone: Tone,
    pub headline: SharedString,
    pub why: Option<SharedString>,
    /// The other reasons the entry has, each in a few words.
    pub also: Vec<SharedString>,
    pub steps: Vec<Step>,
    /// The one copper button. Return presses it.
    pub main: Option<MainVerb>,
}

impl Notice {
    /// Whether all it says is that the new password is not in the file. The
    /// page has a line of its own for a save that failed, for every entry.
    pub fn is_about_the_file(&self) -> bool {
        self.tone == Tone::Attention && self.main.is_none()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// It is about a date: a clock.
    Date,
    Attention,
    /// It is being saved or checked. No symbol says that it is done.
    Underway,
    /// A check mark.
    Done,
}

/// One numbered step.
#[derive(Clone, PartialEq, Eq)]
pub struct Step {
    pub number: usize,
    pub title: SharedString,
    pub why: Option<SharedString>,
    /// Quiet buttons without a key.
    pub verbs: Vec<StepVerb>,
    /// What VoiceOver reads.
    pub spoken: SharedString,
}

#[derive(Clone, PartialEq, Eq)]
pub struct StepVerb {
    pub word: SharedString,
    pub action: StepAction,
}

/// What a quiet button does with the entry. A sign-in to a production system
/// asks as it does everywhere else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepAction {
    OpenWebsite,
    TypeIn,
    SignIn,
}

#[derive(Clone, PartialEq, Eq)]
pub struct MainVerb {
    pub word: SharedString,
    pub action: MainAction,
}

/// Neither of these signs in or types.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MainAction {
    /// Opens the entry for editing, in the password. Nothing is saved.
    ChangePassword,
    /// Opens the entry for editing.
    EnterDetails,
    /// Selects this entry.
    GoOn(EntryInVault),
}

/// Whether the entry has a password and nothing but its date is wrong, which
/// a new password does not change.
pub(super) fn is_only_a_date(health: &VaultHealth<'_>, finding: &Finding) -> bool {
    let dated = matches!(finding.reason(), Reason::Expired | Reason::ExpiresSoon);
    dated && finding.reasons.len() == 1 && health.entry(finding.at).has_password
}

/// The notice of an entry that needs care. `is_younger` says that its password
/// is known to be younger than the date that has passed. Then it is not the
/// password that expired.
pub(super) fn of(
    health: &VaultHealth<'_>,
    names: &Names,
    finding: &Finding,
    around: &Around,
    is_younger: bool,
) -> Notice {
    let entry = health.entry(finding.at);
    let vault = health.vault_of(finding.at);
    let reason = finding.reason();
    let dated = matches!(reason, Reason::Expired | Reason::ExpiresSoon);
    let shared = vault.shared.then(|| {
        let vault = names.vault(vault.path);
        tr!("security.notice.shared", vault = vault)
    });
    let tone = if dated { Tone::Date } else { Tone::Attention };
    let others = finding.reasons.iter().skip(1);
    let also = others
        .map(|other| in_a_few_words(health, finding, *other))
        .collect();

    // Only the date is left: the entry has no password, or a new one that
    // needs nothing else, and still the old date.
    let only_the_date = is_younger && is_only_a_date(health, finding);
    if (dated && !entry.has_password) || only_the_date {
        let (headline, why) = if entry.has_password {
            (name(reason), why(reason))
        } else {
            let why = tr!("security.notice.no_password.enter");
            (headline(health, finding), why)
        };
        return Notice {
            tone,
            headline,
            why: Some(sentences([Some(why), shared])),
            also,
            steps: Vec::new(),
            main: Some(MainVerb {
                word: tr!("security.change.details"),
                action: MainAction::EnterDetails,
            }),
        };
    }
    let of_the_entry = dated && is_younger;
    let reason_why = match reason {
        Reason::Expired | Reason::ExpiresSoon => of_the_entry.then(|| why(reason)),
        Reason::Reused => finding
            .shared
            .as_ref()
            .and_then(|shared| also_for(health, names, shared)),
        Reason::Guessable => Some(why(reason)),
    };
    let why = Some(sentences([reason_why, shared])).filter(|why| !why.is_empty());
    Notice {
        tone,
        headline: if of_the_entry {
            name(reason)
        } else {
            headline(health, finding)
        },
        why,
        also,
        steps: steps(health, finding.at, around),
        main: Some(MainVerb {
            word: tr!("security.change.password"),
            action: MainAction::ChangePassword,
        }),
    }
}

impl Notice {
    /// For an entry with a password somebody still knows who should not, as
    /// `headline` says. `None` when the entry is gone.
    pub fn to_change(
        state: &AppState,
        key: &EntryInVault,
        headline: SharedString,
        around: &Around,
    ) -> Option<Self> {
        let health = state.vault_health()?;
        Some(Self {
            tone: Tone::Attention,
            headline,
            why: None,
            also: Vec::new(),
            steps: steps(&health, health.find(key)?, around),
            main: Some(MainVerb {
                word: tr!("security.change.password"),
                action: MainAction::ChangePassword,
            }),
        })
    }
}

/// The notice of an entry with a new password. `next` is the entry to go on
/// with, once this one is done. Before that a button would lead away from what
/// is wrong, or from what may turn out to be.
pub(super) fn after_a_new_password(
    health: &VaultHealth<'_>,
    at: usize,
    progress: Progress,
    next: Option<(EntryInVault, SharedString)>,
) -> Notice {
    let go_on = next.map(|(key, title)| MainVerb {
        word: tr!("security.saved.next", entry = title),
        action: MainAction::GoOn(key),
    });
    let (tone, headline, why) = match progress {
        Progress::NotSaved(trouble) => {
            let not_saved = not_saved(trouble, false);
            let rest = sentences([not_saved.still_here, Some(not_saved.next)]);
            (Tone::Attention, not_saved.said, Some(rest))
        }
        Progress::Saving => (Tone::Underway, tr!("security.saved.saving"), None),
        Progress::Checking => (Tone::Underway, tr!("security.saved.checking"), None),
        Progress::Done => {
            let keeps = health.vault_of(at).keeps_versions();
            let old_one = keeps.then(|| tr!("security.saved.old_one"));
            (Tone::Done, tr!("security.saved.title"), old_one)
        }
    };
    Notice {
        tone,
        headline,
        why,
        also: Vec::new(),
        steps: Vec::new(),
        main: go_on.filter(|_| tone == Tone::Done),
    }
}

pub(super) fn sentences<const N: usize>(sentences: [Option<SharedString>; N]) -> SharedString {
    let sentences: Vec<SharedString> = sentences.into_iter().flatten().collect();
    sentences.join(" ").into()
}

/// The reason that stands under the entry to start with.
pub(super) fn on_the_overview(
    health: &VaultHealth<'_>,
    finding: &Finding,
    is_younger: bool,
) -> SharedString {
    match (finding.reason(), finding.due) {
        (reason @ Reason::Expired, _) if is_younger => why(reason),
        (Reason::ExpiresSoon, Some(due)) if is_younger => entry_due(due),
        _ => headline(health, finding),
    }
}

/// The most urgent reason of an entry, in a few words.
fn headline(health: &VaultHealth<'_>, finding: &Finding) -> SharedString {
    in_a_few_words(health, finding, finding.reason())
}

fn in_a_few_words(health: &VaultHealth<'_>, finding: &Finding, reason: Reason) -> SharedString {
    match (reason, finding.due, &finding.shared) {
        (Reason::Expired | Reason::ExpiresSoon, Some(due), _) => {
            if health.entry(finding.at).has_password {
                password_due(due)
            } else {
                entry_due(due)
            }
        }
        (Reason::Reused, _, Some(shared)) => {
            let places = number(shared.others + 1);
            tr!("security.notice.reused.places", places = places)
        }
        _ => name(reason),
    }
}

fn password_due(due: Due) -> SharedString {
    let many = |days: u64| usize::try_from(days).unwrap_or(usize::MAX);
    match due {
        Due::Since(0) => tr!("main.notice.expired_today"),
        Due::Since(days) => tp!("main.notice.expired_since", many(days)),
        Due::In(0) => tr!("main.notice.expires_today"),
        Due::In(days) => tp!("main.notice.expires_in", many(days)),
    }
}

fn entry_due(due: Due) -> SharedString {
    match due {
        Due::Since(0) => tr!("security.notice.no_password.expired.today"),
        Due::Since(1) => tr!("security.notice.no_password.expired.yesterday"),
        Due::Since(days) => tr!("security.notice.no_password.expired.days", count = days),
        Due::In(0) => tr!("security.notice.no_password.expires.today"),
        Due::In(1) => tr!("security.notice.no_password.expires.tomorrow"),
        Due::In(days) => tr!("security.notice.no_password.expires.days", count = days),
    }
}

/// A number as a word up to twelve, as both languages write it in a sentence.
fn number(number: usize) -> SharedString {
    match number {
        2 => tr!("security.number.two"),
        3 => tr!("security.number.three"),
        4 => tr!("security.number.four"),
        5 => tr!("security.number.five"),
        6 => tr!("security.number.six"),
        7 => tr!("security.number.seven"),
        8 => tr!("security.number.eight"),
        9 => tr!("security.number.nine"),
        10 => tr!("security.number.ten"),
        11 => tr!("security.number.eleven"),
        12 => tr!("security.number.twelve"),
        more => more.to_string().into(),
    }
}

fn also_for(health: &VaultHealth<'_>, names: &Names, shared: &Shared) -> Option<SharedString> {
    let mut with = shared.with.iter().map(|at| names.entry(health, *at));
    let first = with.next()?;
    Some(match with.next() {
        None => tr!("security.notice.reused.single", first = first),
        Some(second) => {
            let rest = if shared.others == 2 {
                second
            } else {
                tp!("security.notice.reused.others", shared.others - 1)
            };
            tr!("security.notice.reused.several", first = first, rest = rest)
        }
    })
}

/// The new password is made and copied here, it is changed where it is used, and
/// it is saved here last: until then the vault has the one that counts there.
fn steps(health: &VaultHealth<'_>, at: usize, around: &Around) -> Vec<Step> {
    let entry = health.entry(at);
    let verb = |word, action| StepVerb { word, action };
    let (change, verbs, enter) = match classify(entry, None) {
        EntryKind::Sap(sap) => {
            let system = system_name(&sap).unwrap_or_else(|| title(health, at));
            let mut verbs = Vec::new();
            if around.typing {
                let word = tr!("security.step.system.type_in");
                verbs.push(verb(word, StepAction::TypeIn));
            }
            if around.sap_gui && sap.host.is_some() && sap.instance.is_some() {
                let word = tr!("security.step.system.sign_in");
                verbs.push(verb(word, StepAction::SignIn));
            }
            (
                tr!("security.step.system.title", system = system),
                verbs,
                tr!("security.step.enter.accepted_by", place = system),
            )
        }
        EntryKind::Web(_) if web_url(&entry.url).is_some() => {
            let word = tr!("security.step.website.open");
            let website = tr!("security.step.enter.the_website");
            (
                tr!("security.step.website.title"),
                vec![verb(word, StepAction::OpenWebsite)],
                tr!("security.step.enter.accepted_by", place = website),
            )
        }
        EntryKind::Wifi(_) => {
            let router = tr!("security.step.enter.the_router");
            (
                tr!("security.step.router.title"),
                Vec::new(),
                tr!("security.step.enter.accepted_by", place = router),
            )
        }
        _ => (
            tr!("security.step.elsewhere.title"),
            Vec::new(),
            tr!("security.step.enter.elsewhere"),
        ),
    };
    let step = |number: usize, title: SharedString, why, verbs| Step {
        number,
        spoken: tr!(
            "security.step.spoken",
            number = number,
            steps = 3,
            title = title
        ),
        title,
        why,
        verbs,
    };
    vec![
        step(1, tr!("security.step.copy.title"), None, Vec::new()),
        step(2, change, None, verbs),
        step(3, tr!("security.step.enter.title"), Some(enter), Vec::new()),
    ]
}

/// "BRQ 200", as the people who work with it call a system.
fn system_name(sap: &SapSystem) -> Option<SharedString> {
    let sid = sap.sid.as_ref()?.as_str();
    Some(match &sap.client {
        Some(client) => format!("{sid} {client}").into(),
        None => sid.to_string().into(),
    })
}
