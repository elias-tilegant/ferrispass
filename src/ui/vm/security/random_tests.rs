//! What is true of the page for any vaults and any visit.
//!
//! The vaults are invented: up to three open ones, entries that share a login
//! or a password by chance, some in the Trash, some hidden. A visit is a
//! random row of steps, and after each of them the page is checked against a
//! simple picture of the vaults that this file keeps itself.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use chrono::{NaiveDate, TimeDelta, TimeZone};
use keepass::Database;
use keepass::db::fields;
use proptest::prelude::*;

use super::*;
use crate::app::health::{Due, Reason, due};
use crate::i18n::{Language, shown_in};
use crate::keepass::EntryDraft;
use crate::ui::vm::after_leave::{Abilities, after_leave};
use crate::ui::vm::readable::looks_like;

/// The first two are easy to guess. None of them is part of a name.
const PASSWORDS: [&str; 6] = [
    "monkey12",
    "qwertz99",
    "kGx7#pQ!v2Lm9Rt",
    "Wz4%tB8&nH1@yCe",
    "uP6^sJ3*fD0(aXq",
    "",
];

/// Each is a login of its own, and two entries of one are the same login.
const LOGINS: [(&str, &str, &str); 7] = [
    ("Shop", "me", "https://shop.example"),
    ("Club", "me", "https://club.example"),
    ("Club again", "you", "https://club.example"),
    ("NHP 100", "ME", ""),
    ("Radio", "me", ""),
    ("Door", "", ""),
    ("Films", "me", "https://films.example/login"),
];

#[derive(Clone, Debug)]
struct Invented {
    login: usize,
    password: usize,
    /// In days from the first day.
    expires: Option<i64>,
    in_trash: bool,
    hidden: bool,
}

#[derive(Clone, Debug)]
struct World {
    vaults: Vec<(Vec<Invented>, bool)>,
    locked: usize,
}

#[derive(Clone, Debug)]
enum Doing {
    Estimate(usize),
    EstimateAll,
    /// Which entry of the vault in front, by its number, and the password.
    Change(usize, usize),
    /// Something else than the password.
    ChangeNotes(usize),
    Hide(usize, bool),
    /// The last save of the vault in front failed, or a later one did not.
    Save(bool),
    Select(usize),
    Overview,
    ShowHidden,
    Leave,
    DaysPass(i64),
    Lock,
}

fn invented() -> impl Strategy<Value = Invented> {
    (
        0..LOGINS.len(),
        0..PASSWORDS.len(),
        proptest::option::weighted(0.3, -30i64..40),
        proptest::bool::weighted(0.15),
        proptest::bool::weighted(0.2),
    )
        .prop_map(|(login, password, expires, in_trash, hidden)| Invented {
            login,
            password,
            expires,
            in_trash,
            hidden,
        })
}

fn world() -> impl Strategy<Value = World> {
    let vault = (proptest::collection::vec(invented(), 0..7), any::<bool>());
    let locked = prop_oneof![3 => Just(0usize), 1 => 1usize..3];
    (proptest::collection::vec(vault, 1..4), locked)
        .prop_map(|(vaults, locked)| World { vaults, locked })
}

fn doing() -> impl Strategy<Value = Doing> {
    prop_oneof![
        2 => (1usize..6).prop_map(Doing::Estimate),
        3 => Just(Doing::EstimateAll),
        // The last one of them takes the password away.
        5 => (0usize..7, 0..PASSWORDS.len()).prop_map(|(at, to)| Doing::Change(at, to)),
        1 => (0usize..7).prop_map(Doing::ChangeNotes),
        2 => (0usize..7, any::<bool>()).prop_map(|(at, hidden)| Doing::Hide(at, hidden)),
        2 => any::<bool>().prop_map(Doing::Save),
        4 => (0usize..20).prop_map(Doing::Select),
        1 => Just(Doing::Overview),
        1 => Just(Doing::ShowHidden),
        1 => Just(Doing::Leave),
        1 => (1i64..10).prop_map(Doing::DaysPass),
        1 => Just(Doing::Lock),
    ]
}

/// One entry as this file knows it.
struct Known {
    key: EntryInVault,
    invented: Invented,
}

