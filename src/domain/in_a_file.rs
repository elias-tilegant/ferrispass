//! What a vault file cannot hold.

use std::borrow::Cow;

/// Whether a file gives `c` back as something else, or not at all.
fn changes(c: char) -> bool {
    is_left_out(c) || ends_a_part(c) || c == '\r'
}

fn is_left_out(c: char) -> bool {
    let is_lost = matches!(c, '\0'..='\u{1f}' | '\u{fffe}' | '\u{ffff}');
    is_lost && !matches!(c, '\t' | '\n' | '\r') && !ends_a_part(c)
}

/// Word and PowerPoint end a line within a paragraph with the first, and the
/// second ends a page.
fn ends_a_part(c: char) -> bool {
    matches!(c, '\u{b}' | '\u{c}')
}

/// `text` as it comes back out of a vault file.
///
/// The file is XML, which cannot hold most control characters, and KeePassXC
/// rejects a whole vault because of one. So the vault library writes a line
/// break for the two that end a line or a page, and leaves out the others. A
/// carriage return is part of a line break in every XML.
///
/// Text goes through here before it gets into an open vault. Otherwise the
/// vault would differ from its file, and a sync would find a change nobody has
/// made. Protected values are written as Base64 and need none of this.
pub(crate) fn as_in_a_file(text: &str) -> Cow<'_, str> {
    if !text.contains(changes) {
        return Cow::Borrowed(text);
    }
    // It never gets longer, so it does not move and leave a copy behind.
    let mut written = String::with_capacity(text.len());
    let rest = text.chars().filter(|c| !is_left_out(*c));
    let mut rest = rest
        .map(|c| if ends_a_part(c) { '\n' } else { c })
        .peekable();
    while let Some(c) = rest.next() {
        match c {
            '\r' if rest.peek() == Some(&'\n') => {}
            '\r' => written.push('\n'),
            c => written.push(c),
        }
    }
    Cow::Owned(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_stays_unless_the_file_cannot_hold_it() {
        let text = "tab\tline\näöü 日本語 🦀 \u{7f}\u{85}\u{2028}\u{fffd}\u{10ffff}";
        assert!(matches!(as_in_a_file(text), Cow::Borrowed(same) if same == text));
        assert_eq!(as_in_a_file("one\u{b}two\u{c}three"), "one\ntwo\nthree");
        assert_eq!(as_in_a_file("one\r\ntwo\rthree\r\n"), "one\ntwo\nthree\n");
        assert_eq!(as_in_a_file("\0a\u{1}\u{1b}b\u{1f}\u{fffe}\u{ffff}"), "ab");
    }

    /// The library decides what is in the file. This has to say the same.
    #[test]
    fn it_is_what_the_vault_library_writes() {
        use keepass::{Database, DatabaseKey, db::fields};
        let key = || DatabaseKey::new().with_password("demo");
        let codes = (0..0x100).chain(0xfff0..=0x1_0001);
        let texts: Vec<String> = codes
            .filter_map(char::from_u32)
            .map(|c| format!("a{c}b"))
            .chain(["a\r\n\r\nb\n\rc\r\u{b}d\r\u{1}\ne".into()])
            .collect();
        let mut database = Database::new();
        for (number, text) in texts.iter().enumerate() {
            let mut root = database.root_mut();
            let mut entry = root.add_entry();
            entry.set_unprotected(fields::TITLE, number.to_string());
            entry.set_unprotected(fields::NOTES, text.as_str());
        }
        let mut file = Vec::new();
        database.save(&mut file, key()).expect("it is saved");
        let read = Database::parse(&file, key()).expect("it opens");
        assert_eq!(read.num_entries(), texts.len());
        for entry in read.iter_all_entries() {
            let number: usize = entry.get_title().expect("a number").parse().expect("one");
            let text = &texts[number];
            assert_eq!(
                entry.get(fields::NOTES),
                Some(&*as_in_a_file(text)),
                "{text:?}"
            );
        }
    }
}
