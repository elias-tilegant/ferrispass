//! App-wide preferences (auto-lock / clipboard-clear timeouts) persisted
//! at `~/Library/Application Support/ferrispass/settings.json`.
//!
//! Only stores plain numbers - no secrets - so JSON is fine. Same atomic
//! write pattern as `sync/config.rs` and `app/recents.rs` (temp file +
//! fsync + rename).
//!
//! This is the file. The settings the app goes by while it runs, and the
//! one place that changes them, are in `services::settings`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::app::editor::PasswordRules;

const FILE_NAME: &str = "settings.json";

/// `None` on a timeout field means "disabled" - i.e. never auto-lock /
/// never auto-clear. We keep the type explicit (rather than a magic 0)
/// so the UI can distinguish "user picked Never" from "the file is
/// missing this field".
// Not `Eq`: the window geometry is floating point. Equality is only used to
// skip redundant writes, and `PartialEq` is enough for that.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AppSettings {
    pub auto_lock_secs: Option<u64>,
    /// Lock after the Mac itself has had no input for this many seconds,
    /// instead of going by input in FerrisPass. `None` means off, and then
    /// `auto_lock_secs` alone applies, as before. While this is set,
    /// `auto_lock_secs` is not used: when macOS cannot report its idle
    /// time, FerrisPass's own idle clock counts against this threshold
    /// instead (`activity::lock_is_due_with`).
    ///
    /// `#[serde(default)]` so a settings.json without the field reads it as
    /// off. Older builds ignore it.
    #[serde(default)]
    pub mac_idle_lock_secs: Option<u64>,
    /// Whether closing the main window locks. Off, the window goes and the
    /// vaults stay open for quick access and the menu bar.
    ///
    /// A settings.json without the field reads it as on: closing always locked
    /// before. Older builds ignore it and lock.
    #[serde(default = "default_true")]
    pub lock_on_close: bool,
    pub clipboard_clear_secs: Option<u64>,
    /// When `true`, FerrisPass quietly checks GitHub Releases on app start
    /// (rate-limited to ~1×/24h) and says so in the sidebar if a newer build
    /// is available. Off-by-default would be more privacy-conservative,
    /// but the security upside of fast patch propagation in a password
    /// manager is significant - net better default is on.
    ///
    /// `#[serde(default = "default_true")]` so settings.json files written
    /// by older builds (which lack this field) deserialize cleanly with
    /// the right default rather than silently flipping to off.
    #[serde(default = "default_true")]
    pub auto_update_check_enabled: bool,
    /// How long the launch tempfile (e.g. `.sapc` for SAP GUI) lives
    /// before the cleanup task unlinks it. SAP GUI parses the file in
    /// well under 2 s in practice, but slow VPNs or first-launch
    /// keychain prompts can stretch it; 30 s is a comfortable default.
    /// Clamped on read to 10..=60 so a corrupt or hand-edited
    /// settings file can't disable cleanup or set an absurd window.
    #[serde(default = "default_launch_cleanup_secs")]
    pub launch_cleanup_secs: u32,
    /// Master switch for KeePass-style auto-type. Off by default
    /// because the feature pops a system permission prompt on first
    /// use - surfacing that to users who didn't ask for it would be
    /// surprising. `#[serde(default)]` so pre-feature settings.json
    /// files deserialize cleanly (= `false`, matching the cold-start
    /// behaviour).
    #[serde(default)]
    pub auto_type_enabled: bool,
    /// User-tunable global hotkey combo, in `global-hotkey` parse
    /// format (e.g. `ctrl+alt+super+KeyV`). The default matches
    /// KeePassXC's macOS default. Validated at registration time -
    /// a bad combo leaves the feature off with a Settings-tab error.
    #[serde(default = "default_auto_type_hotkey")]
    pub auto_type_hotkey: String,
    /// Whether `quick_access_hotkey` opens the quick access panel from any
    /// app. On by default: the panel is the quick way to a password, and the
    /// shortcut does nothing until it is pressed.
    ///
    /// `#[serde(default = "default_true")]` so a settings.json written
    /// before the switch existed reads it as on. Older builds ignore it.
    #[serde(default = "default_true")]
    pub quick_access_hotkey_enabled: bool,
    /// The shortcut itself, in the format of `auto_type_hotkey`. It stays in
    /// the file while the shortcut is switched off. A settings.json without
    /// the field means ⌃⌥⌘P, the only one there was.
    #[serde(default = "default_quick_access_hotkey")]
    pub quick_access_hotkey: String,
    /// Whether FerrisPass has its item in the menu bar.
    #[serde(default = "default_true")]
    pub menu_bar_item: bool,
    /// The shortcut hint has been painted on a display with a camera cutout.
    #[serde(default)]
    pub notch_hint_shown: bool,
    /// The user has made an entry a favorite in the main window. The starfish
    /// that wobbles for the very first one does not come again.
    #[serde(default)]
    pub first_star_given: bool,
    /// Auto-type sequence template (KeePass placeholder grammar). The
    /// default mirrors `{USERNAME}{TAB}{PASSWORD}{ENTER}` - the
    /// canonical login-form sequence used by ~every browser-form on
    /// the web. Per-entry overrides are not in v1; this is the global
    /// template.
    #[serde(default = "default_auto_type_sequence")]
    pub auto_type_sequence: String,
    /// When `true`, the Touch ID unlock prompt also accepts the
    /// user's macOS account password as a fallback (LAPolicy
    /// `DeviceOwnerAuthentication`). Lets the user unlock the vault
    /// in clamshell mode - the built-in Touch ID sensor is
    /// unreachable when the MacBook lid is closed, and many users
    /// have no Apple Watch fallback configured.
    ///
    /// **Security tradeoff:** with this on, anyone who knows the
    /// user's macOS login password can unlock the vault even
    /// without biometry. That's the same trust boundary 1Password
    /// and Bitwarden offer as an opt-in for Mac users; the
    /// alternative (strict biometry-only) blocks every clamshell
    /// unlock attempt and forces the master vault password.
    ///
    /// Default `true` - the product call here is "convenience over
    /// strict isolation": the user has already proven themselves
    /// to macOS, and the threat of "someone with my Mac password
    /// but not my fingerprint" is small versus the daily friction
    /// in clamshell mode. Users who want the stricter posture
    /// can turn it off in Settings → General.
    ///
    /// `#[serde(default = "default_true")]` so settings.json
    /// written by pre-Touch-ID builds deserialise cleanly with
    /// the documented default rather than silently flipping off.
    #[serde(default = "default_true")]
    pub biometric_allow_passcode_fallback: bool,
    /// How often FerrisPass checks the remote in the background and pulls
    /// in changes from other devices, in seconds. It also does so once after
    /// an unlock. `None` means "Never" (auto-sync off), also after an unlock.
    ///
    /// This doubles as the OAuth *keep-alive*: every tick refreshes the
    /// access token when it's near expiry, and that refresh resets the
    /// refresh token's sliding-inactivity window. Without it, a synced
    /// vault left open but untouched for longer than the tenant's
    /// inactivity window silently loses its refresh token and forces a
    /// full reconnect - the exact pain this setting exists to prevent.
    ///
    /// `#[serde(default)]` so settings.json written by pre-auto-sync
    /// builds deserialises cleanly with the documented default (on,
    /// 15 min) rather than silently disabling the feature. Clamped to a
    /// 60 s floor on read (`auto_sync_secs_clamped`) so a corrupt or
    /// hand-edited file can't hammer Graph every second.
    #[serde(default = "default_auto_sync_secs")]
    pub auto_sync_secs: Option<u64>,
    /// Light, dark, or whatever macOS is set to. Cmd+Shift+D rotated the
    /// live theme and forgot it on quit, and "follow the system" only ever
    /// meant "read it once at startup".
    #[serde(default)]
    pub theme: ThemeChoice,
    /// The base text size: standard or large. The new screens are laid out
    /// in units of it, so spacing and controls grow with the text.
    ///
    /// `#[serde(default)]` so a settings.json without the field reads it as
    /// standard. Older builds ignore it.
    #[serde(default)]
    pub text_size: TextSize,
    /// How much room an entry gets in the list. A value this build does not
    /// know reads as the default and leaves the rest of the file readable.
    #[serde(default, deserialize_with = "known_or_default")]
    pub list_density: ListDensity,
    /// Last window geometry, restored on the next launch. Every start used to
    /// centre a fixed 1120x760 window, which is a poor fit for anyone with a
    /// large display or a tiling habit.
    #[serde(default)]
    pub window: Option<WindowBoundsSetting>,
    /// Argon2 settings above the default unlock budget that the user has
    /// agreed to, as exact values. Not secret, and not per file on purpose:
    /// what the user accepted is a cost, and a vault asking for the same
    /// cost costs the same. A header that asks for more asks again.
    #[serde(default)]
    pub confirmed_kdf_costs: Vec<crate::keepass::limits::KdfCost>,
    /// How a new password is made, for each kind of entry where somebody
    /// chose something else than what it starts with. The rule only, never a
    /// password.
    #[serde(default)]
    pub password_rules: PasswordRules,
}

