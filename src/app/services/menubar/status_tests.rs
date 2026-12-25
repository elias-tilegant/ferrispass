//! What the menu bar item says about the copy on the clipboard and about the
//! vaults: the level, the name and its value, and the menu's lines and rows.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use chrono::Local;
use gpui::TestAppContext;
use zeroize::Zeroizing;

use super::compose::LEVELS;
use super::copy::OurCopy;
use super::menu::{self, Facts, row_id};
use super::tests::{SHOWS, choose};
use super::*;
use crate::app::registry::{self, CommandCtx, Surface};
use crate::app::services::clipboard::{ClipboardService, Countdown};
use crate::app::{SyncOverview, SyncStatus, SyncTrouble};
use crate::clipboard::{AccessBehavior, fake::FakePasteboard};
use crate::i18n::{Language, shown_in};
use crate::keepass::{VaultDocument, repository::snapshot_from_database};
use crate::platform::status_item::fake::{self, Step};
use crate::platform::status_item::{Menu, MenuRow};
use crate::tr;
use ::keepass::db::{Database, fields};

const SECOND: Duration = Duration::from_secs(1);
const SECRET: &str = "SENTINEL-SECRET-7Qx";

/// The item over one unlocked vault, without a window.
struct Bench {
    state: Entity<AppState>,
    pasteboard: FakePasteboard,
}

fn vault(name: &str) -> PathBuf {
    format!("/nonexistent/ferrispass-menubar-tests/SENTINEL-FOLDER-7Qx/{name}.kdbx").into()
}

fn marked_document() -> VaultDocument {
    let mut db = Database::new();
    {
        let mut root = db.root_mut();
        root.name = "SENTINEL-CUSTOMER-7Qx".into();
        let mut entry = root.add_entry();
        entry.set_unprotected(fields::TITLE, "SENTINEL-TITLE-7Qx");
        entry.set_unprotected(fields::USERNAME, "SENTINEL-USER-7Qx");
        entry.set_unprotected(fields::URL, "https://sentinel-url-7qx.invalid");
    }
    let snapshot = snapshot_from_database(&db);
    VaultDocument::new(db, snapshot, "pw".into(), None)
}

fn bench(cx: &mut TestAppContext) -> Bench {
    let bench = without_item(cx);
    bench.unlock("SENTINEL-VAULT-7Qx", cx);
    bench.install(cx);
    bench
}

fn without_item(cx: &mut TestAppContext) -> Bench {
    let pasteboard = FakePasteboard::new(AccessBehavior::Default);
    fake::reset();
    fake::enable();
    cx.update(|cx| {
        ClipboardService::install_for_test(cx, Box::new(pasteboard.clone()));
    });
    Bench {
        state: cx.new(|_| AppState::default()),
        pasteboard,
    }
}

impl Bench {
    fn install(&self, cx: &mut TestAppContext) {
        cx.update(|cx| install(self.state.clone(), cx));
        cx.run_until_parked();
    }

    fn unlock(&self, name: &str, cx: &mut TestAppContext) {
        self.state.update(cx, |state, cx| {
            state.park_for_test();
            state.open_for_test(vault(name), marked_document());
            cx.notify();
        });
        cx.run_until_parked();
    }

    fn lock(&self, cx: &mut TestAppContext) {
        self.state.update(cx, |state, cx| {
            let _ = state.lock_vault(cx);
        });
        cx.run_until_parked();
    }

    /// The vault was last synced `minutes` ago.
    fn synced(&self, name: &str, minutes: i64, cx: &mut TestAppContext) {
        let status = SyncStatus::Synced {
            at: Local::now() - chrono::Duration::minutes(minutes),
            auto_merged: 0,
        };
        self.state.update(cx, |state, cx| {
            state.sync_for_test(&vault(name), status, cx);
        });
        cx.run_until_parked();
    }

    fn copy(&self, clear_after: Option<Duration>, cx: &mut TestAppContext) {
        copy(clear_after, cx);
    }
}

fn copy(clear_after: Option<Duration>, cx: &mut TestAppContext) {
    cx.update(|cx| {
        ClipboardService::handle(cx).update(cx, |service, cx| {
            let secret = Zeroizing::new(SECRET.to_string());
            service.write_secret(secret, clear_after, cx).unwrap();
        });
    });
    cx.run_until_parked();
}

