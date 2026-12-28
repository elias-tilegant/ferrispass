//! The page Locking and copying, without Touch ID: when FerrisPass locks by
//! itself, whether closing the main window locks too, when it clears what it copied, and how long the file for SAP GUI
//! exists.
//!
//! Locking is one sentence made of two settings. Input in FerrisPass counts
//! against `auto_lock_secs`, input at the Mac against `mac_idle_lock_secs`,
//! and the first is not used while the second is set. Changing one of the two
//! words keeps the other as near as it can be: 15 minutes stay 15 minutes,
//! and 4 minutes in FerrisPass become 5 at the Mac, where 4 are not on offer.

use gpui::{App, Entity, SharedString};

use super::{
    Choice, Note, Part, Switch, change, choices, minutes, never, parts, seconds, with_current,
};
use crate::app::AppState;
use crate::app::services::activity::LONGEST_FOR_CHANGES;
use crate::app::services::settings::SettingsStore;
use crate::app::settings::AppSettings;
use crate::tr;

const IN_FERRISPASS: &[Option<u64>] = &[Some(60), Some(240), Some(900), None];
/// Without "Never": that would lock by nothing, with a switch that says it
/// goes by the Mac.
const ON_THE_MAC: &[Option<u64>] = &[Some(300), Some(900), Some(1800)];
/// "Never" and 5 seconds were on offer once. Whoever has one of them keeps it
/// until they choose another.
const COPYING: &[Option<u64>] = &[Some(10), Some(15), Some(30), Some(60)];
const LAUNCH_FILE: &[Option<u64>] = &[Some(10), Some(30), Some(60)];

/// Where input counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    InFerrisPass,
    OnTheMac,
}

impl Place {
    fn times(self) -> &'static [Option<u64>] {
        match self {
            Self::InFerrisPass => IN_FERRISPASS,
            Self::OnTheMac => ON_THE_MAC,
        }
    }
}

/// Everything the page depends on.
#[derive(Clone, Copy, Debug)]
pub struct Facts {
    pub in_ferrispass: Option<u64>,
    pub on_the_mac: Option<u64>,
    pub on_close: bool,
    pub copying: Option<u64>,
    pub launch_file: u64,
    /// An open vault has an entry that signs in to SAP GUI.
    pub sap_sign_in: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Locking {
    pub lock: Lock,
    /// Whether closing the main window locks.
    pub on_close: Switch,
    pub copying: Delay,
    /// Only for people whose open vault has something for SAP GUI.
    pub launch_file: Option<Delay>,
}

/// The words in the sentence about locking that open choices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockWord {
    Time,
    Place,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lock {
    /// Has no button for the place while FerrisPass never locks after a time.
    pub sentence: Vec<Part<LockWord>>,
    /// What the two buttons are called for VoiceOver.
    pub time_label: SharedString,
    pub place_label: SharedString,
    /// In seconds, `None` for never.
    pub times: Vec<Choice<Option<u64>>>,
    pub places: Vec<Choice<Place>>,
    /// What the place means, or that nothing locks because of the time. In
    /// FerrisPass it also says what an entry that is not saved changes.
    pub about: SharedString,
    /// The events that lock whatever the sentence says.
    pub at_once: SharedString,
}

/// An option of the kind "clear after 10 seconds".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Delay {
    pub sentence: Vec<Part<()>>,
    pub label: SharedString,
    pub times: Vec<Choice<Option<u64>>>,
    pub about: SharedString,
}

impl Facts {
    pub fn read(state: &Entity<AppState>, cx: &mut App) -> Self {
        let sap_sign_in = state.read(cx).has_sap_sign_in();
        let settings = SettingsStore::handle(cx);
        let settings = settings.read(cx).get();
        Self {
            in_ferrispass: settings.auto_lock_secs,
            on_the_mac: settings.mac_idle_lock_secs,
            on_close: settings.lock_on_close,
            copying: settings.clipboard_clear_secs,
            launch_file: settings.launch_cleanup_secs_clamped().into(),
            sap_sign_in,
        }
    }

