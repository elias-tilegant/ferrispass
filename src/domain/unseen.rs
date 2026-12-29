//! The signs that show nothing: one list for the whole app, so that no two
//! places disagree about whether somebody can see a sign, or read a name.

use super::whole;

/// Whether `c` shows nothing wherever it is: white space, control characters,
/// the marks that turn the writing direction, the others that take no room, and
/// the letters that are drawn as a gap.
///
/// This is what can be cut off the ends of a text. A sign that belongs to the
/// one in front of it is not among them ([`shows_nothing_alone`]): a red heart
/// ends with one, and without it the heart is black.
pub(crate) fn shows_nothing(c: char) -> bool {
    c.is_whitespace()
        || c.is_control()
        || matches!(
            c,
            '\u{ad}'
                | '\u{34f}'
                | '\u{61c}'
                | '\u{115f}'..='\u{1160}'
                | '\u{17b4}'..='\u{17b5}'
                | '\u{180e}'
                | '\u{200b}'
                | '\u{200e}'..='\u{200f}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{2800}'
                | '\u{3164}'
                | '\u{feff}'
                | '\u{ffa0}'
                | '\u{fff0}'..='\u{fff8}'
                | '\u{1bca0}'..='\u{1bca3}'
                | '\u{1d173}'..='\u{1d17a}'
                | '\u{e0000}'..='\u{e001f}'
                | '\u{e0080}'..='\u{e00ff}'
                | '\u{e01f0}'..='\u{e0fff}'
        )
}

/// Whether nobody sees `c` when nothing else is there: what
/// [`shows_nothing`], and the signs that only change how their neighbors look.
/// These are the joiners of Persian words and of emoji, the signs that choose
/// one of several forms, and the letters that make a flag another flag.
///
/// A text of nothing but such signs is empty for whoever reads it.
pub(crate) fn shows_nothing_alone(c: char) -> bool {
    shows_nothing(c)
        || matches!(
            c,
            '\u{180b}'..='\u{180d}'
                | '\u{180f}'
                | '\u{200c}'..='\u{200d}'
                | '\u{fe00}'..='\u{fe0f}'
                | '\u{e0020}'..='\u{e007f}'
                | '\u{e0100}'..='\u{e01ef}'
        )
}

/// Whether there is anything in `name` that somebody could see. Of a very
/// long one only the start is looked at, and the rest counts as something.
pub(crate) fn can_be_read(name: &str) -> bool {
    whole(name).is_none_or(|name| !name.chars().all(shows_nothing_alone))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Unicode has a list of the characters that are drawn as nothing. The
    /// Braille pattern without a dot is not on it.
    #[test]
    fn the_list_has_every_sign_of_the_one_unicode_has() {
        let unicode = regex::Regex::new(r"^[\p{Default_Ignorable_Code_Point}\s\p{Cc}\u{2800}]$");
        let unicode = unicode.expect("a pattern");
        for c in '\0'..=char::MAX {
            let is_one = unicode.is_match(c.encode_utf8(&mut [0; 4]));
            assert_eq!(shows_nothing_alone(c), is_one, "{c:?}");
        }
    }

    #[test]
    fn a_cut_leaves_a_sign_as_it_looks() {
        for sign in [
            "\u{2764}\u{fe0f}",
            "\u{260e}\u{fe0e}",
            "\u{1f3f4}\u{e0067}\u{e0062}\u{e007f}",
            "\u{645}\u{6cc}\u{200c}",
        ] {
            let around = format!("\u{3164} \u{202e}{sign}\u{200b}\u{e0001}\n");
            assert_eq!(around.trim_matches(shows_nothing), sign);
        }
    }
}
