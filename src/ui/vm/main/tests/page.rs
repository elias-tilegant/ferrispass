//! The page of an entry, and the pages that stand there without one.

use super::*;

fn labels(page: &DetailVm) -> (Option<String>, Option<String>, Option<String>) {
    let action = page.action.as_ref();
    (
        action.map(|action| action.label.to_string()),
        action.and_then(|action| action.reason.as_ref().map(ToString::to_string)),
        page.second.as_ref().map(|second| second.label.to_string()),
    )
}

fn said(
    label: &str,
    reason: Option<&str>,
    second: Option<&str>,
) -> (Option<String>, Option<String>, Option<String>) {
    (
        Some(label.into()),
        reason.map(str::to_string),
        second.map(str::to_string),
    )
}

/// What VoiceOver reads of the question on the page.
fn asked(window: &Window) -> Option<String> {
    let question = window.entry().question.as_ref()?;
    Some(question.says.to_string())
}

/// One entry in a folder, picked.
fn page_of(entry: New) -> Window {
    let title = names::name(&entry.title);
    let mut window = open(vault(|root| {
        folder(root, "Werk", |werk| {
            entry.add(werk);
        });
    }));
    window.pick(&format!("Werk/{title}"));
    window
}

// ------------------------------------------------------------- actions --

/// A network shows its name and a card its numbers under dots, in the order of
/// the form, whatever the file says about them. What the kind has no line for
/// keeps the name it has in the file.
#[test]
fn a_network_and_a_card_have_lines_of_their_own() {
    let lines = |entry: New| -> Vec<(String, Option<String>)> {
        let window = page_of(entry);
        let fields = window.entry().fields.iter();
        let line = |field: &FieldVm| {
            let value = match &field.value {
                FieldValue::Text(text) => Some(text.to_string()),
                _ => None,
            };
            (field.label.to_string(), value)
        };
        fields.map(line).collect()
    };
    let open = |label: &str, value: &str| (label.to_string(), Some(value.to_string()));
    let hidden = |label: &str| (label.to_string(), None);
    in_german(|| {
        let network = new("Zuhause")
            .password("pw")
            .field("SSID", "Gartenweg-7")
            .field("Type", "WPA2");
        assert_eq!(
            lines(network),
            [
                open("Netzwerk", "Gartenweg-7"),
                hidden("Passwort"),
                open("Type", "WPA2"),
            ]
        );
        let card = new("Kreditkarte")
            .field("CVV", "123")
            .field("Holder", "Nele Weiss")
            .field("Number", "0000111122223333")
            .field("PIN", "0815")
            .field("Limit", "500");
        assert_eq!(
            lines(card),
            [
                hidden("Kartennummer"),
                hidden("Prüfnummer"),
                hidden("PIN"),
                open("Name auf der\u{a0}Karte", "Nele Weiss"),
                open("Limit", "500"),
            ]
        );
    });
}

/// The page and the form in its place call the same things the same. A card is
/// valid until a month, as it says itself.
#[test]
fn a_fact_reads_as_it_does_in_the_form() {
    in_german(|| {
        let fact = |entry: New, label: &str| {
            let window = page_of(entry.expires(at(30, 12, 0)));
            let facts = &window.entry().facts;
            let fact = facts.iter().find(|fact| fact.label == label);
            fact.expect("the fact").value.to_string()
        };
        let portal = || new("Portal").login("nora").tagged("Verein");
        assert_eq!(fact(portal(), "Schlagwörter"), "Verein");
        let day = fact(portal(), "Gültig bis");
        let card = new("Karte").field("Number", "1").field("PIN", "2");
        let month = fact(card, "Gültig bis");
        assert!(
            day.starts_with("30. ") && day.ends_with("ber 2026"),
            "{day}"
        );
        assert_eq!(month.len(), 5, "{month}");
        assert_eq!(month.as_bytes()[2], b'/');
    });
}

#[test]
fn the_main_action_goes_by_the_kind_of_the_entry() {
    let sap = || {
        new("NHP 100")
            .login("N.WEISS")
            .server("nhp.example")
            .field("SAP_CLIENT", "100")
    };
    for (at, (entry, does, label)) in [
        (sap(), Some(Does::SignIn), "In NHP 100 anmelden"),
        (
            new("Portal").login("nora").url("https://portal.example"),
            Some(Does::OpenWebsite),
            "Website öffnen",
        ),
        (
            new("WLAN").password("pw"),
            Some(Does::CopyPassword),
            "Passwort kopieren",
        ),
        (
            new("Server").login("root").url("ssh://mw-db02"),
            Some(Does::CopyPassword),
            "Passwort kopieren",
        ),
        (
            new("Werk VPN")
                .login("nora")
                .field("REMOTE_CLIENT", "Cisco"),
            Some(Does::CopyPassword),
            "Passwort kopieren",
        ),
        (
            new("Kreditkarte")
                .field("Number", "0000")
                .field("PIN", "0815"),
            Some(Does::CopyCardNumber),
            "Kartennummer kopieren",
        ),
        (new("Notiz").notes("Text"), None, ""),
        (new("Nur ein Name").user("nora"), None, ""),
    ]
    .into_iter()
    .enumerate()
    {
        in_german(|| {
            let window = page_of(entry);
            let action = window.entry().action.clone();
            assert_eq!(
                action.as_ref().map(|action| action.does),
                does,
                "entry {at}"
            );
            let Some(action) = action else {
                return;
            };
            assert_eq!(action.label, label);
            assert!(action.takes_return(), "entry {at}");
            assert_eq!(window.entry().second, None, "entry {at}");
        });
    }
}

#[test]
fn typing_is_offered_only_where_ferrispass_can_type() {
    in_german(|| {
        let mut window = page_of(
            new("Werk VPN")
                .login("nora")
                .field("REMOTE_CLIENT", "GlobalProtect"),
        );
        assert_eq!(
            labels(window.entry()),
            said("Passwort kopieren", None, None)
        );
        window.around.typing = true;
        assert!(window.refresh().page);
        assert_eq!(
            labels(window.entry()),
            said(
                "In GlobalProtect eintippen",
                None,
                Some("Passwort kopieren")
            )
        );
        let mut window = page_of(new("Portal").login("nora").url("https://portal.example"));
        window.around.typing = true;
        window.refresh();
        assert_eq!(
            labels(window.entry()),
            said("Website öffnen", None, Some("Eintippen …"))
        );
    });
}

#[test]
fn an_incomplete_system_names_what_is_missing() {
    let system = || new("NHQ 100").user("N.WEISS");
    for (entry, reason) in [
        (
            system().password("pw").field("SAP_HOST", "nhq.example"),
            crate::tr!("msg.sap_missing_sysnr").to_string(),
        ),
        (
            system().password("pw").field("SAP_INSTANCE", "00"),
            "Still missing: Server.".into(),
        ),
        (
            system().server("nhq.example"),
            "Still missing: Password.".into(),
        ),
        (
            system().password("pw"),
            "Still missing: Server, System number.".into(),
        ),
        (
            system().field("SAP_HOST", " ").field("SAP_INSTANCE", "00"),
            "Still missing: Server, Password.".into(),
        ),
    ] {
        let window = page_of(entry);
        let page = window.entry();
        assert_eq!(
            labels(page),
            said("Sign in to NHQ", Some(&reason), Some("Add it"))
        );
        let action = page.action.as_ref().expect("an action");
        assert!(!action.takes_return());
        assert_eq!(
            page.second.as_ref().map(|second| second.does),
            Some(Does::Complete)
        );
    }
}

/// The launch file cannot carry `&`, `=` and a line break. The page names the
/// field before anybody presses, and never says what is in it. SAP GUI is not
/// to blame.
#[test]
fn a_system_whose_field_no_launch_takes_names_it() {
    let system = || new("NHQ 100").login("N.WEISS").server("nhq.example");
    let refused = |field: &str| {
        format!("“{field}” contains a character SAP GUI does not accept: &, = or a line break.")
    };
    for (entry, field) in [
        (
            new("NHQ 100").login("N&W").server("nhq.example"),
            "User name",
        ),
        (system().field("SAP_USER", "N=W"), "SAP user"),
        (system().secret("SAP_USER", "N=W"), "SAP user"),
        (new("NHQ 100").login("N.WEISS").server("host=nhq"), "Server"),
        (system().secret("SAP_CLIENT", "1\n00"), "SAP client"),
        (system().field("SAP_LANG", "D&E"), "SAP_LANG"),
    ] {
        let mut window = page_of(entry);
        assert_eq!(
            labels(window.entry()),
            said("Sign in to NHQ", Some(&refused(field)), Some("Correct it"))
        );
        let page = window.entry();
        assert_eq!(
            page.second.as_ref().map(|second| second.does),
            Some(Does::Complete)
        );
        assert!(!page.action.as_ref().expect("an action").takes_return());
        window.around.sap_gui = SapGui::Missing;
        window.refresh();
        let page = window.entry();
        let lacks = page.action.as_ref().and_then(|action| action.lacks.clone());
        assert_eq!(lacks, Some(Lacks::SapGui), "{field}");
    }
    // What is missing comes first.
    let window = page_of(new("NHQ 100").user("N&W").server("nhq.example"));
    let said_first = said(
        "Sign in to NHQ",
        Some("Still missing: Password."),
        Some("Add it"),
    );
    assert_eq!(labels(window.entry()), said_first);
}