fn pass(time: Duration, cx: &mut TestAppContext) {
    cx.executor().advance_clock(time);
    cx.run_until_parked();
}

/// The last image, as whether it is locked and how full it is.
fn image() -> (bool, u8) {
    images().last().copied().expect("an image")
}

fn images() -> Vec<(bool, u8)> {
    fake::steps()
        .into_iter()
        .filter_map(|step| match step {
            Step::SetImage { locked, fill } => Some((locked, fill)),
            _ => None,
        })
        .collect()
}

fn values() -> Vec<Option<String>> {
    fake::steps()
        .into_iter()
        .filter_map(|step| match step {
            Step::SetValue(value) => Some(value),
            _ => None,
        })
        .collect()
}

fn value() -> Option<String> {
    values().pop().flatten()
}

fn name() -> String {
    fake::labels().pop().expect("a name")
}

/// The menu as it opens now, closed again.
fn menu_now(cx: &mut TestAppContext) -> Menu {
    fake::right_click();
    let menu = fake::open_menu().expect("the open menu");
    fake::dismiss_menu();
    cx.run_until_parked();
    menu
}

fn labels(menu: &Menu) -> Vec<Vec<&str>> {
    menu.groups
        .iter()
        .map(|group| group.iter().map(|row| row.label.as_str()).collect())
        .collect()
}

fn row(menu: &Menu, command: CommandId) -> Option<&MenuRow> {
    menu.groups
        .iter()
        .flatten()
        .find(|row| row.id == row_id(command))
}

// The level.

/// Eight steps divide whatever time the settings give, down to the last
/// moment, and no moment of it has none.
#[test]
fn eight_steps_divide_the_time_the_settings_give() {
    let started = Instant::now();
    for seconds in [1, 5, 10, 30, 60, 600, 86_400] {
        let whole = Duration::from_secs(seconds);
        let copy = OurCopy::Running(Countdown {
            started,
            deadline: started + whole,
        });
        let eighth = whole / u32::from(LEVELS);
        for step in 0..LEVELS {
            let from = started + eighth * u32::from(step);
            let level = LEVELS - step;
            assert_eq!(copy.level(from), level, "{seconds} s, start of {level}");
            let last = from + eighth - Duration::from_nanos(1);
            assert_eq!(copy.level(last), level, "{seconds} s, end of {level}");
        }
        assert_eq!(copy.level(started + whole), 0);
        assert_eq!(copy.level(started + whole * 2), 0);
    }
    assert_eq!(OurCopy::Kept.level(started), LEVELS);
    assert_eq!(OurCopy::None.level(started), 0);
    // A time of nothing has no level, and none that divides by zero.
    let over = OurCopy::Running(Countdown {
        started,
        deadline: started,
    });
    assert_eq!(over.level(started), 0);
    assert_eq!(over.seconds(started), None);
}

#[gpui::test]
fn the_level_runs_down_with_the_copy(cx: &mut TestAppContext) {
    let bench = bench(cx);
    assert_eq!(image(), (false, 0));
    bench.copy(Some(SECOND * 10), cx);
    for _ in 0..10 {
        pass(SECOND, cx);
    }
    assert_eq!(bench.pasteboard.ledger().clears, 1);
    let levels: Vec<_> = images().into_iter().map(|(_, fill)| fill).collect();
    assert_eq!(levels, [0, 8, 7, 6, 5, 4, 3, 2, 1, 0]);
    assert!(!fake::misuse());
}

/// However finely the time passes, and whatever the vaults do meanwhile, two
/// redraws of the countdown are at least a second apart, and a step that
/// takes longer than a second is drawn once.
#[gpui::test]
fn the_level_is_redrawn_at_most_once_a_second_and_only_for_a_new_step(cx: &mut TestAppContext) {
    let bench = bench(cx);
    for (seconds, redraws) in [(3_u32, 3_usize), (5, 5), (60, 8)] {
        bench.copy(Some(SECOND * seconds), cx);
        let mut drawn = images().len();
        let start = drawn;
        let mut last = Duration::ZERO;
        for tenth in 1..=seconds * 10 {
            pass(SECOND / 10, cx);
            bench.state.update(cx, |_, cx| cx.notify());
            cx.run_until_parked();
            let now = images().len();
            if now != drawn {
                let at = SECOND * tenth / 10;
                assert_eq!(now, drawn + 1, "{seconds} s at {at:?}");
                assert!(at - last >= SECOND, "{seconds} s at {at:?}");
                (drawn, last) = (now, at);
            }
        }
        assert_eq!(image(), (false, 0));
        assert_eq!(drawn - start, redraws, "{seconds} s");
        let shown = images();
        assert!(shown.windows(2).all(|two| two[0] != two[1]));
    }
}