/// Which appearance the app uses.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    /// Follow the macOS appearance, including a change while running.
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeChoice {
    /// Cycle order for the Cmd+Shift+D shortcut.
    pub fn next(self) -> Self {
        match self {
            ThemeChoice::System => ThemeChoice::Light,
            ThemeChoice::Light => ThemeChoice::Dark,
            ThemeChoice::Dark => ThemeChoice::System,
        }
    }
}

/// The text size the app is set in. The points for each are design tokens.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TextSize {
    #[default]
    Standard,
    Large,
}

/// How much room an entry gets in the list.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ListDensity {
    /// The title and a second line below it.
    #[default]
    TwoLines,
    /// One line, so that more entries fit.
    Compact,
}

/// Reads a value this build knows, and the default for any other. One field a
/// newer build wrote must not cost the user the rest of the settings.
fn known_or_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned + Default,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

/// Window geometry in logical pixels. Stored flat so a hand-edited or
/// truncated settings file degrades to "no saved geometry" rather than
/// failing the whole load.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct WindowBoundsSetting {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl WindowBoundsSetting {
    /// Reject a size below the app's own minimum, and the non-finite values a
    /// hand-edited settings file can carry. Says nothing about position: see
    /// [`Self::is_reachable_on`].
    pub fn is_usable(&self) -> bool {
        self.width >= MIN_WINDOW_WIDTH
            && self.height >= MIN_WINDOW_HEIGHT
            && self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
    }

    /// Where a window that was saved here opens again, or nothing when nobody
    /// could use it there. `least` is the smallest size the window has now. It
    /// may be larger than the one it was saved at, and then the window grows
    /// to it and keeps its place.
    pub fn reopens_at(self, least: (f32, f32), displays: &[Self]) -> Option<Self> {
        (self.is_usable() && self.is_reachable_on(displays)).then(|| Self {
            width: self.width.max(least.0),
            height: self.height.max(least.1),
            ..self
        })
    }

    /// True when the window's title bar would land on one of `displays`, so
    /// the user can grab it. The saved position outlives the display it was
    /// saved on: undock a laptop, and the window reopens at coordinates that
    /// are now off every screen with no way to drag it back.
    ///
    /// Specifically the title bar, not merely some overlap. A window whose
    /// bottom edge clips a screen while its top is above it is as unreachable
    /// as one that missed entirely, because the strip you drag is at the top.
    /// So the top edge has to be on a display, with enough width beside it to
    /// aim at.
    ///
    /// `displays` are screen rectangles in the same logical pixel space, in
    /// the same field order. An empty list means the platform could not tell
    /// us, and is accepted rather than silently discarding the user's layout.
    pub fn is_reachable_on(&self, displays: &[Self]) -> bool {
        displays.is_empty()
            || displays.iter().any(|display| {
                let grabbable_width =
                    (self.x + self.width).min(display.x + display.width) - self.x.max(display.x);
                let top_edge_is_on_screen =
                    self.y >= display.y && self.y + TITLE_BAR_HEIGHT <= display.y + display.height;
                grabbable_width >= MIN_VISIBLE_EDGE && top_edge_is_on_screen
            })
    }
}

