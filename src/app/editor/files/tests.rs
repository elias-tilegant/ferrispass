use zeroize::Zeroizing;

use super::super::testing::editor;
use super::super::{Addition, FormField};
use super::*;
use crate::app::editor::EditKind;
use crate::keepass::EntryDraft;
use crate::keepass::EntryField;

fn file(name: &str, contents: &str) -> EntryFile {
    let contents = Zeroizing::new(contents.as_bytes().to_vec());
    EntryFile::new(name, contents).expect("it is small")
}

fn names(editor: &EditSession) -> Vec<&str> {
    editor.files().iter().map(EntryFile::name).collect()
}

fn on(name: &str) -> FormField {
    FormField::File(name.to_string())
}

fn mail() -> EditSession {
    editor(&EntryDraft {
        title: "Mail".into(),
        files: vec![file("Contract.pdf", "old"), file("key.pem", "key")],
        ..EntryDraft::default()
    })
}

#[test]
fn each_file_is_one_change_that_can_be_taken_back() {
    let mut editor = mail();
    assert_eq!(names(&editor), ["Contract.pdf", "key.pem"]);
    assert!(!editor.has_changes());

    assert_eq!(editor.add_file(file("Plan.pdf", "plan")), "Plan.pdf");
    editor.remove_file("key.pem");
    assert_eq!(names(&editor), ["Contract.pdf", "Plan.pdf"]);
    assert_eq!(editor.changes(), [on("key.pem"), on("Plan.pdf")]);
    editor.take_back(&on("key.pem"));
    assert_eq!(editor.changes(), [on("Plan.pdf")]);
    editor.take_back(&on("Plan.pdf"));
    assert!(!editor.has_changes());

    // Whatever comes and goes, they stand by their names.
    editor.add_file(file("Appendix.pdf", "x"));
    let all = ["Appendix.pdf", "Contract.pdf", "key.pem"];
    assert_eq!(names(&editor), all);
    editor.remove_file("Contract.pdf");
    editor.take_back(&on("Contract.pdf"));
    assert_eq!(names(&editor), all);
}

#[test]
fn a_file_with_a_name_that_is_there_replaces_nothing() {
    let mut editor = mail();
    let new = file("Contract.pdf", "new");
    assert_eq!(editor.add_file(new.clone()), "Contract 2.pdf");
    assert_eq!(names(&editor).len(), 3);
    editor.remove_file("Contract 2.pdf");

    // Taking the old one away first does, and that is one change.
    editor.remove_file("Contract.pdf");
    assert_eq!(editor.add_file(new), "Contract.pdf");
    assert_eq!(editor.changes(), [on("Contract.pdf")]);
    editor.take_back(&on("Contract.pdf"));
    assert!(!editor.has_changes());

    editor.remove_file("Contract.pdf");
    editor.add_file(file("Contract.pdf", "old"));
    assert!(!editor.has_changes(), "it is the same file");
}

#[test]
fn a_new_file_has_its_place_among_the_others() {
    let mut editor = mail();
    for name in ["Scan 10.pdf", "Scan 9.pdf"] {
        editor.add_file(file(name, "scan"));
    }
    let names = names(&editor);
    assert_eq!(
        names,
        ["Contract.pdf", "key.pem", "Scan 9.pdf", "Scan 10.pdf"]
    );
}

#[test]
fn a_file_has_its_line_above_the_notes() {
    let mut editor = mail();
    editor.set_text(EntryField::Username, "alice");
    editor.set_kind(EditKind::Login);
    let lines = editor.lines();
    let slots: Vec<_> = lines.iter().flatten().collect();
    let fields: Vec<_> = slots.iter().map(|slot| &slot.field).collect();
    let last = fields.len() - 1;
    let expected = [&on("Contract.pdf"), &on("key.pem")];
    assert_eq!(fields[last - 2..last], expected);
    let slot = slots[last - 1].clone();
    assert!(slot.removable && slot.own.is_none());
    assert_eq!(slot.label, Addition::File.label());
    assert_eq!(editor.text(&slot.field).as_str(), "key.pem");
    editor.remove(&slot);
    assert_eq!(names(&editor), ["Contract.pdf"]);
    assert!(editor.additions().contains(&Addition::File));
}

#[test]
fn a_size_reads_as_in_the_finder() {
    for (bytes, english, german) in [
        (0, "0 KB", "0 KB"),
        (1, "1 KB", "1 KB"),
        (181_001, "182 KB", "182 KB"),
        (999_000, "999 KB", "999 KB"),
        (999_001, "1 MB", "1 MB"),
        (1_449_999, "1.4 MB", "1,4 MB"),
        (1_450_000, "1.5 MB", "1,5 MB"),
        (10_000_000, "10 MB", "10 MB"),
        (1_234_500_000, "1,234.5 MB", "1.234,5 MB"),
        (
            u64::MAX,
            "18,446,744,073,709.6 MB",
            "18.446.744.073.709,6 MB",
        ),
    ] {
        assert_eq!(size_in(bytes, Language::English), english);
        assert_eq!(size_in(bytes, Language::German), german);
    }
}

#[test]
fn the_error_names_the_file_and_the_limit() {
    let text = FileTrouble::TooLarge("Scan.pdf".into()).text();
    assert_eq!(
        text,
        "“Scan.pdf” is too large. A file in an entry can be up to 10 MB."
    );
    for trouble in [
        FileTrouble::NotAFile("Scan.pdf".into()),
        FileTrouble::Unreadable("Scan.pdf".into()),
    ] {
        assert!(trouble.text().contains("“Scan.pdf”"));
    }
}

#[test]
fn a_change_of_a_file_does_not_print_its_name() {
    let text = format!("{:?}", on("contract-with-north.pdf"));
    assert!(!text.contains("north"));
}

/// Only what was saved before is in an earlier version, and only in a vault
/// that keeps them.
#[test]
fn a_removed_file_is_said_to_stay() {
    let mut editor = mail();
    assert_eq!(editor.after_removal(true), None);
    editor.add_file(file("Plan.pdf", "plan"));
    editor.remove_file("Plan.pdf");
    assert_eq!(editor.after_removal(true), None, "it was never saved");

    editor.remove_file("key.pem");
    let one = "The removed file stays under “Earlier versions”.";
    assert_eq!(editor.after_removal(true).as_deref(), Some(one));
    assert_eq!(editor.after_removal(false), None);
    editor.add_file(file("key.pem", "another key"));
    let replaced = editor.after_removal(true);
    assert_eq!(replaced.as_deref(), Some(one), "the old one is meant");
    editor.remove_file("Contract.pdf");
    let two = "The removed files stay under “Earlier versions”.";
    assert_eq!(editor.after_removal(true).as_deref(), Some(two));
    crate::i18n::shown_in::with(Language::German, || {
        let two = "Die entfernten Dateien bleiben unter „Frühere Versionen“.";
        assert_eq!(editor.after_removal(true).as_deref(), Some(two));
    });

    editor.take_back(&on("Contract.pdf"));
    editor.take_back(&on("key.pem"));
    assert_eq!(editor.after_removal(true), None);
}
