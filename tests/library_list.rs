//! What `scripts/library-list.py` writes for a release is what the page
//! "Software by others" reads. The script asks cargo about this checkout and
//! builds nothing. What it makes of a crate is tried with made-up ones.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use ferrispass::about::Libraries;
use serde_json::{Value, json};

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/library-list.py")
}

#[test]
fn the_app_reads_every_library_of_the_list() {
    let out = Command::new("python3")
        .arg("-I")
        .arg(script())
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

/// Runs `code` with the script as `its` and `given` as `it`. The value of it, or
/// what the script says when it stops.
fn ask(code: &str, given: Value) -> Result<Value, String> {
    let (value, says) = ask_and_hear(code, given);
    value.ok_or(says)
}

/// The same with what the script says beside the value.
fn ask_and_hear(code: &str, given: Value) -> (Option<Value>, String) {
    const RUN: &str = r#"
import importlib.util, json, sys
spec = importlib.util.spec_from_file_location("its", sys.argv[1])
its = importlib.util.module_from_spec(spec)
spec.loader.exec_module(its)
it = json.load(sys.stdin)
print(json.dumps(eval(sys.argv[2])))
"#;
    let mut python = Command::new("python3")
        .args(["-I", "-B", "-c", RUN])
        .arg(script())
        .arg(code)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("python3");
    let mut stdin = python.stdin.take().expect("its input");
    stdin
        .write_all(given.to_string().as_bytes())
        .expect("give it");
    drop(stdin);
    let out = python.wait_with_output().expect("an end");
    let value = out
        .status
        .success()
        .then(|| serde_json::from_slice(&out.stdout).expect("JSON"));
    (value, String::from_utf8_lossy(&out.stderr).into_owned())
}

/// AND binds closer than OR, and a stroke is an OR.
#[test]
fn a_license_is_read_as_an_expression() {
    let or = |parts: Value| json!(["OR", parts]);
    let and = |parts: Value| json!(["AND", parts]);
    for (license, expected) in [
        ("MIT", json!("MIT")),
        ("(MIT)", json!("MIT")),
        ("MIT/Apache-2.0", or(json!(["MIT", "Apache-2.0"]))),
        ("MIT / Apache-2.0", or(json!(["MIT", "Apache-2.0"]))),
        (
            "MIT OR Apache-2.0 AND ISC",
            or(json!(["MIT", ["AND", ["Apache-2.0", "ISC"]]])),
        ),
        (
            "(MIT OR Apache-2.0) AND Unicode-3.0",
            and(json!([["OR", ["MIT", "Apache-2.0"]], "Unicode-3.0"])),
        ),
        (
            "Apache-2.0 WITH LLVM-exception",
            and(json!(["Apache-2.0", "LLVM-exception"])),
        ),
    ] {
        let read = ask("its.parsed('acme', it)", json!(license));
        assert_eq!(read, Ok(expected), "{license}");
    }
    for license in [
        "",
        "MIT AND",
        "OR MIT",
        "(MIT",
        "MIT)",
        "MIT Apache-2.0",
        "MIT WITH",
    ] {
        let says = ask("its.parsed('acme', it)", json!(license)).expect_err(license);
        assert!(says.contains("acme"), "{license}: {says}");
    }
}

/// A folder that looks like one cargo has unpacked.
struct Crate {
    folder: tempfile::TempDir,
    package: Value,
}

impl Crate {
    fn new(license: &str) -> Self {
        let folder = tempfile::tempdir().expect("a folder");
        let mut made = Self {
            folder,
            package: json!({
                "name": "acme",
                "version": "1.0.0",
                "license": license,
                "license_file": null,
                "authors": ["Ada <ada@example.org>", "Grace"],
                "source": "registry+https://github.com/rust-lang/crates.io-index",
            }),
        };
        made.is_at("Cargo.toml");
        made
    }

    fn is_at(&mut self, manifest: &str) {
        let manifest = self.folder.path().join(manifest);
        self.package["manifest_path"] = json!(manifest);
    }

    fn with(self, name: &str, text: impl AsRef<[u8]>) -> Self {
        let path = self.folder.path().join(name);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
        std::fs::write(path, text).expect("a file");
        self
    }

    /// The first line of each text it gets, or what the script says.
    fn texts(&self) -> Result<Vec<String>, String> {
        let (texts, says) = self.texts_and_log();
        texts.ok_or(says)
    }

    fn texts_and_log(&self) -> (Option<Vec<String>>, String) {
        let code = "[text.splitlines()[0] for text in its.texts_of(it)]";
        let (texts, says) = ask_and_hear(code, self.package.clone());
        let texts = texts.map(|texts| serde_json::from_value(texts).expect("texts"));
        (texts, says)
    }
}

/// A text of ours, with a first line to know it by.
fn text_of(license: &str, first: &str) -> String {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/licenses");
    let text = std::fs::read_to_string(folder.join(license)).expect("a license");
    format!("{first}\n\n{text}")
}

const ISC: &str = "ISC\n\nPermission to use, copy, modify, and/or distribute this software for \
    any\npurpose with or without fee is hereby granted, provided that the above\ncopyright \
    notice and this permission notice appear in all copies.\n";

/// Of an OR one text is enough, of an AND it takes all. What is not there is
/// added, or the script stops and says for which crate.
#[test]
fn every_part_of_a_license_has_its_text() {
    let apache = || text_of("Apache-2.0.txt", "theirs: Apache");
    let ours_mit = "MIT License";
    let ours_apache = "Copyright Ada, Grace";
    for (case, (license, files, expected)) in [
        ("MIT OR Apache-2.0", vec![], vec![ours_mit]),
        (
            "MIT OR Apache-2.0",
            vec![("LICENSE-APACHE", apache())],
            vec!["theirs: Apache"],
        ),
        (
            "MIT AND Apache-2.0",
            vec![("LICENSE-APACHE", apache())],
            vec!["theirs: Apache", ours_mit],
        ),
        (
            "Apache-2.0 AND ISC",
            vec![("LICENSE", ISC.to_string())],
            vec!["ISC", ours_apache],
        ),
        (
            "Zlib OR Apache-2.0 AND MIT",
            vec![],
            vec![ours_mit, ours_apache],
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let mut made = Crate::new(license);
        for (name, text) in files {
            made = made.with(name, text);
        }
        let mut texts = made.texts().expect("its texts");
        texts.sort();
        let mut expected = expected;
        expected.sort_unstable();
        assert_eq!(texts, expected, "case {case}");
    }
    let stops = Crate::new("Apache-2.0 AND ISC").with("LICENSE", apache());
    let says = stops.texts().expect_err("ISC is nowhere");
    assert!(says.contains("acme") && says.contains("ISC"), "{says}");
    // One that nobody has heard of matters only where nothing else is enough.
    let made = Crate::new("NEW-1.0 OR MIT").with("LICENSE", "new");
    assert_eq!(made.texts().expect("its texts"), ["new", ours_mit]);
    let stops = Crate::new("NEW-1.0").with("LICENSE", "new");
    let says = stops.texts().expect_err("nobody knows it");
    assert!(says.contains("acme") && says.contains("NEW-1.0"), "{says}");
}

/// Our text has the names from `Cargo.toml` and not their copyright line. So the
/// log of a release says who gets it: one that is new there may have a license
/// that was not found.
#[test]
fn the_log_says_who_gets_our_text() {
    let ours = Crate::new("MIT OR Apache-2.0").texts_and_log();
    assert_eq!(ours.0.expect("a text"), ["MIT License"]);
    assert_eq!(ours.1.trim(), "acme: MIT from scripts/licenses/");
    let theirs = Crate::new("MIT").with("LICENSE", text_of("MIT.txt", "theirs"));
    let theirs = theirs.texts_and_log();
    assert_eq!(theirs.0.expect("its text"), ["theirs"]);
    assert_eq!(theirs.1, "");
}

/// A file that only says which license it is, or where it can be read, is not
/// its text.
#[test]
fn a_title_is_no_license() {
    for (license, title) in [
        (
            "GPL-3.0-or-later",
            "Licensed under the GNU General Public License\nVersion 3, 29 June 2007. \
             See https://www.gnu.org/licenses/gpl-3.0.txt",
        ),
        (
            "BSL-1.0",
            "Boost Software License - Version 1.0 - August 17th, 2003\n\
             See https://www.boost.org/LICENSE_1_0.txt",
        ),
        (
            "Apache-2.0 WITH LLVM-exception",
            "Apache-2.0 with LLVM Exceptions to the Apache 2.0 License",
        ),
        (
            "CC0-1.0",
            "CC0 1.0 Universal. The Affirmer waives all rights.",
        ),
        (
            "MPL-2.0",
            "Mozilla Public License Version 2.0. This is Covered Software.",
        ),
        (
            "Unlicense",
            "This is free and unencumbered software released into the public domain.\n\
             See https://unlicense.org",
        ),
        (
            "Unicode-3.0",
            "Unicode License V3\nSee https://www.unicode.org/license.txt",
        ),
    ] {
        let made = Crate::new(license)
            .with("LICENSE", title)
            .with("LICENSE-APACHE", text_of("Apache-2.0.txt", "Apache"));
        let says = made.texts().expect_err(license);
        assert!(says.contains(license), "{license}: {says}");
    }
    let whole = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("LICENSE"));
    let made = Crate::new("GPL-3.0-or-later").with("COPYING", whole.expect("our license"));
    assert_eq!(made.texts().expect("its text").len(), 1);
}

/// Some licenses are another one with a condition more. Both are there only if
/// both texts are.
#[test]
fn no_text_does_for_two_licenses() {
    let does_for = ask(
        "[[one, other] for one in its.SAYS for other in its.SAYS
            if its.missing(other, [' ... '.join(its.SAYS[one])]) == []]",
        Value::Null,
    );
    let licenses = ask("list(its.SAYS)", Value::Null).expect("licenses");
    let licenses = licenses.as_array().expect("licenses");
    let itself: Vec<_> = licenses.iter().map(|one| json!([one, one])).collect();
    assert!(itself.len() > 10);
    assert_eq!(does_for, Ok(json!(itself)));

    let bsd = |more: &str| {
        format!(
            "BSD\n\n{more}Redistributions in binary form must reproduce the above copyright \
             notice.\nNeither the name nor those of others may be used without specific\nprior \
             written permission."
        )
    };
    let unicode = "UNICODE LICENSE V3\n\nPermission is hereby granted, free of charge, to any \
        person obtaining a copy\nof data files, provided that this copyright and permission \
        notice appear with\nall copies.";
    let advertises = "All advertising materials mentioning features or use of this software\n\
        must display an acknowledgement. ";
    for (case, (license, text)) in [
        ("MIT AND MIT-0", text_of("MIT.txt", "MIT")),
        ("MIT-0 AND Unicode-3.0", unicode.to_string()),
        ("0BSD AND ISC", ISC.to_string()),
        ("BSD-2-Clause", bsd("")),
        ("BSD-3-Clause", bsd(advertises)),
    ]
    .into_iter()
    .enumerate()
    {
        let says = Crate::new(license).with("LICENSE", text).texts();
        let says = says.expect_err("a text is missing");
        assert!(says.contains(license), "case {case}: {says}");
    }
    for (license, text, first) in [
        ("BSD-3-Clause", bsd(""), "BSD"),
        ("Unicode-3.0", unicode.to_string(), "UNICODE LICENSE V3"),
    ] {
        let made = Crate::new(license).with("LICENSE", text);
        assert_eq!(made.texts().expect("its text"), [first]);
    }
}