pub const MIN_WINDOW_WIDTH: f32 = 860.0;
pub const MIN_WINDOW_HEIGHT: f32 = 560.0;
/// How much of a restored window's width must be on screen, in logical
/// pixels. Sized to leave a grabbable piece of title bar, not a whole window.
const MIN_VISIBLE_EDGE: f32 = 80.0;
/// The macOS title bar. The window's top edge plus this much has to fit on
/// the display, or there is nothing to drag it by.
const TITLE_BAR_HEIGHT: f32 = 28.0;

fn default_true() -> bool {
    true
}

fn default_launch_cleanup_secs() -> u32 {
    DEFAULT_LAUNCH_CLEANUP_SECS
}

fn default_auto_sync_secs() -> Option<u64> {
    Some(DEFAULT_AUTO_SYNC_SECS)
}

fn default_auto_type_hotkey() -> String {
    crate::autotype::hotkey::DEFAULT_HOTKEY.to_string()
}

fn default_quick_access_hotkey() -> String {
    crate::app::shortcuts::QUICK_ACCESS_DEFAULT.to_string()
}

fn default_auto_type_sequence() -> String {
    crate::autotype::sequence::DEFAULT_SEQUENCE.to_string()
}

pub const DEFAULT_LAUNCH_CLEANUP_SECS: u32 = 30;
pub const LAUNCH_CLEANUP_SECS_RANGE: std::ops::RangeInclusive<u32> = 10..=60;

/// Default background auto-sync cadence: 15 minutes. Frequent enough to
/// keep the OAuth refresh token's inactivity window alive and devices
/// reasonably in step, infrequent enough not to spam Graph or churn the
/// battery on an idle laptop.
pub const DEFAULT_AUTO_SYNC_SECS: u64 = 900;
/// Lower bound applied on read. A timer faster than this would be
/// pointless (a sync round-trip alone is often >1 s) and abusive toward
/// Graph throttling.
pub const AUTO_SYNC_SECS_FLOOR: u64 = 60;

impl AppSettings {
    /// Read the launch-cleanup TTL with the documented clamp applied.
    /// Centralised so every consumer gets the same safety net rather
    /// than each one re-implementing the bounds check.
    pub fn launch_cleanup_secs_clamped(&self) -> u32 {
        self.launch_cleanup_secs.clamp(
            *LAUNCH_CLEANUP_SECS_RANGE.start(),
            *LAUNCH_CLEANUP_SECS_RANGE.end(),
        )
    }

    /// How long a copied password stays that SAP GUI asks for: as long as the
    /// launch file would be there that carries the others, since SAP GUI takes
    /// a while to start, and no shorter than any other copy.
    pub fn sign_in_copy_lasts(&self) -> Option<std::time::Duration> {
        let copies = self.clipboard_clear_secs?;
        let secs = copies.max(self.launch_cleanup_secs_clamped().into());
        Some(std::time::Duration::from_secs(secs))
    }

