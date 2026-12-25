//! What is true of the line and of the page for any life of a FerrisPass on
//! one Mac: updates, steps back, unlocks, clicks, a clock that moves, and a
//! disk that is full.
//!
//! The expected answers do not come from the code under test. This file keeps
//! a diary of what has happened and reads the answers off it. The words of
//! the versions are invented as well, and each text says where it is from, so
//! that a text on the page leads back to its condition.

use proptest::prelude::*;
use proptest::test_runner::TestCaseResult;
use semver::Version;
use serde_json::{Value, json};

use super::greeting::{Found, Greeting, Record};
use super::page::{Before, Head, Page, Reader, VaultFacts, page};
use super::version::release;
use super::words::{OnlyFor, Release, from_manifest};
use crate::i18n::Language;

/// In their order. The last but two is a test build of the one after it.
const VERSIONS: [&str; 8] = [
    "0.9.6",
    "1.0.0",
    "1.0.1",
    "1.0.2",
    "1.1.0",
    "1.1.1",
    "1.2.0-pre.1",
    "1.2.0",
];
/// The test build and its release count as one version: it has the same words,
/// and nobody has to be greeted twice for them.
const TEST_BUILD: usize = 6;
const HOUR: i64 = 60 * 60;
const DAY: i64 = 24 * HOUR;

fn version(at: usize) -> Version {
    Version::parse(VERSIONS[at]).expect("a version")
}

#[derive(Clone, Debug)]
enum Step {
    /// The app starts, as this version from now on.
    Start(usize),
    Unlock,
    Lock,
    OpenPage,
    LeavePage,
    Hide,
    /// GitHub has a newer one.
    NewerFound,
    /// The clock moves, usually forward, by so many hours.
    Clock(i64),
    /// From now on the file can be written, or not.
    Disk(bool),
}

fn steps(disk_can_fail: bool) -> impl Strategy<Value = Vec<Step>> {
    let step = prop_oneof![
        4 => (1..VERSIONS.len()).prop_map(Step::Start),
        6 => Just(Step::Unlock),
        2 => Just(Step::Lock),
        2 => Just(Step::OpenPage),
        2 => Just(Step::LeavePage),
        1 => Just(Step::Hide),
        1 => Just(Step::NewerFound),
        3 => (0..100i64).prop_map(Step::Clock),
        1 => (-400..400i64).prop_map(Step::Clock),
        1 => any::<bool>().prop_map(move |works| Step::Disk(works || !disk_can_fail)),
    ];
    prop::collection::vec(step, 1..40)
}

/// One version for as long as no other one ran in between.
#[derive(Clone, Debug)]
struct Stay {
    version: usize,
    first_unlock: Option<i64>,
    /// Something has ended the line for good.
    ended: bool,
}

/// What has happened so far.
struct Diary {
    used_0_9: bool,
    stays: Vec<Stay>,
    now: i64,
    unlocked: bool,
    /// The page is open, and whether the line was there when it was opened.
    page: Option<bool>,
}

impl Diary {
    fn stay(&mut self) -> &mut Stay {
        self.stays.last_mut().expect("a start")
    }

    /// Whether the line should be there, from what is written above.
    fn wants_the_line(&self) -> bool {
        let Some((stay, before)) = self.stays.split_last() else {
            return false;
        };
        let mut used = before.iter().filter(|stay| stay.first_unlock.is_some());
        let is_new = used.all(|earlier| earlier.version < stay.version);
        let days = |at: i64| (self.now - at).div_euclid(DAY);
        let in_time = stay
            .first_unlock
            .is_some_and(|at| (-1..7).contains(&days(at)));
        is_new && self.was_here_before() && in_time && !stay.ended
    }

    /// Somebody who has never unlocked anything was not.
    fn was_here_before(&self) -> bool {
        let mut before = self.stays.iter().rev().skip(1);
        self.used_0_9 || before.any(|stay| stay.first_unlock.is_some())
    }

