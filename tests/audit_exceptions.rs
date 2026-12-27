//! The advisories `.cargo/audit.toml` passes over are about crates that are in
//! no release: Cargo.lock lists them for Linux or Windows, and FerrisPass is
//! released for Macs with Apple silicon alone.

#![cfg(target_os = "macos")]

use std::path::Path;
use std::process::Command;

/// The number of each advisory and the crate it is about, as in Cargo.lock.
const EXCEPTIONS: &[(&str, &str)] = &[("RUSTSEC-2026-0724", "zbus")];

/// What a release is built for.
const MAC: &str = "aarch64-apple-darwin";

/// Nothing else is in the file: it could also switch off a whole kind of
/// advisory.
#[test]
fn every_exception_is_listed_with_its_crate() {
    let numbers = EXCEPTIONS.iter().map(|(number, _)| (*number).into());
    let ignore = toml::Value::Array(numbers.collect());
    let advisories = toml::Table::from_iter([("ignore".to_owned(), ignore)]);
    let expected = toml::Table::from_iter([("advisories".to_owned(), advisories.into())]);
    assert_eq!(table(".cargo/audit.toml"), expected);
}

#[test]
fn no_release_has_a_crate_with_an_exception() {
    let lock = table("Cargo.lock");
    let packages = lock["package"].as_array().expect("the crates");
    let crates = crates_of_a_release();
    let has = |name: &str| crates.iter().any(|one| one == name);
    assert!(has("keepass"), "an empty answer would pass");
    for (number, name) in EXCEPTIONS {
        assert!(
            packages
                .iter()
                .any(|one| one["name"].as_str() == Some(name)),
            "Cargo.lock has no {name}: a wrong name, or {number} can go"
        );
        assert!(
            !has(name),
            "a release has {name}, so {number} counts again. \
             `cargo tree --target {MAC} -i {name}` says who brings it."
        );
    }
}

fn table(file: &str) -> toml::Table {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(file);
    let text = std::fs::read_to_string(&file).expect("a file of the project");
    text.parse().expect("TOML")
}

/// The names of all its crates, those for building and for the tests too.
fn crates_of_a_release() -> Vec<String> {
    let tree = Command::new(env!("CARGO"))
        .args(["tree", "--locked", "--offline", "--all-features"])
        .args(["--target", MAC, "--prefix", "none", "--format", "{p}"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("cargo tree");
    let error = String::from_utf8_lossy(&tree.stderr);
    assert!(tree.status.success(), "{error}");
    let crates = String::from_utf8(tree.stdout).expect("names of crates");
    let names = crates.lines().filter_map(|line| line.split(' ').next());
    names.map(str::to_owned).collect()
}
