//! Reads a CSV file: values with commas between them, one row in each line.
//! A value in double quotes can hold commas and line breaks, and a quote in it
//! is doubled (RFC 4180).
//!
//! It is strict where the ones for spreadsheets are lenient. A file that was cut
//! off must not come in without the rest, and a password that was cut off must
//! not come in at all. Every value is a password for all this module knows, so
//! each is wiped, and none is copied on the way.

use zeroize::Zeroizing;

/// Something in the file is not as a program writes it. The number of the line
/// is as an editor shows it, and there is nothing in here from the file itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Damaged {
    pub line: usize,
}

pub(super) struct Row {
    /// Where it begins.
    pub line: usize,
    pub values: Vec<Zeroizing<String>>,
}

/// The first row is given back unfinished when it has this many values. No
/// program knows as many columns, so nobody reads on from there.
const MOST_COLUMNS: usize = 100;

/// The rows of the file, without the lines that have nothing in them. Each has
/// as many values as the first. After the first damage there is nothing more to
/// be had.
///
/// One comes at a time: a file of nothing but commas would otherwise take many
/// times its size in memory before anybody could stop it.
pub(super) struct Rows<'a> {
    rest: &'a str,
    line: usize,
    /// How many values the first row has.
    width: Option<usize>,
}

impl Iterator for Rows<'_> {
    type Item = Result<Row, Damaged>;

    fn next(&mut self) -> Option<Self::Item> {
        while !self.rest.is_empty() && self.ends_line() {}
        if self.rest.is_empty() {
            return None;
        }
        let damaged = match self.row() {
            Ok(row) if self.is_as_wide(&row) => return Some(Ok(row)),
            Ok(row) => Damaged { line: row.line },
            Err(damaged) => damaged,
        };
        self.rest = "";
        Some(Err(damaged))
    }
}

impl<'a> Rows<'a> {
    pub fn of(text: &'a str) -> Self {
        Self {
            // Programs from Windows begin a file with this sign.
            rest: text.strip_prefix('\u{feff}').unwrap_or(text),
            line: 1,
            width: None,
        }
    }

    fn is_as_wide(&mut self, row: &Row) -> bool {
        let width = row.values.len();
        *self.width.get_or_insert(width) == width
    }

    fn row(&mut self) -> Result<Row, Damaged> {
        let line = self.line;
        // One more than there may be is enough to know it.
        let most = self.width.map_or(MOST_COLUMNS, |width| width + 1);
        let mut values = Vec::new();
        loop {
            values.push(match self.rest.strip_prefix('"') {
                Some(rest) => self.quoted(rest)?,
                None => self.plain(),
            });
            if values.len() == most {
                return Ok(Row { line, values });
            } else if let Some(rest) = self.rest.strip_prefix(',') {
                self.rest = rest;
            } else if self.ends_line() {
                return Ok(Row { line, values });
            } else {
                // More after the closing quote.
                return Err(Damaged { line: self.line });
            }
        }
    }

    fn plain(&mut self) -> Zeroizing<String> {
        let end = self.rest.find([',', '\r', '\n']);
        let value = self.take(end.unwrap_or(self.rest.len()));
        value.to_string().into()
    }

    /// `rest` is what comes after the opening quote.
    fn quoted(&mut self, rest: &'a str) -> Result<Zeroizing<String>, Damaged> {
        let began = Damaged { line: self.line };
        self.rest = rest;
        // Where the value ends is known before anything is copied. A string
        // that grows would leave a part of a password behind each time.
        let mut end = 0;
        loop {
            end += rest[end..].find('"').ok_or(began)?;
            if !rest[end + 1..].starts_with('"') {
                break;
            }
            end += 2;
        }
        let raw = self.take(end);
        self.take(1);
        self.line += raw.matches(['\r', '\n']).count() - raw.matches("\r\n").count();
        let mut value = Zeroizing::new(String::with_capacity(raw.len()));
        for (at, part) in raw.split("\"\"").enumerate() {
            if at > 0 {
                value.push('"');
            }
            value.push_str(part);
        }
        Ok(value)
    }