fn looks(bench: &Bench) -> usize {
    bench.pasteboard.ledger().change_count_calls
}

#[gpui::test]
fn nothing_runs_without_a_copy(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let quiet = |cx: &mut TestAppContext| {
        let (before, steps) = (looks(&bench), fake::steps());
        for _ in 0..120 {
            pass(SECOND, cx);
        }
        assert_eq!(looks(&bench), before);
        assert_eq!(fake::steps(), steps);
        assert!(!cx.read(|cx| {
            let listener = cx.global::<Listener>();
            listener._follower.read(cx).is_looking()
        }));
    };
    quiet(cx);
    bench.copy(Some(SECOND * 5), cx);
    pass(SECOND * 5, cx);
    assert_eq!(image(), (false, 0));
    quiet(cx);
    // Gone because something newer is there, and not because it was cleared.
    bench.copy(None, cx);
    bench.pasteboard.foreign_write("theirs");
    pass(SECOND, cx);
    quiet(cx);
}

#[gpui::test]
fn a_copy_that_stays_shows_the_full_level_and_no_countdown(cx: &mut TestAppContext) {
    let bench = bench(cx);
    bench.copy(None, cx);
    let steps = fake::steps();
    assert_eq!(image(), (false, LEVELS));
    assert_eq!(name(), "FerrisPass, something copied is on the clipboard");
    assert_eq!(value(), None);
    for _ in 0..600 {
        pass(SECOND, cx);
    }
    assert_eq!(fake::steps(), steps, "nothing is drawn or said again");
    let menu = menu_now(cx);
    assert_eq!(
        row(&menu, CommandId::APP_CLEAR_COPY).unwrap().label,
        "Clear clipboard now"
    );
}

/// Whenever another app copies something, a second later at most the level,
/// the name, the value and the row are gone, and what it copied is untouched.
#[gpui::test]
fn the_level_goes_within_a_second_when_another_app_copies(cx: &mut TestAppContext) {
    let bench = bench(cx);
    for clear_after in [Some(SECOND * 60), None] {
        for after in [0, 1, 500, 999, 1000, 7300] {
            bench.copy(clear_after, cx);
            pass(Duration::from_millis(after), cx);
            assert!(image().1 > 0);
            bench.pasteboard.foreign_write("theirs");
            let mut waited = Duration::ZERO;
            while image().1 > 0 {
                pass(SECOND / 10, cx);
                waited += SECOND / 10;
                assert!(waited <= SECOND, "{clear_after:?} after {after} ms");
            }
            assert_eq!(name(), "FerrisPass, unlocked");
            assert_eq!(value(), None);
            assert!(row(&menu_now(cx), CommandId::APP_CLEAR_COPY).is_none());
            assert_eq!(bench.pasteboard.ledger().text.as_deref(), Some("theirs"));
        }
    }
}

#[gpui::test]
fn a_new_copy_starts_the_level_again(cx: &mut TestAppContext) {
    let bench = bench(cx);
    bench.copy(Some(SECOND * 8), cx);
    pass(SECOND * 5, cx);
    let low = image().1;
    assert!(low < LEVELS);
    bench.copy(Some(SECOND * 80), cx);
    assert_eq!(image(), (false, LEVELS));
    pass(SECOND * 5, cx);
    assert_eq!(image(), (false, LEVELS));
    assert_eq!(value().as_deref(), Some("75 seconds left"));
}

#[gpui::test]
fn a_locked_item_shows_no_level(cx: &mut TestAppContext) {
    let bench = bench(cx);
    bench.copy(Some(SECOND * 60), cx);
    bench.lock(cx);
    assert_eq!(image(), (true, 0));
    assert_eq!(name(), "FerrisPass, locked");
    assert_eq!(value(), None);
}

