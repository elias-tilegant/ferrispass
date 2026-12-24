use proptest::prelude::*;

use super::*;

fn name(typed: &str) -> Option<String> {
    FileName::from_typed(typed).map(|name| name.file())
}

#[test]
fn a_name_stays_as_it_was_typed() {
    for typed in [
        "Persönlich",
        "Mia & Tom",
        "2026",
        "Projekt (neu)",
        "家族",
        "a.b",
    ] {
        assert_eq!(name(typed), Some(format!("{typed}.kdbx")));
        assert_eq!(FileName::from_typed(typed).unwrap().vault(), typed);
    }
}

#[test]
fn what_a_disk_or_icloud_does_not_take_is_left_out() {
    let cases = [
        ("Haus/Garten", "Haus-Garten.kdbx"),
        ("10:30", "10-30.kdbx"),
        (r#"a\b*c?d"e<f>g|h"#, "a-b-c-d-e-f-g-h.kdbx"),
        ("  Persönlich ", "Persönlich.kdbx"),
        (".versteckt", "versteckt.kdbx"),
        ("~$Persönlich", "$Persönlich.kdbx"),
        ("Ende...", "Ende.kdbx"),
        ("a\nb\tc", "a b c.kdbx"),
        ("a\u{202e}xbdk", "a xbdk.kdbx"),
    ];
    for (typed, file) in cases {
        assert_eq!(name(typed).as_deref(), Some(file), "{typed:?}");
    }
}

#[test]
fn the_ending_is_not_doubled() {
    for typed in [
        "Persönlich.kdbx",
        "Persönlich.KDBX",
        "Persönlich.kdbx .kdbx",
    ] {
        assert_eq!(name(typed).as_deref(), Some("Persönlich.kdbx"));
    }
}

#[test]
fn nothing_is_no_name() {
    for typed in [
        "",
        "   ",
        ".",
        "...",
        ".kdbx",
        "~",
        "\u{200b}",
        "\u{3164}\u{2800}",
        "\u{200d}\u{fe0f}.kdbx",
    ] {
        assert_eq!(name(typed), None, "{typed:?}");
    }
}

/// A sign that belongs to the one in front of it is part of the name.
#[test]
fn a_name_keeps_its_emoji() {
    let typed = "👩\u{200d}💻 \u{2764}\u{fe0f}\u{202e}Haus";
    let file = "👩\u{200d}💻 \u{2764}\u{fe0f} Haus.kdbx";
    assert_eq!(name(typed).as_deref(), Some(file));
}

proptest! {
    /// Whatever is typed, the file is a visible one in the folder and not
    /// somewhere else, and its name can be typed again as it is shown.
    #[test]
    fn a_name_never_leaves_its_folder(typed in "(\\PC|[./:~\\\\ \u{202e}\n]|kdbx|ä){0,300}") {
        if let Some(made) = FileName::from_typed(&typed) {
            let file = made.file();
            let path = Path::new("/folder").join(&file);
            prop_assert_eq!(path.parent(), Some(Path::new("/folder")));
            prop_assert_eq!(path.file_name().and_then(|it| it.to_str()), Some(file.as_str()));
            prop_assert!(!file.starts_with(['.', '~', ' ']));
            prop_assert!(file.len() <= LONGEST + ".kdbx".len());
            prop_assert!(!file.contains(|c: char| c.is_control() || c == '/' || c == ':'));
            prop_assert_eq!(FileName::from_typed(&file), Some(made));
        }
    }
}

#[test]
fn a_vault_goes_into_a_folder_of_its_own() {
    let home = PathBuf::from("/Users/mia");
    let drive = home.join("Library/Mobile Documents/com~apple~CloudDocs");
    let folders = Folders::new(home.clone(), true);
    let stick = PathBuf::from("/Volumes/STICK");
    let of = |place| folders.folder(&place).unwrap();
    assert_eq!(of(Place::ThisMac), home.join("FerrisPass"));
    assert_eq!(of(Place::ICloudDrive), drive.join("FerrisPass"));
    assert_eq!(of(Place::Folder(stick.clone())), stick);
    let off = Folders::new(home, false);
    assert!(!off.icloud_is_on());
    assert_eq!(off.folder(&Place::ICloudDrive), None);
}

#[test]
fn the_way_to_a_file_is_the_one_in_finder() {
    let home = PathBuf::from("/Users/mia");
    let drive = home.join("Library/Mobile Documents/com~apple~CloudDocs");
    let folders = Folders::new(home, false);
    let way = |file: &str| folders.way_to(Path::new(file));
    let names = |names: &[&str]| names.iter().map(|it| it.to_string()).collect::<Vec<_>>();
    assert_eq!(
        way("/Users/mia/FerrisPass/a.kdbx"),
        (Start::Home, names(&["FerrisPass"]))
    );
    assert_eq!(way("/Users/mia/a.kdbx"), (Start::Home, vec![]));
    assert_eq!(
        folders.way_to(&drive.join("FerrisPass/a.kdbx")),
        (Start::ICloudDrive, names(&["FerrisPass"]))
    );
    assert_eq!(
        way("/Volumes/STICK/Tresore/a.kdbx"),
        (Start::Computer, names(&["STICK", "Tresore"]))
    );
    assert_eq!(
        way("/Users/Shared/a.kdbx"),
        (Start::Computer, names(&["Users", "Shared"]))
    );
}
