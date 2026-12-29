//! The earlier versions of the entry that is shown: the list of them, and the
//! page of one.
//!
//! They stand in the place of the entry's page, so while they are open
//! nothing means the entry: no key copies, edits or deletes it.
//!
//! The list is read once for each state of the vault. When the entry or one
//! of its versions is another one by then, a number means another version, so
//! an open version closes, a question goes, and the list says why it is new.
//! A change of any other entry changes nothing here.

use std::collections::HashMap;
use std::time::Instant;

use chrono::{DateTime, Days, Local, Utc};
use gpui::SharedString;

use super::detail::{self, DetailVm, Fact, FieldId, label_on, place_on};
use super::files;
use super::index::{Index, Indexed, ListKind};
use super::named::enumerated;
use super::{EntryKey, MainWindowVm, Page, Reveal, RevealBy, Surroundings};
use crate::app::read::{OpenVault, SnapshotId};
use crate::i18n::fmt;
use crate::keepass::{Costs, Difference, EntryVersions, HistorySeen, VersionPart};
use crate::ui::vm::question::Question;
use crate::{tp, tr};

/// How many versions the list has at first, and how many come with each press
/// on the verb below it. KeePass keeps ten, and a vault can keep them all.
const AT_ONCE: usize = 100;

/// Which of the two is open, and what it was read from.
pub(super) struct Versions {
    pub(super) key: EntryKey,
    pub(super) most: usize,
    pub(super) open: Option<usize>,
    pub(super) read: Option<Read>,
    /// The entry changed while this was open.
    pub(super) changed: bool,
    pub(super) asks: Option<Question<usize>>,
    /// An edit of the entry is not in the file yet.
    pub(super) edit_waits: bool,
}

/// The list as it was read last.
pub(super) struct Read {
    snapshot: SnapshotId,
    /// How many versions were asked for.
    most: usize,
    pub(super) list: EntryVersions,
}

/// What the page is made from, besides the vault.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Shown {
    most: usize,
    open: Option<usize>,
    changed: bool,
    asks: bool,
    edit_waits: bool,
}

/// What the list is once the vault has changed.
enum Now {
    TheSame,
    /// The entry or one of its versions is another one.
    Another,
    /// It has no earlier versions any more.
    Gone,
}

impl Versions {
    pub(super) fn shown(&self) -> Shown {
        Shown {
            most: self.most,
            open: self.open,
            changed: self.changed,
            asks: self.asks.is_some(),
            edit_waits: self.edit_waits,
        }
    }

    /// Reads the list in the state of the vault that `snapshot` stands for.
    fn read_in(&mut self, snapshot: SnapshotId, vault: &OpenVault<'_>) -> Now {
        let most = self.most;
        let read = self.read.as_ref();
        if read.is_some_and(|read| (read.snapshot, read.most) == (snapshot, most)) {
            return Now::TheSame;
        }
        let list = vault.versions(self.key.as_str(), most);
        let Some(list) = list.filter(|list| list.count > 0) else {
            return Now::Gone;
        };
        let is_another = read.is_some_and(|read| read.list.seen != list.seen);
        self.read = Some(Read {
            snapshot,
            most,
            list,
        });
        if !is_another {
            return Now::TheSame;
        }
        (self.open, self.asks, self.changed) = (None, None, true);
        Now::Another
    }
}

/// What stands in the place of the entry's page.
#[derive(Clone, PartialEq)]
pub struct VersionsPage {
    pub key: EntryKey,
    /// The entry as it is, for the list, or as it was.
    pub page: DetailVm,
    pub shows: Shows,
    pub(super) seen: HistorySeen,
}

#[derive(Clone, PartialEq)]
pub enum Shows {
    List(VersionList),
    One(OneVersion),
}

#[derive(Clone, PartialEq, Eq)]
pub struct VersionList {
    pub now: NowLine,
    pub rows: Vec<VersionLine>,
    /// How many older ones there are besides.
    pub left_out: usize,
    /// Why the list is another one than a moment ago.
    pub changed: bool,
}

/// The entry as it is, over its versions. With it every line reads as what
/// the entry was at that time, and not as something done then.
#[derive(Clone, PartialEq, Eq)]
pub struct NowLine {
    pub day: SharedString,
    pub time: Option<SharedString>,
    pub what: SharedString,
    /// The line for VoiceOver.
    pub says: SharedString,
}

