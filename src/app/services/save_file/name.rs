//! The name a file of an entry has in the panel that saves it.
//!
//! It comes out of the vault, where others can write it: a path, a name nobody
//! can see all of, or one that reads differently from what it is.

use crate::domain::{shows_nothing_alone, start_of};
use crate::tr;

/// So many bytes a name can have. Most disks take 255. The rest is for the
/// ones that write an accent apart from its letter.
const MOST: usize = 200;

/// The end of a name that says what kind of file it is has fewer bytes than
/// this. Anything longer is a dot in the middle of a sentence.
const LONGEST_KIND: usize = 20;

/// `name` as a name for a file, and "File" where nothing is left of it. The
/// panel shows it, and whoever saves can still change it.
pub(super) fn file_name(name: &str) -> String {
    let mut clean = String::new();
    for c in start_of(name).chars() {
        match c {
            // Finder shows the one as the other, and both part folders.
            '/' | ':' => clean.push('-'),
            c if c.is_whitespace() => {
                // A row of spaces can push the end of a name out of sight.
                if !clean.ends_with(' ') {
                    clean.push(' ');
                }
            }
            c if shows_nothing_alone(c) => {}
            c => clean.push(c),
        }
    }
    // Finder hides a file with a dot in front.
    let clean = clean.trim_start_matches(['.', ' ']).trim_end();
    if clean.is_empty() {
        return tr!("save_file.unnamed").to_string();
    }
    shortened(clean)
}

/// `name` with room for its end, which stays whole.
fn shortened(name: &str) -> String {
    if name.len() <= MOST {
        return name.to_owned();
    }
    let kind = name.rfind('.').map_or("", |dot| &name[dot..]);
    let kind = if kind.len() < LONGEST_KIND { kind } else { "" };
    let stem = &name[..name.floor_char_boundary(MOST - kind.len())];
    format!("{}{kind}", stem.trim_end())
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    /// What others write into a vault becomes a name, and never a place.
    #[test]
    fn a_name_from_the_vault_becomes_the_name_of_a_file() {
        for (number, (name, expected)) in [
            ("Vertrag 2026.pdf", "Vertrag 2026.pdf"),
            ("Ärzte & Co (alt).tar.gz", "Ärzte & Co (alt).tar.gz"),
            ("../../.ssh/authorized_keys", "-..-.ssh-authorized_keys"),
            ("/etc/hosts", "-etc-hosts"),
            ("C:\\Rechnung.pdf", "C-\\Rechnung.pdf"),
            (".zshrc", "zshrc"),
            (". . .profile", "profile"),
            ("  Notiz.txt \n", "Notiz.txt"),
            // Read from the right it was "gpj.exe".
            ("Foto\u{202e}exe.jpg", "Fotoexe.jpg"),
            ("Foto\u{200b}\u{feff}\u{0}.jpg", "Foto.jpg"),
            ("Foto.jpg\t\t          .command", "Foto.jpg .command"),
            ("", "File"),
            ("..", "File"),
            (" \u{3164}\u{2800} ", "File"),
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(file_name(name), expected, "case {number}");
        }
    }

    /// The end of a long name says what the file is, and stays.
    #[test]
    fn a_long_name_keeps_its_end() {
        let long = file_name(&format!("{}.pdf", "Mietvertrag ".repeat(60)));
        assert!(long.starts_with("Mietvertrag ") && long.ends_with(".pdf"));
        assert!(long.len() <= MOST && long.len() > MOST - 10);
        let umlauts = file_name(&format!("{}.pdf", "ä".repeat(300)));
        assert!(umlauts.ends_with("ä.pdf") && umlauts.len() <= MOST);
        let sentence = file_name(&format!("a.{}", "b".repeat(600)));
        assert_eq!(sentence.len(), MOST);
    }

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::default() })]

        /// Whatever a name holds, it names one file in the folder somebody
        /// chooses, everybody sees all of it, and cleaning it again changes
        /// nothing.
        #[test]
        fn any_name_is_one_file(name in "(\\PC|[./: \t\n\u{0}\u{202e}\u{200b}\u{e9}]){0,300}") {
            let clean = file_name(&name);
            let path = std::path::Path::new(&clean);
            let parts: Vec<_> = path.components().collect();
            prop_assert!(matches!(parts[..], [std::path::Component::Normal(_)]));
            prop_assert!(!clean.contains(['/', ':']) && !clean.starts_with(['.', ' ']));
            prop_assert!(!clean.contains("  ") && !clean.ends_with(' '));
            prop_assert!(clean.chars().all(|c| c == ' ' || !shows_nothing_alone(c)));
            prop_assert!(!clean.is_empty() && clean.len() <= MOST);
            prop_assert_eq!(file_name(&clean), clean);
        }
    }
}