    /// The version before the last one, looked for from the end.
    fn before(&self) -> Before {
        if !self.was_here_before() {
            return Before::None;
        }
        // Going back below it makes the file forget it.
        let mut lowest = self.stays.last().expect("a start").version;
        for stay in self.stays.iter().rev().skip(1) {
            if stay.first_unlock.is_none() {
                lowest = lowest.min(stay.version);
            } else if stay.version < lowest {
                return Before::Version(version(stay.version));
            } else {
                return Before::Unknown;
            }
        }
        Before::V0_9
    }
}

/// The app with its file.
struct App {
    greeting: Greeting,
    file: Option<Record>,
    disk_works: bool,
}

impl App {
    fn start(file: Option<Record>, used_0_9: bool, at: usize, disk_works: bool) -> Self {
        let found = file.clone().map_or(
            Found::Nothing {
                used_before: used_0_9,
            },
            Found::Record,
        );
        let mut app = Self {
            greeting: Greeting::start(found, &version(at), true),
            file,
            disk_works,
        };
        app.write();
        app
    }

    fn write(&mut self) {
        if self.disk_works
            && let Some(record) = self.greeting.to_write()
        {
            // Through its text, as the real one.
            let text = serde_json::to_string(record).expect("a text");
            self.file = Some(serde_json::from_str(&text).expect("a record"));
            self.greeting.written();
        }
    }
}

fn live(steps: &[Step], used_0_9: bool, disk_works: bool) -> TestCaseResult {
    let mut diary = Diary {
        used_0_9,
        stays: Vec::new(),
        now: 1_800_000_000,
        unlocked: false,
        page: None,
    };
    let mut app: Option<App> = None;
    let mut disk = disk_works;
    for step in std::iter::once(&Step::Start(1)).chain(steps) {
        if let Step::Start(at) = step {
            let file = app.take().and_then(|app| app.file);
            app = Some(App::start(file, used_0_9, *at, disk));
            let version = if *at == TEST_BUILD { at + 1 } else { *at };
            if diary
                .stays
                .last()
                .is_none_or(|stay| stay.version != version)
            {
                diary.stays.push(Stay {
                    version,
                    first_unlock: None,
                    ended: false,
                });
            }
            (diary.unlocked, diary.page) = (false, None);
        }
        let app = app.as_mut().expect("a start");
        let was_there = diary.wants_the_line();
        match step {
            Step::Start(_) => {}
            Step::Unlock => {
                app.greeting.unlocked(diary.now);
                diary.unlocked = true;
                let now = diary.now;
                diary.stay().first_unlock.get_or_insert(now);
            }
            Step::Lock => {
                app.greeting.page_left();
                (diary.unlocked, diary.page) = (false, None);
            }
            Step::OpenPage => {
                let stays = was_there || diary.page == Some(true);
                app.greeting.page_opened(diary.now);
                diary.page = Some(stays);
                diary.stay().ended = true;
            }
            Step::LeavePage => {
                app.greeting.page_left();
                diary.page = None;
            }
            Step::Hide => {
                app.greeting.hidden();
                diary.page = None;
                diary.stay().ended = true;
            }
            Step::NewerFound => {
                app.greeting.a_newer_one_is_there();
                diary.stay().ended = true;
            }
            Step::Clock(hours) => {
                diary.now += hours * HOUR;
                // As the window does before it draws the line.
                app.greeting.time_passes(diary.now);
                if was_there && !diary.wants_the_line() {
                    diary.stay().ended = true;
                }
            }
            Step::Disk(works) => (app.disk_works, disk) = (*works, *works),
        }
        app.write();

        let is_there = app.greeting.is_there(diary.now);
        if disk_works {
            // The disk always works in these lives.
            let expected = diary.wants_the_line() || diary.page == Some(true);
            prop_assert_eq!(is_there, expected, "after {:?}, {:?}", step, diary.stays);
            prop_assert_eq!(app.greeting.before(), &diary.before(), "after {:?}", step);
        } else if is_there && diary.page.is_none() {
            // Otherwise it would come with every start for good.
            let file = serde_json::to_value(&app.file).expect("a file");
            let first_unlock = file["first_unlock"].as_i64();
            let days = first_unlock.map(|at| (diary.now - at).div_euclid(DAY));
            prop_assert!(
                days.is_some_and(|days| (-1..7).contains(&days)),
                "{:?}",
                days
            );
            prop_assert!(used_0_9 || diary.stays.len() > 1, "a new installation");
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1_000))]

    #[test]
    fn the_line_comes_once_and_goes_for_good(steps in steps(false), used_0_9 in any::<bool>()) {
        live(&steps, used_0_9, true)?;
    }

    #[test]
    fn a_disk_that_is_full_never_nags(steps in steps(true), used_0_9 in any::<bool>()) {
        live(&steps, used_0_9, false)?;
    }
}

