//! A license as it reads in a narrow window.
//!
//! Such a text is broken into lines by hand, for a page of 70 or 80 letters.
//! Broken once more by a narrow window every second line would be a stub. So
//! the lines of a paragraph are put together again, and what somebody put on a
//! line of its own stays there: a heading, each "Copyright", each point of a
//! list. Two spaces after a sentence become one. No word is added, changed or
//! left out.

/// A line that is this far in stands in the middle of its page.
const IN_THE_MIDDLE: usize = 12;

/// Lines are not broken to the letter by hand. One that ends so many letters
/// early still goes on in the next.
const EARLY: usize = 12;

struct Line<'a> {
    text: &'a str,
    indent: usize,
}

/// `text` in paragraphs, each with the line breaks that mean something.
pub fn paragraphs(text: &str) -> Vec<String> {
    let mut paragraphs = Vec::new();
    let mut lines: Vec<Line> = Vec::new();
    let ends = std::iter::once("");
    for whole in text.lines().chain(ends) {
        let line = whole.trim();
        if !line.is_empty() && !is_a_rule(line) {
            lines.push(Line {
                text: line,
                indent: whole.chars().take_while(|c| c.is_whitespace()).count(),
            });
        } else if !lines.is_empty() {
            paragraphs.push(together(&std::mem::take(&mut lines)));
        }
    }
    paragraphs
}

/// "-----", which only a page of plain text needs.
fn is_a_rule(line: &str) -> bool {
    line.len() > 2 && line.chars().all(|c| "-=*_#~".contains(c))
}

fn together(lines: &[Line]) -> String {
    let widest = lines.iter().map(|line| length(line.text)).max();
    let widest = widest.unwrap_or_default();
    let mut all = String::new();
    for (at, line) in lines.iter().enumerate() {
        if let Some(before) = at.checked_sub(1).map(|at| &lines[at]) {
            let goes_on = goes_on(before, line, widest);
            all.push(if goes_on { ' ' } else { '\n' });
        }
        let words: Vec<_> = line.text.split_whitespace().collect();
        all.push_str(&words.join(" "));
    }
    all
}

/// Whether `line` is the rest of the sentence `before` and not something that
/// stands for itself.
fn goes_on(before: &Line, line: &Line, widest: usize) -> bool {
    if before.indent.max(line.indent) >= IN_THE_MIDDLE || stands_alone(line.text) {
        return false;
    }
    // The first word had no room on the line before.
    let word = line.text.split_whitespace().next().unwrap_or_default();
    length(before.text) + 1 + length(word) + EARLY > widest
}

fn length(text: &str) -> usize {
    text.chars().count()
}

/// Whether a line begins something new wherever the one before ends.
fn stands_alone(line: &str) -> bool {
    let first = line.split_whitespace().next().unwrap_or_default();
    let is_a_point = matches!(first, "-" | "*" | "+" | "•")
        || first
            .strip_suffix([')', '.'])
            .map(|number| number.trim_start_matches('('))
            .is_some_and(|number| {
                number.len() == 1 || (number.len() == 2 && number.chars().all(char::is_numeric))
            });
    is_a_point || line.starts_with("Copyright ") || line.starts_with('©')
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn the_lines_of_a_sentence_come_together() {
        let text = "\
            ISC License\n\n\
            Copyright (c) 2016 A\n\
            Copyright (c) 2017 Somebody Else and Others\n\n\
            Permission to use, copy, modify, and/or distribute this software for any\n\
            purpose with or without fee is hereby granted, provided that the above\n\
            copyright notice appears in all copies.  That is all.\n";
        assert_eq!(
            paragraphs(text),
            [
                "ISC License",
                "Copyright (c) 2016 A\nCopyright (c) 2017 Somebody Else and Others",
                "Permission to use, copy, modify, and/or distribute this software for any \
                 purpose with or without fee is hereby granted, provided that the above \
                 copyright notice appears in all copies. That is all.",
            ]
        );
    }

    #[test]
    fn what_stands_for_itself_stays_on_its_line() {
        let text = "
                    GNU GENERAL PUBLIC LICENSE
                       Version 3, 29 June 2007
-------------------------------------------------
  * Redistributions of source code must retain the above
    notice, this list of conditions and that.
  a) The work must carry prominent notices stating that
  b) The work must carry one.
Short
line that has more letters than the one before it has";
        assert_eq!(
            paragraphs(text),
            [
                "GNU GENERAL PUBLIC LICENSE\nVersion 3, 29 June 2007",
                "* Redistributions of source code must retain the above notice, this list of \
                 conditions and that.\n\
                 a) The work must carry prominent notices stating that\n\
                 b) The work must carry one.\n\
                 Short\n\
                 line that has more letters than the one before it has",
            ]
        );
    }

    #[test]
    fn nothing_makes_no_paragraph() {
        assert!(paragraphs("").is_empty());
        assert!(paragraphs(" \n\t\n----\n").is_empty());
    }

    proptest! {
        /// Whatever comes in, every word of it is there, in its order.
        #[test]
        fn no_word_is_lost(text in "([ -~é]{0,12}[ \\n]{0,3}){0,30}") {
            let all = paragraphs(&text);
            let shown: Vec<_> = all.iter().flat_map(|one| one.split_whitespace()).collect();
            let lines = text.lines().filter(|line| !is_a_rule(line.trim()));
            let given: Vec<_> = lines.flat_map(str::split_whitespace).collect();
            prop_assert_eq!(shown, given);
            for one in &all {
                prop_assert!(!one.is_empty() && one.trim() == one.as_str());
                prop_assert!(!one.contains("  "));
            }
        }
    }
}