/// The follower asks for the change count and for nothing else. The fake
/// counts every other question.
#[gpui::test]
fn the_item_never_reads_the_clipboard(cx: &mut TestAppContext) {
    let bench = bench(cx);
    bench.copy(Some(SECOND * 20), cx);
    for _ in 0..5 {
        pass(SECOND, cx);
        menu_now(cx);
    }
    bench.pasteboard.foreign_write("theirs");
    pass(SECOND, cx);
    menu_now(cx);
    {
        let ledger = bench.pasteboard.ledger();
        assert_eq!(ledger.content_reads, 0);
        assert_eq!(ledger.has_own_marker_calls, 0);
        assert_eq!(ledger.access_behavior_calls, 0);
        assert_eq!((ledger.writes, ledger.clear_attempts), (1, 0));
    }

    // Nor does it have another way to the clipboard than the service.
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/app/services/menubar");
    for file in ["mod.rs", "follow.rs", "copy.rs", "menu.rs", "compose.rs"] {
        let source = std::fs::read_to_string(dir.join(file)).unwrap();
        let code = crate::ui::ds::components::probe::code_only(&source);
        for call in [
            "asteboard",
            "crate::clipboard",
            "write_secret",
            "read_from_clipboard",
            "write_to_clipboard",
            "has_pending",
        ] {
            assert!(!code.contains(call), "{file} has {call}");
        }
    }
}

// The name and its value.

#[gpui::test]
fn the_name_stays_while_the_seconds_are_the_value(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let before = fake::labels().len();
    bench.copy(Some(SECOND * 10), cx);
    for _ in 0..10 {
        pass(SECOND, cx);
    }
    let names = fake::labels().split_off(before);
    let (last, counting) = names.split_last().unwrap();
    assert_eq!(counting.len(), 8);
    for name in counting {
        assert_eq!(name, "FerrisPass, something copied is on the clipboard");
    }
    assert_eq!(last, "FerrisPass, unlocked");

    let expected: Vec<_> = (2..=10)
        .rev()
        .map(|left| Some(format!("{left} seconds left")))
        .chain([Some("1 second left".to_string()), None])
        .collect();
    assert_eq!(values(), expected);
}

#[gpui::test]
fn the_name_and_the_value_speak_german(cx: &mut TestAppContext) {
    shown_in::with(Language::German, || {
        let bench = bench(cx);
        assert_eq!(name(), "FerrisPass, entsperrt");
        bench.copy(Some(SECOND * 2), cx);
        assert_eq!(name(), "FerrisPass, Kopiertes in der Zwischenablage");
        assert_eq!(value().as_deref(), Some("noch 2 Sekunden"));
        pass(SECOND, cx);
        assert_eq!(value().as_deref(), Some("noch 1 Sekunde"));
        bench.lock(cx);
        assert_eq!(name(), "FerrisPass, gesperrt");
    });
}

// The menu.

fn facts_with_everything(now: Instant) -> Facts {
    Facts {
        unlocked: 2,
        sync: SyncOverview {
            syncs: true,
            synced: Some(Local::now() - chrono::Duration::minutes(3)),
            trouble: None,
        },
        copy: OurCopy::Running(Countdown {
            started: now,
            deadline: now + SECOND * 7,
        }),
    }
}

#[test]
fn the_menu_reads_from_top_to_bottom_in_both_languages() {
    let now = Instant::now();
    let facts = facts_with_everything(now);
    let menu = menu::build(&facts, now, Local::now());
    assert_eq!(menu.status, ["2 vaults open", "Synced 3 minutes ago"]);
    assert_eq!(
        labels(&menu),
        [
            vec!["Quick Access", "Open FerrisPass"],
            vec![
                "Sync now",
                "Clear clipboard now (7 seconds left)",
                "Lock everything"
            ],
            vec!["Settings", "Quit"],
        ]
    );
    assert!(
        menu.groups
            .iter()
            .flatten()
            .all(|row| row.enabled && row.hint.is_none())
    );

    let locked = Facts {
        unlocked: 0,
        copy: OurCopy::None,
        ..facts
    };
    shown_in::with(Language::German, || {
        let menu = menu::build(&facts, now, Local::now());
        assert_eq!(
            menu.status,
            ["2 Tresore offen", "Vor 3 Minuten abgeglichen"]
        );
        assert_eq!(
            labels(&menu),
            [
                vec!["Schnellzugriff", "FerrisPass öffnen"],
                vec![
                    "Jetzt abgleichen",
                    "Zwischenablage jetzt leeren (noch 7 Sekunden)",
                    "Alles sperren"
                ],
                vec!["Einstellungen", "Beenden"],
            ]
        );
        let menu = menu::build(&locked, now, Local::now());
        assert_eq!(
            menu.status,
            ["Alle Tresore gesperrt", "Vor 3 Minuten abgeglichen"]
        );
        let sync = row(&menu, CommandId::APP_SYNC_NOW).unwrap();
        assert!(!sync.enabled);
        assert_eq!(
            sync.hint.as_deref(),
            Some("Zum Abgleichen einen Tresor entsperren")
        );
    });
    let menu = menu::build(&locked, now, Local::now());
    assert_eq!(menu.status, ["All vaults locked", "Synced 3 minutes ago"]);
    assert_eq!(
        labels(&menu),
        [
            vec!["Quick Access", "Open FerrisPass"],
            vec!["Sync now"],
            vec!["Settings", "Quit"],
        ]
    );
}