/// If one is missed, our text takes the place of theirs.
#[test]
fn a_license_is_known_by_its_name() {
    let kinds = |names: &[&str]| {
        let kinds = ask(
            "[list(its.about_a_license('', [one])) for one in it]",
            json!(names),
        );
        let kinds = kinds.expect("what they are");
        serde_json::from_value::<Vec<Vec<(String, bool)>>>(kinds).expect("what they are")
    };
    for (names, expected) in [
        (
            &[
                "LICENSE",
                "license",
                "LICENCE.txt",
                "LICENSES",
                "LICENSE.md",
                "LICENSE.markdown",
                "LICENSE.rst",
                "LICENSE-MIT",
                "LICENSE-MIT.md",
                "LICENSE.MIT",
                "LICENSE.MIT.txt",
                "LICENSE.APACHE",
                "LICENSE.APACHE-2.0",
                "LICENSE.BSD",
                "LICENSE.ZLIB",
                "LICENSE_MIT",
                "LICENSE_1_0.txt",
                "LICENSE-2.0.txt",
                "LICENSE-Apache-2.0_WITH_LLVM-exception",
                "LICENSE-THIRD-PARTY",
                "MIT-LICENSE",
                "MIT_LICENSE",
                "MIT LICENSE.txt",
                "Apache-2.0-LICENSE",
                "BSD-3-Clause-LICENSE",
                "THIRD-PARTY-LICENSES.md",
                "COPYING",
                "COPYING3",
                "COPYING.LESSER",
                "UNLICENSE",
            ][..],
            Some(true),
        ),
        (
            &[
                "NOTICE",
                "NOTICES.txt",
                "COPYRIGHT",
                "COPYRIGHT.md",
                "PATENTS",
                "THIRD_PARTY",
                "THIRD-PARTY-NOTICES.txt",
            ],
            Some(false),
        ),
        (
            &[
                "license.rs",
                "copying.rs",
                "license_check.py",
                "LICENSE.html",
                "LICENSE.json",
                "LICENSE.spdx",
                "LICENSE.toml",
                "LICENSE.pdf",
                "license.svg",
                "copyright.svg",
                "notice.PNG",
                "README.md",
                "licensee",
                "noticeable.txt",
                "MIT.txt",
            ],
            None,
        ),
    ] {
        for (name, kind) in names.iter().zip(kinds(names)) {
            let expected: Vec<_> = expected
                .map(|is| (name.to_string(), is))
                .into_iter()
                .collect();
            assert_eq!(kind, expected, "{name}");
        }
    }
}