    /// Auto-sync interval with the 60 s floor applied. `None` is passed
    /// through unchanged - it means the feature is off, not "every 0 s".
    /// Single choke-point so the timer task and any UI both agree on the
    /// effective cadence even if the on-disk value was hand-edited below
    /// the floor.
    pub fn auto_sync_secs_clamped(&self) -> Option<u64> {
        self.auto_sync_secs.map(|s| s.max(AUTO_SYNC_SECS_FLOOR))
    }
}

impl Default for AppSettings {
    fn default() -> Self {
        // Mirrors the previous hardcoded constants so users upgrading
        // from a build without a settings file see no behavior change.
        Self {
            auto_lock_secs: Some(240),
            mac_idle_lock_secs: None,
            lock_on_close: true,
            clipboard_clear_secs: Some(10),
            auto_update_check_enabled: true,
            launch_cleanup_secs: DEFAULT_LAUNCH_CLEANUP_SECS,
            auto_type_enabled: false,
            auto_type_hotkey: default_auto_type_hotkey(),
            quick_access_hotkey_enabled: true,
            quick_access_hotkey: default_quick_access_hotkey(),
            menu_bar_item: true,
            notch_hint_shown: false,
            first_star_given: false,
            auto_type_sequence: default_auto_type_sequence(),
            biometric_allow_passcode_fallback: true,
            auto_sync_secs: default_auto_sync_secs(),
            theme: ThemeChoice::System,
            text_size: TextSize::Standard,
            list_density: ListDensity::TwoLines,
            window: None,
            confirmed_kdf_costs: Vec::new(),
            password_rules: PasswordRules::default(),
        }
    }
}

#[derive(Debug, Error)]
pub enum SettingsError {
    #[error("could not locate app-support directory: {0}")]
    NoSupportDir(String),

    #[error("io error on {0}: {1}")]
    Io(PathBuf, #[source] io::Error),

    #[error("could not serialise settings: {0}")]
    Serialize(#[source] serde_json::Error),
}

/// Read settings from disk. Falls back to `AppSettings::default()` on:
/// missing file (cold first run), parse failure (corrupt file - better
/// to recover than to brick the app on start), or path resolution
/// failure. Real I/O errors still propagate so genuinely broken disks
/// surface.
pub fn load() -> AppSettings {
    read().unwrap_or_default()
}

/// The same, but says so when the file is there and cannot be read. What is
/// in it then has to stay, see [`write_settings`].
pub(crate) fn read() -> Result<AppSettings, SettingsError> {
    match crate::sync::config::app_support_dir() {
        Ok(dir) => load_in(&dir),
        Err(_) => Ok(AppSettings::default()),
    }
}

// Every write of the file holds this lock, from the first read through the
// rename. All of them use the same temporary file.
static WRITE: Mutex<()> = Mutex::new(());

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Writes the settings waiting in `unwritten`, if there are any.
///
/// The value is taken once this write has the lock, not when it was queued,
/// so a write that had to wait writes the newest settings and never puts an
/// older value back. A write that finds nothing has been overtaken by one
/// that took its change along. After a failure the settings wait again.
pub(crate) fn write_newest(unwritten: &Mutex<Option<AppSettings>>) -> Result<(), SettingsError> {
    let dir = crate::sync::config::app_support_dir()
        .map_err(|e| SettingsError::NoSupportDir(e.to_string()))?;
    write_newest_in(&dir, unwritten)
}

fn write_newest_in(
    dir: &Path,
    unwritten: &Mutex<Option<AppSettings>>,
) -> Result<(), SettingsError> {
    let _guard = lock(&WRITE);
    let Some(settings) = lock(unwritten).take() else {
        return Ok(());
    };
    let written = write_settings(dir, &settings);
    if written.is_err() {
        lock(unwritten).get_or_insert(settings);
    }
    written
}

/// What happens once on a Mac and never again. The settings keep a flag for
/// each, which the app sets by itself and no switch shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Once {
    /// The hint about the shortcut on a display with a camera cutout.
    NotchHint,
    /// The starfish that wobbles for the first favorite.
    FirstStar,
}

impl Once {
    const ALL: [Self; 2] = [Self::NotchHint, Self::FirstStar];

    fn field(self) -> &'static str {
        match self {
            Self::NotchHint => "notch_hint_shown",
            Self::FirstStar => "first_star_given",
        }
    }

    pub(crate) fn has_been(self, settings: &AppSettings) -> bool {
        match self {
            Self::NotchHint => settings.notch_hint_shown,
            Self::FirstStar => settings.first_star_given,
        }
    }

    pub(crate) fn note(self, settings: &mut AppSettings) {
        match self {
            Self::NotchHint => settings.notch_hint_shown = true,
            Self::FirstStar => settings.first_star_given = true,
        }
    }
}

/// Change just the flag of `once` in the latest document. What the user did
/// not set must not replace unknown fields, a more recent edit or a broken
/// file.
pub(crate) fn remember_once(once: Once) -> Result<(), SettingsError> {
    let dir = crate::sync::config::app_support_dir()
        .map_err(|e| SettingsError::NoSupportDir(e.to_string()))?;
    remember_once_in(&dir, once)
}

