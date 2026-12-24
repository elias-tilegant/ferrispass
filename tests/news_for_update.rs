//! What `scripts/news-for-update.sh` puts into the signed `update.json` is
//! what an installed app reads there. The script only reads `news/`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use ferrispass::news::{from_manifest, inside};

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
    let news: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON");
    let versions: Vec<_> = news.as_array().expect("a list").iter().collect();
    assert_eq!(versions[0]["version"], "1.0.0", "the newest first");
    let up_to_1_0: Vec<_> = inside()
        .into_iter()
        .filter(|words| words.version <= semver::Version::new(1, 0, 0))
        .collect();
    assert_eq!(from_manifest(news), up_to_1_0);
}

/// Built on a copy with versions that do not exist: by number and not by
/// letter, none that is newer, and no release without words.
#[test]
fn a_release_without_words_stops_and_a_test_build_does_not() {
    let dir = tempfile::tempdir().expect("a folder");
    let script = dir.path().join("scripts/news-for-update.sh");
    std::fs::create_dir_all(dir.path().join("scripts")).expect("a folder");
    std::fs::create_dir_all(dir.path().join("news")).expect("a folder");
    std::fs::copy(root().join("scripts/news-for-update.sh"), &script).expect("the script");
    let mut all: Vec<String> = (0..14).map(|patch| format!("1.9.{patch}")).collect();
    all.push("1.10.0".into());
    for version in &all {
        let file = dir.path().join(format!("news/{version}.json"));
        std::fs::write(file, format!(r#"{{"version": "{version}"}}"#)).expect("a file");
    }
    let versions = |version: &str| -> Option<Vec<String>> {
        let out = run(&script, version);
        if !out.status.success() {
            let said = String::from_utf8_lossy(&out.stderr).into_owned();
            assert!(said.contains(&format!("news/{version}.json")), "{said}");
            return None;
        }
        let news: Vec<serde_json::Value> = serde_json::from_slice(&out.stdout).expect("JSON");
        let version = |words: &serde_json::Value| words["version"].as_str().expect("one").into();
        Some(news.iter().map(version).collect())
    };
    let last = versions("1.10.0").expect("words");
    assert_eq!(last.len(), 12, "as many as the app reads");
    assert_eq!(last[..3], ["1.10.0", "1.9.13", "1.9.12"]);
    assert_eq!(
        versions("1.9.2").expect("words"),
        ["1.9.2", "1.9.1", "1.9.0"]
    );
    assert_eq!(versions("1.10.0-pre.2").expect("words")[0], "1.10.0");
    assert_eq!(versions("1.10.1"), None);
    assert_eq!(versions("1.10.1-pre.1").expect("words")[0], "1.10.0");
}