/// The words about patents and the names go along. They are not the license, and
/// a file that is only called so is nothing.
#[test]
fn only_a_license_is_a_license() {
    let made = Crate::new("Apache-2.0")
        .with("NOTICE", text_of("Apache-2.0.txt", "a notice"))
        .with("COPYRIGHT", "names")
        .with("PATENTS.txt", "patents")
        .with("license.rs", "pub struct License;")
        .with("LICENSE.spdx", "SPDXVersion: SPDX-2.1")
        .with("copyright.svg", "<svg/>")
        .with("tests/fonts/LICENSE", "of a font for the tests");
    let expected = ["names", "a notice", "patents", "Copyright Ada, Grace"];
    assert_eq!(made.texts().expect("its texts"), expected);
    for name in [
        "LICENSE",
        "LICENCE.txt",
        "license-apache.md",
        "LICENSE-Apache-2.0",
        "LICENSE-Apache-2.0_WITH_LLVM-exception",
        "APACHE-LICENSE",
        "LICENSE.APACHE",
        "COPYING",
        "LICENSES/Apache-2.0.txt",
        "LICENSES/Apache-2.0",
        "src/other/LICENSE",
    ] {
        let made = Crate::new("Apache-2.0").with(name, text_of("Apache-2.0.txt", "theirs"));
        assert_eq!(made.texts().expect("its text"), ["theirs"], "{name}");
    }
}

