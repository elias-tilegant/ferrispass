//! Signed update-manifest handling around `cargo-packager-updater`.
//!
//! The updater crate verifies the downloaded application bundle, but not the
//! manifest that assigns a version and URL to that signature. FerrisPass
//! therefore verifies a detached signature over the complete manifest first
//! and binds the install candidate to those signed fields before downloading.

use std::collections::HashMap;
#[cfg(test)]
use std::io::Read;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use cargo_packager_updater::{Config, Update, check_update, target};
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde::Deserialize;
use sha2::Digest as _;
use url::Url;

use super::info::{UpdateError, UpdateInfo};
use super::{MINISIGN_PUBLIC_KEY, UPDATE_ENDPOINT, UPDATE_SIGNATURE_ENDPOINT};
use crate::news::Release;

const MAX_MANIFEST_BYTES: u64 = 256 * 1024;
const MAX_MANIFEST_SIGNATURE_BYTES: u64 = 16 * 1024;
const MAX_BUNDLE_BYTES: u64 = 512 * 1024 * 1024;

/// Ask the GitHub-hosted, signed manifest whether a newer release exists.
/// Blocking: call from `cx.background_spawn`.
#[cfg_attr(test, allow(dead_code))]
pub(super) fn check() -> Result<Option<UpdateInfo>, UpdateError> {
    ensure_signing_configured()?;

    let release = fetch_verified_manifest()?;
    let current = current_version()?;
    if release.version <= current {
        return Ok(None);
    }

    Ok(Some(release.info()))
}

/// Install exactly `expected_version`, which must be the signed version the
/// user confirmed. A newer manifest appearing between check and install is
/// reported as a mismatch and is never installed implicitly.
///
/// FerrisPass performs a second cryptographic check over the bundle itself.
/// Before download, all security-relevant candidate fields are compared
/// against the signed manifest to prevent replaying a different previously
/// signed bundle under the confirmed version.
///
/// `on_progress(downloaded, total)` receives cumulative downloaded bytes.
/// Blocking: call from `cx.background_spawn`.
#[cfg_attr(test, allow(dead_code))]
pub(super) fn install<F>(expected: &UpdateInfo, on_progress: F) -> Result<UpdateInfo, UpdateError>
where
    F: Fn(usize, Option<u64>) + Send + 'static,
{
    let release = fetch_verified_manifest()?;

    release.validate_expected_candidate(expected)?;

    let config = build_config()?;
    let current = current_version()?;
    let update = check_update(current, config)
        .map_err(map_err)?
        // The manifest has one, so the two answers are not from one release.
        .ok_or(UpdateError::ManifestMismatch)?;

    release.validate_candidate(&update)?;
    let info = release.info();

    let bytes = download_bundle(&release.platform, on_progress)?;
    verify_bundle(&bytes, &release.platform.signature)?;

    #[cfg(target_os = "macos")]
    super::macos_installer::install(&update.extract_path, bytes)?;

    #[cfg(not(target_os = "macos"))]
    update.install(bytes).map_err(map_err)?;

    Ok(info)
}

#[derive(Debug, Deserialize)]
struct ReleaseManifest {
    version: String,
    #[serde(default)]
    notes: Option<String>,
    #[serde(default)]
    pub_date: Option<String>,
    /// The words of the last versions, see `crate::news`. Whatever stands
    /// there, the rest of the manifest counts.
    #[serde(default)]
    news: serde_json::Value,
    platforms: HashMap<String, ReleasePlatform>,
}

#[derive(Debug, Deserialize)]
struct ReleasePlatform {
    signature: String,
    url: Url,
    format: String,
    size: u64,
}

#[derive(Debug)]
struct VerifiedRelease {
    version: Version,
    notes: String,
    pub_date: Option<String>,
    news: Vec<Release>,
    platform: ReleasePlatform,
    candidate_id: String,
}