struct Visitor {
    state: AppState,
    page: SecurityPage,
    known: Vec<Known>,
    /// The first of `known` that is in the vault in front.
    front: usize,
    paths: Vec<PathBuf>,
    locked: usize,
    now: DateTime<Local>,
    first_day: DateTime<Local>,
    changed: BTreeSet<EntryInVault>,
    /// Those of `changed` whose file has had the last password.
    in_file: BTreeSet<EntryInVault>,
    /// The vaults that are not in their file.
    unsaved: BTreeSet<OpenVaultId>,
    shows_hidden: bool,
    /// The rows after the last step, while the visit goes on.
    before: Option<Vec<(String, EntryInVault)>>,
}

impl Visitor {
    fn new(world: &World) -> Self {
        static WORLDS: AtomicUsize = AtomicUsize::new(0);
        let number = WORLDS.fetch_add(1, Ordering::Relaxed);
        let path = |name: String| {
            PathBuf::from(format!(
                "/tmp/ferrispass-security-random/{number}/{name}.kdbx"
            ))
        };
        let day = NaiveDate::from_ymd_opt(2026, 12, 23).expect("a day");
        let at = day.and_hms_opt(10, 42, 0).expect("a time");
        let now = Local.from_local_datetime(&at).earliest().expect("a time");
        let mut state = AppState::default();
        let mut known = Vec::new();
        let mut front = 0;
        let mut paths = Vec::new();
        for (at, (entries, shared)) in world.vaults.iter().enumerate() {
            let path = path(format!("Open {at}"));
            if *shared {
                AppState::share_for_test(&path);
            }
            let (database, ids) = database(entries, now);
            let vault = state.open_in_front_for_test(&path, database);
            front = known.len();
            for (invented, id) in entries.iter().zip(ids) {
                let key = EntryInVault {
                    vault,
                    id: id.into(),
                };
                let mut invented = invented.clone();
                // Among others a mark in the vault hides nothing.
                invented.hidden &= !shared;
                known.push(Known { key, invented });
            }
            paths.push(path);
        }
        for at in 0..world.locked {
            state.remember_for_test(path(format!("Locked {at}")));
        }
        Self {
            state,
            page: SecurityPage::default(),
            known,
            front,
            paths,
            locked: world.locked,
            now,
            first_day: now,
            changed: BTreeSet::new(),
            in_file: BTreeSet::new(),
            unsaved: BTreeSet::new(),
            shows_hidden: false,
            before: None,
        }
    }

    fn in_front(&self, at: usize) -> Option<usize> {
        let count = self.known.len() - self.front;
        (count > 0).then(|| self.front + at % count)
    }

    fn step(&mut self, doing: &Doing) {
        match doing {
            Doing::Estimate(count) => self.state.estimate_for_test(*count),
            Doing::EstimateAll => {
                self.state.estimate_for_test(usize::MAX);
                let health = self.state.vault_health();
                let pending = health.map_or(0, |health| health.findings(&self.now).pending);
                assert_eq!(pending, 0);
            }
            Doing::Change(at, to) => {
                let Some(at) = self.in_front(*at).filter(|_| !self.paths.is_empty()) else {
                    return;
                };
                let known = &mut self.known[at];
                if known.invented.in_trash || known.invented.password == *to {
                    return;
                }
                known.invented.password = *to;
                let new = PASSWORDS[*to].to_string();
                let edit = |draft: &mut EntryDraft| draft.password = new.into();
                let document = self.state.document_for_test();
                document.change_entry(&known.key.id, edit).expect("changed");
                self.in_file.remove(&known.key);
                if PASSWORDS[*to].is_empty() {
                    // The window hears of none that was saved.
                    self.changed.remove(&known.key);
                } else {
                    self.changed.insert(known.key.clone());
                    self.page.password_saved(&known.key, self.now);
                }
            }
            Doing::Hide(at, hidden) => {
                let Some(at) = self.in_front(*at) else {
                    return;
                };
                let known = &mut self.known[at];
                known.invented.hidden = *hidden;
                self.state.hide_here_for_test(&known.key, *hidden);
            }
            Doing::ChangeNotes(at) => {
                let Some(at) = self.in_front(*at) else {
                    return;
                };
                let edit = |draft: &mut EntryDraft| draft.notes = format!("{}.", draft.notes);
                let document = self.state.document_for_test();
                let id = &self.known[at].key.id;
                document.change_entry(id, edit).expect("changed");
            }
            Doing::Save(works) => {
                let Some(known) = self.known.last() else {
                    return;
                };
                let vault = known.key.vault;
                if *works {
                    self.state.save_for_test(vault);
                    self.unsaved.remove(&vault);
                } else {
                    self.state.fail_vault_save_for_test(vault);
                    self.unsaved.insert(vault);
                }
            }
            Doing::Select(at) => {
                let rows = self.rows();
                if !rows.is_empty() {
                    let key = rows[at % rows.len()].key.clone();
                    self.page.select(Some(key));
                }
            }
            Doing::Overview => self.page.select(None),
            Doing::ShowHidden => {
                self.page.show_hidden();
                self.shows_hidden = true;
            }
            Doing::Leave => {
                self.page.leave();
                self.changed.clear();
                self.shows_hidden = false;
                self.before = None;
            }
            Doing::DaysPass(days) => self.now += TimeDelta::days(*days),
            Doing::Lock => {
                for vault in std::mem::take(&mut self.unsaved) {
                    self.state.save_for_test(vault);
                }
                self.state.lock_for_test();
                self.known.clear();
                self.front = 0;
                self.paths.clear();
                self.changed.clear();
                self.shows_hidden = false;
                self.before = None;
            }
        }
    }

