use std::path::{Path, PathBuf};

use chrono::NaiveDate;

use super::*;
use crate::app::start::Folders;
use crate::i18n::Language;
use crate::i18n::shown_in::with;

fn sheets() -> [(&'static str, EmergencySheet); 3] {
    let home = PathBuf::from("/Users/anna");
    let folders = Folders::new(home.clone(), true);
    let drive = folders.icloud_drive();
    let printed = NaiveDate::from_ymd_opt(2026, 10, 28).unwrap();
    let sheet = |file: &Path| {
        EmergencySheet::new(file, &folders, "MacBook Air von Anna".to_string(), printed)
    };
    let deep = home.join("Unterlagen/Haus und Familie/Versicherungen und Verträge/Zugänge");
    [
        ("mac", sheet(&home.join("FerrisPass/Persönlich.kdbx"))),
        ("icloud", sheet(&drive.join("FerrisPass/Persönlich.kdbx"))),
        ("long-path", sheet(&deep.join("Persönlich.kdbx"))),
    ]
}

#[test]
fn a_sheet_is_a_pdf_of_one_page() {
    for paper in [Paper::A4, Paper::Letter] {
        for (name, sheet) in sheets() {
            let pdf = pdf(&sheet, paper).unwrap();
            assert!(pdf.starts_with(b"%PDF-"), "{name}");
            let text = String::from_utf8_lossy(&pdf);
            assert_eq!(text.matches("/Type /Page ").count(), 1, "{name}");
            assert!(text.contains("/Type /Pages"), "{name}");
        }
    }
}

#[test]
fn text_wraps_and_is_as_wide_as_it_says() {
    let data = CFMutableData::new(None, 0).unwrap();
    let context = begin(&data, 595.0, 842.0).unwrap();
    let mut page = Page::new(context).unwrap();
    for look in [Look::Text, Look::Mono, Look::Title] {
        let one = page.width("Tresor", look);
        assert!(one > 20.0);
        assert!((page.width("Tresor ", look) - one).abs() < 0.01);
        assert_eq!(page.height("Tresor", look, one + 1.0), look.size().1);
        assert_eq!(
            page.height("Tresor Tresor", look, one + 1.0),
            2.0 * look.size().1
        );
        // A name without a place to break it goes on in the next line.
        let long = "a".repeat(400);
        assert!(page.height(&long, look, 300.0) > 3.0 * look.size().1);
        assert_eq!(page.height("", look, 300.0), 0.0);
    }
}

/// To look at them:
/// `FERRISPASS_SHEETS=<folder> cargo test --lib platform::paper -- --ignored`
#[test]
#[ignore = "writes the sheets into a folder, for somebody to look at"]
fn sheets_to_look_at() {
    let folder = PathBuf::from(std::env::var("FERRISPASS_SHEETS").unwrap());
    for language in Language::ALL {
        for (paper, size) in [(Paper::A4, "a4"), (Paper::Letter, "letter")] {
            for (name, sheet) in sheets() {
                let pdf = with(language, || pdf(&sheet, paper)).unwrap();
                let file = format!("{name}-{size}-{}.pdf", language.code());
                std::fs::write(folder.join(file), pdf).unwrap();
            }
        }
    }
}