impl VerifiedRelease {
    fn parse(bytes: &[u8]) -> Result<Self, UpdateError> {
        let manifest: ReleaseManifest = serde_json::from_slice(bytes)
            .map_err(|e| UpdateError::Parse(format!("signed manifest: {e}")))?;
        let version = Version::parse(&manifest.version)
            .map_err(|e| UpdateError::Parse(format!("manifest version: {e}")))?;
        let target = target().ok_or_else(|| {
            UpdateError::Parse("updates are not supported on this platform".into())
        })?;
        let platform = manifest.platforms.get(&target).ok_or_else(|| {
            UpdateError::Parse(format!("signed manifest has no entry for {target}"))
        })?;

        if platform.signature.trim().is_empty() {
            return Err(UpdateError::Parse(
                "signed manifest contains an empty bundle signature".into(),
            ));
        }
        if platform.url.scheme() != "https" {
            return Err(UpdateError::Parse(
                "signed manifest bundle URL must use HTTPS".into(),
            ));
        }
        if platform.size == 0 || platform.size > MAX_BUNDLE_BYTES {
            return Err(UpdateError::Parse(format!(
                "signed manifest bundle size must be between 1 and {MAX_BUNDLE_BYTES} bytes"
            )));
        }

        Ok(Self {
            version,
            notes: manifest.notes.unwrap_or_default(),
            pub_date: manifest.pub_date,
            news: crate::news::from_manifest(manifest.news),
            platform: ReleasePlatform {
                signature: platform.signature.clone(),
                url: platform.url.clone(),
                format: platform.format.clone(),
                size: platform.size,
            },
            candidate_id: BASE64.encode(sha2::Sha256::digest(bytes)),
        })
    }

    fn info(&self) -> UpdateInfo {
        UpdateInfo {
            version: self.version.to_string(),
            notes: self.notes.clone(),
            pub_date: self.pub_date.clone(),
            candidate_id: Some(self.candidate_id.clone()),
            news: self.news.clone(),
        }
    }

    fn validate_expected_candidate(&self, expected: &UpdateInfo) -> Result<(), UpdateError> {
        let expected_version = Version::parse(&expected.version)
            .map_err(|e| UpdateError::Parse(format!("confirmed version: {e}")))?;
        if self.version != expected_version {
            return Err(UpdateError::VersionMismatch {
                expected: expected_version.to_string(),
                actual: self.version.to_string(),
            });
        }
        if expected.candidate_id.as_deref() != Some(&self.candidate_id) {
            return Err(UpdateError::ManifestMismatch);
        }
        Ok(())
    }

    fn validate_candidate(&self, update: &Update) -> Result<(), UpdateError> {
        let matches = update.version == self.version.to_string()
            && update.download_url == self.platform.url
            && update.signature == self.platform.signature
            && update.format.to_string() == self.platform.format;

        if matches {
            Ok(())
        } else {
            Err(UpdateError::ManifestMismatch)
        }
    }
}

fn fetch_verified_manifest() -> Result<VerifiedRelease, UpdateError> {
    // The manifest and its .minisig are two separate requests against
    // `/releases/latest/download/…`. A release publishing between them
    // pairs the old manifest with the new signature - a benign transient
    // race that would otherwise surface as an alarming signature failure.
    // Re-fetch the pair once before reporting the error for real.
    let mut attempt = 0;
    loop {
        attempt += 1;
        let manifest = download_limited(UPDATE_ENDPOINT, MAX_MANIFEST_BYTES)?;
        let signature = download_limited(UPDATE_SIGNATURE_ENDPOINT, MAX_MANIFEST_SIGNATURE_BYTES)?;
        match verify_manifest(&manifest, &signature) {
            Ok(()) => return VerifiedRelease::parse(&manifest),
            Err(_) if attempt < 2 => continue,
            Err(error) => return Err(error),
        }
    }
}

/// Exact bytes, never a lossy string: the manifest and its signature are
/// verified byte for byte before anything in them is parsed.
fn download_limited(url: &str, max_bytes: u64) -> Result<Vec<u8>, UpdateError> {
    let request = crate::sync::http::metadata_client()
        .map_err(|error| UpdateError::Network(error.to_string()))?
        .get(url)
        .header(reqwest::header::ACCEPT, "application/octet-stream")
        .header(reqwest::header::USER_AGENT, "FerrisPass updater");
    crate::sync::http::fetch_metadata_bytes(request, max_bytes).map_err(|error| match error {
        crate::sync::http::TransferError::TooLarge { max_bytes } => UpdateError::Parse(format!(
            "update metadata exceeds the {max_bytes}-byte limit"
        )),
        other => UpdateError::Network(other.to_string()),
    })
}