// ------------------------------------------------------------------ the page --

/// What one invented version has: how many of each, and the conditions.
#[derive(Clone, Debug)]
struct Invented {
    is_there: bool,
    from_0_9: bool,
    security: bool,
    to_do: bool,
    things: Vec<Vec<OnlyFor>>,
    changed: Vec<Vec<OnlyFor>>,
    rows: Vec<Vec<OnlyFor>>,
}

const CONDITIONS: [OnlyFor; 8] = [
    OnlyFor::English,
    OnlyFor::German,
    OnlyFor::Trash,
    OnlyFor::EarlierVersions,
    OnlyFor::MasterPassword,
    OnlyFor::Sap,
    OnlyFor::Sharepoint,
    OnlyFor::Unknown,
];

fn invented() -> impl Strategy<Value = Invented> {
    let conditions = |most: usize| {
        let one = prop::sample::select(CONDITIONS.to_vec());
        prop::collection::vec(prop::collection::vec(one, 0..3), 0..most)
    };
    (
        prop::bool::weighted(0.9),
        prop::bool::weighted(0.2),
        prop::bool::weighted(0.3),
        prop::bool::weighted(0.3),
        conditions(3),
        conditions(5),
        conditions(5),
    )
        .prop_map(
            |(is_there, from_0_9, security, to_do, things, changed, rows)| Invented {
                is_there,
                from_0_9,
                security,
                to_do,
                things,
                changed,
                rows,
            },
        )
}

/// "1.0.1 row 3", in both languages.
fn text(version: &str, what: &str, at: usize) -> Value {
    json!({"de": format!("{version} {what} {at}"), "en": format!("{version} {what} {at}")})
}

fn words(all: &[Invented]) -> Vec<Release> {
    let is_a_release = |name: &str| !name.contains('-');
    let versions = VERSIONS.iter().filter(|name| is_a_release(name)).zip(all);
    let news = versions.filter(|(_, it)| it.is_there).map(|(name, it)| {
        let conditional = |what: &str, all: &[Vec<OnlyFor>]| -> Vec<Value> {
            let with_condition = |(at, only): (usize, &Vec<OnlyFor>)| {
                let called = text(name, "name", at);
                json!({"id": "security", "name": called, "label": called, "text": text(name, what, at),
                    "only_for": only, "open": "text_size"})
            };
            all.iter().enumerate().map(with_condition).collect()
        };
        let mut news = json!({
            "version": name,
            "headline": text(name, "headline", 0),
            "changed": conditional("changed", &it.changed),
            "rows": conditional("row", &it.rows),
            "things": conditional("thing", &it.things),
        });
        let hole = json!({"title": text(name, "hole", 0), "text": text(name, "hole", 1)});
        // The first is the same for all of them.
        let to_do = json!([text("Every", "Mac", 0), text(name, "to do", 1)]);
        if it.from_0_9 {
            news["from_0_9"] = json!({"sentence": text(name, "from 0.9", 0), "security": hole,
                "to_do": to_do});
        }
        if it.security {
            news["security"] = hole;
        }
        if it.to_do {
            news["to_do"] = to_do;
        }
        if it.to_do || !it.things.is_empty() || !it.changed.is_empty() {
            news["sentence"] = text(name, "sentence", 0);
        }
        news
    });
    from_manifest(news.collect())
}

