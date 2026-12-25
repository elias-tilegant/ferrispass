//! Friendly metadata for an available update - what the UI needs to display
//! the "FerrisPass 0.2.1 available" banner and the release-notes modal.
//!
//! Distinct from `cargo_packager_updater::Update` because that type owns
//! HTTP state and isn't `Clone`. We extract the parts the UI cares about
//! into this `Clone + Send + Sync` struct so it can live inside `AppState`
//! enum variants and survive the round-trip through GPUI subscriptions.

use semver::Version;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use thiserror::Error;

use crate::news::{self, Brings, Reader, Release};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UpdateInfo {
    /// Semver string of the upstream release (e.g. `"0.2.1"`).
    pub version: String,
    /// Free-form release notes from the manifest's `notes` field. Empty
    /// string when the manifest didn't include any.
    pub notes: String,
    /// Optional publish timestamp from the manifest's `pub_date` field
    /// (RFC 3339). Display-only; we don't gate updates on it.
    pub pub_date: Option<String>,
    /// Opaque digest of the exact signed manifest the user confirmed. It is
    /// session-only and deliberately omitted from persisted "What's New"
    /// metadata, where it no longer has a security purpose.
    #[serde(skip)]
    pub(crate) candidate_id: Option<String>,
    /// What the signed manifest says for people, about this version and the
    /// ones before it. Not kept either: once it is installed, the version has
    /// its words inside.
    #[serde(skip)]
    pub news: Vec<Release>,
}

impl UpdateInfo {
    /// What it would bring to the version that runs.
    pub fn brings(&self, reader: Reader<'_>) -> Brings {
        self.for_the_running_one(|running, offered| {
            news::brings(running, offered, &self.news, reader)
        })
    }

    /// Whether the signed manifest says that it closes a security hole of the
    /// version that runs.
    pub fn closes_a_hole(&self) -> bool {
        self.for_the_running_one(|running, offered| {
            news::closes_a_hole(running, offered, &self.news)
        })
    }

    fn for_the_running_one<R: Default>(&self, ask: impl FnOnce(&Version, &Version) -> R) -> R {
        let offered = Version::parse(&self.version);
        offered.map_or_else(|_| R::default(), |offered| ask(&news::running(), &offered))
    }
}

#[derive(Debug, Error)]
pub enum UpdateError {
    /// Network failure during manifest fetch or update download.
    #[error("network error: {0}")]
    Network(String),

    /// Manifest reachable but malformed, or signature couldn't be parsed.
    #[error("could not parse update response: {0}")]
    Parse(String),

    /// Public key embedded in the binary doesn't match the signature on
    /// the downloaded bundle. Hard fail - never apply unverified updates.
    #[error("update signature did not verify against the embedded public key")]
    SignatureInvalid,

    /// The signed release changed after the user confirmed an update. The
    /// caller must show the new release and ask for confirmation again.
    #[error("update changed after confirmation (expected {expected}, found {actual})")]
    VersionMismatch { expected: String, actual: String },

    /// The re-fetched signed manifest or the updater library's parsed
    /// candidate differs from what the user confirmed. Never download it.
    #[error("update candidate no longer matches the signed release you confirmed")]
    ManifestMismatch,

    /// Disk write or atomic-replace failed during install.
    #[error("could not install update: {0}")]
    Install(String),

    /// FerrisPass runs from a place where nothing can be replaced: its disk
    /// image, or the copy macOS makes of an app in quarantine.
    #[error("could not install update: {0}")]
    WrongPlace(String),

    /// The app was swapped and could not be swapped back for certain. `kept`
    /// is where the other copy of the app still is.
    #[error("could not install update: {detail}")]
    Unresolved { kept: PathBuf, detail: String },

    /// Embedded public key is the zeroed placeholder. Means the maintainer
    /// hasn't run `scripts/setup-minisign.sh` yet - signed updates aren't
    /// possible until they do.
    #[error("update signing isn't configured for this build (placeholder public key)")]
    PlaceholderKey,
}

/// What an [`UpdateError`] means to the person who reads about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// The network or GitHub. Trying again later helps.
    NotReached,
    /// An answer came, and it is not one FerrisPass trusts or understands.
    NotVerified,
    /// The app has to be moved first.
    WrongPlace,
    /// The app on the disk may be either version. The other copy is here.
    Unresolved { kept: PathBuf },
    /// The disk. Nothing was replaced.
    NotReplaced,
}

impl UpdateError {
    pub fn trouble(&self) -> Trouble {
        match self {
            Self::Network(_) => Trouble::NotReached,
            Self::Parse(_)
            | Self::SignatureInvalid
            | Self::VersionMismatch { .. }
            | Self::ManifestMismatch
            | Self::PlaceholderKey => Trouble::NotVerified,
            Self::Install(_) => Trouble::NotReplaced,
            Self::WrongPlace(_) => Trouble::WrongPlace,
            Self::Unresolved { kept, .. } => Trouble::Unresolved { kept: kept.clone() },
        }
    }

    /// Whether the release changed since somebody said yes to it. It has to be
    /// shown again before it is installed.
    pub fn release_changed(&self) -> bool {
        matches!(self, Self::VersionMismatch { .. } | Self::ManifestMismatch)
    }
}
