//! Every `settings.json` this build writes has to load into 0.9.2 and every
//! version up to 0.9.5, which read the same fields the same way.
//!
//! Someone who tries a newer build and goes back to one of them keeps the same
//! settings file. 0.9.2 parses it with `serde_json` and, on any error, falls
//! back to the defaults without saying so. A renamed field, a changed type or a
//! renamed value would quietly reset their auto-lock, clipboard and Touch ID
//! choices. New fields are fine: 0.9.2 ignores what it does not know, which is
//! why the copy below has no `deny_unknown_fields`.

use ferrispass::app::editor::{EditKind, PasswordRules};
use ferrispass::app::settings::{
    AppSettings, ListDensity, TextSize, ThemeChoice, WindowBoundsSetting,
};
use ferrispass::keepass::limits::{Argon2Variant, KdfCost};
use ferrispass::keepass::password_rule::{PasswordRule, RuleKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;

// Frozen copy of the 0.9.2 struct, never edited. Field names, types and serde
// attributes are those of `AppSettings`, `ThemeChoice`, `WindowBoundsSetting`
// and `KdfCost` as tagged in v0.9.2. If a test here fails, rethink the change
// to `AppSettings`, not this copy.

#[derive(Debug, Serialize, Deserialize)]
struct Settings092 {
    auto_lock_secs: Option<u64>,
    clipboard_clear_secs: Option<u64>,
    #[serde(default = "default_true")]
    auto_update_check_enabled: bool,
    #[serde(default = "default_launch_cleanup_secs")]
    launch_cleanup_secs: u32,
    #[serde(default)]
    auto_type_enabled: bool,
    #[serde(default = "default_auto_type_hotkey")]
    auto_type_hotkey: String,
    #[serde(default = "default_auto_type_sequence")]
    auto_type_sequence: String,
    #[serde(default = "default_true")]
    biometric_allow_passcode_fallback: bool,
    #[serde(default = "default_auto_sync_secs")]
    auto_sync_secs: Option<u64>,
    #[serde(default)]
    theme: ThemeChoice092,
    #[serde(default)]
    window: Option<WindowBoundsSetting092>,
    #[serde(default)]
    confirmed_kdf_costs: Vec<KdfCost092>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum ThemeChoice092 {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Serialize, Deserialize)]
struct WindowBoundsSetting092 {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

#[derive(Debug, Serialize, Deserialize)]
struct KdfCost092 {
    variant: Argon2Variant092,
    memory: u64,
    iterations: u64,
    parallelism: u32,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Argon2Variant092 {
    Argon2d,
    Argon2id,
}

fn default_true() -> bool {
    true
}

fn default_launch_cleanup_secs() -> u32 {
    30
}

fn default_auto_type_hotkey() -> String {
    "ctrl+alt+super+KeyV".to_string()
}

fn default_auto_type_sequence() -> String {
    "{USERNAME}{TAB}{PASSWORD}{ENTER}".to_string()
}

fn default_auto_sync_secs() -> Option<u64> {
    Some(900)
}

/// Settings with nothing left at its default: every option set, every flag
/// flipped, a window and two Argon2 costs. A field added to `AppSettings` has
/// to be set here too, so the round trip writes it out.
fn every_field_set(theme: ThemeChoice) -> AppSettings {
    let mut password_rules = PasswordRules::default();
    for (kind, rule) in EditKind::ALL.into_iter().zip(RuleKind::ALL) {
        password_rules.remember(kind, PasswordRule::new(rule).with_length(12));
    }
    AppSettings {
        auto_lock_secs: Some(60),
        mac_idle_lock_secs: Some(1800),
        lock_on_close: false,
        clipboard_clear_secs: Some(25),
        auto_update_check_enabled: false,
        launch_cleanup_secs: 45,
        auto_type_enabled: true,
        auto_type_hotkey: "ctrl+shift+KeyA".to_string(),
        quick_access_hotkey_enabled: false,
        quick_access_hotkey: "alt+shift+super+KeyK".to_string(),
        menu_bar_item: false,
        notch_hint_shown: true,
        first_star_given: true,
        auto_type_sequence: "{PASSWORD}{ENTER}".to_string(),
        biometric_allow_passcode_fallback: false,
        auto_sync_secs: Some(300),
        theme,
        text_size: TextSize::Large,
        list_density: ListDensity::Compact,
        window: Some(WindowBoundsSetting {
            x: 40.0,
            y: 64.5,
            width: 1280.0,
            height: 812.25,
        }),
        confirmed_kdf_costs: vec![
            KdfCost {
                variant: Argon2Variant::Argon2d,
                memory: 256 * 1024 * 1024,
                iterations: 12,
                parallelism: 4,
            },
            KdfCost {
                variant: Argon2Variant::Argon2id,
                memory: 64 * 1024 * 1024,
                iterations: 3,
                parallelism: 2,
            },
        ],
        password_rules,
    }
}

/// Write `settings` the way the app does and read the file back the way 0.9.2
/// does. Every field 0.9.2 knows has to come through with the value written.
fn assert_loads_into_092(settings: &AppSettings, case: &str) {
    let written = serde_json::to_string_pretty(settings).expect("settings serialize");
    let loaded: Settings092 = serde_json::from_str(&written).unwrap_or_else(|error| {
        panic!("{case}: 0.9.2 cannot read this settings.json and would reset it: {error}")
    });

    let written: Value = serde_json::from_str(&written).expect("written JSON parses");
    let loaded = serde_json::to_value(&loaded).expect("0.9.2 settings serialize");
    let loaded = loaded.as_object().expect("0.9.2 settings are an object");
    for (field, value) in loaded {
        assert_eq!(
            written.get(field),
            Some(value),
            "{case}: 0.9.2 reads `{field}` differently from what was written"
        );
    }
}

#[test]
fn new_settings_load_into_the_092_struct() {
    assert_loads_into_092(&AppSettings::default(), "defaults");
    for theme in [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark] {
        assert_loads_into_092(
            &every_field_set(theme),
            &format!("every field set, {theme:?}"),
        );
    }
}

/// The Mac idle setting is a field 0.9.2 does not know. A file with it, set
/// or off, has to load into 0.9.2 with every other choice as written.
#[test]
fn a_settings_file_with_the_mac_idle_field_loads_into_092() {
    for mac_idle_lock_secs in [Some(300), Some(1800), None] {
        let settings = AppSettings {
            mac_idle_lock_secs,
            ..AppSettings::default()
        };
        let written = serde_json::to_string_pretty(&settings).expect("settings serialize");
        assert!(
            written.contains("\"mac_idle_lock_secs\""),
            "the field is not in the file:\n{written}"
        );
        assert_loads_into_092(&settings, &format!("Mac idle {mac_idle_lock_secs:?}"));
    }
}

/// A settings.json without the text size reads as standard text. That is
/// every file an older build wrote, and every file 0.9.2 wrote back after
/// reading one with the field: it keeps only the fields it knows.
#[test]
fn a_settings_file_without_the_text_size_reads_it_as_standard() {
    let large = every_field_set(ThemeChoice::Dark);
    assert_eq!(large.text_size, TextSize::Large);
    let written = serde_json::to_string_pretty(&large).expect("settings serialize");
    assert!(written.contains("\"text_size\": \"large\""), "{written}");

    let kept: Settings092 = serde_json::from_str(&written).expect("0.9.2 reads the file");
    let written_back = serde_json::to_string_pretty(&kept).expect("0.9.2 settings serialize");
    assert!(!written_back.contains("text_size"), "{written_back}");

    let read: AppSettings =
        serde_json::from_str(&written_back).expect("this build reads what 0.9.2 wrote");
    assert_eq!(read.text_size, TextSize::Standard);
    assert_eq!(
        read.theme,
        ThemeChoice::Dark,
        "the rest of the file as written"
    );
}

/// The quick access shortcut is a field 0.9.2 does not know, and it is on
/// unless the file says otherwise. A file written before the switch existed
/// reads it as on; a file with it, on or off, reads back as written and still
/// loads into 0.9.2.
#[test]
fn a_settings_file_without_the_quick_access_field_reads_it_as_on() {
    let mut written = serde_json::to_value(AppSettings {
        quick_access_hotkey_enabled: false,
        ..AppSettings::default()
    })
    .expect("settings serialize");
    let removed = written
        .as_object_mut()
        .expect("settings are an object")
        .remove("quick_access_hotkey_enabled");
    assert_eq!(
        removed,
        Some(Value::Bool(false)),
        "the field is not in the file"
    );
    let loaded: AppSettings = serde_json::from_value(written).expect("an older file loads");
    assert!(
        loaded.quick_access_hotkey_enabled,
        "a file without the field turned the quick access shortcut off"
    );

    for enabled in [true, false] {
        let settings = AppSettings {
            quick_access_hotkey_enabled: enabled,
            ..AppSettings::default()
        };
        let written = serde_json::to_string_pretty(&settings).expect("settings serialize");
        let loaded: AppSettings = serde_json::from_str(&written).expect("settings load");
        assert_eq!(loaded.quick_access_hotkey_enabled, enabled);
        assert_loads_into_092(&settings, &format!("quick access shortcut {enabled}"));
    }
}

#[test]
fn settings_from_before_read_the_field_as_not_shown() {
    let mut before = serde_json::to_value(AppSettings::default()).unwrap();
    before
        .as_object_mut()
        .unwrap()
        .remove("notch_hint_shown")
        .unwrap();
    let loaded: AppSettings = serde_json::from_value(before).unwrap();
    assert!(!loaded.notch_hint_shown);
    for shown in [false, true] {
        let current = AppSettings {
            notch_hint_shown: shown,
            ..Default::default()
        };
        let json = serde_json::to_string(&current).unwrap();
        assert_eq!(
            serde_json::from_str::<AppSettings>(&json)
                .unwrap()
                .notch_hint_shown,
            shown
        );
        serde_json::from_str::<Settings092>(&json).unwrap();
    }
}

/// Before the shortcut was free, before the menu bar item could be switched
/// off and before the list had two densities, a file meant ⌃⌥⌘P, an item and
/// two lines. It still does, and nothing else in it is lost.
#[test]
fn a_settings_file_from_before_these_choices_means_what_it_meant() {
    let mut before = serde_json::to_value(every_field_set(ThemeChoice::Dark)).unwrap();
    let fields = before.as_object_mut().unwrap();
    for field in ["quick_access_hotkey", "menu_bar_item", "list_density"] {
        fields.remove(field).expect(field);
    }
    let loaded: AppSettings = serde_json::from_value(before).unwrap();
    let expected = AppSettings {
        quick_access_hotkey: "ctrl+alt+super+KeyP".to_string(),
        menu_bar_item: true,
        list_density: ListDensity::TwoLines,
        ..every_field_set(ThemeChoice::Dark)
    };
    assert_eq!(loaded, expected);
}

/// A density this build has never heard of, from a newer one.
#[test]
fn an_unknown_list_density_costs_nothing_but_itself() {
    let mut newer = serde_json::to_value(every_field_set(ThemeChoice::Dark)).unwrap();
    for unknown in [
        Value::from("three_lines"),
        Value::from(7),
        Value::Null,
        serde_json::json!({ "lines": 3 }),
    ] {
        newer["list_density"] = unknown;
        let loaded: AppSettings = serde_json::from_value(newer.clone()).unwrap();
        let expected = AppSettings {
            list_density: ListDensity::TwoLines,
            ..every_field_set(ThemeChoice::Dark)
        };
        assert_eq!(loaded, expected);
    }
}