/// One version in the list.
#[derive(Clone, PartialEq, Eq)]
pub struct VersionLine {
    pub number: usize,
    /// "today", "10/28/2026", or that nobody knows.
    pub day: SharedString,
    pub time: Option<SharedString>,
    /// "Password and Website": what was different in the version after it.
    pub what: SharedString,
    /// The line for VoiceOver.
    pub says: SharedString,
}

#[derive(Clone, PartialEq, Eq)]
pub struct OneVersion {
    pub number: usize,
    pub back: WayBack,
}

/// Whether the entry can have this version back.
#[derive(Clone, PartialEq, Eq)]
pub enum WayBack {
    /// Not from here, for this reason.
    None(SharedString),
    /// With what changes then. `asks`: the first press only asks.
    Offered {
        label: SharedString,
        says: SharedString,
        asks: bool,
    },
    /// What the entry holds now would be lost, and this is the question.
    Asks(SharedString),
}

impl VersionsPage {
    /// What it was read from.
    pub fn seen(&self) -> HistorySeen {
        self.seen
    }
}

/// What a press on one of these pages is about.
#[derive(Clone, PartialEq, Eq)]
pub struct TheVersions {
    key: EntryKey,
    seen: HistorySeen,
    shown: Shown,
    /// What bringing it back does can be another thing while the entry is the
    /// same: the limit of the vault changes.
    back: Option<WayBack>,
}

/// What a press on the button of a version comes to.
#[derive(Clone, PartialEq, Eq)]
pub enum BringsBack {
    /// This version, from this list. `lose_now`: somebody has said yes to it.
    Run {
        key: EntryKey,
        number: usize,
        seen: HistorySeen,
        lose_now: bool,
    },
    /// The page asks now.
    Asked,
    Nothing,
}

impl Page {
    /// The question goes with what made it one: the vault can keep earlier
    /// versions by now.
    pub(super) fn asks_about_a_version(&self) -> bool {
        let shows = self.versions().map(|page| &page.shows);
        matches!(shows, Some(Shows::One(one)) if matches!(one.back, WayBack::Asks(_)))
    }
}

impl MainWindowVm {
    pub fn versions(&self) -> Option<&VersionsPage> {
        self.page()?.versions()
    }

    /// Whether one of the two pages is there or comes with the next refresh.
    pub fn is_among_versions(&self) -> bool {
        self.versions.is_some()
    }

    /// Which of the two pages is there: `None` for neither, and with it which
    /// version is open and what the list was read from.
    pub fn shown_versions(&self) -> Option<(Option<usize>, HistorySeen)> {
        let seen = self.versions()?.seen;
        Some((self.open_version_page().map(|(_, number)| number), seen))
    }

    /// Shows the earlier versions of the entry that is shown.
    pub fn open_versions(&mut self) {
        let Some(page) = self.page().and_then(Page::entry) else {
            return;
        };
        if page.earlier_versions.is_none() || self.selected() != Some(&page.key) {
            return;
        }
        let key = page.key.clone();
        self.reveal = None;
        self.question = None;
        self.versions = Some(Versions {
            key,
            most: AT_ONCE,
            open: None,
            read: None,
            changed: false,
            asks: None,
            edit_waits: false,
        });
    }

    /// Shows one version of the list.
    pub fn open_version(&mut self, number: usize) {
        let Some(versions) = &mut self.versions else {
            return;
        };
        let read = versions.read.as_ref();
        if read.is_some_and(|read| number < read.list.list.len()) {
            (versions.open, versions.changed) = (Some(number), false);
            self.reveal = None;
        }
    }

    /// Something was changed that this list has not heard of. The next
    /// refresh reads it anew.
    pub fn read_versions_again(&mut self) {
        if let Some(versions) = &mut self.versions {
            (versions.read, versions.open, versions.asks) = (None, None, None);
            versions.changed = true;
            self.reveal = None;
        }
    }

    pub fn more_versions(&mut self) {
        if let Some(versions) = &mut self.versions {
            versions.most = versions.most.saturating_add(AT_ONCE);
        }
    }

    /// From a version to the list, or from the list to the entry.
    pub fn leave_version(&mut self) {
        let Some(versions) = &mut self.versions else {
            return;
        };
        versions.asks = None;
        if versions.open.take().is_none() {
            self.versions = None;
        }
        self.reveal = None;
    }

    /// Back to the entry from wherever.
    pub fn close_versions(&mut self) {
        if self.versions.take().is_some() {
            self.reveal = None;
        }
    }

