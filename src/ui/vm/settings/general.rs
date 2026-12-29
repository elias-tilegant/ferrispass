//! The page General: how FerrisPass looks, whether it opens at login, updates,
//! and the command for Terminal.
//!
//! The row for updates has nine states:
//!
//! | The row says | When |
//! |---|---|
//! | never looked | no look has ever come through |
//! | nothing newer, or what there was | nothing is going on, and an earlier look came through |
//! | looking | |
//! | the look failed | with the time of the last one that did come through |
//! | a version is here | |
//! | getting it | |
//! | it is ready | FerrisPass restarts only on a click |
//! | it could not be installed | |
//! | nobody knows which version is on the disk | until FerrisPass starts again |

use chrono::{DateTime, Local, TimeZone};
use gpui::{App, Entity, SharedString};

use super::{Note, Options, Switch, change, choices};
use crate::app::services::hotkeys;
use crate::app::services::settings::SettingsStore;
use crate::app::services::system_state::SystemState;
use crate::app::services::terminal_command::{CommandService, Failure, TerminalCommand};
use crate::app::settings::{ListDensity, TextSize, ThemeChoice};
use crate::app::time::wall_clock;
use crate::app::{APP_VERSION, AppState};
use crate::i18n::fmt;
use crate::news::{self, shown_text};
use crate::platform::finder;
use crate::platform::login_item::LoginItem;
use crate::tr;
use crate::update::{LastLook, Trouble, UpdateStatus};

/// Everything the page depends on.
#[derive(Clone, Debug)]
pub struct Facts {
    pub theme: ThemeChoice,
    pub text_size: TextSize,
    pub list: ListDensity,
    pub login: LoginFacts,
    pub update: UpdateStatus,
    /// The copy of the app that an install has kept is in its place.
    pub has_copy: bool,
    pub last_look: Option<LastLook>,
    pub look_at_launch: bool,
    pub command: TerminalCommand,
    pub command_busy: bool,
    pub command_failure: Option<Failure>,
    pub now: DateTime<Local>,
}