    fn rows(&self) -> Vec<Row> {
        let items = self.page.vm().map(|vm| Rc::clone(&vm.items));
        let rows = items.iter().flat_map(|items| items.iter());
        let rows = rows.filter_map(|item| match item {
            Item::Entry(row) => Some((**row).clone()),
            Item::Group(_) => None,
        });
        rows.collect()
    }

    /// Why an entry needs care, worked out the slow and simple way.
    fn reasons(&self, known: &Known) -> Vec<Reason> {
        let own = &known.invented;
        let live = |other: &&Known| !other.invented.in_trash;
        let at = own
            .expires
            .map(|days| self.first_day + TimeDelta::days(days));
        let due = due(at.map(|at| at.with_timezone(&Utc)), &self.now);
        let mut others = self.known.iter().filter(live);
        let reused = !PASSWORDS[own.password].is_empty()
            && others.any(|other| {
                other.invented.password == own.password && other.invented.login != own.login
            });
        let holds = [
            (Reason::Expired, matches!(due, Some(Due::Since(_)))),
            (Reason::ExpiresSoon, matches!(due, Some(Due::In(_)))),
            (Reason::Reused, reused),
            (Reason::Guessable, own.password < 2),
        ];
        let reasons = holds.into_iter().filter(|(_, holds)| *holds);
        reasons.map(|(reason, _)| reason).collect()
    }

    fn look(&mut self) {
        let around = Around {
            now: self.now,
            sap_gui: true,
            typing: true,
        };
        let changed = self.changed.iter();
        let written = changed.filter(|key| !self.unsaved.contains(&key.vault));
        self.in_file.extend(written.cloned());
        self.page.refresh(&self.state, &around);
        let Some(vm) = self.page.vm().cloned() else {
            assert!(self.paths.is_empty(), "a page while a vault is open");
            return;
        };
        assert!(!self.paths.is_empty(), "no page after a lock");
        for text in said::on_the_page(&vm) {
            self.no_password_in(&text);
        }
        self.no_password_in(&format!("{vm:?}"));
        self.no_password_in(&format!("{:?}", self.state));
        self.check_the_leaving_page();

        let health = self.state.vault_health().expect("open");
        let pending = health.findings(&self.now).pending;
        let rows = self.rows();
        for row in rows.iter().filter(|row| row.state == RowState::Saved) {
            let at = health.find(&row.key).expect("the entry");
            assert!(!health.is_easy_or_waiting(at), "a mark before its estimate");
            assert!(self.in_file.contains(&row.key), "a mark too early");
        }
        drop(health);
        let keys: BTreeSet<&EntryInVault> = rows.iter().map(|row| &row.key).collect();
        assert_eq!(keys.len(), rows.len(), "an entry stands there twice");

        let known: BTreeMap<&EntryInVault, &Known> =
            self.known.iter().map(|known| (&known.key, known)).collect();
        for row in &rows {
            assert!(!known[&row.key].invented.in_trash, "one from the Trash");
            let marked = row.state != RowState::NeedsCare;
            assert!(!marked || self.changed.contains(&row.key));
            assert!(row.state != RowState::Saved || self.reasons(known[&row.key]).is_empty());
        }

        // The entries that need care are the ones in the list.
        let live = self.known.iter().filter(|known| !known.invented.in_trash);
        let (mut open, mut hidden) = (BTreeMap::new(), BTreeSet::new());
        for known in live {
            let reasons = self.reasons(known);
            let Some(first) = reasons.first() else {
                continue;
            };
            if known.invented.hidden {
                hidden.insert(&known.key);
            } else {
                open.insert(&known.key, *first);
            }
        }
        let shown: BTreeSet<&EntryInVault> = rows
            .iter()
            .filter(|row| row.state == RowState::NeedsCare && !row.hidden)
            .map(|row| &row.key)
            .collect();
        assert_eq!(vm.count.unwrap_or(0), shown.len(), "the number in the head");
        assert!(shown.iter().all(|key| open.contains_key(*key)));
        for (reason, key) in &self.by_group(&vm) {
            if shown.contains(key) && pending == 0 {
                assert_eq!(*reason, list::name(open[key]).to_string());
            }
        }
        if pending == 0 {
            assert_eq!(shown, open.keys().copied().collect());
            self.check_the_hidden(&vm, &rows, &hidden);
        }
        self.check_what_it_claims(&vm, &open, &hidden, pending);
        self.check_the_order(&vm);
    }

