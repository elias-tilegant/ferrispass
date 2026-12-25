//! The small window "About FerrisPass" in words: its pages and what is on each.
//!
//! What the words are about is in `crate::about`. A page says what a row leads
//! to and never does it.

use gpui::SharedString;
use semver::Version;

use crate::about::{Libraries, Library, NEW_ADVISORY, NEW_ISSUE, Part, SOURCE_CODE};
use crate::news::shown;
use crate::tr;

/// The site all the addresses are on. It has the same name in every language.
const GITHUB: &str = "GitHub";

/// A page of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    About,
    Report,
    Licenses,
    /// The license of a part of FerrisPass.
    License(Part),
    Libraries,
    /// The licenses of the library with this number in the list.
    Library(usize),
}

/// What a press on a row does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leads {
    To(Page),
    /// To the page about this version in the main window.
    WhatsNew,
    /// To this address, in the browser.
    Out(&'static str),
}

/// A row of the first page or of the licenses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub leads: Leads,
    pub title: SharedString,
    pub says: Option<SharedString>,
}

/// A way to report something, with what becomes of the words there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Way {
    pub leads: Leads,
    pub title: SharedString,
    pub site: SharedString,
    pub says: [SharedString; 2],
}

/// "Version 1.0".
pub fn version(running: &Version) -> SharedString {
    tr!("about.version", version = shown(running))
}

pub fn first_page() -> [Row; 4] {
    let row = |leads, title| Row {
        leads,
        title,
        says: None,
    };
    [
        row(Leads::WhatsNew, tr!("about.whats_new")),
        row(Leads::To(Page::Report), tr!("about.report.title")),
        Row {
            says: Some(GITHUB.into()),
            ..row(Leads::Out(SOURCE_CODE), tr!("about.source"))
        },
        row(Leads::To(Page::Licenses), tr!("about.licenses.title")),
    ]
}

pub fn ways_to_report() -> [Way; 2] {
    let way = |address, title, says| Way {
        leads: Leads::Out(address),
        title,
        site: GITHUB.into(),
        says: [tr!("about.report.account"), says],
    };
    [
        way(
            NEW_ISSUE,
            tr!("about.report.problem"),
            tr!("about.report.problem_says"),
        ),
        way(
            NEW_ADVISORY,
            tr!("about.report.hole"),
            tr!("about.report.hole_says"),
        ),
    ]
}

/// The parts of FerrisPass, and the way to the libraries if the app has the
/// list of them.
pub fn licenses(has_libraries: bool) -> Vec<Row> {
    let parts = Part::ALL.into_iter().map(|part| Row {
        leads: Leads::To(Page::License(part)),
        title: part.name().into(),
        says: Some(license_of(part)),
    });
    let others = has_libraries.then(|| Row {
        leads: Leads::To(Page::Libraries),
        title: tr!("about.licenses.others"),
        says: Some(tr!("about.licenses.others_say")),
    });
    parts.chain(others).collect()
}

/// "Icons, ISC".
pub fn license_of(part: Part) -> SharedString {
    match part {
        Part::FerrisPass => tr!("about.licenses.gpl"),
        Part::Atkinson | Part::JetBrains => tr!("about.licenses.font"),
        Part::Lucide => tr!("about.licenses.icons"),
    }
}

pub fn libraries(list: &Libraries) -> Vec<Row> {
    let rows = list.all().iter().enumerate().map(|(at, library)| Row {
        leads: Leads::To(Page::Library(at)),
        title: library.name.clone().into(),
        says: Some(license_of_library(library)),
    });
    rows.collect()
}

/// "0.5.2, MIT or Apache-2.0".
pub fn license_of_library(library: &Library) -> SharedString {
    let words = library.license.split(' ').map(|word| match word {
        "OR" => tr!("about.licenses.or"),
        "AND" => tr!("about.licenses.and"),
        "WITH" => tr!("about.licenses.with"),
        name => name.to_owned().into(),
    });
    let license = words.collect::<Vec<_>>().join(" ");
    let known = [library.version.clone(), license];
    let known = known.into_iter().filter(|word| !word.is_empty());
    known.collect::<Vec<_>>().join(", ").into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Language, shown_in};

    fn list(license: &str) -> Libraries {
        let list = format!(
            r#"{{"libraries": [{{"name": "ring", "version": "0.17.14", "license": "{license}",
                "texts": [0]}}], "texts": ["ISC"]}}"#
        );
        Libraries::parse(list.as_bytes()).expect("a list")
    }

    #[test]
    fn a_license_reads_like_words() {
        for (license, says) in [
            ("MIT OR Apache-2.0", "0.17.14, MIT oder Apache-2.0"),
            ("Apache-2.0 AND ISC", "0.17.14, Apache-2.0 und ISC"),
            (
                "Apache-2.0 WITH LLVM-exception",
                "0.17.14, Apache-2.0 mit LLVM-exception",
            ),
            ("", "0.17.14"),
        ] {
            shown_in::with(Language::German, || {
                assert_eq!(license_of_library(&list(license).all()[0]), says);
            });
        }
    }

    #[test]
    fn software_by_others_is_there_with_its_list() {
        let has_the_row = |known| {
            let rows = licenses(known);
            rows.iter()
                .any(|row| row.leads == Leads::To(Page::Libraries))
        };
        assert!(has_the_row(true));
        assert!(!has_the_row(false));
        assert_eq!(licenses(false).len(), Part::ALL.len());
    }

    /// Whoever reports something knows before the browser opens that it is on
    /// GitHub, that it takes an account, and who can read it.
    #[test]
    fn both_ways_say_what_somebody_needs() {
        for way in ways_to_report() {
            assert_eq!(way.site, "GitHub");
            assert_eq!(way.says[0], "You need an account there.");
        }
        let [problem, hole] = ways_to_report();
        assert_eq!(problem.leads, Leads::Out(NEW_ISSUE));
        assert!(problem.says[1].starts_with("Everyone can read"));
        assert_eq!(hole.leads, Leads::Out(NEW_ADVISORY));
        assert!(hole.says[1].starts_with("Confidential."));
    }
}