/// The kind of an entry is read from the start of its fields. What goes on
/// behind that signs in to nothing, and the page says which field it is, also
/// where it looks as if the field was empty.
#[test]
fn a_system_with_a_field_that_goes_on_out_of_sight_names_it() {
    let far = |value: &str| format!("{}{value}", " ".repeat(10_000));
    let system = || new("NHQ 100").login("N.WEISS").server("nhq.example");
    let too_long = |field: &str| format!("“{field}” is too long to sign in with.");
    for (entry, field) in [
        (
            new("NHQ 100").login(&far("N.WEISS")).server("nhq.example"),
            "User name",
        ),
        (system().field("SAP_USER", &far("NWEISS")), "SAP user"),
        (system().secret("SAP_USER", &far("NWEISS")), "SAP user"),
        (
            new("NHQ 100").login("N.WEISS").server(&far("nhq.example")),
            "Server",
        ),
        (system().secret("SAP_CLIENT", &far("200")), "SAP client"),
        (system().field("SAP_SID", &far("NHP")), "SAP_SID"),
        (system().field("SAP_ROLE", &far("PRD")), "SAP_ROLE"),
    ] {
        let window = page_of(entry);
        assert_eq!(
            labels(window.entry()),
            said("Sign in to NHQ", Some(&too_long(field)), Some("Correct it"))
        );
        let action = window.entry().action.as_ref().expect("an action");
        assert!(!action.takes_return());
    }
    let title = format!("NHQ 100 {}", "x".repeat(10_000));
    let window = page_of(new(&title).login("N.WEISS").server("nhq.example"));
    let action = window.entry().action.as_ref().expect("an action");
    assert_eq!(action.reason, Some(too_long("Name").into()));
}

/// A host in a protected field is there. The page says neither that it is
/// missing nor what it is.
#[test]
fn a_protected_host_counts_as_there() {
    let window = page_of(
        new("NHP 100")
            .login("N.WEISS")
            .secret("SAP_HOST", "nhp.example")
            .field("SAP_INSTANCE", "00"),
    );
    let page = window.entry();
    assert_eq!(
        page.action.as_ref().and_then(|action| action.lacks.clone()),
        None
    );
    assert!(!page.facts.iter().any(|fact| fact.label == "Server"));
}

#[test]
fn without_sap_gui_the_password_can_still_be_copied() {
    let mut window = page_of(new("NHQ 100").login("N.WEISS").server("nhq.example"));
    window.around.sap_gui = SapGui::Missing;
    assert!(window.refresh().page);
    assert_eq!(
        labels(window.entry()),
        said(
            "Sign in to NHQ",
            Some("SAP GUI is not installed on this Mac."),
            Some("Copy password")
        )
    );
    assert_eq!(
        window
            .entry()
            .action
            .as_ref()
            .and_then(|action| action.lacks.clone()),
        Some(Lacks::SapGui)
    );
    window.around.sap_gui = SapGui::Unknown;
    window.refresh();
    assert_eq!(
        labels(window.entry()),
        said("Sign in to NHQ", None, None),
        "nobody looked, so nothing is claimed"
    );
}

/// The launch file holds the client of `SAP_CLIENT` and no other. A button
/// that names one from the title would promise a sign-in that does not
/// happen.
#[test]
fn the_button_names_a_client_only_when_it_signs_in_to_it() {
    let system = || new("NHP 100").login("N.WEISS").server("nhp.example");
    let label = |entry: New| labels(page_of(entry).entry()).0.unwrap_or_default();
    assert_eq!(label(system()), "Sign in to NHP");
    assert_eq!(
        label(system().field("SAP_CLIENT", "100")),
        "Sign in to NHP 100"
    );
    assert_eq!(
        label(system().field("SAP_CLIENT", " 1 ")),
        "Sign in to NHP 001"
    );
    assert_eq!(
        label(system().secret("SAP_CLIENT", "100")),
        "Sign in to NHP 100"
    );
    assert_eq!(
        label(system().secret("SAP_CLIENT", "700")),
        "Sign in to NHP"
    );
}

#[test]
fn the_trash_offers_the_way_back_and_never_signs_in() {
    let mut window = open(consultant());
    window.delete("Nordhafen AG/NHP 100");
    window.go_to(Place::Trash);
    window.pick("trash/NHP 100");
    let page = window.entry();
    assert_eq!(labels(page), said("Restore", None, Some("Delete forever…")));
    assert!(page.in_trash);
    assert_eq!(page.folder, None);
    assert_eq!(page.first_step, None);
    assert_eq!(page.line, None);
}

// ---------------------------------------------------------- first step --

/// `step` takes how many VPNs lie in the system's folder, in the one above
/// and in the one above that, and answers which one the page names.
#[test]
fn connect_first_needs_exactly_one_remote_access_nearby() {
    let step = |here: usize, above: usize, far: usize| -> Option<String> {
        let vpns = |group: &mut GroupMut<'_>, count: usize, name: &str| {
            for number in 0..count {
                new(&format!("{name} VPN {number}"))
                    .login("nora")
                    .add(group);
            }
        };
        let mut window = open(vault(|root| {
            vpns(root, far, "Far");
            folder(root, "Nordhafen", |nordhafen| {
                vpns(nordhafen, above, "Above");
                folder(nordhafen, "ERP", |erp| {
                    vpns(erp, here, "Here");
                    new("NHP 100").login("N.WEISS").add(erp);
                });
            });
        }));
        window.pick("ERP/NHP 100");
        window
            .entry()
            .first_step
            .as_ref()
            .map(|first| first.name.to_string())
    };
    assert_eq!(step(1, 0, 0).as_deref(), Some("Here VPN 0"));
    assert_eq!(step(1, 1, 1).as_deref(), Some("Here VPN 0"), "the nearest");
    assert_eq!(step(0, 1, 0).as_deref(), Some("Above VPN 0"));
    assert_eq!(step(2, 0, 0), None, "two candidates mean no line");
    assert_eq!(step(2, 1, 0), None, "and no way around them");
    assert_eq!(step(0, 2, 0), None);
    assert_eq!(step(0, 0, 1), None, "too far away to be certain");
    assert_eq!(step(0, 0, 0), None);
}

/// What the page of the system `path` names as the first step, in a vault
/// filled with `fill`.
fn first_step(path: &str, fill: impl FnOnce(&mut GroupMut<'_>)) -> Option<String> {
    let mut window = open(vault(fill));
    window.pick(path);
    let first = window.entry().first_step.as_ref();
    first.map(|first| first.name.to_string())
}

fn system(title: &str) -> New {
    new(title).login("N.WEISS").server("host.example")
}

/// The vault itself is above everybody, and so is the folder the customers
/// are in. A VPN that lies loose there belongs to no customer.
#[test]
fn a_vpn_in_no_folder_is_nobodys_first_step() {
    let private = || {
        new("Proton VPN")
            .login("nora")
            .url("https://account.proton.example")
    };
    for customers in [None, Some("Kunden")] {
        let mut window = open(vault(|root| {
            let fill = |group: &mut GroupMut<'_>| {
                private().add(group);
                for customer in ["Nordhafen AG", "Brenner GmbH"] {
                    folder(group, customer, |group| {
                        system("NHP 100").add(group);
                    });
                }
            };
            match customers {
                Some(name) => folder(root, name, fill),
                None => fill(root),
            }
        }));
        for path in ["Nordhafen AG/NHP 100", "Brenner GmbH/NHP 100"] {
            window.pick(path);
            assert_eq!(window.entry().first_step, None, "{path}, {customers:?}");
        }
        let vpn = customers.map_or("Proton VPN".into(), |name| format!("{name}/Proton VPN"));
        window.pick(&vpn);
        assert_eq!(window.entry().line, None, "it leads to no customer");
    }
}

/// `app::kinds` takes the name of a program for remote access, which makes
/// "Cisco Webex" one. It is no way into a network.
#[test]
fn only_a_vpn_that_is_told_for_certain_is_a_first_step() {
    let step = |entries: Vec<New>| {
        first_step("Nordhafen AG/NHP 100", |root| {
            folder(root, "Nordhafen AG", |nordhafen| {
                system("NHP 100").add(nordhafen);
                for entry in entries {
                    entry.add(nordhafen);
                }
            });
        })
    };
    let webex = || {
        new("Cisco Webex")
            .login("nora")
            .url("https://webex.example")
    };
    let share = || {
        new("Citrix ShareFile")
            .login("nora")
            .url("https://files.example")
    };
    let stated = || {
        new("Zugang")
            .login("nora")
            .field("REMOTE_CLIENT", "GlobalProtect")
    };
    let named = |title| new(title).login("nora");
    assert_eq!(step(vec![webex()]), None);
    assert_eq!(step(vec![share()]), None);
    assert_eq!(step(vec![webex(), stated()]).as_deref(), Some("Zugang"));
    assert_eq!(
        step(vec![webex(), named("Nordhafen VPN")]).as_deref(),
        Some("Nordhafen VPN")
    );
    assert_eq!(
        step(vec![named("VPN Zertifikat"), stated()]).as_deref(),
        Some("Zugang"),
        "what somebody wrote down goes before a word in a title"
    );
    assert_eq!(step(vec![stated(), stated()]), None);
    assert_eq!(step(vec![named("VPN 1"), named("VPN 2")]), None);
    let gateway = new("VPN Gateway").login("root").url("ssh://gw.example");
    assert_eq!(step(vec![gateway]), None, "a server");
}

#[test]
fn a_website_a_note_and_a_password_have_no_first_step() {
    let mut window = open(consultant());
    for (path, first) in [
        ("Nordhafen AG/NHP 100", true),
        ("Nordhafen AG/mw-db02", true),
        ("Nordhafen AG/Ticketportal", false),
        ("Nordhafen AG/Wartungsfenster", false),
        ("Nordhafen AG/Nordhafen VPN", false),
        ("Brenner GmbH/NHP 100", false),
    ] {
        window.pick(path);
        assert_eq!(window.entry().first_step.is_some(), first, "{path}");
    }
}

#[test]
fn a_remote_access_shows_the_systems_it_leads_to() {
    in_german(|| {
        let mut window = open(consultant());
        window.pick("Nordhafen AG/Nordhafen VPN");
        let line = window.entry().line.clone().expect("a line");
        assert_eq!(line.label, "Führt zu");
        assert_eq!(
            columns(&line),
            [
                "Entwicklung: NHD 100",
                "Qualität: NHQ 100",
                "Produktion: BWP 200, NHP 100",
            ]
            .map(|column| column.replace("BWP 200, NHP 100", "NHP 100, BWP 200")),
            "in the order of the list"
        );
    });
}

// ---------------------------------------------------------------- line --

pub(super) fn columns(line: &LineVm) -> Vec<String> {
    line.stops
        .iter()
        .map(|stop| {
            let systems: Vec<String> = stop
                .systems
                .iter()
                .map(|system| {
                    let shown = if system.shown { "*" } else { "" };
                    format!("{}{shown}", system.name)
                })
                .collect();
            format!("{}: {}", stop.word, systems.join(", "))
        })
        .collect()
}

