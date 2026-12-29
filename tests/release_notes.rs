//! `scripts/release-notes.sh` puts together what the release page and the signed
//! `update.json` say about a version. Nobody can change that after the tag.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const LIST: &str = "## What's changed since v0.9.6\n\n### Bug Fixes\n- Mend a thing\n\n**Full Changelog**: https://example.com/v0.9.6...v1.0.0\n";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn run(note: &Path, list: &str) -> Output {
    let folder = tempfile::tempdir().expect("a folder");
    let file = folder.path().join("list.md");
    std::fs::write(&file, list).expect("a file");
    Command::new("bash")
        .arg(root().join("scripts/release-notes.sh"))
        .args([note, &file])
        .output()
        .expect("run release-notes.sh")
}

fn notes(note: &str, list: &str) -> Output {
    let folder = tempfile::tempdir().expect("a folder");
    let file = folder.path().join("v1.0.0.md");
    std::fs::write(&file, note).expect("a file");
    run(&file, list)
}

fn text(out: &Output) -> &str {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    std::str::from_utf8(&out.stdout).expect("text")
}

fn refuses(note: &str) -> bool {
    let out = notes(note, LIST);
    !out.status.success() && out.stdout.is_empty() && !out.stderr.is_empty()
}

#[test]
fn the_list_stands_under_the_note() {
    for end in ["", "\n", "\n\n"] {
        let out = notes(&format!("## What you will notice{end}"), LIST);
        assert_eq!(text(&out), format!("## What you will notice\n\n{LIST}"));
    }
    let out = run(Path::new("/nowhere/v1.0.0.md"), LIST);
    assert_eq!(text(&out), LIST);
}

#[test]
fn a_note_can_stand_alone_with_the_link() {
    let alone = "## What changes\n\n- A thing.\n\n";
    let link = "**Full Changelog**: https://example.com/v0.9.6...v1.0.0\n";
    for before in ["", "\n", "\n\n"] {
        let note = format!("## What changes\n\n- A thing.\n{before}<!-- without the list -->\n");
        assert_eq!(text(&notes(&note, LIST)), format!("{alone}{link}"));
        assert_eq!(text(&notes(&note, "- The first version\n")), alone);
        // A commit can speak of the link.
        let list = format!("- Mend the **Full Changelog**: link\n{LIST}");
        assert_eq!(text(&notes(&note, &list)), format!("{alone}{link}"));
    }
}

#[test]
fn what_nobody_could_take_back_stops_the_release() {
    for line in [
        "<!-- without list -->",
        "<!-- without the list --> ",
        "<!-- without the list -->\r",
        "<!- without the list -->",
        "<-- without the list -->",
        "<!-- without the list ->",
        "<! without the list >",
    ] {
        assert!(refuses(&format!("## What changes\n\n{line}\n")), "{line}");
    }
    let beside = "<!-- to do -->\n- A thing.\n\n<!-- without the list -->\n";
    assert!(refuses(beside), "another comment beside the line");
    for nothing in [
        "",
        "\n\n",
        " \t\r\n",
        "<!-- without the list -->\n",
        " \n<!-- without the list -->\n",
    ] {
        assert!(refuses(nothing), "{nothing:?}");
    }
}

#[test]
fn a_release_without_its_list_stops() {
    let folder = tempfile::tempdir().expect("a folder");
    let note = folder.path().join("v1.0.0.md");
    std::fs::write(&note, "## What changes\n\n<!-- without the list -->\n").expect("a file");
    let empty = folder.path().join("empty.md");
    std::fs::write(&empty, "").expect("a file");
    let gone = folder.path().join("list.md");
    for note in [&note, Path::new("/nowhere/v1.0.0.md")] {
        for list in [&gone, &empty, folder.path()] {
            let out = Command::new("bash")
                .arg(root().join("scripts/release-notes.sh"))
                .args([note, list])
                .output()
                .expect("run release-notes.sh");
            assert!(!out.status.success() && out.stdout.is_empty());
        }
    }
}

/// The notes in the repository, as they will be on the page.
#[test]
fn every_note_goes_through() {
    let mut seen = 0;
    for file in std::fs::read_dir(root().join("docs/release-notes")).expect("the notes") {
        let file = file.expect("a file").path();
        if file.file_name().is_some_and(|name| name != "README.md") {
            let out = run(&file, LIST);
            assert!(!text(&out).contains("<!--"), "{}", file.display());
            seen += 1;
        }
    }
    assert!(seen > 0);
}