/// A name with an umlaut in an old file is as it was written. A file that is no
/// text stops the script.
#[test]
fn a_text_stays_as_it_is() {
    let mit = text_of("MIT.txt", "MIT");
    let latin = [b"J\xfcrgen\n".as_slice(), mit.as_bytes()].concat();
    let made = Crate::new("MIT").with("LICENSE", latin);
    assert_eq!(made.texts().expect("its text"), ["Jürgen"]);
    let wide: Vec<u8> = mit.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let wide = [b"\xff\xfe".as_slice(), &wide].concat();
    // 0x93 is a quotation mark in a code page of Windows.
    for (case, no_text) in [wide, b"\x93MIT\x94".to_vec()].into_iter().enumerate() {
        let says = Crate::new("MIT").with("LICENSE", no_text).texts();
        let says = says.expect_err("no text");
        assert!(says.contains("acme"), "case {case}: {says}");
    }

    let comment: Vec<_> = mit.lines().map(|line| format!("// {line}")).collect();
    let made = Crate::new("MIT").with("LICENSE", comment.join("\n"));
    assert_eq!(made.texts().expect("its text"), ["MIT"]);
    let some = format!("// a line that begins so\n{mit}");
    let made = Crate::new("MIT").with("LICENSE", some);
    assert_eq!(
        made.texts().expect("its text"),
        ["// a line that begins so"]
    );
}