#[test]
fn the_system_line_marks_the_system_that_is_shown_and_names_gaps() {
    in_german(|| {
        let mut window = open(consultant());
        window.pick("Nordhafen AG/NHP 100");
        let line = window.entry().line.clone().expect("a line");
        assert_eq!(line.name.as_deref(), Some("ERP"));
        assert_eq!(
            columns(&line),
            [
                "Entwicklung: NHD 100",
                "Qualität: NHQ 100",
                "Produktion: NHP 100*"
            ]
        );
        window.pick("Brenner GmbH/NHP 100");
        let line = window.entry().line.clone().expect("a line");
        assert_eq!(line.name, None);
        assert_eq!(
            columns(&line),
            ["Entwicklung: ", "Qualität: NHQ 100", "Produktion: NHP 100*"]
        );
        let brenner = window.key("Brenner GmbH/NHQ 100");
        assert_eq!(line.stops[1].systems[0].key, brenner, "not Nordhafen's");
        window.pick("Nordhafen AG/BWP 200");
        assert_eq!(window.entry().line, None, "alone");
    });
}

/// "Missing" is a claim. It is not made while the system may lie in the same
/// customer's folders under another client, without one, or in a folder
/// below.
#[test]
fn no_gap_is_claimed_for_a_system_the_customer_may_have() {
    in_german(|| {
        let line = |path: &str, fill: &dyn Fn(&mut GroupMut<'_>)| {
            let mut window = open(vault(|root| {
                folder(root, "Kunden", |customers| {
                    folder(customers, "Brenner GmbH", |brenner| fill(brenner));
                    folder(customers, "Nordhafen AG", |nordhafen| {
                        system("NHQ 100").add(nordhafen);
                        system("BRP 100").add(nordhafen);
                    });
                });
            }));
            window.pick(&format!("Brenner GmbH/{path}"));
            columns(&window.entry().line.clone().expect("a line"))
        };
        let two = |group: &mut GroupMut<'_>| {
            system("NHD 100").add(group);
            system("NHP 100").add(group);
        };
        let whole = ["Entwicklung: NHD 100*", "Qualität: ", "Produktion: NHP 100"];
        let without = ["Entwicklung: NHD 100*", "Produktion: NHP 100"];
        assert_eq!(
            line("NHD 100", &two),
            whole,
            "the one of Nordhafen is another"
        );

        let another_client = |group: &mut GroupMut<'_>| {
            two(group);
            system("NHQ 200").add(group);
        };
        assert_eq!(line("NHD 100", &another_client), without);
        let no_client = |group: &mut GroupMut<'_>| {
            two(group);
            new("Test").field("SAP_SID", "NHQ").add(group);
        };
        assert_eq!(line("NHD 100", &no_client), without);
        let protected_client = |group: &mut GroupMut<'_>| {
            two(group);
            new("Test")
                .field("SAP_SID", "NHQ")
                .secret("SAP_CLIENT", "100")
                .add(group);
        };
        assert_eq!(line("NHD 100", &protected_client), without);
        let no_role = |group: &mut GroupMut<'_>| {
            two(group);
            system("NHX 200").add(group);
        };
        assert_eq!(line("NHD 100", &no_role), without);
        let folder_below = |group: &mut GroupMut<'_>| {
            system("BRD 100").add(group);
            system("BRQ 100").add(group);
            folder(group, "Produktion", |group| {
                system("BRP 100").add(group);
            });
        };
        assert_eq!(
            line("BRD 100", &folder_below),
            ["Entwicklung: BRD 100*", "Qualität: BRQ 100"]
        );
        let other_systems = |group: &mut GroupMut<'_>| {
            two(group);
            system("BWQ 100").add(group);
            system("NHD 200").add(group);
        };
        assert_eq!(
            line("NHD 100", &other_systems),
            whole,
            "neither another line nor another role fills the gap"
        );
    });
}

#[test]
fn two_entries_for_one_system_are_told_apart_by_their_titles() {
    let mut window = open(vault(|root| {
        new("NHP 100 Nora").login("nora").add(root);
        new("NHP 100 DDIC").login("DDIC").add(root);
        new("NHQ 100").login("nora").add(root);
    }));
    window.pick("NHQ 100");
    let line = window.entry().line.clone().expect("a line");
    assert_eq!(columns(&line)[2], "Production: NHP 100 DDIC, NHP 100 Nora");

    // In two folders the titles can be the same as well.
    let mut window = open(vault(|root| {
        folder(root, "Projekte", |projects| {
            new("Werk VPN").login("nora").add(projects);
            for name in ["Nordhafen AG", "Brenner GmbH"] {
                folder(projects, name, |group| {
                    system("NHP 100").add(group);
                });
            }
        });
    }));
    window.pick("Projekte/Werk VPN");
    let line = window.entry().line.clone().expect("a line");
    assert_eq!(
        columns(&line),
        ["Production: NHP 100, Brenner GmbH, NHP 100, Nordhafen AG"]
    );
}

// -------------------------------------------------------------- notice --

#[test]
fn a_notice_says_when_the_password_expires_or_has_expired() {
    let notice = |days: i64| {
        let window = page_of(
            new("WLAN")
                .password("pw")
                .expires(now() + Duration::days(days)),
        );
        window
            .entry()
            .notice
            .map(|notice| notice.text().to_string())
    };
    in_german(|| {
        for (days, text) in [
            (15, None),
            (8, Some("Passwort läuft in 8 Tagen ab")),
            (1, Some("Passwort läuft morgen ab")),
            (0, Some("Passwort seit heute abgelaufen")),
            (-1, Some("Passwort seit gestern abgelaufen")),
            (-3, Some("Passwort seit 3 Tagen abgelaufen")),
        ] {
            assert_eq!(notice(days).as_deref(), text, "{days}");
        }
    });
    assert_eq!(notice(-3).as_deref(), Some("Password expired 3 days ago"));
    let window = page_of(new("WLAN").password("pw").expires(at(23, 18, 0)));
    let notice = window.entry().notice.expect("a notice");
    assert_eq!(notice.text(), "Password expires today");
    assert_eq!(notice.verb().as_deref(), Some("Change password"));
    assert!(!notice.is_trouble());
}

#[test]
fn a_failed_save_is_the_one_notice_there_is_room_for() {
    in_german(|| {
        let mut window = page_of(new("WLAN").password("pw").expires(at(20, 8, 0)));
        window
            .state
            .set_status_for_test(SaveStatus::Failed("/geheim".into()), SyncStatus::Idle);
        assert!(window.refresh().page);
        let notice = window.entry().notice.expect("a notice");
        assert_eq!(
            notice.text(),
            "Nicht gesichert. Die Datei ließ sich nicht schreiben. Deine Änderungen sind noch in \
             FerrisPass, aber nicht in der Datei. FerrisPass versucht es weiter, solange es \
             offen ist."
        );
        assert_eq!(notice.verb().as_deref(), Some("Erneut sichern"));
        assert!(notice.is_trouble());
    });
}

/// The promise to keep trying stands only where trying can help, and the
/// button only where the same save can ever work.
#[test]
fn a_failed_save_says_why_and_offers_what_can_help() {
    for (trouble, promises, again) in [
        (SaveTrouble::NoRoom, true, true),
        (SaveTrouble::NotAllowed, false, true),
        (SaveTrouble::ChangedElsewhere, false, false),
        (SaveTrouble::TooLarge, false, false),
    ] {
        let mut window = page_of(new("WLAN").password("pw"));
        window.state.fail_save_for_test(trouble);
        window.refresh();
        let notice = window.entry().notice.expect("a notice");
        let same = crate::ui::vm::save::not_saved(trouble, false).in_full();
        assert_eq!(notice.text(), same, "every window says the same");
        let text = notice.text();
        let promise = text.contains("keeps trying") || text.contains("saves by itself");
        assert_eq!(promise, promises, "{text}");
        assert_eq!(notice.verb().is_some(), again, "{text}");
    }
}

/// Without an entry on the page the list says it, and never both do.
#[test]
fn a_failed_save_is_said_once() {
    let mut window = page_of(new("WLAN").password("pw"));
    assert_eq!(window.vm.unsaved(), None);
    window.state.fail_save_for_test(SaveTrouble::NoRoom);
    window.refresh();
    assert!(window.entry().notice.is_some());
    assert_eq!(window.vm.unsaved_beside_the_page(), None);
    window.vm.go_to(Place::Favorites);
    window.refresh();
    assert!(window.vm.page().and_then(Page::entry).is_none());
    let unsaved = window.vm.unsaved_beside_the_page().expect("said here");
    assert_eq!(unsaved.trouble, SaveTrouble::NoRoom);
}

/// Nor does it stand beside a joke, and the line of the evening keeps for
/// later.
#[test]
fn a_failed_save_leaves_the_plain_words() {
    in_german(|| {
        let mut window = open(household());
        window.around.now = at(22, 22, 0);
        window.state.fail_save_for_test(SaveTrouble::NoRoom);
        window.refresh();
        let hint = |window: &Window| match window.page() {
            Page::NothingSelected(page) => page.hint.to_string(),
            page => panic!("{page:?}"),
        };
        assert!(!hint(&window).contains("Ferris"), "{}", hint(&window));
        window.search("no such thing");
        let Page::NoMatch(page) = window.page() else {
            panic!("{:?}", window.page());
        };
        assert!(page.ferris.is_none() && !page.sentence.contains("Ferris"));
        window.state.remember_for_test(LOCKED_VAULT);
        window.refresh();
        let Page::NoMatch(page) = window.page() else {
            panic!("{:?}", window.page());
        };
        assert_eq!(page.locked.len(), 1);
        assert_eq!(page.ferris, None, "beside a locked vault as well");
        window.vm.clear_search();
        let vault = window.state.open_vault().expect("a vault").id().session();
        let vault = crate::app::OpenVaultId::of(vault).expect("open");
        window.state.save_for_test(vault);
        window.refresh();
        assert!(hint(&window).contains("Ferris"), "{}", hint(&window));
    });
}