    /// Shows a secret of the version that is open, for as long as the button
    /// of the entry does.
    pub fn reveal_in_version(&mut self, field: FieldId, now: Instant) {
        let Some((page, number)) = self.open_version_page() else {
            return;
        };
        let is_there = |shown: &detail::FieldVm| shown.id == field && shown.is_secret();
        if page.page.fields.iter().any(is_there) {
            let key = page.key.clone();
            self.reveal = Some(Reveal {
                key,
                field,
                version: Some(number),
                until: now + RevealBy::Button.time(),
            });
        }
    }

    /// The version that is open, with its number.
    pub fn open_version_page(&self) -> Option<(&VersionsPage, usize)> {
        let page = self.versions()?;
        match &page.shows {
            Shows::One(one) => Some((page, one.number)),
            Shows::List(_) => None,
        }
    }

    /// The state of the vault the page was read in, which a value of a
    /// version is asked for with.
    pub fn versions_read_in(&self) -> Option<SnapshotId> {
        Some(self.versions.as_ref()?.read.as_ref()?.snapshot)
    }

    pub fn the_versions(&self) -> Option<TheVersions> {
        let page = self.versions()?;
        Some(TheVersions {
            key: page.key.clone(),
            seen: page.seen,
            shown: self.versions.as_ref()?.shown(),
            back: match &page.shows {
                Shows::One(one) => Some(one.back.clone()),
                Shows::List(_) => None,
            },
        })
    }

    /// The button of a version was pressed at `now`: the one that brings it
    /// back, or the yes to the question.
    pub fn press_bring_back(&mut self, now: Instant) -> BringsBack {
        let Some((page, number)) = self.open_version_page() else {
            return BringsBack::Nothing;
        };
        let (key, seen) = (page.key.clone(), page.seen);
        let Shows::One(one) = &page.shows else {
            return BringsBack::Nothing;
        };
        let run = |lose_now| BringsBack::Run {
            key,
            number,
            seen,
            lose_now,
        };
        match &one.back {
            WayBack::None(_) => BringsBack::Nothing,
            WayBack::Offered { asks: false, .. } => run(false),
            WayBack::Offered { asks: true, .. } => {
                self.ask_to_lose_now();
                BringsBack::Asked
            }
            WayBack::Asks(_) => {
                let asks = self.versions.as_ref().and_then(|it| it.asks.as_ref());
                if asks.is_some_and(|asks| asks.is_answered_by(&number, now)) {
                    run(true)
                } else {
                    BringsBack::Nothing
                }
            }
        }
    }

    /// Asks whether what the entry holds now may be lost.
    pub fn ask_to_lose_now(&mut self) {
        if let Some(versions) = &mut self.versions
            && let Some(open) = versions.open
        {
            versions.asks = Some(Question::new(open));
        }
    }

    pub(super) fn version_question(&mut self) -> Option<&mut Question<usize>> {
        self.versions.as_mut()?.asks.as_mut()
    }

    pub(super) fn asks_about_a_version(&self) -> bool {
        let versions = self.versions.as_ref();
        versions.is_some_and(|versions| versions.asks.is_some())
    }

    pub(super) fn ask_about_no_version(&mut self) {
        if let Some(versions) = &mut self.versions {
            versions.asks = None;
        }
    }

    /// Reads the list again when the vault has changed, and closes it when
    /// there is nothing to list any more. An entry that is gone has taken its
    /// versions along ([`Self::select`]).
    pub(super) fn follow_versions(&mut self, index: &Index, vault: &OpenVault<'_>) {
        let Some(versions) = &mut self.versions else {
            return;
        };
        versions.edit_waits = vault.has_unsaved_edit(versions.key.as_str());
        match versions.read_in(index.id, vault) {
            Now::TheSame => {}
            Now::Another => self.reveal = None,
            Now::Gone => self.close_versions(),
        }
    }

    /// The page of the versions, while they are open. `entry` is the page of
    /// the entry as it is.
    pub(super) fn versions_page(
        &self,
        index: &Index,
        vault: &OpenVault<'_>,
        entry: &Indexed,
        page: DetailVm,
        around: &Surroundings,
    ) -> Option<Page> {
        let versions = self.versions.as_ref()?;
        let read = &versions.read.as_ref()?.list;
        let one = versions.open.and_then(|number| {
            let (mut page, back) = one(index, vault, entry, &page, number, versions, around)?;
            let unfolded = self.unfolded.as_ref();
            page.files = files::read(vault, &versions.key, Some(number), None, unfolded);
            Some((page, Shows::One(OneVersion { number, back })))
        });
        let (page, shows) = one.unwrap_or_else(|| {
            let list = list(read, entry.kind, versions.changed, around);
            (as_it_is(page), Shows::List(list))
        });
        Some(Page::Versions(Box::new(VersionsPage {
            key: versions.key.clone(),
            page,
            shows,
            seen: read.seen,
        })))
    }
}