    fn take(&mut self, length: usize) -> &'a str {
        let (taken, rest) = self.rest.split_at(length);
        self.rest = rest;
        taken
    }

    /// Goes past the end of the line, if this is one. The last line can end
    /// with the file.
    fn ends_line(&mut self) -> bool {
        let ends = ["\r\n", "\n", "\r"];
        if let Some(rest) = ends.iter().find_map(|end| self.rest.strip_prefix(end)) {
            self.rest = rest;
            self.line += 1;
            return true;
        }
        self.rest.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn rows(text: &str) -> Result<Vec<Row>, Damaged> {
        Rows::of(text).collect()
    }

    /// No message of a test shows a value either.
    fn read(text: &str) -> Vec<(usize, Vec<String>)> {
        let rows = rows(text).expect("it is whole");
        let plain = |row: &Row| {
            let values = row.values.iter().map(|value| value.to_string());
            (row.line, values.collect())
        };
        rows.iter().map(plain).collect()
    }

    #[track_caller]
    fn is_damaged(text: &str, line: usize) {
        assert_eq!(rows(text).err(), Some(Damaged { line }));
    }

    #[test]
    fn values_are_what_stands_between_the_commas() {
        assert_eq!(
            read("name,url\nBank,https://bank.example\n"),
            [
                (1, vec!["name".into(), "url".into()]),
                (2, vec!["Bank".into(), "https://bank.example".into()]),
            ]
        );
        assert_eq!(read("a,,\n"), [(1, vec!["a".into(), "".into(), "".into()])]);
        assert_eq!(read(" a , b "), [(1, vec![" a ".into(), " b ".into()])]);
        assert!(read("").is_empty());
    }

    #[test]
    fn a_value_in_quotes_can_hold_anything() {
        let text = "\"a,\"\"b\"\"\r\nc\",\"\",\"\"\"\"\r\nd,e,f";
        let first = vec!["a,\"b\"\r\nc".into(), "".into(), "\"".into()];
        let second = vec!["d".into(), "e".into(), "f".into()];
        assert_eq!(read(text), [(1, first), (3, second)]);
    }

    #[test]
    fn a_quote_inside_a_plain_value_is_a_sign_like_any_other() {
        let values = vec!["5\" tall".into(), "x".into()];
        assert_eq!(read("5\" tall,x"), [(1, values)]);
    }

    #[test]
    fn any_line_end_will_do_and_blank_lines_count() {
        for end in ["\n", "\r\n", "\r"] {
            let text = ["\u{feff}a", "", "b", ""].join(end);
            let rows = [(1, vec!["a".to_string()]), (3, vec!["b".to_string()])];
            assert_eq!(read(&text), rows);
            // Before the first row they do not say how wide it is.
            let text = ["", "", "a,b", "c,d"].join(end);
            assert_eq!(read(&text).len(), 2);
        }
    }

    #[test]
    fn a_file_that_was_cut_off_is_damaged() {
        is_damaged("a,b\nc,\"d", 2);
        is_damaged("a,b\nc,\"d\"\"", 2);
        is_damaged("a,b\n\"c\nd", 2);
        is_damaged("\"", 1);
        // An empty value is not an empty line.
        is_damaged("a,b\n\"\"", 2);
        is_damaged("a,b\n\"\"\nc,d", 2);
    }

    #[test]
    fn every_row_is_as_wide_as_the_first() {
        is_damaged("a,b\nc,d\ne", 3);
        is_damaged("a,b\nc,d,e\nf,g", 2);
        // Nothing comes after the damage.
        assert_eq!(Rows::of("a,b\nc\nd,e").count(), 2);
        assert_eq!(Rows::of("a,b\n\"c\nd,e").count(), 2);
    }

    #[test]
    fn a_row_that_never_ends_is_cut_off() {
        let commas = ",".repeat(1_000);
        let mut rows = Rows::of(&commas);
        let first = rows.next().expect("a row").expect("it is whole so far");
        assert_eq!(first.values.len(), MOST_COLUMNS);
        let text = format!("a,b\n{commas}");
        let mut rows = Rows::of(&text);
        assert!(rows.next().is_some_and(|row| row.is_ok()));
        assert_eq!(rows.next().and_then(Result::err), Some(Damaged { line: 2 }));
        assert!(rows.next().is_none());
    }

    #[test]
    fn nothing_may_come_after_the_closing_quote() {
        is_damaged("a,b\n\"c\" ,d", 2);
        is_damaged("\"a\nb\"c", 2);
        is_damaged("\"a\"\"\"b\"", 1);
        // The line is the one an editor shows, whatever ends it.
        is_damaged("\"a\rb\r\nc\",d\r\"e", 4);
    }

    /// As Chromium writes a value: in quotes only if it has to be.
    fn written(value: &str, always: bool) -> String {
        if always || value.contains(['"', ',', '\r', '\n']) {
            format!("\"{}\"", value.replace('"', "\"\""))
        } else {
            value.to_string()
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::default() })]

        #[test]
        fn what_was_written_comes_back(
            table in prop::collection::vec(
                prop::collection::vec("[a\"',;\r\n äß🦀]{0,6}", 3), 0..6),
            always in any::<bool>(),
            end in prop::sample::select(vec!["\n", "\r\n"]),
            last in any::<bool>(),
        ) {
            let lines = table.iter().map(|row| {
                let values = row.iter().map(|value| written(value, always));
                values.collect::<Vec<_>>().join(",")
            });
            let mut text = lines.collect::<Vec<_>>().join(end);
            if last {
                text.push_str(end);
            }
            let read = read(&text).into_iter().map(|(_, values)| values);
            prop_assert!(read.collect::<Vec<_>>() == table);
        }

        #[test]
        fn any_text_is_read_or_refused(text in "[a\",\r\n🦀]{0,40}") {
            let lines = text.matches(['\r', '\n']).count() + 1;
            match rows(&text) {
                Ok(rows) => prop_assert!(rows.iter().all(|row| (1..=lines).contains(&row.line))),
                Err(at) => prop_assert!((1..=lines).contains(&at.line)),
            }
        }
    }
}