/// "Synced 3 minutes ago" alone would hide that a change since then has not
/// reached the cloud.
#[test]
fn what_is_wrong_with_the_sync_takes_the_place_of_its_time() {
    let now = Instant::now();
    let line = |trouble, syncs| {
        let mut facts = facts_with_everything(now);
        facts.sync.trouble = Some(trouble);
        facts.sync.syncs = syncs;
        menu::build(&facts, now, Local::now()).status
    };
    for (trouble, english, german) in [
        (
            SyncTrouble::Failed,
            "Last sync failed",
            "Letzter Abgleich fehlgeschlagen",
        ),
        (
            SyncTrouble::Waits,
            "Sync is waiting for you",
            "Der Abgleich wartet auf dich",
        ),
    ] {
        assert_eq!(line(trouble, true), ["2 vaults open", english]);
        shown_in::with(Language::German, || {
            assert_eq!(line(trouble, true), ["2 Tresore offen", german]);
        });
        assert_eq!(line(trouble, false), ["2 vaults open"]);
    }
}

#[test]
fn the_time_since_the_last_sync_is_given_in_its_largest_unit() {
    let today = Local::now();
    let line = |seconds| {
        let facts = Facts {
            unlocked: 1,
            sync: SyncOverview {
                syncs: true,
                synced: Some(today - chrono::Duration::seconds(seconds)),
                trouble: None,
            },
            ..Default::default()
        };
        let menu = menu::build(&facts, Instant::now(), today);
        assert_eq!(menu.status.len(), 2);
        menu.status[1].clone()
    };
    for (seconds, english, german) in [
        (-90, "Synced just now", "Gerade abgeglichen"),
        (0, "Synced just now", "Gerade abgeglichen"),
        (59, "Synced just now", "Gerade abgeglichen"),
        (60, "Synced 1 minute ago", "Vor 1 Minute abgeglichen"),
        (3_599, "Synced 59 minutes ago", "Vor 59 Minuten abgeglichen"),
        (3_600, "Synced 1 hour ago", "Vor 1 Stunde abgeglichen"),
        (86_399, "Synced 23 hours ago", "Vor 23 Stunden abgeglichen"),
        (86_400, "Synced 1 day ago", "Vor 1 Tag abgeglichen"),
        (259_200, "Synced 3 days ago", "Vor 3 Tagen abgeglichen"),
    ] {
        assert_eq!(line(seconds), english);
        shown_in::with(Language::German, || assert_eq!(line(seconds), german));
    }
}

#[test]
fn the_rows_are_the_status_menu_commands_in_table_order() {
    let now = Instant::now();
    let menu = menu::build(&facts_with_everything(now), now, Local::now());
    let context = CommandCtx {
        locked: false,
        selection: None,
        query_empty: true,
    };
    let expected: Vec<_> = registry::for_surface(Surface::StatusMenu, &context)
        .map(|(spec, _)| (row_id(spec.id), (spec.label)().to_string()))
        .collect();
    let rows: Vec<_> = menu.groups.iter().flatten().collect();
    assert_eq!(rows.len(), expected.len());
    for (row, (id, label)) in rows.iter().zip(&expected) {
        assert_eq!(row.id, *id);
        // The row that clears the copy adds the seconds to its word.
        assert!(row.label.starts_with(label), "{} for {label}", row.label);
        assert_eq!(menu::command_for(*id).map(row_id), Some(*id));
    }
    assert_eq!(
        rows.iter().map(|row| row.key).collect::<Vec<_>>(),
        [None, None, None, None, Some('l'), Some(','), Some('q')]
    );
    let mut ids: Vec<_> = rows.iter().map(|row| row.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), rows.len(), "a tag stands for one command");
    assert_eq!(menu::command_for(0), None);
    assert_eq!(menu::command_for(u32::MAX), None);
}