#[derive(Clone, Copy, Debug)]
pub struct LoginFacts {
    pub item: LoginItem,
    /// What was asked for and macOS did not do.
    pub refused: Option<bool>,
    /// A shortcut or the icon in the menu bar opens Quick Access.
    pub quick_access_at_hand: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct General {
    pub look: Options<ThemeChoice>,
    pub text_size: Options<TextSize>,
    pub list: Options<ListDensity>,
    /// `None` where macOS has no login items for this copy of FerrisPass.
    pub login: Option<Login>,
    pub updates: Updates,
    pub look_at_launch: Switch,
    /// Only while the command is installed.
    pub command: Option<Command>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Login {
    pub switch: Switch,
    /// The label of the button that opens the login items in System Settings,
    /// where something has to be allowed there.
    pub settings: Option<SharedString>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateAction {
    Look,
    WhatsNew,
    Install,
    Restart,
    /// Whatever failed.
    Again,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Updates {
    /// The version that runs, or the one there is to get.
    pub name: SharedString,
    pub about: Note,
    pub buttons: Vec<(UpdateAction, SharedString)>,
    /// What stands in the place of the buttons while FerrisPass works.
    pub doing: Option<SharedString>,
    /// Between 0 and 1. While a download has none, nobody knows how much
    /// there is to get.
    pub progress: Option<f32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub name: SharedString,
    pub command: &'static str,
    pub about: Note,
    pub remove: SharedString,
    /// macOS is asking for a password: the button does nothing.
    pub busy: bool,
}

impl Facts {
    pub fn read(state: &Entity<AppState>, cx: &mut App) -> Self {
        let login = LoginFacts::read(cx);
        let settings = SettingsStore::handle(cx);
        let command = CommandService::handle(cx);
        let (settings, command) = (settings.read(cx).get(), command.read(cx));
        let state = state.read(cx);
        let update = state.update_status().clone();
        Self {
            theme: settings.theme,
            text_size: settings.text_size,
            list: settings.list_density,
            login,
            has_copy: update.kept().is_some_and(finder::can_show),
            update,
            last_look: state.last_update_look().cloned(),
            look_at_launch: settings.auto_update_check_enabled,
            command: command.now().clone(),
            command_busy: command.is_busy(),
            command_failure: command.failed().cloned(),
            now: wall_clock().into(),
        }
    }

    pub fn page(&self) -> General {
        General {
            look: Options {
                name: tr!("app_settings.look.name"),
                about: None,
                choices: choices(
                    [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark],
                    self.theme,
                    look_name,
                ),
            },
            text_size: Options {
                name: tr!("app_settings.text_size.name"),
                about: None,
                choices: choices(
                    [TextSize::Standard, TextSize::Large],
                    self.text_size,
                    |size| match size {
                        TextSize::Standard => tr!("app_settings.text_size.standard"),
                        TextSize::Large => tr!("app_settings.text_size.large"),
                    },
                ),
            },
            list: Options {
                name: tr!("app_settings.list.name"),
                about: Some(tr!("app_settings.list.about")),
                choices: choices(
                    [ListDensity::TwoLines, ListDensity::Compact],
                    self.list,
                    |list| match list {
                        ListDensity::TwoLines => tr!("app_settings.list.two_lines"),
                        ListDensity::Compact => tr!("app_settings.list.compact"),
                    },
                ),
            },
            login: login(self.login),
            updates: updates(
                &self.update,
                self.has_copy,
                self.last_look.as_ref(),
                &self.now,
            ),
            look_at_launch: Switch {
                name: tr!("app_settings.updates.at_launch"),
                about: Note::plain(tr!("app_settings.updates.at_launch_about")),
                on: self.look_at_launch,
            },
            command: self.command(),
        }
    }

    fn command(&self) -> Option<Command> {
        if self.command != TerminalCommand::Installed {
            return None;
        }
        let about = if self.command_failure == Some(Failure::NotRemoved) {
            Note::bad(tr!("app_settings.terminal.not_removed"))
        } else {
            Note::plain(tr!("app_settings.terminal.about"))
        };
        Some(Command {
            name: tr!("app_settings.terminal.name"),
            command: crate::cli_install::CLI_NAME,
            about,
            remove: tr!("app_settings.terminal.remove"),
            busy: self.command_busy,
        })
    }
}

impl LoginFacts {
    pub fn read(cx: &mut App) -> Self {
        let system = SystemState::handle(cx);
        let quick_access = hotkeys::quick_access(cx).is_some();
        let settings = SettingsStore::handle(cx);
        let system = system.read(cx);
        Self {
            item: system.login_item(),
            refused: system.login_refused(),
            quick_access_at_hand: quick_access || settings.read(cx).get().menu_bar_item,
        }
    }
}

pub fn login(facts: LoginFacts) -> Option<Login> {
    let waits = facts.item == LoginItem::NeedsApproval;
    let on = match facts.item {
        LoginItem::Unavailable => return None,
        LoginItem::Off => false,
        LoginItem::On | LoginItem::NeedsApproval => true,
    };
    let about = match facts.refused {
        Some(false) if waits => Note::bad(tr!("app_settings.login.not_removed")),
        _ if waits => Note::bad(tr!("app_settings.login.needs_approval")),
        Some(true) => Note::bad(tr!("app_settings.login.not_turned_on")),
        Some(false) => Note::bad(tr!("app_settings.login.not_turned_off")),
        None if facts.quick_access_at_hand => Note::plain(tr!("app_settings.login.about")),
        None => Note::plain(tr!("app_settings.login.about_dock")),
    };
    Some(Login {
        switch: Switch {
            name: tr!("app_settings.login.name"),
            about,
            on,
        },
        settings: waits.then(|| tr!("app_settings.system_settings")),
    })
}

/// "today, 10:42", for the middle of a sentence.
fn when<Tz: TimeZone>(at: &DateTime<Tz>, now: &DateTime<Tz>) -> SharedString {
    let time = fmt::time(at);
    let days = now
        .date_naive()
        .signed_duration_since(at.date_naive())
        .num_days();
    match days {
        0 => tr!("app_settings.today", time = time),
        1 => tr!("app_settings.yesterday", time = time),
        _ => tr!("app_settings.on_day", date = fmt::date(at), time = time),
    }
}

/// When the last look was that came through.
fn last(look: &LastLook, now: &DateTime<Local>) -> SharedString {
    tr!(
        "app_settings.updates.last",
        when = when(&look.at().into(), now)
    )
}

fn sentences(all: impl IntoIterator<Item = SharedString>) -> SharedString {
    all.into_iter().collect::<Vec<_>>().join(" ").into()
}

fn updates(
    status: &UpdateStatus,
    has_copy: bool,
    look: Option<&LastLook>,
    now: &DateTime<Local>,
) -> Updates {
    let mut row = Updates {
        name: tr!("app_settings.updates.installed", version = running()),
        about: Note::plain(SharedString::default()),
        buttons: Vec::new(),
        doing: None,
        progress: None,
    };
    let again = || (UpdateAction::Again, tr!("app_settings.updates.again"));
    match status {
        UpdateStatus::Idle => {
            row.about.text = match look {
                None => tr!("app_settings.updates.never"),
                Some(look) => sentences([
                    last(look, now),
                    match look.newer_than(APP_VERSION) {
                        None => tr!("app_settings.updates.nothing_newer"),
                        Some(version) => {
                            tr!(
                                "app_settings.updates.was_there",
                                version = shown_text(version)
                            )
                        }
                    },
                ]),
            };
            row.buttons = vec![(UpdateAction::Look, tr!("app_settings.updates.check"))];
        }
        UpdateStatus::Checking => {
            row.about.text = tr!("app_settings.updates.asking");
            row.doing = Some(tr!("app_settings.updates.checking"));
        }
        UpdateStatus::LookFailed { trouble, .. } => {
            let why = match trouble {
                Trouble::NotReached => tr!("app_settings.updates.not_reached"),
                _ => tr!("app_settings.updates.not_understood"),
            };
            row.about = Note::bad(sentences(
                std::iter::once(why).chain(look.map(|look| last(look, now))),
            ));
            row.buttons = vec![again()];
        }
        UpdateStatus::Available(info) => {
            row.name = tr!(
                "app_settings.updates.found",
                version = shown_text(&info.version)
            );
            row.about.text = tr!("app_settings.updates.found_about", version = running());
            row.buttons.push((
                UpdateAction::WhatsNew,
                tr!("app_settings.updates.whats_new"),
            ));
            row.buttons
                .push((UpdateAction::Install, tr!("app_settings.updates.install")));
        }
        UpdateStatus::Downloading { info, progress } => {
            row.name = tr!("main.update.loads", version = shown_text(&info.version));
            row.about.text = tr!("app_settings.updates.loading_about");
            row.progress = (*progress > 0.0).then(|| progress.min(1.0));
            // Rounded down: 100 % stands there only when all of it is.
            row.doing = row.progress.map(|progress| {
                tr!(
                    "app_settings.updates.percent",
                    percent = (progress * 100.0).floor()
                )
            });
        }
        UpdateStatus::ReadyToRestart(info) => {
            row.name = tr!(
                "app_settings.updates.ready",
                version = shown_text(&info.version)
            );
            row.about.text = tr!("app_settings.updates.ready_about");
            row.buttons = vec![(UpdateAction::Restart, tr!("app_settings.updates.restart"))];
        }
        UpdateStatus::InstallFailed { info, trouble, .. } => {
            row.name = tr!(
                "app_settings.updates.failed",
                version = shown_text(&info.version)
            );
            row.about = Note::bad(what_went_wrong(trouble, has_copy));
            if !status.is_unresolved() {
                row.buttons = vec![again()];
            }
        }
    }
    row
}

/// Why there is no new version, and which one there still is: except when
/// nobody knows. Then it says where the copy of the app is that was kept, and
/// while it `has_copy`, what somebody can do with it.
pub(crate) fn what_went_wrong(trouble: &Trouble, has_copy: bool) -> SharedString {
    let still = || tr!("app_settings.updates.failed_about", version = running());
    match trouble {
        Trouble::NotReached => sentences([tr!("app_settings.updates.not_reached"), still()]),
        Trouble::NotVerified => sentences([tr!("app_settings.updates.not_understood"), still()]),
        Trouble::WrongPlace => sentences([tr!("app_settings.updates.wrong_place"), still()]),
        Trouble::NotReplaced => still(),
        Trouble::Unresolved { kept } => {
            let is_at = tr!("app_settings.updates.unresolved", path = kept.display());
            let put_back = has_copy.then(|| tr!("app_settings.updates.put_back"));
            sentences([is_at].into_iter().chain(put_back))
        }
    }
}

fn running() -> String {
    news::shown(&news::running())
}

pub fn choose_theme(theme: ThemeChoice, cx: &mut App) {
    change(cx, |settings| settings.theme = theme);
}

pub fn choose_text_size(size: TextSize, cx: &mut App) {
    change(cx, |settings| settings.text_size = size);
}

pub fn choose_list(list: ListDensity, cx: &mut App) {
    change(cx, |settings| settings.list_density = list);
}

pub fn switch_look_at_launch(on: bool, cx: &mut App) {
    change(cx, |settings| settings.auto_update_check_enabled = on);
}

pub(crate) fn look_name(look: ThemeChoice) -> SharedString {
    match look {
        ThemeChoice::System => tr!("app_settings.look.system"),
        ThemeChoice::Light => tr!("app_settings.look.light"),
        ThemeChoice::Dark => tr!("app_settings.look.dark"),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Duration;

    use chrono::Utc;
    use gpui::TestAppContext;

    use super::*;
    use crate::app::services::settings::{change_in_memory, keep_in_memory};
    use crate::app::time::wall_clock_for_test;
    use crate::i18n::{Language, shown_in};
    use crate::ui::vm::settings::Tone;
    use crate::update::{UpdateInfo, fake as github};

    const BOTH: [Language; 2] = [Language::English, Language::German];

    fn info(version: &str, notes: &str) -> UpdateInfo {
        UpdateInfo {
            notes: notes.into(),
            ..github::info(version)
        }
    }

    fn row(status: UpdateStatus, look: Option<&LastLook>) -> Updates {
        updates(&status, true, look, &wall_clock().into())
    }

    fn actions(row: &Updates) -> Vec<UpdateAction> {
        row.buttons.iter().map(|(action, _)| *action).collect()
    }

    fn failed(trouble: Trouble) -> UpdateStatus {
        UpdateStatus::InstallFailed {
            info: info("99.1.0", ""),
            trouble,
            reason: "os error 28".into(),
            release_changed: false,
        }
    }

    #[test]
    fn a_day_is_named_by_how_long_ago_it_is() {
        let now = Utc.with_ymd_and_hms(2026, 3, 1, 9, 10, 0).unwrap();
        for (ago, english, german) in [
            (Duration::from_secs(60), "today, 09:09", "heute, 09:09"),
            // Not twenty-four hours, and another day.
            (
                Duration::from_secs(10 * 3600),
                "yesterday, 23:10",
                "gestern, 23:10",
            ),
            (
                Duration::from_secs(48 * 3600),
                "2026-02-27, 09:10",
                "2026-02-27, 09:10",
            ),
        ] {
            let at = now - ago;
            assert_eq!(when(&at, &now), english);
            shown_in::with(Language::German, || assert_eq!(when(&at, &now), german));
        }
        // The clock of the Mac was changed.
        assert_eq!(
            when(&(now + Duration::from_secs(86_400)), &now),
            "2026-03-02, 09:10"
        );
    }

    #[test]
    fn nothing_newer_is_said_only_after_a_look_that_found_nothing() {
        for language in BOTH {
            shown_in::with(language, || {
                let nothing = tr!("app_settings.updates.nothing_newer");
                let never = row(UpdateStatus::Idle, None);
                assert_eq!(never.about.text, tr!("app_settings.updates.never"));
                assert_eq!(actions(&never), [UpdateAction::Look]);

                let look = LastLook::now(None, APP_VERSION);
                let current = row(UpdateStatus::Idle, Some(&look));
                assert!(current.about.text.ends_with(nothing.as_ref()));

                // FerrisPass was started again and has not looked since.
                let look = LastLook::now(Some(&info("99.1.0", "")), APP_VERSION);
                let there = row(UpdateStatus::Idle, Some(&look));
                assert!(there.about.text.contains("99.1"));
                assert!(!there.about.text.contains(nothing.as_ref()));
                assert!(there.name.contains(&running()));
            });
        }
    }

    #[test]
    fn a_failed_look_says_why_and_when_the_last_good_one_was() {
        let status = |trouble| UpdateStatus::LookFailed {
            trouble,
            reason: "dns error: failed to lookup address".into(),
        };
        let look = LastLook::now(None, APP_VERSION);
        let offline = row(status(Trouble::NotReached), Some(&look));
        assert!(
            offline
                .about
                .text
                .starts_with("GitHub could not be reached. Last checked "),
            "{}",
            offline.about.text
        );
        assert!(!offline.about.text.contains("nothing newer"));
        assert_eq!(offline.about.tone, Tone::Bad);
        assert_eq!(actions(&offline), [UpdateAction::Again]);
        let first = row(status(Trouble::NotReached), None);
        assert_eq!(first.about.text, "GitHub could not be reached.");
        let strange = row(status(Trouble::NotVerified), None);
        assert_eq!(
            strange.about.text,
            "The answer from GitHub could not be verified."
        );
        for row in [offline, first, strange] {
            assert!(!row.about.text.contains("dns"));
        }
    }

    #[test]
    fn a_version_goes_from_here_to_ready() {
        let found = row(UpdateStatus::Available(info("99.1.0", "- Faster")), None);
        assert_eq!(found.name, "Version 99.1 is available");
        assert_eq!(
            actions(&found),
            [UpdateAction::WhatsNew, UpdateAction::Install]
        );
        // Its page shows the version also when it says nothing about itself.
        let silent = row(UpdateStatus::Available(info("99.1.0", " \n")), None);
        assert_eq!(actions(&silent), actions(&found));

        let loading = |progress| {
            let info = info("99.1.0", "");
            row(UpdateStatus::Downloading { info, progress }, None)
        };
        assert_eq!(loading(0.0).doing, None);
        assert_eq!(loading(0.0).progress, None);
        assert_eq!(loading(0.429).doing.unwrap(), "42%");
        assert_eq!(loading(0.999).doing.unwrap(), "99%");
        assert_eq!(loading(1.5).progress, Some(1.0));
        assert!(loading(0.5).buttons.is_empty());

        let ready = row(UpdateStatus::ReadyToRestart(info("99.1.0", "")), None);
        assert_eq!(actions(&ready), [UpdateAction::Restart]);
        assert_eq!(ready.about.text, "Afterwards your vaults are locked.");

        let looking = row(UpdateStatus::Checking, None);
        assert!(looking.buttons.is_empty() && looking.doing.is_some());
    }

    #[test]
    fn a_failed_install_says_which_version_there_is_unless_nobody_knows() {
        for language in BOTH {
            shown_in::with(language, || {
                for trouble in [
                    Trouble::NotReached,
                    Trouble::NotVerified,
                    Trouble::WrongPlace,
                    Trouble::NotReplaced,
                ] {
                    let row = row(failed(trouble.clone()), None);
                    assert!(row.about.text.contains(&running()), "{trouble:?}");
                    assert!(row.name.contains("99.1 "));
                    assert_eq!(actions(&row), [UpdateAction::Again]);
                }
                let kept = PathBuf::from("/Applications/.FerrisPass-old");
                let unresolved = Trouble::Unresolved { kept };
                let row = row(failed(unresolved.clone()), None);
                assert!(!row.about.text.contains(&running()));
                assert!(row.about.text.contains("/Applications/.FerrisPass-old"));
                assert!(row.buttons.is_empty(), "another try would lose the path");

                let put_back = tr!("app_settings.updates.put_back");
                assert!(row.about.text.ends_with(put_back.as_ref()));
                let gone = updates(&failed(unresolved), false, None, &wall_clock().into());
                assert!(gone.about.text.ends_with("/.FerrisPass-old."));
            });
        }
    }

    #[test]
    fn opening_at_login_says_what_macos_makes_of_it() {
        let facts = |item, refused, quick_access_at_hand| LoginFacts {
            item,
            refused,
            quick_access_at_hand,
        };
        assert_eq!(login(facts(LoginItem::Unavailable, None, true)), None);
        let row = |item, refused, at_hand| login(facts(item, refused, at_hand)).unwrap();

        let on = row(LoginItem::On, None, true);
        assert!(on.switch.on && on.settings.is_none());
        assert!(on.switch.about.text.starts_with("Quick Access is there"));
        let dock = row(LoginItem::On, None, false);
        assert!(!dock.switch.about.text.contains("Quick Access"));

        // Switched on, and it does not open yet, so it is never said that it
        // still does. Whoever switched it off does not want to allow it.
        for (refused, says) in [
            (None, tr!("app_settings.login.needs_approval")),
            (Some(true), tr!("app_settings.login.needs_approval")),
            (Some(false), tr!("app_settings.login.not_removed")),
        ] {
            let waits = row(LoginItem::NeedsApproval, refused, true);
            assert!(waits.switch.on);
            assert_eq!(waits.settings.as_deref(), Some("System Settings"));
            assert!(!waits.switch.about.text.contains("opens"));
            assert_eq!(waits.switch.about, Note::bad(says));
        }

        let refused = row(LoginItem::Off, Some(true), true);
        assert!(!refused.switch.on && refused.settings.is_none());
        assert_eq!(refused.switch.about.tone, Tone::Bad);
        let stays = row(LoginItem::On, Some(false), true);
        assert!(stays.switch.on);
        assert!(stays.switch.about.text.contains("still opens"));
    }

    #[gpui::test]
    fn the_page_shows_what_was_chosen(cx: &mut TestAppContext) {
        use crate::app::services::terminal_command::fake::{self as terminal, Disk};
        use crate::platform::login_item::fake as login_items;

        login_items::reset();
        terminal::reset(Disk::Free);
        wall_clock_for_test::reset();
        cx.update(keep_in_memory);
        let state = cx.update(|cx| {
            use gpui::AppContext as _;
            cx.new(|_| AppState::default())
        });
        let page = |cx: &mut TestAppContext| cx.update(|cx| Facts::read(&state, cx).page());
        fn chosen<T: Copy>(options: &Options<T>) -> T {
            let chosen: Vec<_> = options.choices.iter().filter(|one| one.chosen).collect();
            assert_eq!(chosen.len(), 1);
            chosen[0].value
        }
        let before = page(cx);
        assert_eq!(chosen(&before.look), ThemeChoice::System);
        assert_eq!(chosen(&before.text_size), TextSize::Standard);
        assert_eq!(chosen(&before.list), ListDensity::TwoLines);
        assert!(before.look_at_launch.on);
        assert_eq!(before.command, None);

        cx.update(|cx| {
            choose_theme(ThemeChoice::Dark, cx);
            choose_text_size(TextSize::Large, cx);
            choose_list(ListDensity::Compact, cx);
            switch_look_at_launch(false, cx);
            change_in_memory(cx, |settings| settings.menu_bar_item = false);
        });
        terminal::put(Disk::Ours);
        cx.update(crate::app::services::terminal_command::look_again);
        let after = page(cx);
        assert_eq!(chosen(&after.look), ThemeChoice::Dark);
        assert_eq!(chosen(&after.text_size), TextSize::Large);
        assert_eq!(chosen(&after.list), ListDensity::Compact);
        assert!(!after.look_at_launch.on);
        let login = after.login.expect("this Mac has login items");
        assert_eq!(
            login.switch.about.text,
            tr!("app_settings.login.about_dock")
        );
        let command = after.command.expect("it is installed");
        assert!(!command.busy);

        terminal::fail_with("rm: Operation not permitted");
        cx.update(crate::app::services::terminal_command::remove);
        assert!(page(cx).command.unwrap().busy);
        cx.run_until_parked();
        let command = page(cx).command.expect("it is still there");
        assert_eq!(command.about.tone, Tone::Bad);

        // What to do with the copy of the app is there while the copy is.
        let kept = "/Applications/.FerrisPass-old";
        state.update(cx, |state, cx| {
            let unresolved = Trouble::Unresolved { kept: kept.into() };
            state.pretend_the_update_is(failed(unresolved), cx);
        });
        let put_back = tr!("app_settings.updates.put_back");
        for (files, has_copy) in [(&[kept][..], true), (&[], false)] {
            finder::shown::there_is(files);
            let about = page(cx).updates.about.text;
            assert_eq!(about.contains(put_back.as_ref()), has_copy);
        }
    }
}
