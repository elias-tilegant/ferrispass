//! Provider-neutral cloud sync. Owns provider discovery and configuration,
//! plus the SharePoint OAuth/Graph and Apple iCloud Drive file adapters.
//! per-vault sync configuration, and the upload-on-save orchestration.
//!
//! Short overview:
//!
//! - Auth: device-code flow against `login.microsoftonline.com`, refresh
//!   tokens persisted to the macOS Keychain, one for each account (`sign_in`).
//! - Storage: each synced vault has a `SyncConfig` JSON file under the app's
//!   support dir, keyed by the SHA-256 of the canonical local path.
//! - Save flow: `AppState::save_async`'s success branch chains an upload
//!   via `AppState::sync_now_for_path`. Disk saves and pushes are each
//!   serialized per path with a dirty-on-burst guard (`saves_in_flight`,
//!   `syncs_in_flight`) so rapid edits collapse into the latest write and
//!   exactly one follow-up push instead of concurrent same-etag uploads.
//! - Conflicts: 412 on upload triggers a remote-decrypt + entry-level diff
//!   (see `crate::keepass::merge`); user resolves per entry; merged file is
//!   re-uploaded with the fresh ETag.

pub mod auth;
pub mod config;
pub mod graph;
pub mod http;
pub mod icloud;
pub mod link;
pub mod lock;
pub mod other;
pub(crate) mod quote;
pub mod service;
pub mod shared_vault;
pub mod sign_in;
#[cfg(test)]
pub(crate) mod test_cloud;
pub mod tokens;
