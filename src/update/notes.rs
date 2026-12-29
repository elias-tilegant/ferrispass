//! Small files of the updater beside the settings, none of them about a vault.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum WhatsNewError {
    #[error("could not locate app-support directory: {0}")]
    NoSupportDir(String),

    #[error("io error on {0}: {1}")]
    Io(PathBuf, #[source] io::Error),

    #[error("could not serialise update notes: {0}")]
    Serialize(#[source] serde_json::Error),
}

pub(crate) fn app_support_dir() -> Result<PathBuf, WhatsNewError> {
    crate::sync::config::app_support_dir().map_err(|e| WhatsNewError::NoSupportDir(e.to_string()))
}

/// Puts `value` into the file `name` in one step, so nobody reads half of it.
pub(crate) fn write_json(
    dir: &Path,
    name: &str,
    value: &impl Serialize,
) -> Result<(), WhatsNewError> {
    fs::create_dir_all(dir).map_err(|e| WhatsNewError::Io(dir.to_path_buf(), e))?;
    let target = dir.join(name);
    let tmp = {
        let mut buf = target.as_os_str().to_owned();
        buf.push(".tmp");
        PathBuf::from(buf)
    };

    let text = serde_json::to_string_pretty(value).map_err(WhatsNewError::Serialize)?;

    {
        let mut file = fs::File::create(&tmp).map_err(|e| WhatsNewError::Io(tmp.clone(), e))?;
        use std::io::Write as _;
        file.write_all(text.as_bytes())
            .map_err(|e| WhatsNewError::Io(tmp.clone(), e))?;
        file.sync_all()
            .map_err(|e| WhatsNewError::Io(tmp.clone(), e))?;
    }
    fs::rename(&tmp, &target).map_err(|e| WhatsNewError::Io(target, e))?;
    Ok(())
}