fn download_bundle<F>(platform: &ReleasePlatform, on_progress: F) -> Result<Vec<u8>, UpdateError>
where
    F: Fn(usize, Option<u64>),
{
    let request = crate::sync::http::transfer_client()
        .map_err(|error| UpdateError::Network(error.to_string()))?
        .get(platform.url.as_str())
        .header(reqwest::header::ACCEPT, "application/octet-stream")
        .header(reqwest::header::USER_AGENT, "FerrisPass updater");
    let expected = platform.size;
    crate::sync::http::run_transfer(async move {
        let response = request
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|error| UpdateError::Network(error.to_string()))?;
        if let Some(content_length) = response.content_length()
            && content_length != expected
        {
            return Err(UpdateError::Network(format!(
                "update bundle length mismatch (signed {expected}, received {content_length})"
            )));
        }
        read_exact_bundle_response(response, expected, on_progress).await
    })
    .map_err(|error| UpdateError::Network(error.to_string()))?
}

async fn read_exact_bundle_response<F>(
    mut response: reqwest::Response,
    expected: u64,
    on_progress: F,
) -> Result<Vec<u8>, UpdateError>
where
    F: Fn(usize, Option<u64>),
{
    if expected == 0 || expected > MAX_BUNDLE_BYTES {
        return Err(UpdateError::Parse(
            "signed update bundle size is out of range".into(),
        ));
    }
    let capacity = usize::try_from(expected)
        .map_err(|_| UpdateError::Parse("signed update bundle size is too large".into()))?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(capacity).map_err(|error| {
        UpdateError::Install(format!("could not reserve bundle buffer: {error}"))
    })?;

    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| UpdateError::Network(error.to_string()))?
    {
        let new_len = bytes
            .len()
            .checked_add(chunk.len())
            .ok_or_else(|| UpdateError::Network("update bundle size overflow".into()))?;
        if new_len > capacity {
            return Err(UpdateError::Network(format!(
                "update bundle length mismatch (signed {expected}, received more than {expected})"
            )));
        }
        bytes.extend_from_slice(&chunk);
        on_progress(bytes.len(), Some(expected));
    }

    if bytes.len() != capacity {
        return Err(UpdateError::Network(format!(
            "update bundle length mismatch (signed {expected}, received {})",
            bytes.len()
        )));
    }
    Ok(bytes)
}

#[cfg(test)]
fn read_exact_bundle<R, F>(
    mut reader: R,
    expected: u64,
    on_progress: F,
) -> Result<Vec<u8>, UpdateError>
where
    R: Read,
    F: Fn(usize, Option<u64>),
{
    if expected == 0 || expected > MAX_BUNDLE_BYTES {
        return Err(UpdateError::Parse(
            "signed update bundle size is out of range".into(),
        ));
    }

    let capacity = usize::try_from(expected)
        .map_err(|_| UpdateError::Parse("signed update bundle size is too large".into()))?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(capacity).map_err(|error| {
        UpdateError::Install(format!("could not reserve bundle buffer: {error}"))
    })?;
    let mut chunk = [0u8; 64 * 1024];

    loop {
        let remaining = expected
            .saturating_add(1)
            .saturating_sub(bytes.len() as u64);
        if remaining == 0 {
            break;
        }
        let read_len = usize::try_from(remaining.min(chunk.len() as u64)).unwrap_or(chunk.len());
        let count = reader
            .read(&mut chunk[..read_len])
            .map_err(|error| UpdateError::Network(error.to_string()))?;
        if count == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..count]);
        on_progress(bytes.len().min(capacity), Some(expected));
    }

    if bytes.len() as u64 != expected {
        return Err(UpdateError::Network(format!(
            "update bundle length mismatch (signed {expected}, received {})",
            bytes.len()
        )));
    }
    Ok(bytes)
}

fn verify_manifest(manifest: &[u8], signature: &[u8]) -> Result<(), UpdateError> {
    let public_key =
        PublicKey::decode(MINISIGN_PUBLIC_KEY.trim()).map_err(|_| UpdateError::SignatureInvalid)?;
    let signature = std::str::from_utf8(signature)
        .ok()
        .and_then(|value| Signature::decode(value).ok())
        .ok_or(UpdateError::SignatureInvalid)?;

    public_key
        .verify(manifest, &signature, false)
        .map_err(|_| UpdateError::SignatureInvalid)
}