/// A line or a row stands there only where it has something to say.
#[test]
fn a_vault_without_sync_and_an_empty_clipboard_leave_nothing_behind() {
    let now = Instant::now();
    let build = |facts: Facts| menu::build(&facts, now, Local::now());
    let open = build(Facts {
        unlocked: 1,
        ..Default::default()
    });
    assert_eq!(open.status, ["1 vault open"]);
    assert_eq!(
        labels(&open),
        [
            vec!["Quick Access", "Open FerrisPass"],
            vec!["Lock everything"],
            vec!["Settings", "Quit"],
        ]
    );
    // Locked, the middle group is empty and takes its separator along.
    let locked = build(Facts::default());
    assert_eq!(locked.status, ["All vaults locked"]);
    assert_eq!(
        labels(&locked),
        [
            vec!["Quick Access", "Open FerrisPass"],
            vec!["Settings", "Quit"]
        ]
    );
    // A vault that syncs and was not synced yet has a command and no time.
    let fresh = build(Facts {
        unlocked: 1,
        sync: SyncOverview {
            syncs: true,
            synced: None,
            trouble: None,
        },
        ..Default::default()
    });
    assert_eq!(fresh.status, ["1 vault open"]);
    assert!(row(&fresh, CommandId::APP_SYNC_NOW).unwrap().enabled);
}

#[gpui::test]
fn the_menu_gives_the_seconds_left_at_the_moment_it_opens(cx: &mut TestAppContext) {
    let bench = bench(cx);
    let clear = |cx: &mut TestAppContext| {
        row(&menu_now(cx), CommandId::APP_CLEAR_COPY).map(|row| row.label.clone())
    };
    assert_eq!(clear(cx), None);
    bench.copy(Some(SECOND * 10), cx);
    let set = fake::steps().len();
    assert_eq!(clear(cx).unwrap(), "Clear clipboard now (10 seconds left)");
    // Between two looks as well, and without a new menu for each second.
    pass(SECOND * 27 / 10, cx);
    assert_eq!(clear(cx).unwrap(), "Clear clipboard now (8 seconds left)");
    pass(SECOND * 64 / 10, cx);
    assert_eq!(clear(cx).unwrap(), "Clear clipboard now (1 second left)");
    let menus = fake::steps()
        .split_off(set)
        .into_iter()
        .filter(|step| matches!(step, Step::SetMenu(_)));
    assert_eq!(menus.count(), 0);
    pass(SECOND, cx);
    assert_eq!(clear(cx), None);
}

#[gpui::test]
fn the_lines_follow_the_vaults(cx: &mut TestAppContext) {
    let bench = bench(cx);
    assert_eq!(menu_now(cx).status, ["1 vault open"]);
    bench.unlock("two", cx);
    assert_eq!(menu_now(cx).status, ["2 vaults open"]);
    // The parked vault syncs, and the one in view does not.
    bench.synced("SENTINEL-VAULT-7Qx", 3, cx);
    let menu = menu_now(cx);
    assert_eq!(menu.status, ["2 vaults open", "Synced 3 minutes ago"]);
    assert!(row(&menu, CommandId::APP_SYNC_NOW).unwrap().enabled);

    bench.lock(cx);
    let menu = menu_now(cx);
    assert_eq!(menu.status, ["All vaults locked", "Synced 3 minutes ago"]);
    let sync = row(&menu, CommandId::APP_SYNC_NOW).unwrap();
    assert!(!sync.enabled);
    assert_eq!(sync.hint.as_deref(), Some("Unlock a vault to sync"));

    // A grey row does nothing, not even bring a window forward.
    SHOWS.set(0);
    fake::right_click();
    let index = fake::shown_menu()
        .unwrap()
        .iter()
        .position(|row| row.id == row_id(CommandId::APP_SYNC_NOW));
    fake::choose(index.unwrap());
    cx.run_until_parked();
    assert_eq!(SHOWS.get(), 0);
}

