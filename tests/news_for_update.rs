//! What `scripts/news-for-update.sh` puts into the signed `update.json` is
//! what an installed app reads there. The script only reads `news/`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use ferrispass::news::{closes_a_hole, from_manifest, inside};
use semver::Version;
use serde_json::{Value, json};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn run(script: &Path, version: &str) -> Output {
    Command::new("bash")
        .arg(script)
        .arg(version)
        .output()
        .expect("run news-for-update.sh")
}

#[test]
fn an_installed_app_reads_every_word_of_the_manifest() {
    let out = run(&root().join("scripts/news-for-update.sh"), "1.0.0");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // The whole manifest may have 256 KiB, and the release notes half of it.
    assert!(out.stdout.len() < 64 * 1024, "{} bytes", out.stdout.len());
    let news: Value = serde_json::from_slice(&out.stdout).expect("JSON");
    let versions: Vec<_> = news.as_array().expect("a list").iter().collect();
    assert_eq!(versions[0]["version"], "1.0.0", "the newest first");
    let up_to_1_0: Vec<_> = inside()
        .into_iter()
        .filter(|words| words.version <= Version::new(1, 0, 0))
        .collect();
    assert_eq!(from_manifest(news), up_to_1_0);
}

/// A copy of the script beside versions that do not exist.
struct Copy(tempfile::TempDir);

impl Copy {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("a folder");
        for folder in ["scripts", "news"] {
            std::fs::create_dir_all(dir.path().join(folder)).expect("a folder");
        }
        let script = "scripts/news-for-update.sh";
        std::fs::copy(root().join(script), dir.path().join(script)).expect("the script");
        Self(dir)
    }

    fn write(&self, name: &str, words: &Value) {
        let file = self.0.path().join(format!("news/{name}.json"));
        std::fs::write(file, words.to_string()).expect("a file");
    }

    fn run(&self, version: &str) -> Output {
        run(&self.0.path().join("scripts/news-for-update.sh"), version)
    }

    /// What it says when it stops.
    fn refuses(&self, version: &str) -> String {
        let out = self.run(version);
        assert!(!out.status.success() && out.stdout.is_empty());
        String::from_utf8_lossy(&out.stderr).into_owned()
    }

    fn words(&self, version: &str) -> Vec<Value> {
        serde_json::from_slice(&self.run(version).stdout).expect("JSON")
    }
}

/// By number and not by letter, none that is newer, and no release without
/// words.
#[test]
fn a_release_without_words_stops_and_a_test_build_does_not() {
    let copy = Copy::new();
    let mut all: Vec<String> = (0..14).map(|patch| format!("1.9.{patch}")).collect();
    all.push("1.10.0".into());
    for version in &all {
        copy.write(version, &json!({"version": version}));
    }
    let versions = |version: &str| -> Option<Vec<String>> {
        let out = copy.run(version);
        if !out.status.success() {
            let said = String::from_utf8_lossy(&out.stderr).into_owned();
            let (release, _) = version.split_once('+').unwrap_or((version, ""));
            assert!(said.contains(&format!("news/{release}.json")), "{said}");
            return None;
        }
        let news: Vec<Value> = serde_json::from_slice(&out.stdout).expect("JSON");
        let version = |words: &Value| words["version"].as_str().expect("one").into();
        Some(news.iter().map(version).collect())
    };
    let last = versions("1.10.0").expect("words");
    assert_eq!(last.len(), 12, "the last ones");
    assert_eq!(last[..3], ["1.10.0", "1.9.13", "1.9.12"]);
    assert_eq!(
        versions("1.9.2").expect("words"),
        ["1.9.2", "1.9.1", "1.9.0"]
    );
    assert_eq!(versions("1.10.0-pre.2").expect("words")[0], "1.10.0");
    assert_eq!(versions("1.10.1"), None);
    assert_eq!(versions("1.10.1-pre.1").expect("words")[0], "1.10.0");
    // The hyphen is behind the plus, so this is a release.
    assert_eq!(versions("1.10.1+mac-1"), None);
}

/// Somebody has copied the file of the version before and changed all but one
/// line of it.
#[test]
fn a_file_is_about_the_version_in_its_name() {
    let copy = Copy::new();
    copy.write("1.0.0", &json!({"version": "1.0.0"}));
    copy.write("1.0.1", &json!({"version": "1.0.0", "security": {}}));
    let said = copy.refuses("1.0.1");
    assert!(
        said.contains("news/1.0.1.json says it is about 1.0.0"),
        "{said}"
    );
}

/// An app that is thirty versions behind reads the list whole and hears of the
/// hole and of what is left to do, and of nothing else that old.
#[test]
fn what_matters_is_there_however_old_it_is() {
    let copy = Copy::new();
    let text = |text: &str| json!({"de": text, "en": text});
    for patch in 0..=30 {
        let version = format!("1.0.{patch}");
        let mut words = json!({"version": version, "headline": text("News"),
            "rows": [{"label": text("Word"), "text": text("Something else.")}]});
        match patch {
            3 => words["security"] = json!({"title": text("A hole"), "still_open": text("Bad.")}),
            7 => words["to_do"] = json!([text("Update them all.")]),
            9 => words["security"] = json!(false),
            11 => words["to_do"] = json!([]),
            _ => {}
        }
        copy.write(&version, &words);
    }
    let all = copy.words("1.0.30");
    assert_eq!(all.len(), 12 + 2);
    assert!(all[11].get("rows").is_some(), "the last twelve are whole");
    assert_eq!(
        all[12],
        json!({"version": "1.0.7", "to_do": [text("Update them all.")]})
    );
    assert_eq!(
        all[13],
        json!({"version": "1.0.3",
            "security": {"title": text("A hole"), "still_open": text("Bad.")}})
    );
    let words = from_manifest(Value::Array(all));
    assert_eq!(words.len(), 14);
    let [old, last] = [2, 30].map(|patch| Version::new(1, 0, patch));
    assert!(closes_a_hole(&old, &last, &words));
    assert!(!closes_a_hole(&Version::new(1, 0, 3), &last, &words));
}

/// The app would leave out the oldest ones, or not read the manifest at all.
#[test]
fn more_than_an_app_reads_stops_the_release() {
    let copy = Copy::new();
    for patch in 0..60 {
        let version = format!("1.0.{patch}");
        copy.write(&version, &json!({"version": version, "security": {}}));
    }
    let all = copy.words("1.0.59");
    assert_eq!(all.len(), 60);
    assert_eq!(from_manifest(Value::Array(all)).len(), 60);
    copy.write("1.0.60", &json!({"version": "1.0.60"}));
    let said = copy.refuses("1.0.60");
    assert!(said.contains("61 versions"), "{said}");

    let copy = Copy::new();
    let long = "a".repeat(64 * 1024);
    copy.write(
        "1.0.0",
        &json!({"version": "1.0.0", "sentence": {"en": long}}),
    );
    let said = copy.refuses("1.0.0");
    assert!(said.contains("Too many words"), "{said}");
}
