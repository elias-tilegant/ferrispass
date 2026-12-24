//! How much of what a vault holds a window shows.

use zeroize::Zeroizing;

/// What the screen shows of a text from a vault that stands in one line.
///
/// A text is laid out to its end, also where only the start of it has room,
/// and a small file can hold one with a hundred million letters. That would
/// stop the window whenever the entry comes into view.
pub fn line(text: &str) -> String {
    excerpt(text, LINE)
}

const LINE: usize = 1_000;

/// The same for a secret. What it made on the way is wiped.
pub fn line_of_a_secret(secret: Zeroizing<String>) -> Zeroizing<String> {
    if secret.len() <= LINE {
        secret
    } else {
        Zeroizing::new(line(&secret))
    }
}

/// The same for a list of texts, without putting all of it together first.
pub fn joined(texts: &[&str], between: &str) -> String {
    let mut joined = String::new();
    for (place, text) in texts.iter().enumerate() {
        if place > 0 {
            joined.push_str(between);
        }
        // More than has room, so that it shows that something is left out.
        joined.push_str(&text[..text.floor_char_boundary(2 * LINE)]);
        if joined.len() > LINE {
            break;
        }
    }
    line(&joined)
}

/// The same for a text that can be scrolled.
pub fn paragraphs(text: &str) -> String {
    excerpt(text, 100_000)
}

fn excerpt(text: &str, longest: usize) -> String {
    if text.len() <= longest {
        return text.to_string();
    }
    let start = &text[..text.floor_char_boundary(longest)];
    // The right size at once. A text that grows leaves its first letters
    // behind in memory, and this can be a secret.
    let mut shown = String::with_capacity(start.len() + CUT.len());
    shown.push_str(start);
    shown.push_str(CUT);
    shown
}

/// Stands for what is left out.
const CUT: &str = "…";

/// How many rows a list shows that puts all of them into the window.
pub const MOST_ROWS: usize = 5_000;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_text_is_cut_between_two_letters() {
        assert_eq!(line("Mail"), "Mail");
        let long = line(&"ä".repeat(1_000_000));
        assert_eq!(long, format!("{}…", "ä".repeat(500)));
        assert_eq!(line(&format!("a{long}")).chars().count(), 501);
        assert_eq!(paragraphs(&long), long);
    }

    /// Memory that is given back is not wiped, only what the last owner of a
    /// secret holds.
    #[test]
    fn a_secret_leaves_no_copy_behind() {
        let short = Zeroizing::new("x7!".to_string());
        let place = short.as_ptr();
        assert_eq!(line_of_a_secret(short).as_ptr(), place, "moved");
        let long = line_of_a_secret(Zeroizing::new("x7!".repeat(10_000)));
        assert!(long.ends_with("x…") && long.len() < 1_100);
        assert_eq!(long.capacity(), long.len(), "it never grew");
    }

    #[test]
    fn a_long_list_reads_like_one_long_text() {
        let short = ["Work", "Mail", "Old"];
        assert_eq!(joined(&short, " / "), "Work / Mail / Old");
        assert_eq!(joined(&[], " / "), "");
        let long = "ä".repeat(700);
        for list in [vec![&long[..]; 3], vec!["Work", &long], vec!["Work"; 300]] {
            assert_eq!(joined(&list, " / "), line(&list.join(" / ")));
        }
    }
}