/// FerrisPass tries again by itself, every few seconds at first. The page and
/// the foot of the sidebar keep what they say meanwhile, or the main button
/// would jump with every try.
#[test]
fn a_repeat_of_a_failed_save_moves_nothing() {
    let mut window = page_of(new("WLAN").password("pw"));
    window.state.fail_save_for_test(SaveTrouble::NotAllowed);
    window.refresh();
    let before = window.entry().notice.expect("a notice");
    window
        .state
        .set_status_for_test(SaveStatus::Saving, SyncStatus::Idle);
    window.refresh();
    let meanwhile = window.entry().notice.expect("the notice stays");
    assert_eq!(meanwhile.text(), before.text());
    assert_eq!(meanwhile.verb(), before.verb());
    let Notice::NotSaved(unsaved) = meanwhile else {
        panic!("another notice");
    };
    assert!(unsaved.trying, "the button waits");
    let sidebar = window.vm.sidebar().expect("a sidebar");
    assert_eq!(sidebar.sync, SyncState::NotSaved);
}

/// A note with a date has nothing to change a password of.
#[test]
fn an_entry_without_a_password_has_its_date_in_the_facts_only() {
    let window = page_of(new("Ausweis").notes("Im Schrank").expires(at(20, 8, 0)));
    let page = window.entry();
    assert_eq!(page.notice, None);
    assert_eq!(page.facts.len(), 1);
    assert_eq!(page.facts[0].label, "Valid until");
}

// ---------------------------------------------- fields, facts and notes --

fn fields(page: &DetailVm) -> Vec<String> {
    page.fields
        .iter()
        .map(|field| field.accessible_name().to_string())
        .collect()
}

#[test]
fn a_field_that_is_not_there_has_no_line() {
    in_german(|| {
        let mut window = open(consultant());
        window.pick("Nordhafen AG/Ticketportal");
        assert_eq!(
            fields(window.entry()),
            [
                "Benutzer, n.weiss",
                "Passwort, verborgen",
                "Einmalcode, verborgen",
                "Website, tickets.nordhafen.example",
            ]
        );
        window.pick("Nordhafen AG/mw-db02");
        assert_eq!(
            fields(window.entry()),
            [
                "Benutzer, root",
                "Passwort, verborgen",
                "Adresse, ssh://mw-db02.nordhafen.example",
            ]
        );
        window.pick("Nordhafen AG/Wartungsfenster");
        assert!(window.entry().fields.is_empty());
        assert_eq!(
            window.entry().notes.as_deref(),
            Some("Sonntags von 2 bis 6 Uhr.")
        );
    });
}

/// Other programs write a field without a name, or with one that has nothing
/// to show. What it holds is there all the same.
#[test]
fn a_field_without_a_readable_name_is_shown() {
    for name in ["", "  ", "\u{202e}\u{7}", "\u{200b}"] {
        let window = page_of(new("Router").login("nora").field(name, "Raum 417"));
        assert_eq!(
            window.entry().fields.last().map(|it| &*it.label),
            Some("Untitled field")
        );
        let hidden = page_of(new("Router").login("nora").secret(name, "geheim"));
        assert_eq!(
            hidden.entry().fields.last().map(|it| &*it.label),
            Some("Untitled field")
        );
    }
}

/// A copy reads a value by the id of its field, so the id has to lead to the
/// value the line shows. SAP GUI signs in with `SAP_USER`, a copy of the user
/// takes the one of the entry.
#[test]
fn a_copy_gives_what_the_line_shows() {
    let sap = || system("NHP 100").user("nora.weiss@example.org");
    for (entry, said) in [
        (
            sap().field("SAP_USER", "NWEISS"),
            &["SAP user, NWEISS", "User name, nora.weiss@example.org"][..],
        ),
        (sap(), &["User name, nora.weiss@example.org"]),
        (
            sap().field("SAP_USER", " nora.weiss@example.org"),
            &["User name, nora.weiss@example.org"],
        ),
        (
            sap().user("").field("SAP_USER", "NWEISS"),
            &["SAP user, NWEISS"],
        ),
        (
            sap().secret("SAP_USER", "NWEISS"),
            &["SAP user, hidden", "User name, nora.weiss@example.org"],
        ),
        (
            new("Portal")
                .user("nora")
                .url("https://portal.example")
                .field("SAP_USER", "NWEISS")
                .field("Raum", "4.12"),
            &[
                "User name, nora",
                "Website, portal.example",
                "Raum, 4.12",
                "SAP_USER, NWEISS",
            ],
        ),
    ] {
        let mut window = page_of(entry);
        let page = window.entry().clone();
        let mut names = fields(&page);
        names.retain(|name| name != "Password, hidden");
        assert_eq!(names, said);
        for field in &page.fields {
            let FieldValue::Text(shown) = &field.value else {
                continue;
            };
            let id = page.key.as_str();
            let document = window.state.document_for_test();
            let copied = match &field.id {
                FieldId::User => document
                    .snapshot()
                    .find_entry(id)
                    .map(|entry| entry.username.clone()),
                FieldId::Custom(key) => document
                    .custom_field_value(id, key.as_str())
                    .map(|value| value.to_string()),
                other => panic!("{other:?} is no text"),
            };
            assert_eq!(copied.as_deref().map(str::trim), Some(shown.as_ref()));
        }
    }
}

/// KeePass programs keep further addresses of an entry in fields of its own,
/// and such an address can carry a login too. The whole value is hidden, so
/// that a copy still gives what the line stands for.
#[test]
fn a_field_with_a_login_in_an_address_is_hidden() {
    let window = page_of(
        new("Portal")
            .url("https://a.example")
            .field("KP2A_URL_1", "https://nora:geheim@b.example")
            .field("KP2A_URL_2", "https://c.example/start"),
    );
    assert_eq!(
        fields(window.entry()),
        [
            "Website, a.example",
            "KP2A_URL_1, hidden",
            "KP2A_URL_2, https://c.example/start",
        ]
    );
}

/// An address that cannot be shown is still there, for somebody who looks
/// for it.
#[test]
fn an_address_that_cannot_be_shown_is_hidden_and_not_left_out() {
    let broken = "https://nora:ge/heim@host.example";
    let mut window = page_of(new("Portal").url(broken));
    assert_eq!(fields(window.entry()), ["Address, hidden"]);
    let now = std::time::Instant::now();
    assert!(
        window.vm.reveal(FieldId::Address, RevealBy::Button, now),
        "it can be looked at like any secret"
    );
    let window = page_of(
        new("Zugang")
            .url(broken)
            .field("REMOTE_CLIENT", "GlobalProtect"),
    );
    assert_eq!(fields(window.entry()), ["Address, hidden"]);
    assert_eq!(window.entry().facts.len(), 1, "the program, and no portal");
}

#[test]
fn facts_say_what_is_written_down_and_nothing_else() {
    in_german(|| {
        let facts = |window: &Window| -> Vec<String> {
            window
                .entry()
                .facts
                .iter()
                .map(|fact| format!("{}: {}", fact.label, fact.value))
                .collect()
        };
        let mut window = open(consultant());
        window.pick("Nordhafen AG/NHP 100");
        assert_eq!(
            facts(&window),
            [
                "Stärke: Leicht zu erraten",
                "Mandant: 100",
                "Server: nhp.nordhafen.example",
                "Systemnummer: 00",
            ]
        );
        assert_eq!(
            fields(window.entry()),
            ["Benutzer, N.WEISS", "Passwort, verborgen"],
            "what the facts say is no field as well"
        );
        window.pick("Nordhafen AG/Nordhafen VPN");
        assert_eq!(
            facts(&window),
            [
                "Stärke: Leicht zu erraten",
                "Programm: GlobalProtect",
                "Portal: vpn.nordhafen.example"
            ]
        );
        window.pick("Brenner GmbH/NHQ 100");
        assert_eq!(
            facts(&window),
            ["Mandant: 100"],
            "no empty row for the rest"
        );
    });
}

/// Only a password that is easy to guess looks like something to do. Nothing is
/// said about one in the trash, nor about one that somebody has left out of the
/// checks, which "Security" does not list either.
#[test]
fn a_password_that_nobody_minds_has_no_strength() {
    let strength = |window: &Window| -> Vec<bool> {
        let facts = window.entry().facts.iter();
        let strength = facts.filter(|fact| fact.label == tr!("main.facts.strength"));
        strength.map(|fact| fact.warns).collect()
    };
    let entry = |password: &str| new("Mail").user("nora").password(password);
    assert_eq!(strength(&page_of(entry("sommer2026"))), [true]);
    assert_eq!(strength(&page_of(entry("vT4-hq9_Rw7mLc2+Zx8d"))), [false]);

    let mut window = page_of(entry("sommer2026"));
    window.delete("Werk/Mail");
    window.go_to(Place::Trash);
    window.pick("trash/Mail");
    assert!(strength(&window).is_empty());

    let mut window = open(vault(|root| {
        let mut entry = root.add_entry();
        entry.set_unprotected(fields::TITLE, "Mail");
        entry.set_protected(fields::PASSWORD, "sommer2026");
        entry.quality_check = Some(false);
    }));
    window.pick("Mail");
    assert!(strength(&window).is_empty());
}

/// The star has its own place on the page, so it is not among the tags. Of a
/// file the name is there and nothing of what is in it.
#[test]
fn the_page_names_the_tags_and_files_of_an_entry() {
    let mut window = page_of(new("Fahrrad").tagged("winter").starred().tagged("Balkon"));
    let facts = |window: &Window| -> Vec<String> {
        let facts = window.entry().facts.iter();
        let facts = facts.map(|fact| format!("{}: {}", fact.label, fact.value));
        facts.collect()
    };
    assert_eq!(facts(&window), ["Tags: Balkon and winter"]);
    window.change(|document| {
        document.synced_for_test(|database| {
            let id = database.iter_all_entries().next().map(|entry| entry.id());
            let id = id.expect("the only entry");
            let mut entry = database.entry_mut(id).expect("the entry");
            for name in ["Rechnung.pdf", "Foto.jpg", "\u{202e}"] {
                let file = ::keepass::db::Value::protected(b"what is in it".to_vec());
                entry.add_attachment(name, file);
            }
        });
    });
    window.refresh();
    assert_eq!(facts(&window), ["Tags: Balkon and winter"]);
    assert_eq!(
        files(&window),
        (vec!["Foto.jpg", "Rechnung.pdf", "Untitled file"], None)
    );
    let window = page_of(new("Fahrrad").starred());
    assert_eq!(facts(&window), [""; 0], "no empty row");
    assert_eq!(files(&window), (vec![], None));
}