    pub fn page(&self) -> Locking {
        Locking {
            lock: self.lock(),
            on_close: Switch {
                name: tr!("app_settings.locking.on_close"),
                about: Note::plain(tr!("app_settings.locking.on_close_about")),
                on: self.on_close,
            },
            copying: self.copying(),
            launch_file: self.sap_sign_in.then(|| self.launch_file()),
        }
    }

    fn lock(&self) -> Lock {
        let (place, time) = in_force(self.in_ferrispass, self.on_the_mac);
        let place_name = |place| match place {
            Place::InFerrisPass => tr!("app_settings.locking.in_ferrispass"),
            Place::OnTheMac => tr!("app_settings.locking.on_the_mac"),
        };
        let time_word = (LockWord::Time, time_name(time, minutes));
        let (sentence, about, at_once) = if time.is_some() {
            let sentence = parts(
                &[time_word, (LockWord::Place, place_name(place))],
                |marks| {
                    tr!(
                        "app_settings.locking.after",
                        time = marks[0],
                        where = marks[1]
                    )
                },
            );
            let about = match place {
                Place::InFerrisPass => {
                    let about = tr!("app_settings.locking.in_ferrispass_about");
                    // After a longer time the lock does not wait for changes.
                    if time < Some(LONGEST_FOR_CHANGES.as_secs()) {
                        let changes = tr!("app_settings.locking.in_ferrispass_changes");
                        format!("{about} {changes}").into()
                    } else {
                        about
                    }
                }
                Place::OnTheMac => tr!("app_settings.locking.on_the_mac_about"),
            };
            (sentence, about, tr!("app_settings.locking.at_once"))
        } else {
            let sentence = parts(&[time_word], |marks| {
                tr!("app_settings.locking.not_after", never = marks[0])
            });
            (
                sentence,
                tr!("app_settings.locking.never_about"),
                tr!("app_settings.locking.never_at_once"),
            )
        };
        Lock {
            sentence,
            time_label: tr!("app_settings.locking.time_label"),
            place_label: tr!("app_settings.locking.where_label"),
            times: choices(with_current(place.times(), time), time, |time| {
                time_name(time, minutes)
            }),
            places: choices([Place::InFerrisPass, Place::OnTheMac], place, place_name),
            about,
            at_once,
        }
    }

    fn copying(&self) -> Delay {
        let time = self.copying;
        let word = ((), time_name(time, seconds));
        Delay {
            sentence: parts(&[word], |marks| match time {
                Some(_) => tr!("app_settings.copying.name", time = marks[0]),
                None => tr!("app_settings.copying.never", never = marks[0]),
            }),
            label: tr!("app_settings.copying.label"),
            times: choices(with_current(COPYING, time), time, |time| {
                time_name(time, seconds)
            }),
            about: match time {
                Some(_) => tr!("app_settings.copying.about"),
                None => tr!("app_settings.copying.never_about"),
            },
        }
    }

    fn launch_file(&self) -> Delay {
        let time = Some(self.launch_file);
        let word = ((), seconds(self.launch_file));
        Delay {
            sentence: parts(&[word], |marks| {
                tr!("app_settings.launch_file.name", time = marks[0])
            }),
            label: tr!("app_settings.launch_file.label"),
            times: choices(with_current(LAUNCH_FILE, time), time, |time| {
                time_name(time, seconds)
            }),
            about: tr!("app_settings.launch_file.about"),
        }
    }
}

fn time_name(time: Option<u64>, unit: impl Fn(u64) -> SharedString) -> SharedString {
    time.map_or_else(never, unit)
}

/// Which of the two settings counts, and its time.
fn in_force(in_ferrispass: Option<u64>, on_the_mac: Option<u64>) -> (Place, Option<u64>) {
    match on_the_mac {
        Some(_) => (Place::OnTheMac, on_the_mac),
        None => (Place::InFerrisPass, in_ferrispass),
    }
}

pub fn choose_lock_time(time: Option<u64>, cx: &mut App) {
    change(cx, |settings| set_lock_time(settings, time));
}

pub fn choose_lock_place(place: Place, cx: &mut App) {
    change(cx, |settings| set_lock_place(settings, place));
}

