//! What `scripts/library-list.py` writes for a release is what the page
//! "Software by others" reads. The script asks cargo about this checkout and
//! builds nothing.

use std::path::Path;
use std::process::Command;

use ferrispass::about::Libraries;
use serde_json::Value;

#[test]
fn the_app_reads_every_library_of_the_list() {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/library-list.py");
    let out = Command::new("python3")
        .arg("-I")
        .arg(script)
        .output()
        .expect("run library-list.py");
    let complaints = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{complaints}");
    let raw: Value = serde_json::from_slice(&out.stdout).expect("JSON");
    let written = raw["libraries"].as_array().expect("a list").len();
    let list = Libraries::parse(&out.stdout).expect("a list");
    let names: Vec<_> = list.all().iter().map(|one| one.name.as_str()).collect();
    assert_eq!(names.len(), written, "one of them has no text");

    for there in [
        "rust-argon2",
        "gpui-pre",
        "keepass",
        "Rust standard library",
    ] {
        assert!(names.contains(&there), "{there}");
    }
    // What the tests need, a macro and the app itself.
    for not_linked in ["proptest", "serde_derive", "ferrispass"] {
        assert!(!names.contains(&not_linked), "{not_linked}");
    }
    for library in list.all() {
        let name = &library.name;
        assert!(!library.license.is_empty(), "{name}");
        assert!(!library.version.contains("placeholder"), "{name}");
        let is_whole = list.texts(library).any(|text| text.len() >= 600);
        assert!(is_whole, "{name}");
    }
}