fn files(window: &Window) -> (Vec<&str>, Option<&str>) {
    let files = &window.entry().files;
    let names = files.lines.iter().map(|line| line.name.as_ref());
    (names.collect(), files.more.as_deref())
}

/// An entry can have a thousand files. The first few have a line, and the
/// others come with a press, a hundred at a time, until another entry is on
/// the page.
#[test]
fn the_rest_of_the_files_comes_with_a_press() {
    let mut window = open(vault(|root| {
        new("Fahrrad").add(root);
        new("Garten").add(root);
    }));
    window.change(|document| {
        document.synced_for_test(|database| {
            for number in 0..1_000 {
                let mut root = database.root_mut();
                let mut entry = root.entry_by_name_mut("Fahrrad").expect("the entry");
                let file = ::keepass::db::Value::protected(vec![1; number % 2]);
                entry.add_attachment(format!("{number:03}.txt"), file);
            }
        });
    });
    window.refresh();
    window.pick("Fahrrad");
    let first = ["000.txt", "001.txt", "002.txt", "003.txt", "004.txt"];
    assert_eq!(files(&window), (first.to_vec(), Some("995 more files")));
    let empty = window.entry().files.lines.iter().map(|line| line.is_empty);
    assert_eq!(empty.collect::<Vec<_>>(), [true, false, true, false, true]);

    for (count, left) in [(105, Some("895 more files")), (205, Some("795 more files"))] {
        window.vm.more_files();
        window.refresh();
        let (names, more) = files(&window);
        assert_eq!((names.len(), more), (count, left));
    }
    for _ in 0..8 {
        window.vm.more_files();
        window.refresh();
    }
    let (names, more) = files(&window);
    assert_eq!((names.len(), more), (1_000, None));
    let ids = window
        .entry()
        .files
        .lines
        .iter()
        .map(|line| line.id.number());
    assert_eq!(ids.collect::<HashSet<_>>().len(), 1_000);

    window.pick("Garten");
    window.pick("Fahrrad");
    assert_eq!(files(&window).0.len(), 5);
}

/// A line is the same one when other files come before it, so what it says
/// stays with it.
#[test]
fn a_file_keeps_its_number() {
    let mut window = page_of(new("Fahrrad"));
    let attach = |window: &mut Window, name: &str| {
        window.change(|document| {
            document.synced_for_test(|database| {
                let id = database.iter_all_entries().next().map(|entry| entry.id());
                let mut entry = database.entry_mut(id.expect("it")).expect("the entry");
                entry.add_attachment(name, ::keepass::db::Value::protected(vec![1]));
            });
        });
        window.refresh();
    };
    let of = |window: &Window, name: &str| {
        let mut lines = window.entry().files.lines.iter();
        let line = lines.find(|line| line.name == name).expect("its line");
        (line.id.at, line.id.number())
    };
    attach(&mut window, "Vertrag.pdf");
    let (at, number) = of(&window, "Vertrag.pdf");
    attach(&mut window, "Foto.jpg");
    assert_eq!(of(&window, "Vertrag.pdf"), (at + 1, number));
    assert_ne!(of(&window, "Foto.jpg").1, number);
}

/// Of a very long name the page has only the start. It is cleaned before it says
/// that it goes on. Two names that differ after the cut are two files.
#[test]
fn a_very_long_name_of_a_file_is_cut() {
    let unseen = "\u{202e}".repeat(10_000);
    // The cut comes before the bicycle, which has four bytes.
    let long = |end| format!("{}\u{1f6b2}{end}", "x".repeat(9_997));
    let names = [
        format!("Bill{unseen}.pdf"),
        long("a"),
        long("b"),
        unseen.clone(),
    ];
    let mut window = page_of(new("Fahrrad"));
    window.change(|document| {
        document.synced_for_test(|database| {
            let id = database.iter_all_entries().next().map(|entry| entry.id());
            let id = id.expect("the only entry");
            let mut entry = database.entry_mut(id).expect("the entry");
            for name in &names {
                entry.add_attachment(name, ::keepass::db::Value::protected(vec![1]));
            }
        });
    });
    window.refresh();
    let lines = &window.entry().files.lines;
    let shown: Vec<&str> = lines.iter().map(|line| line.name.as_ref()).collect();
    let cut = format!("{}\u{2026}", "x".repeat(200));
    assert_eq!(shown, ["Bill\u{2026}", &cut, &cut, "Untitled file"]);
    assert_eq!(file_name(&unseen), "Untitled file", "and so in the form");
    let numbers = lines.iter().map(|line| line.id.number());
    assert_eq!(numbers.collect::<HashSet<_>>().len(), names.len());
    for (line, name) in lines.iter().zip(&names) {
        assert!(line.id.is_of(name));
        assert!(!line.id.is_of(&line.id.start), "that is another file");
        assert!(!line.id.is_of(&line.name));
    }
}

#[test]
fn the_line_under_the_title_names_kind_folder_and_vault() {
    in_german(|| {
        let mut window = open(consultant());
        let mut line = |path: &str| {
            window.pick(path);
            let page = window.entry();
            (
                page.what.as_ref().map(ToString::to_string),
                page.folder.as_ref().map(ToString::to_string),
                page.vault.to_string(),
            )
        };
        let said = |what: &str, folder: Option<&str>| {
            (
                Some(what.to_string()),
                folder.map(str::to_string),
                "Beratung".into(),
            )
        };
        assert_eq!(
            line("Nordhafen AG/NHP 100"),
            said("Produktivsystem", Some("Nordhafen AG"))
        );
        assert_eq!(
            line("Nordhafen AG/Nordhafen VPN"),
            said("Fernzugang", Some("Nordhafen AG"))
        );
        assert_eq!(line("Postfach"), said("Login", None));
    });
}

/// Each has an NHP 100 in a folder "SAP", with the same user and the same
/// client. Whoever picks one and says yes has to read whose it is.
#[test]
fn two_customers_are_told_apart_when_their_systems_lie_deeper() {
    in_german(|| {
        for above in [None, Some("Kunden"), Some("Projekte")] {
            let mut window = open(vault(|root| {
                let fill = |group: &mut GroupMut<'_>| {
                    for customer in ["Nordhafen AG", "Brenner GmbH"] {
                        folder(group, customer, |group| {
                            folder(group, "SAP", |group| {
                                system("NHP 100").field("SAP_CLIENT", "100").add(group);
                            });
                        });
                    }
                };
                match above {
                    Some(name) => folder(root, name, fill),
                    None => fill(root),
                }
            }));
            window.search("nhp");
            let rows: Vec<EntryRow> = window.list().rows().cloned().collect();
            assert_eq!(rows.len(), 2);
            let prefix = if above == Some("Projekte") {
                "Projekte, "
            } else {
                ""
            };
            let mut customers = Vec::new();
            for row in rows {
                let line = row.second_line.clone().expect("a second line");
                let folder = line
                    .strip_suffix(" · N.WEISS")
                    .expect("the user after the folders")
                    .to_string();
                let name = row.accessible_name(&"Beratung".into());
                assert_eq!(
                    name,
                    format!(
                        "SAP-System NHP 100, Produktivsystem, {folder}, Mandant 100, \
                         N.WEISS, Beratung"
                    )
                );
                window.vm.pick(&row.key);
                window.refresh();
                assert_eq!(window.entry().folder.as_deref(), Some(folder.as_str()));
                window.vm.press(PressedBy::Click, std::time::Instant::now());
                window.refresh();
                assert_eq!(
                    asked(&window).as_deref(),
                    Some(
                        format!(
                            "Du meldest dich in einem Produktivsystem an: {folder}, NHP, \
                             Mandant 100."
                        )
                        .as_str()
                    )
                );
                customers.push(folder);
            }
            customers.sort();
            assert_eq!(
                customers,
                [
                    format!("{prefix}Brenner GmbH, SAP"),
                    format!("{prefix}Nordhafen AG, SAP")
                ],
                "under {above:?}"
            );

            // The list by folders says below its heads what they leave open.
            window.vm.clear_search();
            window.go_to(Place::AllItems);
            let deeper: Vec<String> = window
                .list()
                .rows()
                .filter_map(|row| row.second_line.as_ref().map(ToString::to_string))
                .collect();
            if above == Some("Projekte") {
                assert_eq!(
                    deeper,
                    ["Brenner GmbH, SAP · N.WEISS", "Nordhafen AG, SAP · N.WEISS"]
                );
            } else {
                assert_eq!(deeper, ["SAP · N.WEISS", "SAP · N.WEISS"]);
                assert!(window.lines().contains(&"[Nordhafen AG]".to_string()));
            }
        }
    });
}

#[test]
fn a_folder_without_a_readable_name_leaves_no_hole_in_the_path() {
    let mut window = open(vault(|root| {
        folder(root, "Werk", |group| {
            folder(group, "\u{202E}\u{200B}", |group| {
                system("NHP 100").add(group);
            });
        });
    }));
    window.search("nhp");
    window.vm.pick_first();
    window.refresh();
    assert_eq!(
        window.entry().folder.as_deref(),
        Some("Werk, Untitled folder")
    );
}

/// A system whose client only the title says, and one without a system id.
#[test]
fn the_plain_question_names_the_customer_too() {
    in_german(|| {
        let question = |entry: New| {
            let mut window = page_of(entry);
            window.vm.press(PressedBy::Click, std::time::Instant::now());
            window.refresh();
            asked(&window).expect("a question")
        };
        assert_eq!(
            question(system("NHP 100")),
            "Werk, NHP ist ein Produktivsystem. Anmelden?"
        );
        assert_eq!(
            question(system("Lagerverwaltung").field("SAP_ROLE", "PRD")),
            "Werk, Lagerverwaltung ist ein Produktivsystem. Anmelden?"
        );
    });
}