fn vaults() -> impl Strategy<Value = Vec<VaultFacts>> {
    let one =
        any::<[bool; 5]>().prop_map(|[trash, earlier, password, sap, sharepoint]| VaultFacts {
            trash,
            earlier_versions: earlier,
            master_password: password,
            sap,
            sharepoint,
        });
    prop::collection::vec(one, 0..4)
}

/// Whether a sentence with these conditions is true for somebody. The vaults
/// that are left after each of them have all of it.
fn is_true(only: &[OnlyFor], german: bool, vaults: &[VaultFacts]) -> bool {
    let locked = vaults.is_empty();
    let mut left = vaults.to_vec();
    for condition in only {
        match condition {
            OnlyFor::English if german => return false,
            OnlyFor::German if !german => return false,
            OnlyFor::English | OnlyFor::German => {}
            OnlyFor::Trash => left.retain(|vault| vault.trash),
            OnlyFor::EarlierVersions => left.retain(|vault| vault.earlier_versions),
            OnlyFor::MasterPassword => left.retain(|vault| vault.master_password),
            OnlyFor::Sap => left.retain(|vault| vault.sap),
            OnlyFor::Sharepoint => left.retain(|vault| vault.sharepoint),
            OnlyFor::Unknown => return false,
        }
    }
    let said_while_locked = [OnlyFor::English, OnlyFor::German, OnlyFor::MasterPassword];
    !left.is_empty() || locked && only.iter().all(|it| said_while_locked.contains(it))
}

