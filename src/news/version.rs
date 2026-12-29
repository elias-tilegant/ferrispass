//! What a version is called on the screen, and which release a test build
//! belongs to.

use semver::Version;

/// Longer than any version FerrisPass gets. One from outside can be.
const LONGEST: usize = 24;

/// The release a version belongs to: 1.0.0 for 1.0.0-pre.2. What is said about
/// a version, and what somebody has read of it, goes by this.
pub fn release(version: &Version) -> Version {
    Version::new(version.major, version.minor, version.patch)
}

/// "1.0", "1.0.2", and all of it for a test build: "1.1.0-pre.2".
pub fn shown(version: &Version) -> String {
    let Version {
        major,
        minor,
        patch,
        ..
    } = version;
    if !version.pre.is_empty() {
        return cut(format!("{major}.{minor}.{patch}-{}", version.pre));
    }
    if *patch == 0 {
        format!("{major}.{minor}")
    } else {
        format!("{major}.{minor}.{patch}")
    }
}

/// The same for a version that is only a text yet.
pub fn shown_text(version: &str) -> String {
    Version::parse(version).map_or_else(|_| cut(version.to_owned()), |version| shown(&version))
}

fn cut(text: String) -> String {
    match text.char_indices().nth(LONGEST) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_is_called_what_people_call_it() {
        for (version, name) in [
            ("1.0.0", "1.0"),
            ("0.10.0", "0.10"),
            ("1.0.2", "1.0.2"),
            ("0.9.6", "0.9.6"),
            ("1.1.0-pre.2", "1.1.0-pre.2"),
            ("1.1.0+42", "1.1"),
            ("no version", "no version"),
        ] {
            assert_eq!(shown_text(version), name);
        }
        let long = format!("1.0.0-{}", "x".repeat(10_000));
        assert_eq!(shown_text(&long), format!("1.0.0-{}…", "x".repeat(18)));
    }
}