    fn check_the_hidden(&self, vm: &SecurityVm, rows: &[Row], hidden: &BTreeSet<&EntryInVault>) {
        let said = crate::tp!("security.hidden.count", hidden.len());
        let mut texts = vec![vm.line.clone()];
        texts.extend(vm.ends.iter().filter_map(|end| match end {
            EndRow::Hidden { text, .. } => Some(text.clone()),
            EndRow::SomeoneLeaves { .. } => None,
        }));
        texts.extend(vm.items.iter().filter_map(|item| match item {
            Item::Group(text) => Some(text.clone()),
            Item::Entry(_) => None,
        }));
        let there: BTreeSet<&EntryInVault> = rows
            .iter()
            .filter(|row| row.hidden)
            .map(|row| &row.key)
            .collect();
        if hidden.is_empty() {
            assert!(there.is_empty());
        } else {
            if self.shows_hidden {
                assert_eq!(&there, hidden);
            } else {
                assert!(texts.contains(&said), "{said}: {texts:?}");
                assert!(there.is_empty());
            }
        }
    }

    fn check_what_it_claims(
        &self,
        vm: &SecurityVm,
        open: &BTreeMap<&EntryInVault, Reason>,
        hidden: &BTreeSet<&EntryInVault>,
        pending: usize,
    ) {
        let said = said::on_the_page(vm).join("\n");
        let nothing = said.contains("Nothing to do right now");
        let nothing_else = said.contains("Nothing else to do");
        let done = pending == 0 && open.is_empty();
        let all = hidden.is_empty() && self.locked == 0 && self.unsaved.is_empty();
        if nothing {
            assert!(done && all, "{said}");
        }
        if nothing_else {
            assert!(done && !all, "{said}");
        }
        if said.contains("checked, on this Mac") || said.contains("checked on this Mac") {
            assert_eq!(pending, 0);
        }
        if let Beside::Overview(overview) = &vm.beside {
            assert_eq!(overview.locked.len(), self.locked);
            assert_eq!(overview.unsaved.len(), self.unsaved.len());
            assert!(overview.checks.is_empty() || self.unsaved.is_empty());
            assert_eq!(nothing || nothing_else, done);
            let named: usize = overview.counts.iter().map(|count| count.number).sum();
            assert_eq!(named, vm.count.unwrap_or(0));
            let reasons: BTreeSet<Reason> = self
                .known
                .iter()
                .filter(|known| !known.invented.in_trash)
                .flat_map(|known| self.reasons(known))
                .collect();
            for (check, reason) in [
                ("Nothing expired", Reason::Expired),
                ("Nothing expires within", Reason::ExpiresSoon),
                ("No password used twice", Reason::Reused),
                ("None easy to guess", Reason::Guessable),
            ] {
                assert!(
                    !(said.contains(check) && reasons.contains(&reason)),
                    "{said}"
                );
            }
        }
        if let Beside::Entry { key, notice, .. } = &vm.beside
            && let Some(MainVerb {
                action: MainAction::GoOn(next),
                ..
            }) = &notice.main
        {
            assert!(
                open.contains_key(next),
                "it goes on with one that needs care"
            );
            assert_ne!(next, key, "and not with the same one");
        }
    }