fn remember_once_in(dir: &Path, once: Once) -> Result<(), SettingsError> {
    remember_field(dir, once.field(), &true)
}

/// Change just the window's place, for an app that runs on the defaults
/// because it could not read the file when it started.
pub(crate) fn remember_window(bounds: WindowBoundsSetting) -> Result<(), SettingsError> {
    let dir = crate::sync::config::app_support_dir()
        .map_err(|e| SettingsError::NoSupportDir(e.to_string()))?;
    remember_field(&dir, "window", &bounds)
}

/// Puts one field into the latest document and leaves the rest of it, and a
/// broken file, as they are.
fn remember_field(dir: &Path, name: &str, value: &impl Serialize) -> Result<(), SettingsError> {
    let _guard = lock(&WRITE);
    let path = dir.join(FILE_NAME);
    let mut document = match fs::read(&path) {
        Ok(bytes) => match serde_json::from_slice::<serde_json::Value>(&bytes) {
            Ok(value) if value.is_object() => value,
            _ => return Ok(()),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            serde_json::to_value(AppSettings::default()).map_err(SettingsError::Serialize)?
        }
        Err(e) => return Err(SettingsError::Io(path, e)),
    };
    document[name] = serde_json::to_value(value).map_err(SettingsError::Serialize)?;
    write_document(dir, &document)
}

/// Puts `settings` into the file, as an earlier run of the app would have.
#[cfg(test)]
pub(crate) fn save(settings: &AppSettings) -> Result<(), SettingsError> {
    write_newest(&Mutex::new(Some(settings.clone())))
}

#[cfg(test)]
fn save_in(dir: &Path, settings: &AppSettings) -> Result<(), SettingsError> {
    write_newest_in(dir, &Mutex::new(Some(settings.clone())))
}