/// SAP GUI signs in with `SAP_USER`, and an entry can have another user
/// besides. Where that field is hidden the question says so, and neither it
/// nor the row names the other user, who signs in to nothing here.
#[test]
fn only_who_signs_in_is_named() {
    const TOKEN: &str = "https://b.example/reset-password/8f3k2";
    let sap = || system("NHP 100").user("alice").field("SAP_CLIENT", "100");
    let hidden = "NHP 100, user hidden";
    for (entry, about, second_line) in [
        (sap(), "NHP 100 as alice", Some("alice")),
        (
            sap().field("SAP_USER", "NWEISS"),
            "NHP 100 as NWEISS",
            Some("NWEISS"),
        ),
        (sap().secret("SAP_USER", "PROD_ADMIN"), hidden, None),
        (sap().secret("SAP_USER", "alice"), hidden, None),
        (sap().field("SAP_USER", TOKEN), hidden, None),
        // There is nobody in this one, so the launch takes the other.
        (
            sap().field("SAP_USER", "  "),
            "NHP 100 as alice",
            Some("alice"),
        ),
        (
            sap().user("").secret("SAP_USER", "PROD_ADMIN"),
            hidden,
            None,
        ),
        (sap().user(""), "NHP 100", None),
    ] {
        let mut window = page_of(entry);
        window.vm.press(PressedBy::Click, std::time::Instant::now());
        window.refresh();
        let question = window.entry().question.clone().expect("a question");
        assert_eq!(question.about, about);
        for said in [&question.about, &question.says, &question.asks] {
            assert!(!said.contains("PROD_ADMIN"), "{about}");
        }
        let row = window.row("Werk/NHP 100");
        assert_eq!(row.second_line.as_deref(), second_line, "{about}");
        assert_eq!(row.user.as_deref(), second_line, "{about}");
        let name = row.accessible_name(&"Privat".into());
        assert_eq!(name.contains("alice"), second_line == Some("alice"));
    }
    in_german(|| {
        let mut window = page_of(sap().secret("SAP_USER", "PROD_ADMIN"));
        window.vm.press(PressedBy::Click, std::time::Instant::now());
        window.refresh();
        let question = window.entry().question.clone().expect("a question");
        assert_eq!(question.about, "NHP 100, Benutzer verborgen");
    });
}

/// What an entry is, is said only where it is certain. A customer number is
/// no password, and a passport is no note.
#[test]
fn an_entry_says_no_kind_it_does_not_have() {
    in_german(|| {
        let mut window = open(vault(|root| {
            new("Kundennummer Telekom").user("4711").add(root);
            new("Nur ein Code").code().add(root);
            new("Reisepass").field("Nummer", "C01X").add(root);
            new("Tresorfach")
                .secret("PIN", "0815")
                .notes("Bank")
                .add(root);
            new("Leer").add(root);
            new("Alarmanlage").notes("Kalender").add(root);
            new("WLAN").password("pw").add(root);
            new("App")
                .login("nora")
                .url("androidapp://bank.example")
                .add(root);
        }));
        let mut said = |title: &str| {
            window.pick(title);
            let what = window.entry().what.clone();
            let row = window.row(title);
            let name = row.accessible_name(&"Privat".into());
            (
                row.kind,
                what.map(|what| what.to_string()),
                row.second_line.as_ref().map(ToString::to_string),
                name.to_string(),
            )
        };
        let entry = |kind, what: Option<&str>, line: Option<&str>, name: &str| {
            (
                kind,
                what.map(str::to_string),
                line.map(str::to_string),
                name.to_string(),
            )
        };
        assert_eq!(
            said("Kundennummer Telekom"),
            entry(
                ListKind::Other,
                None,
                Some("4711"),
                "Kundennummer Telekom, 4711, Privat"
            )
        );
        assert_eq!(
            said("Nur ein Code"),
            entry(
                ListKind::Other,
                None,
                Some("Einmalcode"),
                "Nur ein Code, Privat"
            )
        );
        assert_eq!(
            said("Leer"),
            entry(ListKind::Other, None, None, "Leer, Privat")
        );
        // Something is written down, and nobody signs in with it.
        for title in ["Reisepass", "Tresorfach", "Alarmanlage"] {
            let name = format!("Notiz {title}, Privat");
            assert_eq!(
                said(title),
                entry(ListKind::Note, Some("Notiz"), None, &name)
            );
        }
        assert_eq!(
            said("WLAN"),
            entry(
                ListKind::Password,
                Some("Passwort"),
                None,
                "Passwort WLAN, Privat"
            )
        );
        assert_eq!(
            said("App"),
            entry(
                ListKind::Password,
                Some("Passwort"),
                Some("nora"),
                "Passwort App, nora, Privat"
            ),
            "no browser opens its address"
        );
        window.go_to(Place::AllItems);
        assert_eq!(
            window.lines(),
            [
                "[Passwörter]",
                "App",
                "WLAN",
                "[Notizen]",
                "Alarmanlage",
                "Reisepass",
                "Tresorfach",
                "[Weitere]",
                "Kundennummer Telekom",
                "Leer",
                "Nur ein Code",
            ]
        );
    });
}

#[test]
fn an_entry_without_a_title_says_so_in_the_language_of_the_window() {
    let mut window = open(vault(|root| {
        new("").login("nora").add(root);
        new("Zug").login("nora").add(root);
        new("\u{200B}")
            .login("N.WEISS")
            .server("host.example")
            .field("SAP_ROLE", "DEV")
            .add(root);
    }));
    assert_eq!(window.titles(), ["Untitled", "Zug", "Untitled"]);
    in_german(|| {
        window.refresh();
        assert_eq!(
            window.titles(),
            ["Ohne Namen", "Zug", "Ohne Namen"],
            "the index is the one that was built in English"
        );
        assert_eq!(window.vm.builds().index, 1);
        window.vm.pick_first();
        window.refresh();
        assert_eq!(window.entry().title, "Ohne Namen");
        assert_eq!(
            labels(window.entry()).0.as_deref(),
            Some("In Ohne Namen anmelden")
        );
    });
}

/// A heart is red by a sign behind it that nobody sees. It stays, and what
/// belongs to nothing goes before the title is cut.
#[test]
fn a_title_keeps_the_signs_that_belong_to_it() {
    let unseen = "\u{200B}".repeat(300);
    for (title, shown) in [
        ("\u{2764}\u{FE0F} Haus", "\u{2764}\u{FE0F} Haus"),
        ("Haus \u{2764}\u{FE0F}", "Haus \u{2764}\u{FE0F}"),
        (&format!("{unseen}Haus \u{FE0F}"), "Haus"),
    ] {
        let window = page_of(new(title).login("nora"));
        assert_eq!(window.titles(), [shown]);
        assert_eq!(window.entry().title, shown);
    }
}

#[test]
fn a_note_is_cleaned_and_never_cut() {
    let line = "Erst den Dienst anhalten, dann das Laufwerk trennen. ".repeat(30);
    let window = page_of(
        new("Anleitung").notes(&format!("{line}\r\n\r\n\u{202E}Ende\u{0007} der Anleitung")),
    );
    let notes = window.entry().notes.clone().expect("notes");
    assert!(notes.chars().count() > 1_500);
    assert_eq!(notes, format!("{}\n\nEnde der Anleitung", line.trim_end()));
}

#[test]
fn names_and_addresses_on_the_page_are_cleaned() {
    let window = page_of(
        new("Portal\u{202E}")
            .login("nora\u{0000}weiss")
            .url("\u{202E}https://n.weiss:geheim@portal.example/ab\u{200B}")
            .field("Raum\u{2067}", "4.12\u{0007}"),
    );
    let page = window.entry();
    assert_eq!(page.title, "Portal");
    assert_eq!(
        fields(page),
        [
            "User name, noraweiss",
            "Password, hidden",
            "Website, portal.example",
            "Raum, 4.12",
        ]
    );
}

#[test]
fn times_are_worded_in_both_languages() {
    let changed = |at: DateTime<Local>| {
        page_of(new("WLAN").password("pw").changed(at))
            .entry()
            .changed
            .as_ref()
            .map(ToString::to_string)
            .expect("a time")
    };
    let clock = |at: DateTime<Local>| crate::i18n::fmt::time(&at);
    let today = at(23, 9, 5);
    let yesterday = at(22, 18, 2);
    assert_eq!(changed(today), format!("today, {}", clock(today)));
    assert_eq!(
        changed(yesterday),
        format!("yesterday, {}", clock(yesterday))
    );
    assert_eq!(changed(at(21, 9, 5)), crate::i18n::fmt::date(&at(21, 9, 5)));
    in_german(|| {
        assert_eq!(changed(today), format!("heute, {}", clock(today)));
        assert_eq!(changed(yesterday), format!("gestern, {}", clock(yesterday)));
    });
}

#[test]
fn earlier_versions_are_a_number_and_none_is_no_line() {
    in_german(|| {
        let mut window = page_of(new("WLAN").password("pw"));
        assert_eq!(window.entry().earlier_versions, None);
        let key = window.entry().key.clone();
        for (count, said) in [(1, "1 frühere Version"), (2, "2 frühere Versionen")] {
            window
                .change(|document| document.toggle_starred(key.as_str()))
                .expect("changed");
            window.refresh();
            assert_eq!(
                window.entry().earlier_versions.as_deref(),
                Some(said),
                "{count}"
            );
        }
    });
}

// ---------------------------------------------------- without an entry --

