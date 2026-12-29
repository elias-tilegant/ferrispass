//! Which systems belong together, and that customers never mix.

use super::landscape::{System, lines, stops};
use super::*;
use crate::app::kinds::Sid;

struct Sys(&'static str, &'static str, &'static str, Option<SystemRole>);

use SystemRole::{Development, PreProduction, Production, Quality, Sandbox};

/// A system by folder, id, client and role, without a line of its own.
fn system(Sys(folder, sid, client, role): Sys) -> System {
    System {
        key: EntryKey::new(Default::default(), &format!("{folder}/{sid} {client}")),
        folder: folder.into(),
        sid: Sid::parse(sid),
        client: (!client.is_empty()).then(|| client.into()),
        role,
        line: None,
    }
}

fn systems(all: impl IntoIterator<Item = Sys>) -> Vec<System> {
    all.into_iter().map(system).collect()
}

/// The lines as they read: the name, then the systems.
fn read(systems: &[System]) -> Vec<String> {
    lines(systems)
        .iter()
        .map(|line| {
            let members: Vec<&str> = line
                .members
                .iter()
                .map(|at| systems[*at].key.as_str())
                .collect();
            format!(
                "{}: {}",
                line.name.as_deref().unwrap_or("-"),
                members.join(", ")
            )
        })
        .collect()
}

/// The columns of the only line, a gap as its role with nothing behind it.
fn columns(systems: &[System]) -> Vec<String> {
    columns_with(systems, systems)
}

/// [`columns`] with the systems of the customer in whatever folder.
fn columns_with(systems: &[System], near: &[System]) -> Vec<String> {
    let lines = lines(systems);
    assert_eq!(lines.len(), 1, "{lines:?}");
    stops(&lines[0], systems, near)
        .iter()
        .map(|stop| {
            let keys: Vec<&str> = stop.systems.iter().map(EntryKey::as_str).collect();
            assert_eq!(stop.is_gap(), keys.is_empty());
            match stop.role {
                Some(role) => format!("{role:?}: {}", keys.join(", ")),
                None => format!("?: {}", keys.join(", ")),
            }
        })
        .collect()
}

#[test]
fn two_customers_with_the_same_systems_never_mix() {
    let all = systems([
        Sys("Nordhafen", "NHD", "100", Some(Development)),
        Sys("Brenner", "NHQ", "100", Some(Quality)),
        Sys("Nordhafen", "NHP", "100", Some(Production)),
        Sys("Brenner", "NHP", "100", Some(Production)),
    ]);
    assert_eq!(
        read(&all),
        [
            "-: Nordhafen/NHD 100, Nordhafen/NHP 100",
            "-: Brenner/NHQ 100, Brenner/NHP 100",
        ]
    );

    // Both wrote down the same name for their line.
    let mut named = all.clone();
    for system in &mut named {
        system.line = Some("ERP".into());
    }
    assert_eq!(
        read(&named),
        [
            "ERP: Nordhafen/NHD 100, Nordhafen/NHP 100",
            "ERP: Brenner/NHQ 100, Brenner/NHP 100",
        ]
    );
}

#[test]
fn systems_are_alike_by_client_and_the_first_two_characters() {
    let all = systems([
        Sys("Werk", "NHD", "100", Some(Development)),
        Sys("Werk", "NHP", "200", Some(Production)),
        Sys("Werk", "NBP", "100", Some(Production)),
        Sys("Werk", "NHP", "100", Some(Production)),
        Sys("Werk", "NHQ", "", Some(Quality)),
    ]);
    assert_eq!(
        read(&all),
        [
            "-: Werk/NBP 100",
            "-: Werk/NHD 100, Werk/NHP 100",
            "-: Werk/NHP 200",
            "-: Werk/NHQ ",
        ],
        "a system without a client is not known to have the same one"
    );
}

#[test]
fn a_line_that_is_written_down_wins_and_takes_its_like_along() {
    let mut all = systems([
        Sys("Werk", "NHD", "100", Some(Development)),
        Sys("Werk", "NHP", "100", Some(Production)),
        Sys("Werk", "XYQ", "300", Some(Quality)),
    ]);
    all[1].line = Some("ERP".into());
    all[2].line = Some(" erp ".into());
    assert_eq!(
        read(&all),
        ["ERP: Werk/NHD 100, Werk/XYQ 300, Werk/NHP 100".replace("ERP", "erp")],
        "in any case; the first system in the line that names it words it"
    );

    // One client leads to two lines: nobody can say which one is meant.
    all[2] = system(Sys("Werk", "NHQ", "100", Some(Quality)));
    all[2].line = Some("Vertrieb".into());
    assert_eq!(
        read(&all),
        [
            "ERP: Werk/NHP 100",
            "Vertrieb: Werk/NHQ 100",
            "-: Werk/NHD 100",
        ]
    );
}

#[test]
fn a_role_nobody_has_is_a_gap_that_says_so() {
    assert_eq!(
        columns(&systems([
            Sys("Werk", "NHP", "100", Some(Production)),
            Sys("Werk", "NHD", "100", Some(Development)),
        ])),
        [
            "Development: Werk/NHD 100",
            "Quality: ",
            "Production: Werk/NHP 100",
        ]
    );
}

#[test]
fn no_gap_is_claimed_while_a_role_is_unknown() {
    assert_eq!(
        columns(&systems([
            Sys("Werk", "NHD", "100", Some(Development)),
            Sys("Werk", "NHX", "100", None),
        ])),
        ["Development: Werk/NHD 100", "?: Werk/NHX 100"],
        "the unknown one may be the quality system"
    );
}

/// The rule that lets nobody into a wrong system is strict, the one that
/// says a system is missing has to look further.
#[test]
fn no_gap_is_claimed_while_another_system_may_fill_it() {
    let line = || {
        systems([
            Sys("Werk", "NHD", "100", Some(Development)),
            Sys("Werk", "NHP", "100", Some(Production)),
        ])
    };
    let gap = |other: System| {
        let mut near = line();
        near.push(other);
        columns_with(&line(), &near).contains(&"Quality: ".to_string())
    };
    let quality = |sid, client| system(Sys("Test", sid, client, Some(Quality)));
    assert!(!gap(quality("NHQ", "100")), "in another folder");
    assert!(!gap(quality("NHQ", "200")), "under another client");
    assert!(!gap(quality("NHQ", "")), "without a client");
    assert!(
        !gap(system(Sys("Werk", "NHX", "100", None))),
        "of no known role"
    );
    assert!(!gap(quality("", "")), "without a system id");
    assert!(gap(quality("BWQ", "100")), "another line");
    assert!(gap(system(Sys("Test", "NHS", "100", Some(Sandbox)))));

    let mut named = quality("XYQ", "300");
    named.line = Some("erp".into());
    assert!(gap(named.clone()), "a line of another name");
    let mut with_name = line();
    with_name
        .iter_mut()
        .for_each(|system| system.line = Some("ERP".into()));
    let mut near = with_name.clone();
    near.push(named);
    assert_eq!(
        columns_with(&with_name, &near),
        ["Development: Werk/NHD 100", "Production: Werk/NHP 100"],
        "the same line, written down in another folder"
    );
}

#[test]
fn a_line_has_room_for_five_roles_and_two_systems_of_one() {
    assert_eq!(
        columns(&systems([
            Sys("Werk", "NHP", "100", Some(Production)),
            Sys("Werk", "NHV", "100", Some(PreProduction)),
            Sys("Werk", "NHQ", "100", Some(Quality)),
            Sys("Werk", "NHR", "100", Some(Quality)),
            Sys("Werk", "NHD", "100", Some(Development)),
            Sys("Werk", "NHS", "100", Some(Sandbox)),
        ])),
        [
            "Sandbox: Werk/NHS 100",
            "Development: Werk/NHD 100",
            "Quality: Werk/NHQ 100, Werk/NHR 100",
            "PreProduction: Werk/NHV 100",
            "Production: Werk/NHP 100",
        ]
    );
}

#[test]
fn a_system_alone_has_no_line_around_it() {
    let all = systems([Sys("Werk", "NHP", "100", Some(Production))]);
    assert!(stops(&lines(&all)[0], &all, &all).is_empty());
    assert!(lines(&[]).is_empty());
}

#[test]
fn client_000_comes_after_the_ones_people_work_in() {
    let mut all = systems([
        Sys("Werk", "NHP", "000", Some(Production)),
        Sys("Werk", "NHP", "100", Some(Production)),
    ]);
    for system in &mut all {
        system.line = Some("ERP".into());
    }
    assert_eq!(read(&all), ["ERP: Werk/NHP 100, Werk/NHP 000"]);
}

/// Two users of one system are one system. Nothing belongs together there,
/// so nothing is missing either.
#[test]
fn two_entries_for_one_system_are_no_line_with_gaps() {
    let twins = systems([
        Sys("Werk", "NHP", "100", Some(Production)),
        Sys("Werk", "NHP", "100", Some(Production)),
    ]);
    assert!(columns(&twins).is_empty());
    let mut named = twins.clone();
    named
        .iter_mut()
        .for_each(|system| system.line = Some("ERP".into()));
    assert!(columns(&named).is_empty());
    assert_eq!(
        columns(&systems([
            Sys("Werk", "NHP", "100", Some(Production)),
            Sys("Werk", "NHP", "100", Some(Production)),
            Sys("Werk", "NHD", "100", Some(Development)),
        ]))
        .len(),
        3,
        "beside another system it is a line"
    );
}