pub(crate) fn load_in(dir: &Path) -> Result<AppSettings, SettingsError> {
    let path = dir.join(FILE_NAME);
    match fs::read_to_string(&path) {
        Ok(text) => match serde_json::from_str::<AppSettings>(&text) {
            Ok(s) => Ok(s),
            // Corrupt file: don't block startup; treat as defaults.
            Err(_) => Ok(AppSettings::default()),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(AppSettings::default()),
        Err(e) => Err(SettingsError::Io(path, e)),
    }
}

/// Fails if the file is there and cannot be read: nobody could say what the
/// write would replace.
fn write_settings(dir: &Path, settings: &AppSettings) -> Result<(), SettingsError> {
    let on_disk = load_in(dir)?;
    // These flags go to disk by themselves, and this value can be from before
    // that.
    let mut current = settings.clone();
    for once in Once::ALL {
        if once.has_been(&on_disk) {
            once.note(&mut current);
        }
    }
    write_document(dir, &current)
}

fn write_document(dir: &Path, settings: &impl Serialize) -> Result<(), SettingsError> {
    fs::create_dir_all(dir).map_err(|e| SettingsError::Io(dir.to_path_buf(), e))?;
    let target = dir.join(FILE_NAME);
    let tmp = {
        let mut buf = target.as_os_str().to_owned();
        buf.push(".tmp");
        PathBuf::from(buf)
    };

    let text = serde_json::to_string_pretty(settings).map_err(SettingsError::Serialize)?;

    {
        let mut file = fs::File::create(&tmp).map_err(|e| SettingsError::Io(tmp.clone(), e))?;
        use std::io::Write as _;
        file.write_all(text.as_bytes())
            .map_err(|e| SettingsError::Io(tmp.clone(), e))?;
        file.sync_all()
            .map_err(|e| SettingsError::Io(tmp.clone(), e))?;
    }
    fs::rename(&tmp, &target).map_err(|e| SettingsError::Io(target, e))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn what_happened_once_survives_an_earlier_snapshot_and_leaves_invalid_settings_intact() {
        for once in Once::ALL {
            let dir = TempDir::new().unwrap();
            let snapshot = AppSettings {
                auto_lock_secs: Some(73),
                ..Default::default()
            };
            assert!(!once.has_been(&snapshot));
            remember_once_in(dir.path(), once).unwrap();
            save_in(dir.path(), &snapshot).unwrap();
            let saved = load_in(dir.path()).unwrap();
            assert_eq!(saved.auto_lock_secs, Some(73));
            for other in Once::ALL {
                assert_eq!(other.has_been(&saved), other == once, "{other:?}");
            }

            let file = dir.path().join(FILE_NAME);
            for damaged in ["{ damaged", "[]"] {
                fs::write(&file, damaged).unwrap();
                remember_once_in(dir.path(), once).unwrap();
                assert_eq!(fs::read_to_string(&file).unwrap(), damaged);
            }
        }
    }

    /// A write that waits for the file writes what the settings are when its
    /// turn comes, not what they were when it started to wait.
    #[test]
    fn a_write_that_had_to_wait_writes_the_newest_settings() {
        let dir = TempDir::new().unwrap();
        let unwritten = Mutex::new(Some(with_launch_cleanup(20)));
        std::thread::scope(|scope| {
            let file = lock(&WRITE);
            let waiting = scope.spawn(|| write_newest_in(dir.path(), &unwritten));
            // Taking the settings comes after the lock on the file, so they
            // are still there however long the other thread has run.
            std::thread::sleep(std::time::Duration::from_millis(50));
            let queued = lock(&unwritten).replace(with_launch_cleanup(40));
            assert!(queued.is_some(), "taken before the file was free");
            drop(file);
            waiting.join().unwrap().unwrap();
        });
        assert_eq!(load_in(dir.path()).unwrap().launch_cleanup_secs, 40);
        assert!(lock(&unwritten).is_none());
    }

    /// A write under way has taken the settings, so nothing is left to write.
    /// The one at the end of the app waits for it all the same.
    #[test]
    fn a_write_with_nothing_left_waits_for_the_one_under_way() {
        let dir = TempDir::new().unwrap();
        let unwritten = Mutex::new(None);
        std::thread::scope(|scope| {
            let file = lock(&WRITE);
            let last = scope.spawn(|| write_newest_in(dir.path(), &unwritten));
            std::thread::sleep(std::time::Duration::from_millis(50));
            assert!(!last.is_finished(), "the app would end during the write");
            drop(file);
            last.join().unwrap().unwrap();
        });
    }

    #[test]
    fn save_then_load_roundtrips() {
        let dir = TempDir::new().unwrap();
        let s = AppSettings {
            auto_lock_secs: Some(60),
            clipboard_clear_secs: None,
            launch_cleanup_secs: 45,
            ..AppSettings::default()
        };
        save_in(dir.path(), &s).unwrap();
        let loaded = load_in(dir.path()).unwrap();
        assert_eq!(loaded, s);
    }

    /// Old settings files (written before launch_cleanup_secs existed)
    /// must deserialize cleanly with the documented default applied -
    /// otherwise upgrading the app would brick the settings file.
    #[test]
    fn missing_launch_cleanup_uses_default() {
        let dir = TempDir::new().unwrap();
        // Write a v0.2.x-shaped settings file (no launch_cleanup_secs).
        fs::write(
            dir.path().join(FILE_NAME),
            r#"{"auto_lock_secs":60,"clipboard_clear_secs":null,"auto_update_check_enabled":true}"#,
        )
        .unwrap();
        let loaded = load_in(dir.path()).unwrap();
        assert_eq!(loaded.launch_cleanup_secs, DEFAULT_LAUNCH_CLEANUP_SECS);
    }

    /// Hand-edited or corrupt TTL values can't be allowed to disable
    /// cleanup (0) or invent a 24-hour window (huge value). The
    /// clamp() is the single defensive choke-point everyone reads
    /// through.
    fn with_launch_cleanup(secs: u32) -> AppSettings {
        AppSettings {
            launch_cleanup_secs: secs,
            ..AppSettings::default()
        }
    }

    #[test]
    fn mac_idle_lock_secs_is_off_by_default_and_round_trips() {
        let defaults = AppSettings::default();
        assert_eq!(defaults.mac_idle_lock_secs, None);
        assert_eq!(defaults.auto_lock_secs, Some(240));
        let json = serde_json::to_string(&defaults).unwrap();
        assert!(json.contains("\"mac_idle_lock_secs\":null"), "{json}");

        let dir = TempDir::new().unwrap();
        for value in [Some(900), Some(300), None] {
            let settings = AppSettings {
                mac_idle_lock_secs: value,
                ..AppSettings::default()
            };
            save_in(dir.path(), &settings).unwrap();
            assert_eq!(load_in(dir.path()).unwrap(), settings);
        }
    }

    /// A settings.json from before the Mac idle setting has to parse, not
    /// fall back to the defaults, and leave the setting off.
    #[test]
    fn an_older_settings_file_reads_the_field_as_off() {
        let older = r#"{"auto_lock_secs":240,"clipboard_clear_secs":10}"#;
        let parsed: AppSettings = serde_json::from_str(older).expect("older file parses");
        assert_eq!(parsed.mac_idle_lock_secs, None);
        assert_eq!(parsed.auto_lock_secs, Some(240));
    }

    /// Closing the window has always locked, so it goes on for whoever has
    /// said nothing about it.
    #[test]
    fn an_older_settings_file_locks_when_the_window_closes() {
        assert!(AppSettings::default().lock_on_close);
        let older = r#"{"auto_lock_secs":240,"clipboard_clear_secs":10}"#;
        let parsed: AppSettings = serde_json::from_str(older).expect("older file parses");
        assert!(parsed.lock_on_close);

        let dir = TempDir::new().unwrap();
        let settings = AppSettings {
            lock_on_close: false,
            ..AppSettings::default()
        };
        save_in(dir.path(), &settings).unwrap();
        assert_eq!(load_in(dir.path()).unwrap(), settings);
    }

    /// Settings files written before these fields existed have to keep
    /// loading, with the documented defaults rather than a failed parse.
    #[test]
    fn a_settings_file_without_theme_or_window_still_loads() {
        let older = r#"{"auto_lock_secs":240,"clipboard_clear_secs":10}"#;
        let parsed: AppSettings = serde_json::from_str(older).expect("older file parses");
        assert_eq!(parsed.theme, ThemeChoice::System);
        assert_eq!(parsed.window, None);
    }

    #[test]
    fn the_theme_choice_cycles_back_to_system() {
        assert_eq!(ThemeChoice::System.next(), ThemeChoice::Light);
        assert_eq!(ThemeChoice::Light.next(), ThemeChoice::Dark);
        assert_eq!(ThemeChoice::Dark.next(), ThemeChoice::System);
    }

    /// Geometry from a hand-edited file must not open a window the user
    /// cannot use.
    #[test]
    fn unusable_window_geometry_is_rejected() {
        let usable = WindowBoundsSetting {
            x: 100.0,
            y: 80.0,
            width: 1200.0,
            height: 800.0,
        };
        assert!(usable.is_usable());
        assert!(
            !WindowBoundsSetting {
                width: MIN_WINDOW_WIDTH - 1.0,
                ..usable
            }
            .is_usable(),
            "below the window minimum"
        );
        assert!(
            !WindowBoundsSetting {
                height: MIN_WINDOW_HEIGHT - 1.0,
                ..usable
            }
            .is_usable(),
            "below the window minimum"
        );
        assert!(
            !WindowBoundsSetting {
                x: f32::NAN,
                ..usable
            }
            .is_usable(),
            "a non-finite coordinate is not a position"
        );
    }

    /// The window of 0.9.6 could be smaller than this one can. One that was
    /// saved smaller opens at its smallest size, where it stood.
    #[test]
    fn a_window_saved_smaller_grows_to_the_least_size() {
        let saved = |width, height| WindowBoundsSetting {
            x: 100.0,
            y: 80.0,
            width,
            height,
        };
        let least = crate::ui::windows::main::LEAST_SIZE;
        for (was, is) in [
            ((MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT), least),
            ((MIN_WINDOW_WIDTH, 800.0), (least.0, 800.0)),
            ((1200.0, MIN_WINDOW_HEIGHT), (1200.0, least.1)),
            ((1200.0, 800.0), (1200.0, 800.0)),
        ] {
            let opens = saved(was.0, was.1).reopens_at(least, &[]);
            assert_eq!(opens, Some(saved(is.0, is.1)), "saved at {was:?}");
        }
        assert_eq!(saved(200.0, 100.0).reopens_at(least, &[]), None);
    }

    /// Undocking a laptop leaves the saved position on a screen that is no
    /// longer there. Restoring it put the window where nobody could drag it
    /// back, and the size-only check accepted every one of those positions.
    #[test]
    fn geometry_on_a_display_that_is_gone_is_rejected() {
        let built_in = WindowBoundsSetting {
            x: 0.0,
            y: 0.0,
            width: 1512.0,
            height: 982.0,
        };
        let on_built_in = WindowBoundsSetting {
            x: 100.0,
            y: 80.0,
            width: 1200.0,
            height: 800.0,
        };
        // Where an external display to the right of the built-in one was.
        let on_unplugged_display = WindowBoundsSetting {
            x: 2000.0,
            ..on_built_in
        };

        assert!(on_unplugged_display.is_usable(), "the size is fine");
        assert!(on_built_in.is_reachable_on(&[built_in]));
        assert!(!on_unplugged_display.is_reachable_on(&[built_in]));
        assert!(
            on_unplugged_display.is_reachable_on(&[
                built_in,
                WindowBoundsSetting {
                    x: 1512.0,
                    ..built_in
                }
            ]),
            "plugging the display back in restores the saved position"
        );
        assert!(
            on_unplugged_display.is_reachable_on(&[]),
            "an unknown display layout keeps the user's geometry"
        );
    }

    /// A window dragged mostly off the edge still has to come back where the
    /// user left it. Only the unreachable case is rejected.
    #[test]
    fn geometry_hanging_off_a_screen_edge_is_kept() {
        let screen = WindowBoundsSetting {
            x: 0.0,
            y: 0.0,
            width: 1512.0,
            height: 982.0,
        };
        let mostly_off_the_right = WindowBoundsSetting {
            x: 1400.0,
            y: 40.0,
            width: 1200.0,
            height: 800.0,
        };
        assert!(mostly_off_the_right.is_reachable_on(&[screen]));
    }

    /// The strip you drag a window by is at its top. A window whose bottom
    /// edge clips a screen while its title bar is above it is as unreachable
    /// as one that missed entirely, and an overlap check alone accepted it.
    #[test]
    fn geometry_whose_title_bar_is_offscreen_is_rejected() {
        let screen = WindowBoundsSetting {
            x: 0.0,
            y: 0.0,
            width: 1512.0,
            height: 982.0,
        };

        // Most of this window is on screen, which an overlap check is happy
        // with. Its title bar is not, so there is nothing to drag.
        let title_bar_above_the_screen = WindowBoundsSetting {
            x: 100.0,
            y: -100.0,
            width: 1200.0,
            height: 800.0,
        };
        assert!(!title_bar_above_the_screen.is_reachable_on(&[screen]));

        let title_bar_below_the_screen = WindowBoundsSetting {
            x: 100.0,
            y: 970.0,
            width: 1200.0,
            height: 800.0,
        };
        assert!(!title_bar_below_the_screen.is_reachable_on(&[screen]));

        let hanging_off_the_bottom = WindowBoundsSetting {
            x: 100.0,
            y: 900.0,
            width: 1200.0,
            height: 800.0,
        };
        assert!(
            hanging_off_the_bottom.is_reachable_on(&[screen]),
            "a window mostly below the screen is still grabbable by its top"
        );
    }

    #[test]
    fn launch_cleanup_secs_clamps_to_range() {
        assert_eq!(with_launch_cleanup(0).launch_cleanup_secs_clamped(), 10);
        assert_eq!(with_launch_cleanup(9999).launch_cleanup_secs_clamped(), 60);
        assert_eq!(with_launch_cleanup(30).launch_cleanup_secs_clamped(), 30);
    }

    #[test]
    fn load_missing_returns_defaults() {
        let dir = TempDir::new().unwrap();
        let loaded = load_in(dir.path()).unwrap();
        assert_eq!(loaded, AppSettings::default());
    }

    #[test]
    fn load_corrupt_returns_defaults_not_error() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join(FILE_NAME), "{ bogus json").unwrap();
        let loaded = load_in(dir.path()).unwrap();
        // Must recover gracefully - don't brick the app on a stray file.
        assert_eq!(loaded, AppSettings::default());
    }

    #[test]
    fn never_options_serialize_as_null() {
        // Belt-and-braces: the UI's "Never" option must round-trip
        // through JSON as `null`, not be silently coerced to 0.
        let s = AppSettings {
            auto_lock_secs: None,
            clipboard_clear_secs: None,
            ..AppSettings::default()
        };
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains("\"auto_lock_secs\":null"));
        assert!(json.contains("\"clipboard_clear_secs\":null"));
    }

    /// Old settings files (written before auto_type_* existed) must
    /// deserialize cleanly with documented defaults applied. Same
    /// shape as the launch_cleanup_secs back-compat check, but a
    /// regression here would be louder: the feature would either
    /// fail to load or default to the wrong combo on upgrade.
    /// settings.json written before the Touch ID feature shipped
    /// must deserialise cleanly with the documented default applied.
    /// A regression here would silently flip every upgrading user
    /// to "biometry-only" - breaking the clamshell-mode unlock
    /// flow they may rely on without ever opening Settings.
    #[test]
    fn missing_biometric_fallback_uses_default_true() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join(FILE_NAME),
            r#"{"auto_lock_secs":60,"clipboard_clear_secs":null,"auto_update_check_enabled":true,"launch_cleanup_secs":30,"auto_type_enabled":false,"auto_type_hotkey":"ctrl+alt+v","auto_type_sequence":"{USERNAME}"}"#,
        )
        .unwrap();
        let loaded = load_in(dir.path()).unwrap();
        assert!(loaded.biometric_allow_passcode_fallback);
    }

    /// settings.json written before auto-sync shipped must deserialise
    /// with the feature ON at the 15-min default - a regression here
    /// would silently leave upgrading users with no keep-alive, which
    /// is the precise failure mode the feature was added to fix.
    #[test]
    fn missing_auto_sync_secs_uses_default_on() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join(FILE_NAME),
            r#"{"auto_lock_secs":60,"clipboard_clear_secs":null,"auto_update_check_enabled":true,"launch_cleanup_secs":30}"#,
        )
        .unwrap();
        let loaded = load_in(dir.path()).unwrap();
        assert_eq!(loaded.auto_sync_secs, Some(DEFAULT_AUTO_SYNC_SECS));
    }

    /// A hand-edited or corrupt sub-floor interval must be clamped up to
    /// the 60 s floor, while `None` (= "Never") passes through untouched.
    fn with_auto_sync(secs: Option<u64>) -> AppSettings {
        AppSettings {
            auto_sync_secs: secs,
            ..AppSettings::default()
        }
    }

    #[test]
    fn auto_sync_secs_clamps_to_floor_but_keeps_none() {
        assert_eq!(
            with_auto_sync(Some(1)).auto_sync_secs_clamped(),
            Some(AUTO_SYNC_SECS_FLOOR)
        );
        assert_eq!(
            with_auto_sync(Some(1800)).auto_sync_secs_clamped(),
            Some(1800)
        );
        assert_eq!(with_auto_sync(None).auto_sync_secs_clamped(), None);
    }

    #[test]
    fn missing_auto_type_fields_use_defaults() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join(FILE_NAME),
            r#"{"auto_lock_secs":60,"clipboard_clear_secs":null,"auto_update_check_enabled":true,"launch_cleanup_secs":30}"#,
        )
        .unwrap();
        let loaded = load_in(dir.path()).unwrap();
        assert!(!loaded.auto_type_enabled, "opt-in default off");
        assert_eq!(loaded.auto_type_hotkey, default_auto_type_hotkey());
        assert_eq!(loaded.auto_type_sequence, default_auto_type_sequence());
    }
}
