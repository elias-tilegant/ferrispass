//! The libraries that are linked into the app, with the texts of their
//! licenses.
//!
//! `scripts/library-list.py` makes the list when the app is put together. It is
//! a file in the app and signed with it, and only a release has one: an app
//! that was built by hand says nothing about it. A list that cannot be read
//! counts as none, and what does not fit together in it is left out.

use std::fs::File;
use std::io::Read as _;
use std::path::Path;
use std::sync::Arc;

use serde::Deserialize;

/// More than this is not read. The script stops before that.
const MOST_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Deserialize)]
struct InTheFile {
    libraries: Vec<Library>,
    texts: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Library {
    pub name: String,
    pub version: String,
    /// As the library says it: "MIT OR Apache-2.0".
    pub license: String,
    /// Which of the texts are about it. Many libraries share one.
    texts: Vec<usize>,
}

/// Never without a library in it.
#[derive(Debug, PartialEq, Eq)]
pub struct Libraries {
    all: Vec<Library>,
    texts: Vec<Arc<str>>,
}

impl Libraries {
    /// The list of the app that runs, if it has one.
    #[cfg(not(test))]
    pub fn of_the_app() -> Option<Self> {
        let app = std::env::current_exe().ok()?;
        let contents = app.parent()?.parent()?;
        Self::read(&contents.join("Resources/Licenses/libraries.json"))
    }

    #[cfg(test)]
    pub fn of_the_app() -> Option<Self> {
        fake::LIST.with_borrow(|list| list.as_deref().and_then(Self::parse))
    }

    #[cfg_attr(test, allow(dead_code))]
    fn read(file: &Path) -> Option<Self> {
        let mut bytes = Vec::new();
        let file = File::open(file).ok()?;
        file.take(MOST_BYTES + 1).read_to_end(&mut bytes).ok()?;
        (bytes.len() as u64 <= MOST_BYTES).then(|| Self::parse(&bytes))?
    }

    /// Reads a list as the script writes it.
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let InTheFile { libraries, texts } = serde_json::from_slice(bytes).ok()?;
        let has_its_texts = |library: &Library| {
            let mut numbers = library.texts.iter();
            !library.name.is_empty()
                && !library.texts.is_empty()
                && numbers.all(|at| texts.get(*at).is_some_and(|text| !text.is_empty()))
        };
        let all: Vec<_> = libraries.into_iter().filter(has_its_texts).collect();
        (!all.is_empty()).then(|| Self {
            all,
            texts: texts.into_iter().map(Arc::from).collect(),
        })
    }

    /// In the order of their names.
    pub fn all(&self) -> &[Library] {
        &self.all
    }

    /// The texts of the licenses `library` is under.
    pub fn texts<'a>(&'a self, library: &'a Library) -> impl Iterator<Item = &'a Arc<str>> {
        library.texts.iter().filter_map(|at| self.texts.get(*at))
    }
}

/// The list of the app, for the tests: none until one is put there.
#[cfg(test)]
pub mod fake {
    use std::cell::RefCell;

    thread_local! {
        pub(super) static LIST: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
    }

    pub fn put(list: Option<&str>) {
        LIST.set(list.map(|list| list.as_bytes().to_vec()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = r#"{
        "libraries": [
            {"name": "aead", "version": "0.5.2", "license": "MIT OR Apache-2.0", "texts": [1, 0]},
            {"name": "gone", "version": "1.0.0", "license": "MIT", "texts": [7]},
            {"name": "bare", "version": "1.0.0", "license": "MIT", "texts": []},
            {"name": "ring", "version": "0.17.14", "license": "ISC", "texts": [0]}
        ],
        "texts": ["one", "two"]
    }"#;

    #[test]
    fn a_library_is_there_with_its_texts_or_not_at_all() {
        let list = Libraries::parse(LIST.as_bytes()).expect("a list");
        let names: Vec<_> = list.all().iter().map(|one| one.name.as_str()).collect();
        assert_eq!(names, ["aead", "ring"]);
        let texts: Vec<_> = list.texts(&list.all()[0]).map(|text| &**text).collect();
        assert_eq!(texts, ["two", "one"]);
    }

    #[test]
    fn what_is_no_list_counts_as_none() {
        for (case, list) in [
            "",
            "[]",
            "{}",
            r#"{"libraries": [], "texts": []}"#,
            r#"{"libraries": [{"name": "a", "version": "1", "license": "MIT", "texts": [0]}], "texts": [""]}"#,
            r#"{"libraries": [{"name": "a", "version": "1", "license": "MIT", "texts": [-1]}], "texts": ["x"]}"#,
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(Libraries::parse(list.as_bytes()), None, "case {case}");
        }
    }

    #[test]
    fn a_file_that_is_missing_or_too_long_counts_as_none() {
        let folder = tempfile::tempdir().expect("a folder");
        let file = folder.path().join("libraries.json");
        assert_eq!(Libraries::read(&file), None);
        std::fs::write(&file, LIST).expect("written");
        assert!(Libraries::read(&file).is_some());
        let much = format!("{LIST}{}", " ".repeat(MOST_BYTES as usize));
        std::fs::write(&file, much).expect("written");
        assert_eq!(Libraries::read(&file), None);
    }
}
