use super::*;
use crate::i18n::Language;
use crate::i18n::shown_in::with;

/// Writes down what is drawn where. Every letter is as wide as an average
/// one of the system font and a bit more.
#[derive(Default)]
struct Notes {
    texts: Vec<Text>,
    lines: Vec<(f32, f32, f32)>,
    frames: Vec<(f32, f32, f32, f32)>,
    scale: f32,
    left: f32,
}

#[derive(Debug)]
struct Text {
    text: String,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl Notes {
    fn rows(text: &str, look: Look, width: f32) -> usize {
        let per_row = (width / (look.size().0 * 0.6)) as usize;
        text.chars().count().div_ceil(per_row)
    }
}

impl Canvas for Notes {
    fn width(&mut self, text: &str, look: Look) -> f32 {
        text.chars().count() as f32 * look.size().0 * 0.6
    }

    fn height(&mut self, text: &str, look: Look, width: f32) -> f32 {
        Self::rows(text, look, width) as f32 * look.size().1
    }

    fn text(&mut self, text: &str, look: Look, left: f32, top: f32, width: f32) {
        let right = left + self.width(text, look).min(width);
        let bottom = top + self.height(text, look, width);
        self.texts.push(Text {
            text: text.to_string(),
            left,
            top,
            right,
            bottom,
        });
    }

    fn line(&mut self, left: f32, right: f32, y: f32) {
        self.lines.push((left, right, y));
    }

    fn frame(&mut self, left: f32, top: f32, width: f32, height: f32) {
        self.frames.push((left, top, left + width, top + height));
    }

    fn chest(&mut self, _: f32, _: f32, _: f32) {}