/// The version and the number a text of [`text`] comes from.
fn origin(text: &str) -> (Version, usize) {
    let mut parts = text.split(' ');
    let version = parts.next().and_then(|name| Version::parse(name).ok());
    let at = parts.next_back().and_then(|at| at.parse().ok());
    (version.expect("a version"), at.expect("a number"))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(3_000))]

    #[test]
    fn nobody_reads_what_is_not_true_for_them(
        all in prop::collection::vec(invented(), VERSIONS.len() - 1),
        running in 0..VERSIONS.len(),
        before in prop_oneof![
            1 => Just(Before::None),
            2 => Just(Before::V0_9),
            1 => Just(Before::Unknown),
            4 => (1..VERSIONS.len()).prop_map(|at| Before::Version(version(at))),
        ],
        german in any::<bool>(),
        vaults in vaults(),
    ) {
        let words = words(&all);
        let releases: Vec<&str> = VERSIONS.iter().copied().filter(|name| !name.contains('-')).collect();
        let of = |version: &Version| {
            let name = version.to_string();
            &all[releases.iter().position(|it| *it == name).expect("a release")]
        };
        let running = version(running);
        let now = release(&running);
        let language = if german { Language::German } else { Language::English };
        let Page { head, notices, to_do, changed, things, rows, earlier, version: shown } =
            page(&running, &before, &words, Reader { language, vaults: &vaults });
        prop_assert_eq!(&shown, &running);

        // Which versions the page is about.
        let had = match &before {
            Before::Version(before) if release(before) < now => Some(release(before)),
            _ => None,
        };
        let is_since = |version: &Version| match &had {
            Some(had) => version > had && *version <= now,
            None if before == Before::V0_9 => {
                *version == now || (*version <= now && version.major >= 1)
            }
            None if before == Before::None => *version <= now,
            None => *version == now,
        };
        let since: Vec<&Release> = words.iter().filter(|words| is_since(&words.version)).collect();

        // Every sentence is true, and no true one is missing.
        for (what, texts) in [
            ("row", rows.iter().map(|row| &row.text).collect::<Vec<_>>()),
            ("thing", things.iter().map(|thing| &thing.text).collect()),
            ("changed", changed.iter().map(|change| &change.text).collect()),
        ] {
            let conditions = |version: &Version| {
                let words = of(version);
                match what {
                    "row" => &words.rows,
                    "thing" => &words.things,
                    _ => &words.changed,
                }
            };
            for text in &texts {
                let (version, at) = origin(text);
                prop_assert!(is_since(&version), "{} for {:?}", text, &before);
                prop_assert!(is_true(&conditions(&version)[at], german, &vaults), "{}", text);
            }
            if before != Before::None && had.is_some() {
                let true_ones: usize = since.iter()
                    .map(|words| conditions(&words.version).iter()
                        .filter(|only| is_true(only, german, &vaults)).count())
                    .sum();
                prop_assert_eq!(texts.len(), true_ones, "{}", what);
            }
        }

        // What is left to do stands there once, and never beside a sentence
        // that says there is nothing.
        let mut left: Vec<&String> = notices.iter().flat_map(|notice| &notice.to_do).collect();
        prop_assert!(left.is_empty() || to_do.is_empty(), "in one place");
        left.extend(&to_do);
        let from_0_9 = before == Before::V0_9;
        let asks = |words: &Invented| words.to_do || (from_0_9 && words.from_0_9);
        let has_to_do = before != Before::None && since.iter().any(|words| asks(of(&words.version)));
        prop_assert_eq!(!left.is_empty(), has_to_do);
        let once: std::collections::BTreeSet<_> = left.iter().collect();
        prop_assert_eq!(once.len(), left.len());

        // Every hole that was closed since has a notice.
        let closed: usize = since.iter()
            .map(|words| of(&words.version))
            .map(|it| usize::from(it.security) + usize::from(from_0_9 && it.from_0_9))
            .sum();
        prop_assert_eq!(notices.len(), if before == Before::None { 0 } else { closed });

        // Ferris is there when all is well, and not beside anything else.
        let ferris = matches!(head, Head::Started | Head::Moved(_) | Head::Swept);
        prop_assert!(!ferris || (left.is_empty() && notices.is_empty()));
        let is_different = !things.is_empty() || !changed.is_empty();
        prop_assert!(is_different || !matches!(head, Head::Moved(_)));
        prop_assert!(!is_different || head != Head::Swept);
        if before == Before::None {
            prop_assert_eq!(&head, &Head::Started);
            prop_assert!(changed.is_empty(), "nothing was different for them");
        }
        if let Head::Since(version) = &head {
            prop_assert_eq!(Before::Version(version.clone()), before.clone());
            prop_assert!(since.len() > 1);
        }

        // While everything is locked there is no button.
        if vaults.is_empty() {
            prop_assert!(rows.iter().all(|row| row.open.is_none()));
            prop_assert!(things.iter().all(|thing| !thing.has_button));
        }

        // The updates before are the ones that are not on the page already.
        prop_assert!(earlier.len() <= 6);
        prop_assert!(earlier.is_sorted_by(|newer, older| newer.version > older.version));
        for update in &earlier {
            prop_assert!(update.version < now);
            let is_on_the_page = rows.iter().any(|row| origin(&row.text).0 == update.version);
            prop_assert!(!is_on_the_page);
            for text in &update.texts {
                let (version, at) = origin(&text.text);
                prop_assert_eq!(&version, &update.version);
                let words = of(&version);
                if text.text.contains(" row ") {
                    prop_assert!(is_true(&words.rows[at], german, &vaults));
                } else if text.text.contains(" thing ") {
                    prop_assert!(is_true(&words.things[at], german, &vaults));
                }
            }
        }
    }
}