#[test]
fn nothing_selected_lists_the_last_six_entries_by_day() {
    in_german(|| {
        let mut window = open(vault(|root| {
            for number in 0..8 {
                new(&format!("Eintrag {number}")).login("nora").add(root);
            }
            new("Portal").url("https://portal.example").add(root);
        }));
        let Page::NothingSelected(page) = window.page() else {
            panic!("{:?}", window.page());
        };
        assert!(page.fresh && page.offers.is_empty());
        assert_eq!(page.holds, None);
        assert_eq!(
            page.hint, "Such mit ⌘F oder wähl einen Eintrag.",
            "there is nothing to go on with yet"
        );

        for (path, used) in [
            ("Eintrag 0", at(19, 9, 0)),
            ("Eintrag 1", at(20, 9, 0)),
            ("Eintrag 2", at(21, 9, 0)),
            ("Eintrag 3", at(21, 9, 1)),
            ("Eintrag 4", at(22, 9, 0)),
            ("Eintrag 5", at(23, 9, 0)),
            ("Portal", at(23, 9, 30)),
        ] {
            let key = window.key(path);
            window.state.use_entry_for_test(key.as_str(), used);
        }
        assert!(window.refresh().page);
        let Page::NothingSelected(page) = window.page() else {
            panic!("{:?}", window.page());
        };
        let days: Vec<String> = page
            .offers
            .iter()
            .map(|day| {
                let titles: Vec<&str> = day.rows.iter().map(|row| row.title.as_ref()).collect();
                format!("{}: {}", day.word, titles.join(", "))
            })
            .collect();
        let date = |day| crate::i18n::fmt::date(&at(day, 9, 0));
        assert_eq!(
            days,
            [
                "Heute: Portal, Eintrag 5".to_string(),
                "Gestern: Eintrag 4".into(),
                format!("{}: Eintrag 3, Eintrag 2", date(21)),
                format!("{}: Eintrag 1", date(20)),
            ]
        );
        assert_eq!(page.holds, Some(ListKind::Web), "the kind used last");
        assert!(!page.fresh);
    });
}

/// Before anything was used the page offers the first favorites. They give way
/// to what was used, and one that went to the trash is no offer.
#[test]
fn a_fresh_page_offers_up_to_three_favorites() {
    in_german(|| {
        let mut window = open(vault(|root| {
            for number in 0..5 {
                let entry = new(&format!("Eintrag {number}")).login("nora");
                if number == 0 { entry } else { entry.starred() }.add(root);
            }
        }));
        let offers = |window: &Window| -> Vec<String> {
            let Page::NothingSelected(page) = window.page() else {
                panic!("{:?}", window.page());
            };
            assert_eq!(page.holds.is_none(), page.fresh);
            let titles = |offer: &Offered| -> Vec<String> {
                offer.rows.iter().map(|row| row.title.to_string()).collect()
            };
            let words = page.offers.iter();
            words
                .map(|offer| format!("{}: {}", offer.word, titles(offer).join(", ")))
                .collect()
        };
        assert_eq!(
            offers(&window),
            ["Favoriten: Eintrag 1, Eintrag 2, Eintrag 3"]
        );
        let key = window.key("Eintrag 0");
        window.state.use_entry_for_test(key.as_str(), now());
        assert!(window.refresh().page);
        assert_eq!(offers(&window), ["Heute: Eintrag 0"]);
    });
}

#[test]
fn the_line_about_the_evening_stands_there_once_per_evening() {
    in_german(|| {
        let mut window = open(household());
        let look = |window: &mut Window, at: DateTime<Local>| {
            window.around.now = at;
            window.refresh();
            let Page::NothingSelected(page) = window.page() else {
                panic!("{:?}", window.page());
            };
            (page.asleep, page.hint.contains("Feierabend"))
        };
        assert_eq!(look(&mut window, at(22, 20, 59)), (false, false));
        assert_eq!(look(&mut window, at(22, 21, 0)), (true, true));
        assert_eq!(
            look(&mut window, at(22, 21, 5)),
            (true, true),
            "it stays while the page does"
        );
        window.pick("Mail");
        window.go_to(Place::Favorites);
        window.go_to(Place::AllItems);
        assert!(window.vm.selected().is_some(), "Mail is a favorite");
        window.go_to_folder("Familie");
        assert_eq!(
            look(&mut window, at(22, 23, 0)),
            (true, false),
            "he sleeps on, and says it no more"
        );
        assert_eq!(
            look(&mut window, at(23, 3, 0)),
            (true, false),
            "same evening"
        );
        assert_eq!(look(&mut window, at(23, 5, 0)), (false, false));
        assert_eq!(
            look(&mut window, at(23, 22, 0)),
            (true, true),
            "the next one"
        );
    });
}

#[test]
fn an_evening_runs_from_nine_to_five() {
    let evening_of = |at: DateTime<Local>| evening(&at).map(|day| day.to_string());
    assert_eq!(evening_of(at(22, 20, 59)), None);
    assert_eq!(evening_of(at(22, 21, 0)).as_deref(), Some("2026-12-22"));
    assert_eq!(evening_of(at(23, 4, 59)).as_deref(), Some("2026-12-22"));
    assert_eq!(evening_of(at(23, 5, 0)), None);
}

#[test]
fn each_empty_place_has_its_own_page() {
    let mut window = open(vault(|root| {
        folder(root, "Leer", |_| {});
        new("Mail").login("nora").add(root);
    }));
    window.go_to(Place::Favorites);
    assert_eq!(*window.page(), Page::NoFavorites);
    window.go_to_folder("Leer");
    assert_eq!(
        *window.page(),
        Page::EmptyPlace("Nothing in this folder yet".into())
    );
    window.go_to(Place::Trash);
    assert_eq!(
        *window.page(),
        Page::EmptyPlace("The trash is empty".into())
    );

    let mut window = open(vault(|_| {}));
    assert_eq!(*window.page(), Page::NewVault);
    window.go_to(Place::Favorites);
    assert_eq!(*window.page(), Page::NewVault, "nothing to star yet");
}

/// He says he looked everywhere, so he is there only when he did.
#[test]
fn ferris_stands_under_no_match_only_when_every_vault_was_searched() {
    in_german(|| {
        let no_match = |others: &[&str], parked: bool| {
            let mut window = open(household());
            if parked {
                window.state = AppState::default();
                window
                    .state
                    .open_for_test(PathBuf::from(OTHER_VAULT), household());
                window.state.park_for_test();
                window
                    .state
                    .open_for_test(PathBuf::from(VAULT), household());
                window.refresh();
            }
            for path in others {
                window.state.remember_for_test(path);
            }
            window.search("no such thing");
            let Page::NoMatch(page) = window.page() else {
                panic!("{:?}", window.page());
            };
            page.clone()
        };
        let names = |vaults: &[NamedVault]| -> Vec<String> {
            vaults.iter().map(|vault| vault.name.to_string()).collect()
        };
        let page = no_match(&[VAULT], false);
        assert_eq!(page.ferris, Some(Looked::Everywhere));
        assert!(page.sentence.starts_with("Ferris"));
        assert_eq!(page.query, "no such thing");
        assert_eq!(names(&page.searched), ["Beratung"]);

        let page = no_match(&[LOCKED_VAULT], false);
        assert_eq!(page.ferris, Some(Looked::NotInTheLocked));
        assert!(!page.sentence.contains("Ferris"), "he does not say he has");
        assert_eq!(names(&page.locked), ["Archiv"]);

        let page = no_match(&[], true);
        assert_eq!(page.ferris, None, "an unlocked vault he did not look into");
        assert_eq!(names(&page.not_searched), ["Privat"]);

        let page = no_match(&[LOCKED_VAULT], true);
        assert_eq!(page.ferris, Some(Looked::NotInTheLocked));
        assert_eq!(names(&page.not_searched), ["Privat"]);
        assert_eq!(names(&page.locked), ["Archiv"]);
    });
}

// ------------------------------------------- what a protected field says --

/// Every field of the system is protected. What it is, its role and that it
/// is production come from them all the same, and nothing they hold does.
#[test]
fn protected_fields_say_what_an_entry_is_and_nothing_else() {
    in_german(|| {
        let mut window = open(vault(|root| {
            folder(root, "Werk", |werk| {
                new("Finanzen")
                    .login("N.WEISS")
                    .secret("SAP_HOST", "geheim.example")
                    .secret("SAP_INSTANCE", "00")
                    .secret("SAP_SID", "QXP")
                    .secret("SAP_CLIENT", "815")
                    .secret("SAP_LINE", "Geheimlinie")
                    .add(werk);
                system("QXD 815").add(werk);
                new("Zugang")
                    .login("nora")
                    .secret("REMOTE_CLIENT", "Geheimprogramm")
                    .add(werk);
            });
        }));
        let row = window.row("Werk/Finanzen").clone();
        assert_eq!(row.kind, ListKind::Sap);
        assert_eq!(row.role, Some(SystemRole::Production));
        assert!(row.production);
        assert_eq!(row.sid, None);
        assert_eq!(
            row.accessible_name(&"Beratung".into()),
            "SAP-System Finanzen, Produktivsystem, Werk, N.WEISS, Beratung"
        );

        window.pick("Werk/Finanzen");
        let page = window.entry();
        assert_eq!(page.what.as_deref(), Some("Produktivsystem"));
        assert_eq!(
            labels(page),
            said("In Finanzen anmelden", None, None),
            "the launch reads them too"
        );
        let first = page.first_step.as_ref().expect("a first step");
        assert_eq!(first.name, "Zugang");
        assert!(labels_of_facts(page).is_empty());

        // It may be the production system of the one beside it.
        window.pick("Werk/QXD 815");
        assert_eq!(window.entry().line, None);

        window.pick("Werk/Zugang");
        let page = window.entry();
        assert_eq!(page.kind, ListKind::Remote);
        assert_eq!(page.what.as_deref(), Some("Fernzugang"));
        assert!(labels_of_facts(page).is_empty(), "the program is not said");

        for path in ["Werk/Finanzen", "Werk/QXD 815", "Werk/Zugang"] {
            window.pick(path);
            for text in secrets::texts(&window.vm) {
                for (at, word) in ["geheim", "Geheim", "QXP"].iter().enumerate() {
                    assert!(!text.contains(word), "word {at}, {path}");
                }
            }
        }
    });
}

/// What the page says about an entry besides its password.
fn labels_of_facts(page: &DetailVm) -> Vec<&str> {
    let labels = page.facts.iter().map(|fact| fact.label.as_ref());
    labels.filter(|label| *label != "Stärke").collect()
}