    fn shrink(&mut self, scale: f32, left: f32) {
        (self.scale, self.left) = (scale, left);
    }
}

fn folders() -> Folders {
    Folders::new("/Users/anna".into(), true)
}

fn sheet_for(file: &str) -> EmergencySheet {
    let printed = NaiveDate::from_ymd_opt(2026, 10, 28).unwrap();
    let mac = "MacBook Air von Anna".to_string();
    EmergencySheet::new(Path::new(file), &folders(), mac, printed)
}

const ON_THE_MAC: &str = "/Users/anna/FerrisPass/Persönlich.kdbx";
const IN_ICLOUD: &str =
    "/Users/anna/Library/Mobile Documents/com~apple~CloudDocs/FerrisPass/Persönlich.kdbx";
const ON_A_STICK: &str = "/Volumes/STICK/Wichtig/Persönlich.kdbx";

fn drawn(file: &str, paper: Paper, language: Language) -> Notes {
    let mut notes = Notes::default();
    with(language, || {
        draw(&sheet_for(file), paper, &mut notes);
    });
    notes
}

fn facts(file: &str) -> Vec<(String, String)> {
    let facts = with(Language::German, || sheet_for(file).facts());
    facts
        .into_iter()
        .map(|(name, fact, _)| (name, fact))
        .collect()
}

#[test]
fn the_sheet_says_where_the_file_is() {
    let owned = |facts: &[(&str, &str)]| -> Vec<(String, String)> {
        (facts.iter())
            .map(|(name, fact)| (name.to_string(), fact.to_string()))
            .collect()
    };
    assert_eq!(
        facts(ON_THE_MAC),
        owned(&[
            ("Datei", ON_THE_MAC),
            ("Auf dem Mac", "MacBook Air von Anna"),
            ("Erstellt am", "28. Oktober 2026"),
        ])
    );
    assert_eq!(
        facts(IN_ICLOUD),
        owned(&[
            ("Datei", "Persönlich.kdbx"),
            ("Liegt in", "iCloud Drive, darin der Ordner „FerrisPass“"),
            ("Kopie auf", "MacBook Air von Anna"),
            ("Erstellt am", "28. Oktober 2026"),
        ])
    );
    // The stick is not on that Mac for good.
    assert_eq!(
        facts(ON_A_STICK),
        owned(&[
            ("Datei", "Persönlich.kdbx"),
            ("Liegt in", "STICK, Wichtig"),
            ("Erstellt am", "28. Oktober 2026"),
        ])
    );
}

#[test]
fn only_a_vault_in_icloud_needs_the_apple_account() {
    for (file, frames) in [(ON_THE_MAC, 1), (ON_A_STICK, 1), (IN_ICLOUD, 2)] {
        let notes = drawn(file, Paper::A4, Language::English);
        assert_eq!(notes.frames.len(), frames, "{file}");
        let apple = notes.texts.iter().any(|it| it.text.contains("Apple"));
        assert_eq!(apple, frames == 2, "{file}");
        // The name of the owner, and the lines to write on.
        assert_eq!(notes.lines.len(), 3);
    }
}

#[test]
fn everything_is_on_the_page_and_nothing_on_top_of_another() {
    let long = format!(
        "/Users/anna/{}/Persönlich.kdbx",
        "Ein langer Ordner/".repeat(24)
    );
    for file in [ON_THE_MAC, IN_ICLOUD, ON_A_STICK, &long] {
        for paper in [Paper::A4, Paper::Letter] {
            for language in Language::ALL {
                let about = format!("{file} {paper:?} {language:?}");
                let notes = drawn(file, paper, language);
                let (width, height) = paper.size();
                assert!(notes.scale > 0.5 && notes.scale <= 1.0, "{about}");
                let x = |x: f32| notes.left + x * notes.scale;
                for text in &notes.texts {
                    assert!(x(text.left) >= SIDE - 0.1, "{about}: {text:?}");
                    assert!(x(text.right) <= width - SIDE + 0.1, "{about}: {text:?}");
                    let bottom = text.bottom * notes.scale;
                    assert!(bottom <= height - BOTTOM + 0.1, "{about}: {text:?}");
                }
                for (n, one) in notes.texts.iter().enumerate() {
                    for other in &notes.texts[n + 1..] {
                        let beside = one.right <= other.left || other.right <= one.left;
                        let below = one.bottom <= other.top || other.bottom <= one.top;
                        assert!(beside || below, "{about}: {one:?} {other:?}");
                    }
                    for (left, right, y) in &notes.lines {
                        let beside = one.right <= *left || *right <= one.left;
                        assert!(
                            beside || one.bottom <= *y || *y <= one.top,
                            "{about}: {one:?}"
                        );
                    }
                }
                // There is room to write above every line in a box.
                let writing = &notes.lines[1..];
                for (_, _, y) in writing {
                    let above = (notes.texts.iter().map(|it| it.bottom))
                        .filter(|bottom| bottom <= y)
                        .fold(0.0, f32::max);
                    assert!((y - above) * notes.scale >= 20.0, "{about}");
                }
            }
        }
    }
}

/// Whoever finds the sheet may never have heard of either app.
#[test]
fn the_sheet_says_where_the_apps_come_from() {
    for file in [ON_THE_MAC, IN_ICLOUD, ON_A_STICK] {
        for language in Language::ALL {
            let notes = drawn(file, Paper::A4, language);
            for address in ["github.com/elias-tilegant/ferrispass", "keepassxc.org"] {
                let is_there = notes.texts.iter().any(|it| it.text.contains(address));
                assert!(is_there, "{file} {language:?} {address}");
            }
        }
    }
}

#[test]
fn the_pdf_is_named_after_the_vault() {
    let names = Language::ALL.map(|it| with(it, || sheet_for(ON_THE_MAC).file_name()));
    assert_eq!(
        names,
        [
            "Emergency sheet Persönlich.pdf",
            "Notfallblatt Persönlich.pdf"
        ]
    );
}

#[test]
fn the_paper_is_the_one_in_the_printer() {
    assert_eq!(Paper::nearest(595.276), Paper::A4);
    assert_eq!(Paper::nearest(612.0), Paper::Letter);
    // A5.
    assert_eq!(Paper::nearest(420.0), Paper::A4);
}