/// Right after the start nothing is unlocked, and what syncs is only on the
/// disk.
#[gpui::test]
fn sync_now_is_there_and_grey_when_the_app_starts_locked(cx: &mut TestAppContext) {
    let path = vault("synced-before-the-start");
    let config = crate::sync::config::SyncConfig::new_icloud(
        path.clone(),
        path.clone(),
        String::new(),
        String::new(),
    );
    let bench = without_item(cx);
    bench.state.update(cx, |state, _| {
        state.remember_for_test(vault("never-synced"));
    });
    bench.install(cx);
    assert!(row(&menu_now(cx), CommandId::APP_SYNC_NOW).is_none());

    crate::sync::config::save(&config).unwrap();
    bench.state.update(cx, |state, _| {
        state.remember_for_test(path.clone());
    });
    // The next lock looks again.
    bench.unlock("local", cx);
    assert!(row(&menu_now(cx), CommandId::APP_SYNC_NOW).is_none());
    bench.lock(cx);
    let menu = menu_now(cx);
    std::fs::remove_file(crate::sync::config::config_path_for(&path).unwrap()).unwrap();
    assert_eq!(menu.status, ["All vaults locked"]);
    assert!(!row(&menu, CommandId::APP_SYNC_NOW).unwrap().enabled);
}

// What the rows do.

#[gpui::test]
fn clear_copy_now_clears_ours_and_leaves_the_panel_open(cx: &mut TestAppContext) {
    let app = super::tests::setup(cx);
    app.open_panel(cx);
    copy(None, cx);
    assert!(cx.update(|cx| ClipboardService::handle(cx).read(cx).copy_is_current()));
    SHOWS.set(0);
    choose(cx, CommandId::APP_CLEAR_COPY);
    assert!(!cx.update(|cx| ClipboardService::handle(cx).read(cx).has_pending()));
    assert_eq!(image(), (false, 0));
    assert!(cx.update(|cx| panel::is_open(cx)));
    assert_eq!(SHOWS.get(), 0);
    assert!(row(&menu_now(cx), CommandId::APP_CLEAR_COPY).is_none());
}

/// The clipboard belongs to the app, so the command works without a main
/// window as well.
#[gpui::test]
fn clear_copy_now_needs_no_window(cx: &mut TestAppContext) {
    let bench = bench(cx);
    bench.copy(Some(SECOND * 30), cx);
    choose(cx, CommandId::APP_CLEAR_COPY);
    assert_eq!(bench.pasteboard.ledger().clears, 1);
    assert_eq!(bench.pasteboard.ledger().text, None);
    assert_eq!(image(), (false, 0));
}

#[gpui::test]
fn clear_copy_now_leaves_what_another_app_copied(cx: &mut TestAppContext) {
    let bench = bench(cx);
    bench.copy(Some(SECOND * 30), cx);
    fake::right_click();
    cx.run_until_parked();
    let index = fake::shown_menu()
        .unwrap()
        .iter()
        .position(|row| row.id == row_id(CommandId::APP_CLEAR_COPY))
        .unwrap();
    bench.pasteboard.foreign_write("theirs");
    fake::choose(index);
    cx.run_until_parked();
    assert_eq!(bench.pasteboard.ledger().clears, 0);
    assert_eq!(bench.pasteboard.ledger().text.as_deref(), Some("theirs"));
    assert_eq!(image(), (false, 0));
}

#[gpui::test]
fn sync_now_starts_a_sync_in_the_background(cx: &mut TestAppContext) {
    let app = super::tests::setup(cx);
    let path = app
        .state
        .read_with(cx, |state, _| state.unlocked_paths()[0].clone());
    let set = |status: SyncStatus, cx: &mut TestAppContext| {
        app.state
            .update(cx, |state, cx| state.sync_for_test(&path, status, cx));
        cx.run_until_parked();
    };
    set(SyncStatus::Idle, cx);
    app.open_panel(cx);
    SHOWS.set(0);
    choose(cx, CommandId::APP_SYNC_NOW);
    // There is no file behind the vault, so the sync ran and failed.
    app.state.read_with(cx, |state, _| {
        assert!(matches!(state.sync_status(), SyncStatus::Failed(_)));
    });
    assert!(cx.update(|cx| panel::is_open(cx)));
    assert_eq!(SHOWS.get(), 0);

    // A sign-in that expired needs the user, where the sign-in is.
    set(SyncStatus::Reconnect { detail: None }, cx);
    choose(cx, CommandId::APP_SYNC_NOW);
    assert!(!cx.update(|cx| panel::is_open(cx)));
    assert_eq!(SHOWS.get(), 1);
}