/// A title is a guess, a protected field is not. Where the two differ the
/// window says nothing rather than something wrong.
#[test]
fn a_title_that_a_protected_field_contradicts_is_not_repeated_as_a_fact() {
    in_german(|| {
        let facts = |entry: New| -> Vec<String> {
            let window = page_of(entry);
            let facts = window.entry().facts.iter();
            facts
                .filter(|fact| fact.label == "Mandant")
                .map(|fact| fact.value.to_string())
                .collect()
        };
        let entry = || new("NHP 100").login("N.WEISS");
        assert!(facts(entry().secret("SAP_CLIENT", "200")).is_empty());
        assert_eq!(facts(entry().secret("SAP_CLIENT", "100")), ["100"]);
        assert_eq!(facts(entry().field("SAP_CLIENT", "200")), ["200"]);
        assert_eq!(facts(entry()), ["100"], "the title says it");

        let window = page_of(entry().secret("SAP_SID", "NHD"));
        let page = window.entry();
        assert_eq!(page.sid, None);
        assert_eq!(page.what.as_deref(), Some("Entwicklungssystem"));
        assert!(!page.production);

        let window = page_of(entry().secret("SAP_ROLE", "QAS"));
        assert_eq!(window.entry().what.as_deref(), Some("Qualitätssystem"));

        let vpn = new("Cisco VPN")
            .login("nora")
            .secret("REMOTE_CLIENT", "Forti");
        let mut window = page_of(vpn);
        window.around.typing = true;
        window.refresh();
        assert!(labels_of_facts(window.entry()).is_empty());
        assert_eq!(
            labels(window.entry()),
            said("Passwort kopieren", None, Some("Eintippen …")),
            "nor does a button name another program"
        );
    });
}

// ------------------------------------- what lies loose says nothing --

/// In the vault itself and in the folder that holds the customers everything
/// lies beside everything. A VPN there leads to nothing in particular.
#[test]
fn what_lies_loose_beside_a_vpn_is_not_behind_it() {
    let loose = |group: &mut GroupMut<'_>| {
        new("Mullvad VPN").login("nora").add(group);
        new("Zugang")
            .login("nora")
            .field("REMOTE_CLIENT", "GlobalProtect")
            .add(group);
        new("Raspberry Pi")
            .login("pi")
            .url("ssh://10.0.0.7")
            .add(group);
        system("NHP 100").add(group);
    };
    for customers in [None, Some("Kunden")] {
        let mut window = open(vault(|root| match customers {
            None => loose(root),
            Some(name) => folder(root, name, |group| {
                loose(group);
                folder(group, "Nordhafen AG", |_| {});
            }),
        }));
        let path = |title: &str| match customers {
            None => title.to_string(),
            Some(name) => format!("{name}/{title}"),
        };
        for title in ["Raspberry Pi", "NHP 100"] {
            window.pick(&path(title));
            assert_eq!(window.entry().first_step, None, "{title}, {customers:?}");
        }
        for title in ["Mullvad VPN", "Zugang"] {
            window.pick(&path(title));
            assert_eq!(window.entry().line, None, "{title}, {customers:?}");
        }
    }
}

/// A loose system may be anybody's, so what any customer has may be the one
/// that seems to be missing beside it. And what is in the trash has no line.
#[test]
fn a_loose_system_claims_no_gap_a_customer_may_fill() {
    in_german(|| {
        let mut window = open(vault(|root| {
            folder(root, "Kunden", |customers| {
                system("NHD 100").add(customers);
                system("NHP 100").add(customers);
                folder(customers, "Nordhafen AG", |nordhafen| {
                    system("NHQ 100").add(nordhafen);
                });
            });
        }));
        window.pick("Kunden/NHP 100");
        let line = window.entry().line.clone().expect("a line");
        assert_eq!(
            columns(&line),
            ["Entwicklung: NHD 100", "Produktion: NHP 100*"]
        );
        window.delete("Kunden/NHP 100");
        window.go_to(Place::Trash);
        window.pick("trash/NHP 100");
        assert_eq!(window.entry().line, None);
    });
}

// ------------------------------------- two that look the same --

/// Two people sign in to one system. The line says who is who.
#[test]
fn two_users_of_one_system_are_told_apart_in_its_line() {
    let mut window = open(vault(|root| {
        folder(root, "SAP", |sap| {
            system("NHD 100").add(sap);
            for user in ["N.WEISS", "BASIS"] {
                system("NHP 100").user(user).add(sap);
            }
            system("NHQ 100").user("").add(sap);
            system("NHQ 100").user("DDIC").add(sap);
        });
        folder(root, "Allein", |alone| {
            for user in ["N.WEISS", "BASIS"] {
                system("BWP 200").user(user).add(alone);
            }
        });
    }));
    window.pick("SAP/NHD 100");
    let line = window.entry().line.clone().expect("a line");
    let mut said = columns(&line);
    for column in &mut said {
        let (role, systems) = column.split_once(": ").expect("a role");
        let mut systems: Vec<&str> = systems.split("NHP 100, ").collect();
        systems.sort();
        *column = format!("{role}: {}", systems.join("|"));
    }
    assert_eq!(said[0], "Development: NHD 100*");
    assert!(said[1].contains("NHQ 100, DDIC"));
    assert!(said[2].contains("BASIS") && said[2].contains("N.WEISS"));
    window.pick("Allein/BWP 200");
    assert_eq!(window.entry().line, None, "one system is no line");
}

/// The entries used last stand outside every folder, so each says where it
/// is and whose it is.
#[test]
fn two_entries_used_last_are_told_apart() {
    let mut window = open(vault(|root| {
        folder(root, "Work", |work| {
            for user in ["nora", "nora-admin"] {
                new("GitHub")
                    .login(user)
                    .url("https://git.example")
                    .add(work);
            }
        });
        new("Mail").login("nora").add(root);
    }));
    let keys: Vec<EntryKey> = window.list().rows().map(|row| row.key.clone()).collect();
    for key in keys {
        window.state.use_entry_for_test(key.as_str(), now());
    }
    window.refresh();
    let Page::NothingSelected(page) = window.page() else {
        panic!("{:?}", window.page());
    };
    let mut lines: Vec<&str> = page.offers[0]
        .rows
        .iter()
        .filter_map(|row| row.second_line.as_deref())
        .collect();
    lines.sort();
    assert_eq!(lines, ["Work · nora", "Work · nora-admin", "nora"]);
}

/// Each customer has a vault, and an NHP 100 in it.
#[test]
fn the_question_names_the_vault_where_no_folder_tells_whose_it_is() {
    in_german(|| {
        let question = |in_folder: bool, others: bool| {
            let mut window = open(vault(|root| {
                let entry = system("NHP 100").field("SAP_CLIENT", "100");
                if in_folder {
                    folder(root, "SAP", |sap| {
                        entry.add(sap);
                    });
                } else {
                    entry.add(root);
                }
            }));
            if others {
                window.state.remember_for_test(LOCKED_VAULT);
            }
            window.refresh();
            window.vm.pick_first();
            window.refresh();
            window.vm.press(PressedBy::Click, std::time::Instant::now());
            window.refresh();
            let asked = asked(&window).expect("a question");
            asked
                .strip_prefix("Du meldest dich in einem Produktivsystem an: ")
                .expect("the question")
                .to_string()
        };
        assert_eq!(question(false, false), "Beratung, NHP, Mandant 100.");
        assert_eq!(question(true, false), "SAP, NHP, Mandant 100.");
        assert_eq!(question(true, true), "Beratung, SAP, NHP, Mandant 100.");
    });
}

/// A vault has one name, and it is the same in the sidebar, under a search,
/// on the page, in the question and on the lock screen.
#[test]
fn a_vault_has_the_same_name_wherever_it_is_said() {
    in_german(|| {
        let mut window = open(vault(|root| {
            system("NHP 100").add(root);
        }));
        window.refresh();
        let rows = &window.vm.sidebar().expect("a sidebar").rows;
        let row = rows
            .iter()
            .find(|row| matches!(row.item, SidebarItem::Vault { .. }));
        assert_eq!(row.expect("the vault").name, "Beratung");
        window.vm.pick_first();
        window.refresh();
        assert_eq!(window.entry().vault, "Beratung");

        // Another one of that name is opened somewhere else meanwhile.
        for twin in [
            "/nonexistent/a/Beratung.kdbx",
            "/other/ferrispass-window-tests/beratung.kdbx",
        ] {
            window.state.remember_for_test(twin);
        }
        window.refresh();
        let name = "Beratung in nonexistent/ferrispass-window-tests";
        assert_eq!(window.entry().vault, name);
        window.vm.press(PressedBy::Click, std::time::Instant::now());
        window.refresh();
        let question = asked(&window).expect("a question");
        assert!(question.starts_with(name));
        let vaults = |window: &Window| -> Vec<String> {
            let rows = &window.vm.sidebar().expect("a sidebar").rows;
            rows.iter()
                .filter(|row| matches!(row.item, SidebarItem::Vault { .. }))
                .map(|row| row.name.to_string())
                .collect()
        };
        let mut all = vaults(&window);
        all.sort();
        assert_eq!(
            all,
            [
                "Beratung in a",
                name,
                "beratung in other/ferrispass-window-tests",
            ]
        );
        window.search("nhp");
        let scope = window.list().head.scope.clone().expect("a scope");
        assert_eq!(scope, format!("In {name}"));
        window.search("no such thing");
        let Page::NoMatch(page) = window.page() else {
            panic!("{:?}", window.page());
        };
        assert_eq!(page.searched[0].name, name);
        assert_eq!(page.locked.len(), 2);
    });
}

/// The icon the vault has for a website stands in the row and on the page,
/// as a PNG and as an ICO. One that cannot be read leaves the letter there.
#[test]
fn an_icon_of_the_vault_stands_in_the_row_and_on_the_page() {
    use crate::custom_icon::tests::{plain_ico, png};
    let mut damaged = plain_ico(32);
    damaged.truncate(40);
    for (bytes, shows) in [(png(32, 32), true), (plain_ico(32), true), (damaged, false)] {
        let mut document = vault(|root| {
            new("Garden")
                .login("nora")
                .url("https://garden.example")
                .add(root);
        });
        let id = document.snapshot().live_entries()[0].id.clone();
        let _ = document.set_entry_custom_icon(&id, bytes);
        let mut window = open(document);
        window.pick("Garden");
        let list = window.vm.list().expect("a list");
        let row = list.rows().next().expect("the row");
        let page = window.entry();
        assert_eq!((row.icon.is_some(), page.icon.is_some()), (shows, shows));
        assert!(row.letter.is_some() && page.letter.is_some());
    }
}