/// The head of the list: the entry with nothing that can be done with it.
fn as_it_is(page: DetailVm) -> DetailVm {
    DetailVm {
        what: Some(tr!("glossary.earlier_versions")),
        ..only_to_read(page)
    }
}

/// The page without everything that is about the entry of today.
fn only_to_read(page: DetailVm) -> DetailVm {
    DetailVm {
        folder: None,
        notice: None,
        undecided: None,
        first_step: None,
        question: None,
        action: None,
        second: None,
        line: None,
        changed: None,
        earlier_versions: None,
        ..page
    }
}

/// Day and time for one line of the list.
fn when(at: Option<DateTime<Utc>>, now: DateTime<Local>) -> (SharedString, Option<SharedString>) {
    let Some(at) = at else {
        return (tr!("versions.no_date"), None);
    };
    let time = fmt::time(&at.with_timezone(&now.timezone()));
    (day(at, now), Some(time.into()))
}

fn now_line(changed_at: Option<DateTime<Utc>>, now: DateTime<Local>) -> NowLine {
    let as_it_is = tr!("versions.as_it_is");
    let (day, time) = when(changed_at, now);
    let parts = [Some(&as_it_is), Some(&day), time.as_ref()];
    let parts: Vec<&str> = parts.into_iter().flatten().map(|it| it.as_ref()).collect();
    NowLine {
        says: parts.join(", ").into(),
        day,
        time,
        // Under "Changed after that".
        what: tr!("versions.now"),
    }
}

fn list(read: &EntryVersions, kind: ListKind, changed: bool, around: &Surroundings) -> VersionList {
    let rows = read.list.iter().map(|version| {
        let what = words(&version.changed_after, kind);
        let what = what.unwrap_or_else(|| tr!("versions.nothing"));
        let (day, time) = when(version.changed_at, around.now);
        let as_of = as_of(version.changed_at, around.now);
        VersionLine {
            number: version.number,
            says: tr!("versions.row", as_of = as_of, what = what),
            day,
            time,
            what,
        }
    });
    let rows: Vec<_> = rows.collect();
    VersionList {
        now: now_line(read.changed_at, around.now),
        left_out: read.count - rows.len(),
        rows,
        changed,
    }
}

fn one(
    index: &Index,
    vault: &OpenVault<'_>,
    entry: &Indexed,
    now: &DetailVm,
    number: usize,
    versions: &Versions,
    around: &Surroundings,
) -> Option<(DetailVm, WayBack)> {
    let version = vault.version(entry.key.as_str(), number)?;
    let times = HashMap::from([(version.entry.id.clone(), version.times)]);
    let read = Indexed::read(entry.key.clone(), &version.entry, entry.folder, &times);
    let mut page = detail::build(
        index,
        &read,
        &version.entry,
        &detail::Around {
            now: around.now,
            sap_gui: around.sap_gui,
            typing: around.typing,
            unsaved: None,
            undecided: None,
            vault: now.vault.clone(),
            code_period: None,
        },
    );
    // A code of today from the key of then would be taken for one that works.
    let fields = page.fields.len();
    page.fields.retain(|field| field.id != FieldId::Code);
    if page.fields.len() < fields {
        page.facts.insert(
            0,
            Fact::text(tr!("glossary.one_time_code"), tr!("versions.code_is_there")),
        );
    }
    let page = DetailVm {
        what: Some(as_of(version.times.changed_at, around.now)),
        // The line of its systems is not here, and nothing is missing in it.
        left_out: detail::left_out(read.kind, &version.entry, None),
        ..only_to_read(page)
    };
    let back = way_back(&version.changes, version.costs, now, entry.kind, versions);
    Some((page, back))
}