fn set_lock_time(settings: &mut AppSettings, time: Option<u64>) {
    match (
        in_force(settings.auto_lock_secs, settings.mac_idle_lock_secs).0,
        time,
    ) {
        (Place::OnTheMac, Some(_)) => settings.mac_idle_lock_secs = time,
        // Never is never, wherever input would have counted.
        (Place::OnTheMac, None) => {
            settings.mac_idle_lock_secs = None;
            settings.auto_lock_secs = None;
        }
        (Place::InFerrisPass, _) => settings.auto_lock_secs = time,
    }
}

fn set_lock_place(settings: &mut AppSettings, place: Place) {
    let (now, time) = in_force(settings.auto_lock_secs, settings.mac_idle_lock_secs);
    if now == place {
        return;
    }
    // "Never" in FerrisPass has no word for the place, so nobody gets here
    // with it. If they do, the Mac's longest time is the nearest to it.
    let time = place
        .times()
        .iter()
        .flatten()
        .copied()
        .min_by_key(|offered| offered.abs_diff(time.unwrap_or(u64::MAX)));
    match place {
        Place::OnTheMac => settings.mac_idle_lock_secs = time,
        Place::InFerrisPass => {
            settings.mac_idle_lock_secs = None;
            settings.auto_lock_secs = time;
        }
    }
}

pub fn switch_lock_on_close(on: bool, cx: &mut App) {
    change(cx, |settings| settings.lock_on_close = on);
}

pub fn choose_copying(time: Option<u64>, cx: &mut App) {
    change(cx, |settings| settings.clipboard_clear_secs = time);
}