fn verify_bundle(bundle: &[u8], encoded_signature: &str) -> Result<(), UpdateError> {
    let public_key =
        PublicKey::decode(MINISIGN_PUBLIC_KEY.trim()).map_err(|_| UpdateError::SignatureInvalid)?;
    let signature = BASE64
        .decode(encoded_signature)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .and_then(|value| Signature::decode(&value).ok())
        .ok_or(UpdateError::SignatureInvalid)?;

    public_key
        .verify(bundle, &signature, false)
        .map_err(|_| UpdateError::SignatureInvalid)
}

fn ensure_signing_configured() -> Result<(), UpdateError> {
    let raw = MINISIGN_PUBLIC_KEY.trim();
    if raw.contains("PLACEHOLDER") || raw.contains("AAAAAAAAAAAA") {
        Err(UpdateError::PlaceholderKey)
    } else {
        Ok(())
    }
}

fn build_config() -> Result<Config, UpdateError> {
    ensure_signing_configured()?;

    // cargo-packager-updater expects base64 of the entire two-line public-key
    // file and decodes it internally before verifying the bundle signature.
    let pubkey = BASE64.encode(MINISIGN_PUBLIC_KEY.trim().as_bytes());
    let endpoint = UPDATE_ENDPOINT
        .parse()
        .map_err(|e: url::ParseError| UpdateError::Parse(format!("endpoint URL: {e}")))?;

    Ok(Config {
        endpoints: vec![endpoint],
        pubkey,
        ..Default::default()
    })
}

fn current_version() -> Result<Version, UpdateError> {
    Version::parse(env!("CARGO_PKG_VERSION"))
        .map_err(|e| UpdateError::Parse(format!("CARGO_PKG_VERSION: {e}")))
}

