//! What the small window "About FerrisPass" knows: which version this is, where
//! to report something, and under which licenses it all is. No GPUI types.
//!
//! The addresses are written down here and nowhere else. Nothing about the Mac
//! or a vault is ever put into one.

mod libraries;
mod reflow;

use semver::Version;

#[cfg(test)]
pub use libraries::fake;
pub use libraries::{Libraries, Library};
pub use reflow::paragraphs;

use crate::news::shown;

pub const SOURCE_CODE: &str = "https://github.com/elias-tilegant/ferrispass";

/// The form for something that does not work. Everybody can read it.
pub const NEW_ISSUE: &str = "https://github.com/elias-tilegant/ferrispass/issues/new";

/// The form that `SECURITY.md` names. Only those who work on FerrisPass can
/// read it.
pub const NEW_ADVISORY: &str =
    "https://github.com/elias-tilegant/ferrispass/security/advisories/new";

/// What helps in every report: "FerrisPass 1.0, macOS 27.2". A test build says
/// all of its version, since there can be many before a release.
pub fn version_line(running: &Version, macos: Option<&str>) -> String {
    let app = format!("FerrisPass {}", shown(running));
    match macos {
        Some(macos) => format!("{app}, macOS {macos}"),
        None => app,
    }
}

/// What FerrisPass is made of besides the libraries, each with a license of its
/// own. The texts are a part of the app: they need no network and no file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    FerrisPass,
    /// The type secrets are set in.
    Atkinson,
    /// The one before it, which steps in where that is missing.
    JetBrains,
    /// The glyphs.
    Lucide,
}

impl Part {
    pub const ALL: [Self; 4] = [
        Self::FerrisPass,
        Self::Atkinson,
        Self::JetBrains,
        Self::Lucide,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::FerrisPass => "FerrisPass",
            Self::Atkinson => "Atkinson Hyperlegible Mono",
            Self::JetBrains => "JetBrains Mono",
            Self::Lucide => "Lucide",
        }
    }

    pub fn license(self) -> &'static str {
        match self {
            Self::FerrisPass => include_str!("../../LICENSE"),
            Self::Atkinson => {
                include_str!("../../assets/licenses/OFL-AtkinsonHyperlegibleMono.txt")
            }
            Self::JetBrains => include_str!("../../assets/licenses/OFL-JetBrainsMono.txt"),
            Self::Lucide => include_str!("../../assets/licenses/ISC-Lucide.txt"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_for_a_report_has_both_versions() {
        for (running, macos, line) in [
            ("1.0.0", Some("27.2"), "FerrisPass 1.0, macOS 27.2"),
            ("1.0.2", Some("26.0.1"), "FerrisPass 1.0.2, macOS 26.0.1"),
            (
                "1.1.0-pre.2",
                Some("27.2"),
                "FerrisPass 1.1.0-pre.2, macOS 27.2",
            ),
            ("1.0.0", None, "FerrisPass 1.0"),
        ] {
            let running = Version::parse(running).expect("a version");
            assert_eq!(version_line(&running, macos), line);
        }
    }

    /// `SECURITY.md` and the window lead to the same form, and an address has
    /// nothing in it but the way to its page.
    #[test]
    fn the_addresses_are_the_ones_of_the_project() {
        assert_eq!(SOURCE_CODE, env!("CARGO_PKG_REPOSITORY"));
        assert!(include_str!("../../SECURITY.md").contains(NEW_ADVISORY));
        for address in [NEW_ISSUE, NEW_ADVISORY] {
            assert!(address.starts_with(SOURCE_CODE));
            assert!(!address.contains(['?', '#', '&', '%']));
        }
    }

    #[test]
    fn every_part_has_the_license_it_is_under() {
        for (part, begins) in Part::ALL.into_iter().zip([
            "GNU GENERAL PUBLIC LICENSE Version 3",
            "Copyright 2020-2024 The Atkinson Hyperlegible Mono Project Authors",
            "Copyright 2020 The JetBrains Mono Project Authors",
            "ISC License",
        ]) {
            let text = paragraphs(part.license()).join(" ").replace('\n', " ");
            assert!(text.starts_with(begins), "{}: {text:.90}", part.name());
        }
    }
}