    /// The group and the key of each row that is not hidden.
    fn by_group(&self, vm: &SecurityVm) -> Vec<(String, EntryInVault)> {
        let mut group = String::new();
        let mut rows = Vec::new();
        for item in vm.items.iter() {
            match item {
                Item::Group(name) => group = name.to_string(),
                Item::Entry(row) if !row.hidden => rows.push((group.clone(), row.key.clone())),
                Item::Entry(_) => {}
            }
        }
        rows
    }

    /// Rows that stood in one group before and after a step stand there in the
    /// same order.
    fn check_the_order(&mut self, vm: &SecurityVm) {
        let after = self.by_group(vm);
        if let Some(before) = &self.before {
            let stayed: Vec<_> = before.iter().filter(|row| after.contains(row)).collect();
            let still: Vec<_> = after.iter().filter(|row| before.contains(row)).collect();
            assert_eq!(stayed, still, "the rows have moved");
        }
        self.before = Some(after);
    }

    fn check_the_leaving_page(&self) {
        for (vault, _) in self.state.shared_vaults() {
            let page = after_leave(&self.state, vault, Abilities::default(), self.now);
            let page = page.expect("a page for a shared vault");
            for text in said::when_someone_leaves(&page) {
                self.no_password_in(&text);
            }
            self.no_password_in(&format!("{page:?}"));
            let rows = page.groups.iter().flat_map(|group| &group.rows);
            let keys: BTreeSet<EntryInVault> = rows.map(|row| row.key.clone()).collect();
            let with_password: BTreeSet<EntryInVault> = self
                .known
                .iter()
                .filter(|known| known.key.vault == vault && !known.invented.in_trash)
                .filter(|known| !PASSWORDS[known.invented.password].is_empty())
                .map(|known| known.key.clone())
                .collect();
            assert_eq!(keys, with_password);
            let rows: usize = page.groups.iter().map(|group| group.rows.len()).sum();
            assert_eq!((rows, page.entries), (keys.len(), keys.len()));
        }
    }

    fn no_password_in(&self, text: &str) {
        for password in PASSWORDS.iter().filter(|password| !password.is_empty()) {
            assert!(!text.contains(password), "a password is in a text");
        }
    }
}

fn database(entries: &[Invented], now: DateTime<Local>) -> (Database, Vec<String>) {
    let mut database = Database::new();
    let mut root = database.root_mut();
    let mut trash = root.add_group();
    trash.name = "Trash".into();
    let trash = trash.id();
    let mut ids = Vec::new();
    for invented in entries {
        let mut entry = root.add_entry();
        let (title, user, url) = LOGINS[invented.login];
        entry.set_unprotected(fields::TITLE, title);
        entry.set_unprotected(fields::USERNAME, user);
        entry.set_unprotected(fields::URL, url);
        entry.set_protected(fields::PASSWORD, PASSWORDS[invented.password]);
        if let Some(days) = invented.expires {
            entry.times.expires = Some(true);
            entry.times.expiry = Some((now + TimeDelta::days(days)).naive_utc());
        }
        entry.quality_check = invented.hidden.then_some(false);
        let id = entry.id();
        ids.push(id.uuid().to_string());
        if invented.in_trash {
            entry.move_to(trash).expect("moved");
        }
    }
    database.meta.recyclebin_enabled = Some(true);
    database.meta.recyclebin_uuid = Some(trash.uuid());
    (database, ids)
}

/// Up to a little more than what is shown of a title, and often about as much.
fn titles() -> impl Strategy<Value = String> {
    prop_oneof![
        "[ -~]{0,58}",
        "[ -~]{59,62}",
        "[a-cA-C \u{1}\u{202E}\u{200B}äÄßΣςİK]{0,64}",
        "[ \u{200B}]{0,2}(Untitled)?[ \u{200B}]{0,2}"
    ]
}

proptest! {
    /// The short way for a plain title leads to the same as the long one.
    #[test]
    fn titles_are_compared_as_they_are_shown(title in titles()) {
        for language in [Language::English, Language::German] {
            let (reads_as, shown) = shown_in::with(language, || {
                (names::reads_as(&title), names::shown_title(&title))
            });
            prop_assert_eq!(reads_as, looks_like(&shown));
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn the_page_says_what_is_so(
        world in world(),
        visit in proptest::collection::vec(doing(), 1..14),
    ) {
        let mut visitor = Visitor::new(&world);
        visitor.look();
        for doing in &visit {
            visitor.step(doing);
            visitor.look();
        }
    }
}