fn map_err(e: cargo_packager_updater::Error) -> UpdateError {
    let msg = e.to_string();
    let lower = msg.to_lowercase();

    if lower.contains("base64") || lower.contains("invalid symbol") || lower.contains("decode") {
        UpdateError::Parse(msg)
    } else if lower.contains("signature") || lower.contains("pubkey") || lower.contains("verify") {
        UpdateError::SignatureInvalid
    } else if lower.contains("install")
        || lower.contains("relocate")
        || lower.contains("extract")
        || lower.contains("permission")
    {
        UpdateError::Install(msg)
    } else if lower.contains("parse") || lower.contains("json") || lower.contains("deserialize") {
        UpdateError::Parse(msg)
    } else {
        UpdateError::Network(msg)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use cargo_packager_updater::UpdateFormat;

    use super::*;

    fn release() -> VerifiedRelease {
        VerifiedRelease {
            version: Version::parse("1.2.3").unwrap(),
            notes: "Security fixes".into(),
            pub_date: Some("2026-07-13T12:00:00Z".into()),
            news: Vec::new(),
            platform: ReleasePlatform {
                signature: "signed-payload".into(),
                url: Url::parse("https://example.test/FerrisPass-1.2.3.app.tar.gz").unwrap(),
                format: "app".into(),
                size: 4,
            },
            candidate_id: "confirmed-manifest".into(),
        }
    }

    fn candidate(release: &VerifiedRelease) -> Update {
        Update {
            config: Config::default(),
            body: None,
            current_version: "1.2.2".into(),
            version: release.version.to_string(),
            date: None,
            target: "macos".into(),
            extract_path: PathBuf::from("FerrisPass.app"),
            download_url: release.platform.url.clone(),
            signature: release.platform.signature.clone(),
            timeout: None,
            headers: Default::default(),
            format: UpdateFormat::App,
        }
    }

    #[test]
    fn accepts_candidate_bound_to_signed_manifest() {
        let release = release();
        assert!(release.validate_candidate(&candidate(&release)).is_ok());
    }

    #[test]
    fn rejects_replayed_bundle_under_confirmed_version() {
        let release = release();
        let mut candidate = candidate(&release);
        candidate.download_url =
            Url::parse("https://example.test/FerrisPass-1.2.2.app.tar.gz").unwrap();
        candidate.signature = "previously-signed-payload".into();

        assert!(matches!(
            release.validate_candidate(&candidate),
            Err(UpdateError::ManifestMismatch)
        ));
    }

    #[test]
    fn rejects_version_not_bound_to_signed_manifest() {
        let release = release();
        let mut candidate = candidate(&release);
        candidate.version = "1.2.4".into();

        assert!(matches!(
            release.validate_candidate(&candidate),
            Err(UpdateError::ManifestMismatch)
        ));
    }

    #[test]
    fn requires_the_version_the_user_confirmed() {
        let release = release();
        let mut expected = release.info();
        expected.version = "1.2.2".into();
        let error = release.validate_expected_candidate(&expected).unwrap_err();

        assert!(matches!(
            error,
            UpdateError::VersionMismatch { expected, actual }
                if expected == "1.2.2" && actual == "1.2.3"
        ));
    }

    /// The words are for reading. An update must not depend on them.
    #[test]
    fn whatever_is_said_about_a_version_it_can_be_installed() {
        let manifest = |news: Option<serde_json::Value>| {
            let mut manifest = serde_json::json!({
                "version": "99.0.1",
                "platforms": {
                    target().expect("a platform"): {
                        "signature": "signed-payload",
                        "url": "https://example.test/FerrisPass.app.tar.gz",
                        "format": "app",
                        "size": 4,
                    },
                },
            });
            if let Some(news) = news {
                manifest["news"] = news;
            }
            let bytes = serde_json::to_vec(&manifest).unwrap();
            VerifiedRelease::parse(&bytes).expect("a release").info()
        };
        let row = |text: &str| {
            let row = serde_json::json!({"label": {"en": "Files"}, "text": {"en": text}});
            serde_json::json!([row])
        };
        for unreadable in [
            serde_json::json!(null),
            serde_json::json!("new things"),
            serde_json::json!({"version": "99.0.1"}),
            serde_json::json!([7, {"version": []}, [[[[]]]]]),
        ] {
            assert_eq!(manifest(Some(unreadable)).news, []);
        }
        assert!(!manifest(None).closes_a_hole());

        let signed = manifest(Some(serde_json::json!([
            {"version": "99.0.1", "rows": row("Files stay.")},
            {"version": "99.0.0", "security": {}},
            // It is not on offer, so nobody is told about it.
            {"version": "99.0.2", "rows": row("Something else.")},
        ])));
        assert!(signed.closes_a_hole(), "the version in between does");
        let brings = signed.brings(crate::news::Reader {
            language: crate::i18n::Language::English,
            vaults: &[],
        });
        let rows: Vec<&str> = brings.rows.iter().map(|row| row.text.as_str()).collect();
        assert_eq!((brings.holes, rows), (1, vec!["Files stay."]));
        // What is kept for the next start has none of it.
        let kept = serde_json::to_value(&signed).unwrap();
        assert_eq!(kept.get("news"), None);
    }

    #[test]
    fn requires_the_exact_manifest_the_user_confirmed() {
        let release = release();
        let mut expected = release.info();
        expected.candidate_id = Some("same-version-but-different-manifest".into());

        assert!(matches!(
            release.validate_expected_candidate(&expected),
            Err(UpdateError::ManifestMismatch)
        ));
    }

    #[test]
    fn rejects_unsigned_manifest_data() {
        assert!(matches!(
            verify_manifest(br#"{"version":"9.9.9"}"#, b"not a minisign signature"),
            Err(UpdateError::SignatureInvalid)
        ));
    }

    #[test]
    fn bounded_bundle_reader_requires_signed_length() {
        let progress = std::cell::RefCell::new(Vec::new());
        let bytes = read_exact_bundle(std::io::Cursor::new(b"test"), 4, |done, total| {
            progress.borrow_mut().push((done, total));
        })
        .unwrap();

        assert_eq!(bytes, b"test");
        assert_eq!(progress.borrow().last(), Some(&(4, Some(4))));
        assert!(read_exact_bundle(std::io::Cursor::new(b"too long"), 3, |_, _| {}).is_err());
        assert!(read_exact_bundle(std::io::Cursor::new(b"short"), 8, |_, _| {}).is_err());
    }
}