/// Nothing but a time deletes the file, so `None` changes nothing.
pub fn choose_launch_file(time: Option<u64>, cx: &mut App) {
    let Some(time) = time.and_then(|time| u32::try_from(time).ok()) else {
        return;
    };
    change(cx, |settings| settings.launch_cleanup_secs = time);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Language, shown_in};
    use proptest::prelude::*;

    fn facts() -> Facts {
        let settings = AppSettings::default();
        Facts {
            in_ferrispass: settings.auto_lock_secs,
            on_the_mac: settings.mac_idle_lock_secs,
            on_close: settings.lock_on_close,
            copying: settings.clipboard_clear_secs,
            launch_file: settings.launch_cleanup_secs.into(),
            sap_sign_in: false,
        }
    }

    /// The sentence with its buttons in brackets.
    fn read<W>(sentence: &[Part<W>]) -> String {
        let parts: Vec<_> = sentence
            .iter()
            .map(|part| match part {
                Part::Text(text) => text.to_string(),
                Part::Button(_, word) => format!("[{word}]"),
            })
            .collect();
        parts.join(" ")
    }

    fn labels(times: &[Choice<Option<u64>>]) -> Vec<String> {
        times
            .iter()
            .map(|one| {
                let mark = if one.chosen { "*" } else { "" };
                format!("{}{mark}", one.label)
            })
            .collect()
    }

    fn german<R>(read: impl FnOnce() -> R) -> R {
        shown_in::with(Language::German, read)
    }

    #[test]
    fn locking_is_one_sentence() {
        let app = facts().lock();
        assert_eq!(
            read(&app.sentence),
            "After [4 minutes] of inactivity [in FerrisPass]"
        );
        assert_eq!(
            labels(&app.times),
            ["1 minute", "4 minutes*", "15 minutes", "Never"]
        );
        let mac = Facts {
            on_the_mac: Some(900),
            ..facts()
        };
        german(|| {
            assert_eq!(
                read(&facts().lock().sentence),
                "Nach [4 Minuten] ohne Eingabe [in FerrisPass]"
            );
            assert_eq!(
                read(&mac.lock().sentence),
                "Nach [15 Minuten] ohne Eingabe [am Mac]"
            );
        });
        let mac = mac.lock();
        assert_eq!(
            labels(&mac.times),
            ["5 minutes", "15 minutes*", "30 minutes"]
        );
        assert_eq!(mac.places.iter().filter(|one| one.chosen).count(), 1);
        assert!(mac.places[1].chosen);
        assert_ne!(mac.about, app.about);
        assert_eq!(mac.at_once, app.at_once);
    }

    /// Only where it is so: in FerrisPass, and with a time that ends before
    /// changes stop to count.
    #[test]
    fn the_exception_for_changes_stands_where_it_counts() {
        for language in Language::ALL {
            shown_in::with(language, || {
                let changes = tr!("app_settings.locking.in_ferrispass_changes");
                for (in_ferrispass, on_the_mac, is_said) in [
                    (Some(60), None, true),
                    (Some(240), None, true),
                    (Some(900), None, true),
                    (Some(3600), None, false),
                    (Some(7200), None, false),
                    (Some(240), Some(900), false),
                    (None, Some(900), false),
                    (None, None, false),
                ] {
                    let facts = Facts {
                        in_ferrispass,
                        on_the_mac,
                        ..facts()
                    };
                    let lock = facts.lock();
                    let case = format!("{language:?}, {in_ferrispass:?}, {on_the_mac:?}");
                    assert_eq!(lock.about.ends_with(&*changes), is_said, "{case}");
                    // Never without the rule it is the exception to.
                    let rule = tr!("app_settings.locking.in_ferrispass_about");
                    assert!(!is_said || lock.about.starts_with(&*rule), "{case}");
                }
            });
        }
    }

    #[test]
    fn never_has_no_place_and_still_locks_at_once() {
        let never = Facts {
            in_ferrispass: None,
            ..facts()
        };
        let lock = never.lock();
        assert_eq!(
            read(&lock.sentence),
            "After a period of inactivity: [Never]"
        );
        assert_eq!(
            lock.about,
            "Your vaults stay open while the Mac and its screen are awake, even when nobody is there."
        );
        // What locks at once is all there is, and not something on top.
        assert!(lock.at_once.starts_with("They still lock right away"));
        assert!(facts().lock().at_once.starts_with("FerrisPass also locks"));
        german(|| {
            assert_eq!(
                read(&never.lock().sentence),
                "Nach einer Zeit ohne Eingabe: [Nie]"
            );
        });
    }

    /// The switch alone says it, so nothing beside it is wrong once it is off.
    /// The settings are a window as well, and closing that one locks nothing.
    #[test]
    fn closing_the_main_window_has_a_switch_of_its_own() {
        for language in Language::ALL {
            shown_in::with(language, || {
                let main = match language {
                    Language::English => "main window",
                    Language::German => "Hauptfenster",
                };
                for (on_close, in_ferrispass) in [
                    (true, Some(240)),
                    (false, Some(240)),
                    (true, None),
                    (false, None),
                ] {
                    let page = Facts {
                        on_close,
                        in_ferrispass,
                        ..facts()
                    }
                    .page();
                    assert_eq!(page.on_close.on, on_close);
                    assert!(page.on_close.name.contains(main), "{}", page.on_close.name);
                    assert!(!page.lock.at_once.contains(main), "{}", page.lock.at_once);
                }
            });
        }
    }

    #[test]
    fn what_is_no_longer_on_offer_stays_until_it_is_changed() {
        assert_eq!(
            labels(&facts().copying().times),
            ["10 seconds*", "15 seconds", "30 seconds", "60 seconds"]
        );
        let five = Facts {
            copying: Some(5),
            ..facts()
        };
        assert_eq!(labels(&five.copying().times)[0], "5 seconds*");
        let never = Facts {
            copying: None,
            ..facts()
        };
        let copying = never.copying();
        assert_eq!(read(&copying.sentence), "Clear the clipboard: [Never]");
        assert_eq!(
            copying.about,
            "A copied password stays on the clipboard until you copy something else or FerrisPass locks."
        );
        assert_ne!(copying.about, five.copying().about);
        assert_eq!(copying.times.len(), 5);
        assert_eq!(labels(&copying.times)[4], "Never*");
        german(|| {
            assert_eq!(
                read(&never.copying().sentence),
                "Zwischenablage leeren: [Nie]"
            );
            assert_eq!(
                read(&facts().copying().sentence),
                "Zwischenablage leeren nach [10 Sekunden]"
            );
        });
        let odd = Facts {
            in_ferrispass: Some(90),
            ..facts()
        };
        assert_eq!(
            labels(&odd.lock().times),
            [
                "1 minute",
                "90 seconds*",
                "4 minutes",
                "15 minutes",
                "Never"
            ]
        );
    }

    #[test]
    fn nobody_reads_about_sap_who_does_not_use_it() {
        assert_eq!(facts().page().launch_file, None);
        let sap = Facts {
            sap_sign_in: true,
            launch_file: 45,
            ..facts()
        };
        let row = sap.page().launch_file.expect("a vault has an entry for it");
        assert_eq!(read(&row.sentence), "Delete launch file after [45 seconds]");
        assert_eq!(
            labels(&row.times),
            ["10 seconds", "30 seconds", "45 seconds*", "60 seconds"]
        );
    }

    #[gpui::test]
    fn a_choice_reaches_the_settings(cx: &mut gpui::TestAppContext) {
        use gpui::AppContext as _;

        cx.update(crate::app::services::settings::keep_in_memory);
        let state = cx.update(|cx| cx.new(|_| AppState::default()));
        cx.update(|cx| {
            choose_lock_place(Place::OnTheMac, cx);
            choose_lock_time(Some(1800), cx);
            choose_copying(Some(60), cx);
            choose_launch_file(Some(10), cx);
            choose_launch_file(None, cx);
            let facts = Facts::read(&state, cx);
            assert_eq!(facts.on_the_mac, Some(1800));
            assert_eq!(facts.copying, Some(60));
            assert_eq!(facts.launch_file, 10);
            assert!(!facts.sap_sign_in);

            // Never at the Mac is not on offer, and would not fall back to
            // the time for FerrisPass.
            choose_lock_time(None, cx);
            let facts = Facts::read(&state, cx);
            assert_eq!((facts.in_ferrispass, facts.on_the_mac), (None, None));
        });
    }

    #[derive(Clone, Copy, Debug)]
    enum Click {
        Time(usize),
        Place(Place),
    }

    fn click() -> impl Strategy<Value = Click> {
        prop_oneof![
            (0usize..6).prop_map(Click::Time),
            Just(Click::Place(Place::InFerrisPass)),
            Just(Click::Place(Place::OnTheMac)),
        ]
    }

    fn time() -> impl Strategy<Value = Option<u64>> {
        prop_oneof![Just(None), (1u64..10_000).prop_map(Some)]
    }

    proptest! {
        /// Whatever is clicked from whatever settings: the sentence says what
        /// was clicked, and the time that counts in the code is the one in the
        /// sentence.
        #[test]
        fn the_sentence_and_the_lock_agree(
            in_ferrispass in time(),
            on_the_mac in time(),
            clicks in proptest::collection::vec(click(), 1..12),
        ) {
            let mut settings = AppSettings {
                auto_lock_secs: in_ferrispass,
                mac_idle_lock_secs: on_the_mac,
                ..AppSettings::default()
            };
            for click in clicks {
                let shown = |settings: &AppSettings| Facts {
                    in_ferrispass: settings.auto_lock_secs,
                    on_the_mac: settings.mac_idle_lock_secs,
                    ..facts()
                }.lock();
                let before = shown(&settings);
                let had_a_time = before.times.iter().any(|one| one.chosen && one.value.is_some());
                match click {
                    Click::Time(at) => {
                        let time = before.times[at % before.times.len()].value;
                        set_lock_time(&mut settings, time);
                        let after = shown(&settings);
                        prop_assert!(after.times.iter().any(|one| one.chosen && one.value == time));
                        if time.is_some() {
                            prop_assert_eq!(&after.places, &before.places);
                        }
                    }
                    Click::Place(place) => {
                        let same = before.places.iter().any(|one| one.chosen && one.value == place);
                        let untouched = settings.clone();
                        set_lock_place(&mut settings, place);
                        prop_assert!(!same || settings == untouched);
                        let after = shown(&settings);
                        prop_assert!(after.places.iter().any(|one| one.chosen && one.value == place));
                        // Another place never switches the lock off.
                        prop_assert!(
                            !had_a_time || after.times.iter().any(|one| one.chosen && one.value.is_some())
                        );
                    }
                }
                let after = shown(&settings);
                prop_assert_eq!(after.times.iter().filter(|one| one.chosen).count(), 1);
                let locks = settings.mac_idle_lock_secs.or(settings.auto_lock_secs);
                let never = tr!("app_settings.locking.never_about");
                prop_assert_eq!(after.about == never, locks.is_none());
                prop_assert_eq!(after.sentence.len(), if locks.is_some() { 4 } else { 2 });
            }
        }
    }
}
