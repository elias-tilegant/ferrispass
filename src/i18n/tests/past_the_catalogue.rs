//! Finds the texts that get to a window past the catalogue.
//!
//! `no_literals_in_render_code` sees what is handed straight to an element.
//! This one reads every string in the code that decides what somebody gets to
//! see. One that reads like words is either for people, then it belongs into
//! `locales/`, or it is a name, then it stands in [`NAMES`].

use std::sync::LazyLock;

use super::*;

/// The code that decides what a window says. An error of the other folders is
/// in English, for the log and the command line.
const SPEAKS: [&str; 3] = ["src/ui", "src/app", "src/about"];

/// What is the same in every language, or is never shown. Either the whole text
/// is here or each of its words.
const NAMES: &[&str] = &[
    // Programs, services, fonts and what this app is made with.
    "Apple",
    "Atkinson",
    "Cisco",
    "Citrix",
    "Drive",
    "Dropbox",
    "Hyperlegible",
    "Lucide",
    "Mail",
    "Menlo",
    "Microsoft",
    "Mono",
    "Remote Desktop Manager Enterprise Edition",
    "Workspot",
    // Keys. The one with another name in German is in the catalogue.
    "Command",
    "Control",
    "Esc",
    "Num",
    "Option",
    // Folders on the disk and in SharePoint, as the system calls them.
    "Desktop",
    "Documents",
    "Freigegebene Dokumente",
    "Library/Mobile Documents/com~apple~CloudDocs",
    "Shared Documents",
    // Fields in the vault file, and choices in the settings file.
    "Dark",
    "Holder",
    "Light",
    "Number",
    "System",
    "Type",
    // Where the keys of a window count, and the ids of windows and elements.
    "About",
    "Input",
    "News",
    "Panel",
    "Settings",
    "in view",
];

/// What a string is handed to that shows it to nobody, or compares it.
const NOT_FOR_PEOPLE: &str = r"(?x)
    \b(?:trace|debug|info|warn|error|eprintln|anyhow|panic|unreachable
        |(?:debug_)?assert(?:_eq|_ne)?|matches|prints)\s*!\s*\(
    |\b(?:expect|note_failure|contains|starts_with|ends_with|strip_prefix
        |strip_suffix|eq_ignore_ascii_case|debug_struct|debug_tuple
        |Error::new|BiometricError::Backend)\s*\(";

/// Files of the old window. They go with it, and with them the entry here: one
/// that has nothing more to find fails the test.
const OLD_WINDOW: &[&str] = &[
    "src/app/actions.rs",
    "src/app/state/binding.rs",
    "src/app/state/changed_file.rs",
    "src/app/state/connect.rs",
    "src/app/state/connect/copy.rs",
    "src/app/state/merge_save.rs",
    "src/app/state/mod.rs",
    "src/app/state/present.rs",
    "src/app/state/save.rs",
    "src/app/state/sync.rs",
    "src/app/sync_history.rs",
    "src/app/time.rs",
    "src/ui/legacy/screens/about.rs",
    "src/ui/legacy/screens/add_entry.rs",
    "src/ui/legacy/screens/add_group.rs",
    "src/ui/legacy/screens/add_vault.rs",
    "src/ui/legacy/screens/conflict.rs",
    "src/ui/legacy/screens/connect.rs",
    "src/ui/legacy/screens/settings.rs",
    "src/ui/legacy/screens/sync_settings.rs",
    "src/ui/legacy/screens/vault.rs",
    "src/ui/legacy/screens/welcome.rs",
    "src/ui/legacy/screens/whats_new.rs",
    "src/ui/legacy/shell/entry_edit.rs",
    "src/ui/legacy/shell/forms.rs",
    "src/ui/legacy/shell/handlers.rs",
    "src/ui/legacy/shell/inputs.rs",
    "src/ui/legacy/shell/mod.rs",
    "src/ui/legacy/shell/render.rs",
    "src/ui/legacy/shell/secrets.rs",
    "src/ui/legacy/shell/tasks.rs",
    "src/ui/widgets/atoms.rs",
    "src/ui/widgets/password.rs",
    "src/ui/widgets/update_chip.rs",
];

/// Which characters of `source` nobody reads: attributes, tests, what `Debug`
/// writes, and the arguments of [`NOT_FOR_PEOPLE`].
fn unseen(chars: &[char], parts: &[Part]) -> Vec<bool> {
    // One character for one, so that a place in the text is one in `chars`.
    let code: String = (chars.iter().zip(parts))
        .map(|(&c, part)| match part {
            Part::Code if c.is_ascii() => c,
            _ => ' ',
        })
        .collect();
    let mut unseen = vec![false; chars.len()];
    let mut skip = |from: usize, to: usize| unseen[from..to].fill(true);
    let starts = |pattern: &str| -> Vec<(usize, usize)> {
        let pattern = Regex::new(pattern).expect("a pattern");
        (pattern.find_iter(&code))
            .map(|found| (found.start(), found.end()))
            .collect()
    };
    for (from, bracket) in starts(r"#!?\[") {
        skip(from, closing(&code, bracket - 1));
    }
    let tests = r"#\[(?:cfg\((?:test|any\(test|all\((?:[^\]]*, )?test)\b|test\]|gpui::test\b)";
    for (from, _) in starts(tests) {
        skip(from, item_end(&code, from));
    }
    for (from, _) in starts(r"\bimpl\b[^{;]*\bDebug\s+for\b") {
        skip(from, item_end(&code, from));
    }
    for (from, bracket) in starts(NOT_FOR_PEOPLE) {
        skip(from, closing(&code, bracket - 1));
    }
    unseen
}

/// The place after the bracket that closes the one at `from`.
fn closing(code: &str, from: usize) -> usize {
    let mut depth = 0usize;
    for (at, c) in code[from..].char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return from + at + 1;
        }
    }
    code.len()
}