/// The license of a repository lies at its root, and the crate in a folder.
#[test]
fn a_crate_out_of_a_repository_has_the_license_of_that() {
    let mut made = Crate::new("MIT")
        .with(".git/HEAD", "ref")
        .with("LICENSE-MIT", text_of("MIT.txt", "of the repository"))
        .with("other/LICENSE-MIT", text_of("MIT.txt", "of another crate"))
        .with("crates/acme/Cargo.toml", "");
    made.is_at("crates/acme/Cargo.toml");
    assert_eq!(made.texts().expect("a text"), ["MIT License"]);
    made.package["source"] = json!("git+https://example.org/acme?rev=0123456#0123456789abcdef");
    assert_eq!(made.texts().expect("its text"), ["of the repository"]);
    // One of its own comes first, and what lies further up is not looked at.
    let made = made.with(
        "crates/acme/LICENSE",
        text_of("MIT.txt", "of the crate itself"),
    );
    assert_eq!(made.texts().expect("its text"), ["of the crate itself"]);
}

/// Two crates can have the same name and version and come from two places.
#[test]
fn a_crate_is_known_by_its_place() {
    let one = |place: &str, source: Value| {
        json!({
            "id": place,
            "name": "acme",
            "version": "1.0.0",
            "source": source,
            "manifest_path": format!("/crates/{place}/Cargo.toml"),
        })
    };
    let crates_io = json!("registry+https://github.com/rust-lang/crates.io-index");
    let fork = "https://example.org/acme?rev=0123456";
    let packages = [
        one("a", crates_io),
        one("b", json!(format!("git+{fork}#0123456789abcdef"))),
        one("c", Value::Null),
    ];
    let code = "[setattr(its, 'cargo', lambda *_: it['tree'])] \
        and [one['id'] for one in its.linked(it['packages'])]";
    let linked = |tree: &str| ask(code, json!({"tree": tree, "packages": packages}));
    let a = "acme v1.0.0\n";
    let b = &format!("acme v1.0.0 ({fork}#01234567)\n");
    let c = "acme v1.0.0 (/crates/c)\n";
    for (tree, expected) in [
        (a.to_string(), json!(["a"])),
        (b.to_string(), json!(["b"])),
        (c.to_string(), json!(["c"])),
        ([a, b, a, c].concat(), json!(["a", "c", "b"])),
    ] {
        assert_eq!(linked(&tree), Ok(expected), "{tree}");
    }
    let says = linked("acme v2.0.0\n").expect_err("nobody knows it");
    assert!(says.contains("acme v2.0.0"), "{says}");
}