fn way_back(
    changes: &Difference,
    costs: Costs,
    now: &DetailVm,
    kind: ListKind,
    versions: &Versions,
) -> WayBack {
    if now.in_trash {
        return WayBack::None(tr!("versions.in_trash"));
    }
    let Some(parts) = words(changes, kind) else {
        return WayBack::None(tr!("versions.same"));
    };
    if versions.edit_waits {
        return WayBack::None(tr!("versions.edit_waits"));
    }
    if costs.loses_now && versions.asks.is_some() {
        let lost = match costs.older {
            0 => tr!("versions.loses_now"),
            others => tp!("versions.loses_others", others),
        };
        return WayBack::Asks(format!("{} {lost}", tr!("versions.keeps_none")).into());
    }
    let changes = tr!("versions.changes", parts = parts);
    if costs.loses_now {
        return WayBack::Offered {
            label: tr!("versions.bring_back_asks"),
            says: changes,
            asks: true,
        };
    }
    let mut says = format!("{changes} {}", tr!("versions.keeps_now"));
    if costs.older > 0 {
        says = format!("{says} {}", tp!("versions.older_go", costs.older));
    }
    WayBack::Offered {
        label: tr!("versions.bring_back"),
        says: says.into(),
        asks: false,
    }
}

/// "Password, User and 2 more", or `None` if nothing is different.
fn words(difference: &Difference, kind: ListKind) -> Option<SharedString> {
    let mut parts: Vec<SharedString> = Vec::new();
    let mut more = difference.more;
    let mut named: Vec<&VersionPart> = difference.parts.iter().collect();
    // The lines of a card in the order its page has them. The core knows them
    // by their keys only.
    let is_field = |part: &VersionPart| matches!(part, VersionPart::Field(_));
    for fields in named.chunk_by_mut(|one, other| is_field(one) && is_field(other)) {
        fields.sort_by_key(|part| match part {
            VersionPart::Field(key) => place_on(kind, key),
            _ => 0,
        });
    }
    for part in named {
        let word = word(part, kind);
        // A field somebody added can be called like a usual one.
        if parts.contains(&word) {
            more += 1;
        } else {
            parts.push(word);
        }
    }
    enumerated(parts, more)
}

fn word(part: &VersionPart, kind: ListKind) -> SharedString {
    match part {
        VersionPart::Password => tr!("editor.label.password"),
        VersionPart::User => tr!("editor.label.user"),
        VersionPart::Address if kind == ListKind::Web => tr!("editor.label.website"),
        VersionPart::Address => tr!("editor.label.address"),
        VersionPart::Title => tr!("versions.part.title"),
        VersionPart::OneTimeCode => tr!("glossary.one_time_code"),
        VersionPart::Passkey => tr!("versions.part.passkey"),
        VersionPart::Notes => tr!("editor.label.notes"),
        VersionPart::Field(key) => label_on(kind, key),
        VersionPart::Expires => tr!("versions.part.expires"),
        VersionPart::Files => tr!("versions.part.files"),
        VersionPart::Tags => tr!("editor.label.tags"),
        VersionPart::Star => tr!("versions.part.star"),
        VersionPart::Icon => tr!("versions.part.icon"),
        VersionPart::Folder => tr!("versions.part.folder"),
        VersionPart::Other => tr!("versions.part.rest"),
    }
}

/// "today", "yesterday" and the date for everything else.
fn day(at: DateTime<Utc>, now: DateTime<Local>) -> SharedString {
    let at = at.with_timezone(&now.timezone());
    let (day, today) = (at.date_naive(), now.date_naive());
    if day == today {
        tr!("versions.today")
    } else if Some(day) == today.checked_sub_days(Days::new(1)) {
        tr!("versions.yesterday")
    } else {
        fmt::date(&at).into()
    }
}

/// "As of today, 10:39".
fn as_of(at: Option<DateTime<Utc>>, now: DateTime<Local>) -> SharedString {
    let Some(at) = at else {
        return tr!("versions.as_of_no_date");
    };
    let time = fmt::time(&at.with_timezone(&now.timezone()));
    tr!("versions.as_of", day = day(at, now), time = time)
}

impl std::fmt::Debug for VersionsPage {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut shown = formatter.debug_struct("VersionsPage");
        shown.field("key", &self.key);
        match &self.shows {
            Shows::List(list) => shown
                .field("rows", &list.rows.len())
                .field("left_out", &list.left_out)
                .field("changed", &list.changed),
            Shows::One(one) => shown
                .field("number", &one.number)
                .field("can_come_back", &!matches!(one.back, WayBack::None(_))),
        };
        shown.finish()
    }
}