/// The place after the item that begins at `from`, with its attributes.
fn item_end(code: &str, from: usize) -> usize {
    let mut at = from;
    while let Some(c) = code[at..].chars().next() {
        match c {
            ';' => return at + 1,
            '{' => return closing(code, at),
            '(' | '[' => at = closing(code, at),
            _ => at += 1,
        }
    }
    code.len()
}

/// Whether somebody would read `text` as words: two of them in a row, or one
/// that begins with a capital letter. A name such as "OneDrive" is none, and
/// neither is a path.
fn reads_like_words(text: &str) -> bool {
    static IN_A_ROW: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?:^|[^A-Za-z_./-])[A-Za-z’']{2,}[,;:.]? [a-z’']{2,}(?:$|[^A-Za-z_/(=])")
            .expect("a pattern")
    });
    static CAPITAL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?:^|[^A-Za-z0-9_])[A-Z][a-z]{2,}(?:$|[^A-Za-z0-9_])").expect("a pattern")
    });
    let is_a_path = text.contains('/') && !text.contains(char::is_whitespace);
    !is_a_path && (IN_A_ROW.is_match(text) || CAPITAL.is_match(text))
}

fn is_a_name(text: &str) -> bool {
    let has_a_hump = |word: &str| word.chars().skip(1).any(char::is_uppercase);
    let mut words = (text.split(|c: char| !c.is_alphabetic())).filter(|word| word.len() > 1);
    NAMES.contains(&text) || words.all(|word| NAMES.contains(&word) || has_a_hump(word))
}

/// What is wrong in `source`, with the lines.
fn past_the_catalogue(source: &str) -> Vec<(usize, String)> {
    static FILLED_IN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\{[^{}]*\}|\\n|\\\s+").expect("a pattern"));
    static AN_ERROR: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\{(?:e|err|error)(?::[^{}]*)?\}").expect("a pattern"));
    let chars: Vec<char> = source.chars().collect();
    let parts = classify(&chars);
    let unseen = unseen(&chars, &parts);
    let mut found = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        if parts[at] != Part::Literal {
            at += 1;
            continue;
        }
        let end = (at..chars.len())
            .find(|&j| parts[j] != Part::Literal)
            .unwrap_or(chars.len());
        if !unseen[at] {
            let literal: String = chars[at..end].iter().collect();
            let text = (literal.trim_start_matches(['r', 'b', 'c', '#'])).trim_matches(['"', '#']);
            let words = FILLED_IN.replace_all(text, " ");
            let words = words.trim();
            let is_text = reads_like_words(words) && !is_a_name(words);
            if is_text || AN_ERROR.is_match(text) {
                found.push((line_of(&chars, at), literal));
            }
        }
        at = end;
    }
    found
}