/// A question that came up in the background stands there as a sync that
/// failed. The first pick already brings the window to it.
#[gpui::test]
fn sync_now_brings_a_waiting_question_forward(cx: &mut TestAppContext) {
    let app = super::tests::setup(cx);
    let path = app
        .state
        .read_with(cx, |state, _| state.unlocked_paths()[0].clone());
    let settings = |cx: &mut TestAppContext| {
        app.state.read_with(cx, |state, _| {
            matches!(state.overlay(), crate::app::Overlay::Settings)
        })
    };
    for (cost, shows) in [(false, 1), (true, 2)] {
        app.state.update(cx, |state, cx| {
            state.sync_for_test(&path, SyncStatus::Idle, cx);
            if cost {
                state.ask_about_cost_for_test(&path, cx);
            } else {
                state.put_off_conflict_for_test(&path, cx);
            }
        });
        cx.run_until_parked();
        app.open_panel(cx);
        if !cost {
            SHOWS.set(0);
        }
        choose(cx, CommandId::APP_SYNC_NOW);
        assert!(!cx.update(|cx| panel::is_open(cx)));
        assert_eq!(SHOWS.get(), shows);
        // The cost is allowed in the sync settings, and nowhere else.
        assert_eq!(settings(cx), cost);
    }
}

// Names.

/// Everything the item was ever given, in either language, with a vault, a
/// folder, a customer, an entry, a sync account, a remote file and a secret
/// that each carry a marker.
#[gpui::test]
fn no_name_from_a_vault_reaches_the_item_or_its_menu(cx: &mut TestAppContext) {
    for language in Language::ALL {
        shown_in::with(language, || {
            let mut cx = cx.new_app();
            let cx = &mut cx;
            let bench = bench(cx);
            let mut menus = vec![menu_now(cx)];
            bench.unlock("SENTINEL-OTHER-7Qx", cx);
            bench.synced("SENTINEL-OTHER-7Qx", 3, cx);
            bench.synced("SENTINEL-VAULT-7Qx", 90, cx);
            menus.push(menu_now(cx));
            bench.copy(Some(SECOND * 10), cx);
            pass(SECOND * 3, cx);
            menus.push(menu_now(cx));
            choose(cx, CommandId::APP_SYNC_NOW);
            bench.state.update(cx, |state, cx| {
                let status = SyncStatus::Failed("SENTINEL-ERROR-7Qx".into());
                state.sync_for_test(&vault("SENTINEL-OTHER-7Qx"), status, cx);
            });
            cx.run_until_parked();
            menus.push(menu_now(cx));
            bench.copy(None, cx);
            menus.push(menu_now(cx));
            bench.lock(cx);
            menus.push(menu_now(cx));

            let mut texts = fake::labels();
            texts.extend(values().into_iter().flatten());
            menus.extend(fake::steps().into_iter().filter_map(|step| match step {
                Step::SetMenu(menu) => Some(menu),
                _ => None,
            }));
            for menu in menus {
                texts.extend(menu.status);
                for row in menu.groups.into_iter().flatten() {
                    texts.push(row.label);
                    texts.extend(row.hint);
                }
            }
            // Every kind of text was there to be looked at.
            for seen in [
                tr!("menubar.state.copy").to_string(),
                tr!("menubar.status.all_locked").to_string(),
                tr!("menubar.sync.unlock_first").to_string(),
                tr!("action.clear_copy.label").to_string(),
                crate::tp!("menubar.copy.left", 7).to_string(),
                crate::tp!("menubar.status.open", 2).to_string(),
                crate::tp!("menubar.status.synced.hours", 1).to_string(),
            ] {
                assert!(texts.contains(&seen), "{seen} in {texts:?}");
            }
            for text in texts {
                let text = text.to_lowercase();
                for marker in ["sentinel", "7qx", "kdbx", "nonexistent", "example"] {
                    assert!(!text.contains(marker), "{text}");
                }
            }
        });
    }
}

/// The left click is Quick Access in every state of the item.
#[gpui::test]
fn a_left_click_opens_quick_access_while_a_copy_runs(cx: &mut TestAppContext) {
    let _app = super::tests::setup(cx);
    copy(Some(SECOND * 30), cx);
    fake::click();
    cx.run_until_parked();
    assert!(cx.update(|cx| panel::is_open(cx)));
    assert!(fake::shown_menu().is_none());
}