/// The files and folders that only the tests have, by their name without the
/// ending: what `file` names as `#[cfg(test)] mod name;`, or with a `path` of
/// its own.
fn only_for_tests(file: &str, source: &str) -> Vec<String> {
    static MODULE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"#\[cfg\(test\)\]\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+);").expect("a pattern")
    });
    static PATH: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"#\[cfg\(test\)\]\s*#\[path = "(\w+)\.rs"\]"#).expect("a pattern")
    });
    let own = file.trim_end_matches(".rs");
    let folder = own.strip_suffix("/mod").unwrap_or(own);
    let beside = own.rsplit_once('/').map_or("", |(beside, _)| beside);
    let code = code_only(source);
    let inside = MODULE.captures_iter(&code).map(|found| (folder, found));
    let named = PATH.captures_iter(source).map(|found| (beside, found));
    (inside.chain(named))
        .map(|(folder, found)| format!("{folder}/{}", &found[1]))
        .collect()
}

#[test]
fn every_text_comes_from_the_catalogue() {
    let mut problems = Vec::new();
    let mut old: BTreeSet<&str> = OLD_WINDOW.iter().copied().collect();
    for place in SPEAKS {
        let files = rust_files(&root().join(place));
        assert!(!files.is_empty(), "nothing to scan at {place}");
        let tests: Vec<String> = (files.iter())
            .flat_map(|(file, source)| only_for_tests(file, source))
            .collect();
        for (file, source) in files {
            let is_a_test = tests.iter().any(|test| {
                let rest = file.strip_prefix(test.as_str());
                rest.is_some_and(|rest| rest.starts_with(['.', '/']))
            });
            if is_a_test {
                continue;
            }
            let found = past_the_catalogue(&source);
            if !found.is_empty() && OLD_WINDOW.contains(&&*file) {
                old.remove(&*file);
                continue;
            }
            problems.extend(found.into_iter().map(|(line, literal)| {
                format!("{file}:{line}: {literal} belongs in locales/, or is a name")
            }));
        }
    }
    let gone = old.iter().map(|file| {
        format!("{file} has nothing of the old window any more: take it out of OLD_WINDOW")
    });
    problems.extend(gone);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn a_file_for_tests_is_known_by_its_module() {
    let source = "#[cfg(test)]\npub(crate) mod whole;\nmod page;\n#[cfg(test)]\nmod tests;";
    let found =
        ["src/ui/vm/start.rs", "src/ui/vm/start/mod.rs"].map(|file| only_for_tests(file, source));
    let expected = ["src/ui/vm/start/whole", "src/ui/vm/start/tests"];
    assert_eq!(found, [expected, expected]);
    let named = "#[cfg(test)]\n#[path = \"start_tests.rs\"]\nmod tests;";
    let found = only_for_tests("src/ui/vm/start.rs", named);
    assert_eq!(found, ["src/ui/vm/start_tests"]);
}

#[test]
fn the_scan_finds_words_and_nothing_else() {
    let source = r##"
        const TITLE: &str = "Open website";
        const WINDOW: &str = "MainWindow";
        #[error("the vault is gone")]
        fn says(error: &Error) -> String {
            log::warn!("the vault is gone: {error}");
            let id = "not-saved-text";
            let name = format!("{} {}", "OneDrive", "Num 0");
            match error {
                Error::Gone => tr!("save.gone", name = "a name").into(),
                Error::Open => tr!("save.open", what = "Your vault").into(),
                Error::Locked => "Locked".into(),
                _ => format!("It did not work: {error}"),
            }
        }
        impl fmt::Debug for Page {
            fn fmt(&self) { formatter.write_str("Two words") }
        }
        fn raw(error: Error) -> String { format!("{error}") }
        fn long() -> &'static str {
            "The vault is \
             still open."
        }
        #[cfg(all(target_os = "macos", not(test)))]
        fn name() -> &'static str { "This Mac" }
        #[cfg(all(target_os = "macos", test))]
        fn name() -> &'static str { "Test Mac" }
        #[cfg(test)]
        mod tests {
            const SAYS: &str = "only in a test";
        }
        const LAST: &str = r#"the "very" last one"#;
    "##;
    let found: Vec<_> = past_the_catalogue(source)
        .into_iter()
        .map(|(line, literal)| (line, literal.chars().take(14).collect::<String>()))
        .collect();
    assert_eq!(
        found,
        [
            (2, "\"Open website\"".to_owned()),
            (11, "\"Your vault\"".to_owned()),
            (12, "\"Locked\"".to_owned()),
            (13, "\"It did not wo".to_owned()),
            (19, "\"{error}\"".to_owned()),
            (21, "\"The vault is ".to_owned()),
            (25, "\"This Mac\"".to_owned()),
            (32, "r#\"the \"very\" ".to_owned()),
        ]
    );
}
