//! The list: its order, its groups, its rows and its search.

use super::*;
use crate::app::settings::ListDensity;

#[test]
fn a_folder_lists_the_way_in_then_lines_logins_servers_and_notes() {
    in_german(|| {
        let mut window = open(consultant());
        window.go_to_folder("Nordhafen AG");
        assert_eq!(
            window.lines(),
            [
                "[Weg ins Netz]",
                "Nordhafen VPN",
                "[ERP]",
                "NHD 100",
                "NHQ 100",
                "NHP 100",
                "[SAP-Systeme]",
                "BWP 200",
                "[Logins]",
                "Ticketportal",
                "[Server]",
                "mw-db02",
                "[Notizen]",
                "Wartungsfenster",
            ],
            "NHD 100 names no line and belongs to ERP all the same"
        );
        assert_eq!(window.list().head.name, "Nordhafen AG");
        assert_eq!(window.list().head.count, 8);
    });
}

#[test]
fn system_lines_stand_by_name_and_development_comes_before_production() {
    let mut window = open(vault(|root| {
        folder(root, "Werk", |werk| {
            for (title, line) in [
                ("ZZP 100", "Personal"),
                ("AAP 100", "Vertrieb"),
                ("ZZD 100", "Personal"),
                ("AAS 100", "Vertrieb"),
                ("AAQ 100", "Vertrieb"),
                ("AAD 100", "Vertrieb"),
            ] {
                new(title).line(line).add(werk);
            }
        });
    }));
    window.go_to_folder("Werk");
    assert_eq!(
        window.lines(),
        [
            "[Personal]",
            "ZZD 100",
            "ZZP 100",
            "[Vertrieb]",
            "AAS 100",
            "AAD 100",
            "AAQ 100",
            "AAP 100",
        ]
    );
}

/// The names of the lines are counted as well, and those of the folders in the
/// list of all entries.
#[test]
fn a_line_with_a_number_stands_as_in_finder() {
    let mut window = open(vault(|root| {
        for number in [10, 9] {
            folder(root, &format!("Site {number}"), |site| {
                for (title, line) in [("AAP 100", "Wave 10"), ("ZZP 100", "Wave 9")] {
                    new(title).line(line).add(site);
                }
            });
        }
    }));
    assert_eq!(window.lines()[0], "[Site 9]");
    window.go_to_folder("Site 9");
    let heads = window.lines().into_iter();
    let heads: Vec<_> = heads.filter(|line| line.starts_with('[')).collect();
    assert_eq!(heads, ["[Wave 9]", "[Wave 10]"]);
}

#[test]
fn all_entries_stand_by_folder_and_keep_the_order_inside() {
    in_german(|| {
        let window = open(consultant());
        assert_eq!(
            window.lines(),
            [
                "[Brenner GmbH]",
                "NHQ 100",
                "NHP 100",
                "[Nordhafen AG]",
                "Nordhafen VPN",
                "NHD 100",
                "NHQ 100",
                "NHP 100",
                "BWP 200",
                "Ticketportal",
                "mw-db02",
                "Wartungsfenster",
                "[Ohne Ordner]",
                "Postfach",
            ]
        );
        assert_eq!(window.list().head.name, "Alle Einträge");
        assert_eq!(window.list().head.count, 11);
    });
}

/// Rows without the head of a group begin a little lower, see `ListHead`.
#[test]
fn a_list_says_whether_it_begins_with_a_head() {
    let mut window = open(consultant());
    assert!(window.list().is_grouped());
    window.search("nhp");
    assert!(!window.list().is_grouped() && !window.list().found_nothing());
    window.search("zzq");
    assert!(!window.list().is_grouped() && window.list().found_nothing());
    window.search("");
    window.go_to(Place::Trash);
    let list = window.list();
    assert!(!list.is_grouped() && !list.found_nothing(), "only empty");
}

/// Where nothing above a row names its folder, the row does. Two customers
/// have an NHP 100, and a list with both has to tell them apart.
#[test]
fn a_row_says_its_folder_wherever_no_head_does() {
    let mut window = open(consultant());
    assert_eq!(
        window.row("Nordhafen AG/NHP 100").second_line.as_deref(),
        Some("ERP · N.WEISS")
    );
    assert_eq!(
        window.first_row("Nordhafen VPN").second_line.as_deref(),
        Some("GlobalProtect · nora.weiss")
    );
    assert_eq!(
        window.first_row("Wartungsfenster").second_line,
        None,
        "its glyph says that it is a note"
    );

    window.go_to_folder("Nordhafen AG");
    assert_eq!(
        window.first_row("NHP 100").second_line.as_deref(),
        Some("N.WEISS"),
        "place and head say the folder and the line"
    );

    window.search("nhp 100");
    let lines: Vec<&str> = window
        .list()
        .rows()
        .filter(|row| row.title == "NHP 100")
        .filter_map(|row| row.second_line.as_deref())
        .collect();
    assert_eq!(lines.len(), 2);
    assert!(lines.contains(&"Nordhafen AG · N.WEISS"));
    assert!(lines.contains(&"Brenner GmbH · NWEISS"));

    let used = window.key("Brenner GmbH/NHP 100");
    window.state.use_entry_for_test(used.as_str(), now());
    window.go_to(Place::RecentlyUsed);
    assert_eq!(
        window.first_row("NHP 100").second_line.as_deref(),
        Some("Brenner GmbH · NWEISS")
    );
}

/// A folder is often called what the systems in it are. The line is left out
/// then, also where the head above the row has the word.
#[test]
fn a_row_does_not_say_the_line_after_a_folder_of_that_name() {
    let mut window = open(vault(|root| {
        folder(root, "Nordhafen AG", |customer| {
            folder(customer, "Ewm", |systems| {
                new("NHW 100").login("N.WEISS").line("EWM").add(systems);
                new("NHP 100").login("N.WEISS").line("ERP").add(systems);
            });
        });
        folder(root, "CRM", |systems| {
            new("NHC 100").login("N.WEISS").line("CRM").add(systems);
        });
    }));
    window.go_to(Place::AllItems);
    let says = |title: &str| window.first_row(title).second_line.clone();
    assert_eq!(says("NHW 100").as_deref(), Some("Ewm · N.WEISS"));
    assert_eq!(says("NHP 100").as_deref(), Some("Ewm · ERP · N.WEISS"));
    assert_eq!(says("NHC 100").as_deref(), Some("N.WEISS"));
}

/// A folder can be called after both lines in it. Its name says neither of
/// them alone, so each row has its own. The folder around the customers is not
/// in the row, so it says nothing.
#[test]
fn a_folder_with_a_comma_in_its_name_is_one_folder() {
    let mut window = open(vault(|root| {
        folder(root, "Customers", |customers| {
            folder(customers, "Nordhafen AG", |customer| {
                new("NHC 100")
                    .login("N.WEISS")
                    .line("Customers")
                    .add(customer);
                folder(customer, "ERP, EWM", |systems| {
                    new("NHP 100").login("N.WEISS").line("ERP").add(systems);
                    new("NHW 100").login("N.WEISS").line("EWM").add(systems);
                    new("NHX 100")
                        .login("N.WEISS")
                        .line("erp, ewm")
                        .add(systems);
                });
            });
        });
    }));
    window.go_to(Place::AllItems);
    let says = |title: &str| window.first_row(title).second_line.clone();
    let row = |title: &str| says(title).expect("a second line").to_string();
    assert!(row("NHP 100").ends_with("ERP, EWM · ERP · N.WEISS"));
    assert!(row("NHW 100").ends_with("ERP, EWM · EWM · N.WEISS"));
    assert!(row("NHX 100").ends_with("ERP, EWM · N.WEISS"));
    assert!(row("NHC 100").ends_with("Customers · N.WEISS"));
}

/// Without its user or its client an entry looks like one that has none, so
/// both stay, whatever the folder, the line or the other one is called.
#[test]
fn a_row_never_leaves_out_the_user_or_the_client() {
    let mut window = open(vault(|root| {
        folder(root, "Admin", |own| {
            new("Router").login("admin").add(own);
            folder(own, "root", |servers| {
                new("Server").login("root").add(servers);
            });
        });
        folder(root, "Nordhafen AG", |customer| {
            folder(customer, "SAP client 100", |systems| {
                let system = new("ERP").login("100").line("ERP").field("SAP_SID", "NHP");
                system.field("SAP_CLIENT", "100").add(systems);
            });
            folder(customer, "SAP", |systems| {
                let system = new("Test").login("SAP client 200").field("SAP_SID", "NHQ");
                system.field("SAP_CLIENT", "200").add(systems);
            });
        });
    }));
    window.go_to(Place::AllItems);
    let says = |title: &str| window.first_row(title).second_line.clone();
    assert_eq!(says("Router").as_deref(), Some("admin"));
    assert_eq!(says("Server").as_deref(), Some("root · root"));
    let all = "SAP client 100 · ERP · SAP client 100 · 100";
    assert_eq!(says("ERP").as_deref(), Some(all));
    let all = "SAP · SAP client 200 · SAP client 200";
    assert_eq!(says("Test").as_deref(), Some(all));
}

#[test]
fn a_folder_inside_a_folder_is_a_group_of_its_own() {
    in_german(|| {
        let mut window = open(vault(|root| {
            folder(root, "Reisen", |travel| {
                new("Bahn").login("nora").add(travel);
                folder(travel, "Alt", |old| {
                    new("Fähre").login("nora").add(old);
                    folder(old, "Noch älter", |older| {
                        new("Zeppelin").login("nora").add(older);
                    });
                });
            });
        }));
        window.go_to_folder("Reisen");
        assert_eq!(
            window.lines(),
            ["[Reisen]", "Bahn", "[Alt]", "Fähre", "Zeppelin"]
        );
        assert_eq!(
            window.first_row("Fähre").second_line.as_deref(),
            Some("nora")
        );
        assert_eq!(
            window.first_row("Zeppelin").second_line.as_deref(),
            Some("Noch älter · nora"),
            "the head says Alt, not where in it"
        );
        window.go_to(Place::AllItems);
        assert_eq!(
            window.lines(),
            ["[Reisen]", "Bahn", "Fähre", "Zeppelin"],
            "by the folders of the first level"
        );
        assert_eq!(
            window.first_row("Fähre").second_line.as_deref(),
            Some("Alt · nora")
        );
    });
}

#[test]
fn the_right_slot_has_the_role_and_at_most_one_state() {
    let mut window = open(vault(|root| {
        for (title, days) in [
            ("NHD 100", None),
            ("NHQ 100", Some(-1)),
            ("NHP 100", Some(14)),
            ("NHS 100", Some(15)),
        ] {
            let mut entry = new(title).login("N.WEISS");
            entry.expires = days.map(|days| now() + Duration::days(days));
            entry.add(root);
        }
        new("Mail").login("nora").add(root);
    }));
    window.refresh();
    let slot = |title: &str| {
        let row = window.first_row(title);
        (
            row.role_word().map(|word| word.to_string()),
            row.state_word().map(|word| word.to_string()),
            row.production,
        )
    };
    let said = |role: &str, state: Option<&str>, production| {
        (
            Some(role.to_string()),
            state.map(str::to_string),
            production,
        )
    };
    assert_eq!(slot("NHD 100"), said("Development", None, false));
    assert_eq!(slot("NHQ 100"), said("Quality", Some("expired"), false));
    assert_eq!(slot("NHP 100"), said("Production", Some("expires"), true));
    assert_eq!(slot("NHS 100"), said("Sandbox", None, false), "too far off");
    assert_eq!(slot("Mail"), (None, None, false));
}

/// The role in a protected field makes a production system, and the row
/// says so: it is the word that keeps a hand away.
#[test]
fn a_protected_role_still_marks_production() {
    let window = open(vault(|root| {
        new("NHD 100")
            .login("N.WEISS")
            .secret("SAP_ROLE", "PRD")
            .add(root);
    }));
    let row = window.first_row("NHD 100");
    assert!(row.production);
    assert_eq!(row.role, Some(SystemRole::Production));
}

#[test]
fn a_date_of_expiry_is_counted_in_days_of_the_calendar() {
    let times = |at: DateTime<Local>| crate::keepass::EntryTimes {
        expires_at: Some(at.to_utc()),
        ..Default::default()
    };
    let now = now();
    for (date, said) in [
        (at(23, 10, 29), Some(Expiry::Since(0))),
        (at(23, 10, 31), Some(Expiry::In(0))),
        (at(24, 0, 1), Some(Expiry::In(1))),
        (at(22, 23, 59), Some(Expiry::Since(1))),
        (at(20, 12, 0), Some(Expiry::Since(3))),
        (at(31, 12, 0), Some(Expiry::In(8))),
        (now + Duration::days(14), Some(Expiry::In(14))),
        (now + Duration::days(15), None),
    ] {
        assert_eq!(expiry(&times(date), &now), said, "{date}");
    }
    assert_eq!(expiry(&Default::default(), &now), None);
}

#[test]
fn a_search_lists_what_was_found_in_the_order_of_the_ranking() {
    let mut window = open(consultant());
    let used = window.key("Brenner GmbH/NHP 100");
    window.state.use_entry_for_test(used.as_str(), now());
    let mut found = 0;
    for query in [
        "nhp",
        "nhp 100",
        "brenner nhp",
        "nordhafen",
        "weiss",
        "erp",
        "vpn",
        "ticketprotal",
        "example",
        "100",
        "nothing like it",
    ] {
        window.search(query);
        let ranked: Vec<String> = window
            .state
            .open_vault()
            .expect("open")
            .entries_in(&Place::AllItems, query)
            .into_iter()
            .map(|entry| entry.id.clone())
            .collect();
        let listed: Vec<&str> = window.list().rows().map(|row| row.key.as_str()).collect();
        assert_eq!(listed, ranked, "{query}");
        assert!(
            window
                .list()
                .items
                .iter()
                .all(|item| item.entry().is_some()),
            "a ranking has no groups"
        );
        found += listed.len();
    }
    assert!(found > 30, "the comparison has something to compare");
}

#[test]
fn a_search_shows_the_kinds_it_found_with_their_counts() {
    in_german(|| {
        let mut window = open(consultant());
        window.search("nordhafen");
        let kinds = |window: &Window| -> Vec<String> {
            window
                .list()
                .head
                .kinds
                .iter()
                .map(|kind| {
                    let chosen = if kind.chosen { "*" } else { "" };
                    format!("{} {}{chosen}", kind.word, kind.count)
                })
                .collect()
        };
        assert_eq!(
            kinds(&window),
            [
                "Alle 8*",
                "Fernzugang 1",
                "SAP 4",
                "Logins 1",
                "Server 1",
                "Notizen 1"
            ]
        );
        assert_eq!(window.list().head.scope.as_deref(), Some("In Beratung"));

        window.vm.narrow(Some(Narrow::Kind(ListKind::Sap)));
        window.refresh();
        assert_eq!(window.list().head.count, 4);
        assert!(window.list().rows().all(|row| row.kind == ListKind::Sap));
        assert_eq!(kinds(&window)[0], "Alle 8");
        assert_eq!(kinds(&window)[2], "SAP 4*", "the others keep their counts");
    });
}

/// A search goes through the whole vault, wherever it starts, and says so.
/// What is in the trash is in no search.
#[test]
fn a_search_from_any_place_goes_through_the_whole_vault() {
    let mut window = open(consultant());
    window.delete("Brenner GmbH/NHQ 100");
    window.search("nh");
    let found = |window: &Window| -> Vec<EntryKey> {
        let rows = window.list().rows();
        rows.map(|row| row.key.clone()).collect()
    };
    let everywhere = found(&window);
    let same = window.titles().into_iter().filter(|it| *it == "NHQ 100");
    assert_eq!(same.count(), 1, "the other one is in the trash");
    let folder = window.folder("Brenner GmbH");
    let tag = Place::Tag(FAVORITE_TAG.into());
    for place in [
        folder,
        tag,
        Place::Favorites,
        Place::RecentlyUsed,
        Place::Trash,
    ] {
        window.go_to(place.clone());
        window.search("nh");
        assert_eq!(found(&window), everywhere, "{place:?}");
        assert_eq!(
            window.list().head.scope.as_deref(),
            Some("In Beratung"),
            "{place:?}"
        );
    }
}

/// "Nothing found" would be wrong while the search has matches of another
/// kind.
#[test]
fn a_chosen_kind_that_a_search_leaves_behind_hides_nothing() {
    let mut window = open(consultant());
    window.search("n");
    window.vm.narrow(Some(Narrow::Kind(ListKind::Server)));
    window.search("nhp");
    assert_eq!(window.titles(), ["NHP 100", "NHP 100"]);
    assert!(window.list().head.kinds[0].chosen, "all kinds");
    window.search("nordhafen");
    assert_eq!(window.titles(), ["mw-db02"], "the choice is back");
}

#[test]
fn a_place_offers_kinds_only_when_it_has_more_than_one() {
    let mut window = open(household());
    let words = |window: &Window| -> Vec<String> {
        let kinds = &window.list().head.kinds;
        kinds.iter().map(|kind| kind.word.to_string()).collect()
    };
    assert_eq!(
        words(&window),
        ["All kinds", "Logins", "Passwords", "Notes"]
    );
    window.go_to(Place::Favorites);
    assert!(window.list().head.kinds.is_empty());
    assert_eq!(window.list().head.scope, None);
}

#[test]
fn the_places_beside_the_folders_list_what_they_say() {
    let mut window = open(consultant());
    window.go_to(Place::Favorites);
    assert_eq!(window.titles(), ["NHP 100"]);

    window.go_to(Place::RecentlyUsed);
    assert_eq!(window.list().head.count, 0);
    for (path, minute) in [
        ("Nordhafen AG/Ticketportal", 1),
        ("Postfach", 3),
        ("Brenner GmbH/NHP 100", 2),
    ] {
        let key = window.key(path);
        window
            .state
            .use_entry_for_test(key.as_str(), at(23, 9, minute));
    }
    window.go_to(Place::AllItems);
    window.go_to(Place::RecentlyUsed);
    assert_eq!(
        window.lines(),
        ["Postfach", "NHP 100", "Ticketportal"],
        "newest first and without groups"
    );

    window.delete("Postfach");
    window.go_to(Place::Trash);
    assert_eq!(window.titles(), ["Postfach"]);
    assert_eq!(window.list().head.name, "Trash");
}

/// The list of the entries used last comes up when the first one is used,
/// and does not move the row somebody copies from.
#[test]
fn recently_used_stays_put_while_an_entry_is_selected() {
    let mut window = open(consultant());
    window.go_to(Place::RecentlyUsed);
    assert!(matches!(window.page(), Page::EmptyPlace(_)));
    let use_now = |window: &mut Window, path: &str, minute| {
        let key = window.key(path);
        window
            .state
            .use_entry_for_test(key.as_str(), at(23, 9, minute));
        window.refresh();
    };
    use_now(&mut window, "Postfach", 1);
    use_now(&mut window, "Brenner GmbH/NHP 100", 2);
    assert_eq!(window.titles(), ["NHP 100", "Postfach"]);

    window.pick("Postfach");
    use_now(&mut window, "Postfach", 3);
    assert_eq!(window.titles(), ["NHP 100", "Postfach"], "still in its row");
    window.go_to(Place::AllItems);
    window.go_to(Place::RecentlyUsed);
    assert_eq!(window.titles(), ["Postfach", "NHP 100"]);
}

/// The name of a network stands under its title. A protected one is as hidden
/// there as on its page.
#[test]
fn a_network_says_its_name_unless_that_is_protected() {
    let window = open(vault(|root| {
        let network = |title: &str| new(title).password("pw");
        network("Zuhause").field("SSID", "Gartenweg-7").add(root);
        network("Garten").secret("SSID", "Laube-3").add(root);
    }));
    for (title, line) in [("Zuhause", Some("Gartenweg-7")), ("Garten", None)] {
        let row = window.first_row(title);
        assert_eq!(row.kind, ListKind::Wifi, "{title}");
        assert_eq!(row.second_line.as_deref(), line, "{title}");
    }
}

#[test]
fn a_private_vault_reads_as_well_as_a_consultants() {
    in_german(|| {
        let mut window = open(household());
        assert_eq!(
            window.lines(),
            [
                "[Familie]",
                "Filme",
                "WLAN zu Hause",
                "Alarmanlage",
                "[Finanzen]",
                "Sparkasse",
                "Kreditkarte",
                "[Ohne Ordner]",
                "Buchladen",
                "Mail",
            ]
        );
        assert_eq!(
            window.first_row("WLAN zu Hause").second_line,
            None,
            "a line that says the kind says nothing"
        );
        assert_eq!(
            window.first_row("Filme").second_line.as_deref(),
            Some("filme.example")
        );
        assert_eq!(window.first_row("Alarmanlage").second_line, None);
        window.go_to_folder("Familie");
        assert_eq!(
            window.lines(),
            [
                "[Logins]",
                "Filme",
                "[Passwörter]",
                "WLAN zu Hause",
                "[Notizen]",
                "Alarmanlage",
            ]
        );
    });
}

#[test]
fn a_vault_without_folders_stands_by_kind() {
    in_german(|| {
        let window = open(vault(|root| {
            new("WLAN").password("pw").add(root);
            new("Mail").login("nora").url("mail.example").add(root);
            new("Musik")
                .login("nora")
                .url("https://musik.example")
                .add(root);
        }));
        assert_eq!(
            window.lines(),
            ["[Logins]", "Mail", "Musik", "[Passwörter]", "WLAN"]
        );
        let window = open(vault(|root| {
            new("Mail").login("nora").url("mail.example").add(root);
        }));
        assert_eq!(window.lines(), ["Mail"], "one kind alone needs no head");
    });
}

/// Nothing about SAP shows in a vault without it, in either language.
#[test]
fn a_private_vault_says_no_word_about_sap() {
    for language in [Language::English, Language::German] {
        shown_in::with(language, || {
            let mut window = open(household());
            let mut said = Vec::new();
            let paths = [
                "Mail",
                "Familie/WLAN zu Hause",
                "Familie/Filme",
                "Familie/Alarmanlage",
                "Finanzen/Sparkasse",
                "Finanzen/Kreditkarte",
            ];
            for path in paths {
                window.pick(path);
                said.push((path, secrets::texts(&window.vm).join("\n")));
            }
            window.search("no such thing");
            said.push(("a search", secrets::texts(&window.vm).join("\n")));
            for word in [
                "SAP", "Mandant", "Portal", "Kunde", "Customer", "Produkti", "Producti", "Netz",
                "network", "System",
            ] {
                for (at, said) in &said {
                    assert!(!said.contains(word), "{word}, {at}");
                }
            }
        });
    }
}

#[test]
fn customers_are_groups_of_their_own_only_under_a_folder_called_that() {
    let customers = |name: &'static str| {
        vault(move |root| {
            folder(root, name, |customers| {
                new("Preisliste").notes("2027").add(customers);
                folder(customers, "Nordhafen AG", |nordhafen| {
                    new("NHP 100").login("N.WEISS").add(nordhafen);
                });
                folder(customers, "Brenner GmbH", |brenner| {
                    new("NHP 100").login("NWEISS").add(brenner);
                });
            });
            folder(root, "Familie", |family| {
                new("WLAN").password("pw").add(family);
            });
        })
    };
    let window = open(customers("Kunden"));
    assert_eq!(
        window.lines(),
        [
            "[Kunden]",
            "Preisliste",
            "[Brenner GmbH]",
            "NHP 100",
            "[Nordhafen AG]",
            "NHP 100",
            "[Familie]",
            "WLAN",
        ],
        "customers in front, as in the sidebar"
    );
    let window = open(customers("Projekte"));
    assert_eq!(
        window.lines(),
        [
            "[Familie]",
            "WLAN",
            "[Projekte]",
            "Preisliste",
            "NHP 100",
            "NHP 100",
        ],
        "SAP systems in it make no customer of a folder"
    );
    assert_eq!(
        window.row("Nordhafen AG/NHP 100").second_line.as_deref(),
        Some("Nordhafen AG · N.WEISS"),
        "and the row says which one it is"
    );
}

#[test]
fn voiceover_reads_a_row_in_full_and_in_order() {
    in_german(|| {
        let window = open(consultant());
        let vault = &window.vm.sidebar().expect("a sidebar").vault;
        let name = |path: &str| window.row(path).accessible_name(vault).to_string();
        assert_eq!(
            name("Nordhafen AG/NHP 100"),
            "SAP-System NHP 100, Produktivsystem, Nordhafen AG, Mandant 100, N.WEISS, Beratung"
        );
        assert_eq!(
            name("Postfach"),
            "Login Postfach, nora@example.org, Beratung"
        );
        let window = open(vault_with_expired());
        let vault = &window.vm.sidebar().expect("a sidebar").vault;
        assert_eq!(
            window.first_row("WLAN").accessible_name(vault),
            "Passwort WLAN, Beratung, abgelaufen"
        );
    });
}

fn vault_with_expired() -> VaultDocument {
    vault(|root| {
        new("WLAN").password("pw").expires(at(20, 8, 0)).add(root);
    })
}

#[test]
fn heads_and_rows_have_the_heights_of_the_design() {
    let window = open(consultant());
    let heights = |density| -> (f32, f32) {
        let items = &window.list().items;
        (items[0].height(density), items[1].height(density))
    };
    assert!(matches!(window.list().items[0], ListItem::Head(_)));
    assert_eq!(heights(ListDensity::TwoLines), (34., 46.));
    assert_eq!(heights(ListDensity::Compact), (28., 28.));
}

#[test]
fn a_title_is_cleaned_and_kept_whole() {
    let long = "Zugang zur Wartungsoberfläche der Förderanlage in Halle 7, zweiter Aufgang links";
    let window = open(vault(|root| {
        new(&format!("{long}\u{202E}\u{0007}"))
            .login("nora\u{2066}")
            .add(root);
    }));
    let row = window.list().rows().next().expect("a row");
    assert!(long.chars().count() > 60);
    assert_eq!(row.title, long);
    assert_eq!(row.second_line.as_deref(), Some("nora"));
}

// ------------------------------------- two that look the same --

/// Each customer has a folder "SAP" with an NHP 100 in it. The place says
/// whose it is, since nothing else in the list does.
#[test]
fn the_head_of_a_folder_says_whose_it_is() {
    for (above, prefix) in [("Kunden", ""), ("Projekte", "Projekte, ")] {
        let mut window = open(vault(|root| {
            folder(root, above, |group| {
                for customer in ["Nordhafen AG", "Brenner GmbH"] {
                    folder(group, customer, |group| {
                        folder(group, &format!("SAP {customer}"), |group| {
                            new("NHP 100").login("N.WEISS").add(group);
                        });
                    });
                }
            });
        }));
        for customer in ["Nordhafen AG", "Brenner GmbH"] {
            window.go_to_folder(&format!("SAP {customer}"));
            let name = window.list().head.name.clone();
            assert_eq!(name, format!("{prefix}{customer}, SAP {customer}"));
        }
        window.go_to_folder(above);
        assert_eq!(window.list().head.name, above);
    }
}

/// The client stands in the row wherever the title does not say it.
#[test]
fn systems_that_differ_only_by_client_are_told_apart() {
    in_german(|| {
        let mut window = open(vault(|root| {
            folder(root, "Werk", |werk| {
                for client in ["000", "100", "2"] {
                    new("SAP ERP PRD")
                        .login("E.WEISS")
                        .field("SAP_SID", "NHP")
                        .field("SAP_CLIENT", client)
                        .line("ERP")
                        .add(werk);
                }
                new("NHQ 100 (1000)")
                    .login("E.WEISS")
                    .field("SAP_CLIENT", "100")
                    .add(werk);
                new("NHD 100")
                    .login("E.WEISS")
                    .field("SAP_CLIENT", "200")
                    .add(werk);
                new("Lager 1000")
                    .login("E.WEISS")
                    .field("SAP_SID", "LGP")
                    .field("SAP_CLIENT", "100")
                    .add(werk);
            });
        }));
        let lines = |window: &Window| -> Vec<String> {
            let rows = window.list().rows();
            rows.map(|row| {
                let line = row.second_line.as_deref().unwrap_or_default();
                format!("{}: {line}", row.title)
            })
            .collect()
        };
        window.go_to_folder("Werk");
        let mut said = lines(&window);
        said.sort();
        assert_eq!(
            said,
            [
                "Lager 1000: Mandant 100 · E.WEISS",
                "NHD 100: Mandant 200 · E.WEISS",
                "NHQ 100 (1000): E.WEISS",
                "SAP ERP PRD: Mandant 000 · E.WEISS",
                "SAP ERP PRD: Mandant 002 · E.WEISS",
                "SAP ERP PRD: Mandant 100 · E.WEISS",
            ]
        );
        window.search("prd");
        let mut said = lines(&window);
        said.sort();
        assert_eq!(said[0], "SAP ERP PRD: Werk · Mandant 000 · E.WEISS");
        assert_eq!(said.len(), 3);
    });
}

/// A folder without a readable name has a row, a head and entries, so it
/// needs a word.
#[test]
fn a_folder_without_a_readable_name_is_called_something() {
    in_german(|| {
        let mut window = open(vault(|root| {
            new("Mail").login("nora").add(root);
            folder(root, "\u{202E}\u{200B}", |group| {
                new("Bahn").login("nora").add(group);
            });
        }));
        assert_eq!(
            window.lines(),
            ["[Ordner ohne Namen]", "Bahn", "[Ohne Ordner]", "Mail"]
        );
        let sidebar = window.vm.sidebar().expect("a sidebar");
        let row = sidebar.rows.iter().find(|row| row.folder().is_some());
        assert_eq!(row.expect("a folder").name, "Ordner ohne Namen");
        window.vm.go_to(Place::Group(
            window.vm.index.as_ref().expect("an index").folders[1]
                .id
                .to_string(),
        ));
        window.refresh();
        assert_eq!(window.list().head.name, "Ordner ohne Namen");
    });
}

/// Two lines and a kind can have the same word and are still different
/// groups.
#[test]
fn a_line_that_is_called_like_a_kind_has_a_head_of_its_own() {
    in_german(|| {
        let mut window = open(vault(|root| {
            folder(root, "Werk", |werk| {
                new("Werk VPN").login("nora").add(werk);
                new("NHP 100").line("Weg ins Netz").add(werk);
                new("Tickets").url("https://tickets.example").add(werk);
            });
            folder(root, "Lager", |lager| {
                new("LGP 100").line("SAP-Systeme").add(lager);
                new("BWP 200").add(lager);
            });
        }));
        window.go_to_folder("Werk");
        assert_eq!(
            window.lines(),
            [
                "[Weg ins Netz]",
                "Werk VPN",
                "[Weg ins Netz]",
                "NHP 100",
                "[Logins]",
                "Tickets",
            ]
        );
        window.go_to_folder("Lager");
        assert_eq!(
            window.lines(),
            ["[SAP-Systeme]", "LGP 100", "[SAP-Systeme]", "BWP 200"]
        );
    });
}

// ---------------------------------------------- words of a kind --

/// A website is a login, whatever lies beside it, and people who meet on
/// video use one as well: only a VPN is a way into a network.
#[test]
fn a_website_is_a_login_beside_a_vpn_and_for_a_video_call() {
    in_german(|| {
        let shop = || new("Buchladen").login("nora").url("https://buch.example");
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
        let window = open(vault(|root| {
            shop().add(root);
            webex().add(root);
            share().add(root);
            new("Mullvad VPN").login("nora").add(root);
        }));
        assert_eq!(
            window.lines(),
            [
                "[Weg ins Netz]",
                "Mullvad VPN",
                "[Logins]",
                "Buchladen",
                "Cisco Webex",
                "Citrix ShareFile",
            ]
        );
        for title in ["Cisco Webex", "Citrix ShareFile"] {
            assert_eq!(window.row(title).kind, ListKind::Web, "{title}");
        }

        // What is a way into a network stays one, whatever its address.
        for (why, entry) in [
            ("its field", webex().field("REMOTE_CLIENT", "Cisco")),
            (
                "a program of Cisco",
                new("Cisco AnyConnect").url("https://gw.nordhafen.example"),
            ),
            (
                "its address",
                new("Cisco").url("https://vpn.nordhafen.example"),
            ),
            (
                "a program for nothing else",
                new("GlobalProtect").url("https://gw.nordhafen.example"),
            ),
            ("no address", new("Citrix").login("nora")),
        ] {
            let title = entry.title.clone();
            let window = open(vault(|root| {
                entry.add(root);
            }));
            assert_eq!(window.row(&title).kind, ListKind::Remote, "{why}");
        }
    });
}

// --------------------------------- a chosen kind and empty places --

/// A place with entries never looks empty because of the kind that was
/// chosen: once it has none of that kind, it shows all of them.
#[test]
fn a_chosen_kind_never_makes_a_place_or_a_search_look_empty() {
    // Another search, and a sync that takes the last match of the kind.
    let mut window = open(vault(|root| {
        new("NH Portal").url("https://nh.example").add(root);
        new("NHP 100").login("N.WEISS").add(root);
    }));
    window.search("nh");
    window.vm.narrow(Some(Narrow::Kind(ListKind::Web)));
    window.refresh();
    assert_eq!(window.titles(), ["NH Portal"]);
    window.search("nhp");
    assert_eq!(window.titles(), ["NHP 100"]);
    assert!(window.page().entry().is_some());
    window.search("nh");
    window.delete("NH Portal");
    assert_eq!(window.titles(), ["NHP 100"]);
    assert_eq!(window.entry().title, "NHP 100", "the first match");
    assert!(
        !window.vm.is_picked(),
        "the hand meant the one that is gone"
    );

    // The last one of the kind leaves the place.
    let filled = || {
        open(vault(|root| {
            folder(root, "Werk", |werk| {
                for title in ["NHP 100", "NHQ 100"] {
                    new(title).login("N.WEISS").code().starred().add(werk);
                }
                new("Portal")
                    .url("https://portal.example")
                    .code()
                    .starred()
                    .add(werk);
            });
        }))
    };
    for place in ["all", "favorites", "recent", "codes", "folder", "trash"] {
        let mut window = filled();
        let keys = ["Werk/NHP 100", "Werk/NHQ 100", "Werk/Portal"].map(|path| window.key(path));
        for key in &keys {
            window.state.use_entry_for_test(key.as_str(), now());
            if place == "trash" {
                window
                    .change(|document| document.delete_entry(key.as_str()))
                    .expect("deleted");
            }
        }
        let folder = window.folder("Werk");
        window.go_to(match place {
            "favorites" => Place::Favorites,
            "recent" => Place::RecentlyUsed,
            "codes" => Place::TotpEnabled,
            "folder" => folder,
            "trash" => Place::Trash,
            _ => Place::AllItems,
        });
        window.vm.narrow(Some(Narrow::Kind(ListKind::Web)));
        window.refresh();
        assert_eq!(window.titles(), ["Portal"], "{place}");
        window
            .change(|document| match place {
                "trash" => document.delete_entry_permanent(keys[2].as_str()),
                _ => document.delete_entry(keys[2].as_str()),
            })
            .expect("deleted");
        window.refresh();
        assert_eq!(window.list().head.count, 2, "{place}");
        assert!(
            matches!(window.page(), Page::NothingSelected(_)),
            "{place}: {:?}",
            window.page()
        );
        let all: Vec<&KindCount> = window.list().head.kinds.iter().collect();
        assert!(
            all.is_empty() || all[0].chosen && all[0].to.is_none(),
            "{place}: the head says that all kinds are shown"
        );
        window.vm.narrow(Some(Narrow::Kind(ListKind::Note)));
        window.refresh();
        assert_eq!(window.list().head.count, 2, "{place}: a kind it never had");
    }
}

// ------------------------------------------------ recently used --

/// Somebody who clicks the place again wants to see what was used since.
#[test]
fn recently_used_is_new_when_it_is_opened_again() {
    let mut window = open(consultant());
    let use_at = |window: &mut Window, path: &str, minute| {
        let key = window.key(path);
        window
            .state
            .use_entry_for_test(key.as_str(), at(23, 9, minute));
        window.refresh();
    };
    use_at(&mut window, "Nordhafen AG/NHD 100", 1);
    window.go_to(Place::RecentlyUsed);
    window.pick("Nordhafen AG/NHD 100");
    let other = window.key("Nordhafen AG/NHQ 100");
    window.vm.pick(&other);
    window.refresh();
    use_at(&mut window, "Nordhafen AG/NHQ 100", 2);
    assert_eq!(window.titles(), ["NHD 100"], "no row moves by itself");
    window.go_to(Place::RecentlyUsed);
    assert_eq!(window.titles(), ["NHQ 100", "NHD 100"]);
    assert_eq!(window.vm.selected(), Some(&other));
}

/// The clock on the wall can be set back, and two uses can have one time.
#[test]
fn an_entry_used_at_an_earlier_time_on_the_clock_is_listed_too() {
    let mut window = open(consultant());
    window.go_to(Place::RecentlyUsed);
    for (path, minute, count) in [
        ("Postfach", 30, 1),
        ("Nordhafen AG/NHD 100", 30, 2),
        ("Nordhafen AG/NHQ 100", 10, 3),
    ] {
        let key = window.key(path);
        window
            .state
            .use_entry_for_test(key.as_str(), at(23, 9, minute));
        window.refresh();
        assert_eq!(window.list().head.count, count, "{path}");
    }
}

/// Which choices there are beside the kinds, with their counts.
fn more(window: &Window) -> Vec<String> {
    let more = window.list().head.more.iter();
    more.map(|choice| {
        let chosen = if choice.chosen { "*" } else { "" };
        format!("{} {}{chosen}", choice.word, choice.count)
    })
    .collect()
}

/// Codes and tags are a choice only where some entries have them and others
/// have not. The tag that makes the star is none.
#[test]
fn codes_and_tags_are_a_choice_where_they_tell_entries_apart() {
    let mut window = open(vault(|root| {
        let bank = |title: &str| new(title).login("nora").url("https://bank.example");
        bank("Account").code().tagged("bank").starred().add(root);
        bank("Card")
            .code()
            .tagged("bank")
            .tagged("Abroad")
            .add(root);
        bank("Letter").add(root);
        folder(root, "With both", |both| {
            bank("Loan").code().tagged("bank").add(both);
            bank("Savings").code().tagged("bank").add(both);
        });
    }));
    window.go_to(Place::AllItems);
    assert_eq!(
        more(&window),
        ["With one-time code 4", "#Abroad 1", "#bank 4"]
    );
    assert_eq!(window.list().head.kinds[0].word, "All");
    assert_eq!(window.list().head.kinds.len(), 1, "they are of one kind");
    window.vm.narrow(Some(Narrow::Tag("Abroad".into())));
    window.refresh();
    assert_eq!(window.titles(), ["Card"]);
    assert_eq!(more(&window)[1], "#Abroad 1*");
    window.vm.narrow(Some(Narrow::WithCode));
    window.refresh();
    assert_eq!(window.list().head.count, 4);
    window.vm.narrow(None);
    window.refresh();
    assert_eq!(window.list().head.count, 5);

    let both = window.folder("With both");
    window.go_to(both);
    assert!(more(&window).is_empty(), "all of them have both");
    assert!(window.list().head.kinds.is_empty());
}

/// Somebody with neither sees what was there before.
#[test]
fn without_codes_and_tags_there_is_no_other_choice() {
    let window = open(vault(|root| {
        new("Mail")
            .login("nora")
            .url("https://mail.example")
            .add(root);
        new("Wi-Fi").password("x").add(root);
    }));
    assert!(more(&window).is_empty());
    assert_eq!(window.list().head.kinds[0].word, "All kinds");
}

/// A search finds them as well, and a choice it leaves behind hides nothing.
#[test]
fn a_search_can_be_narrowed_to_the_entries_with_a_code() {
    let mut window = open(consultant());
    window.search("nordhafen");
    assert_eq!(more(&window), ["With one-time code 1"]);
    window.vm.narrow(Some(Narrow::WithCode));
    window.refresh();
    assert_eq!(window.titles(), ["Ticketportal"]);
    window.search("nhp");
    assert_eq!(window.titles().len(), 2, "all of them");
}

/// A tag is a word somebody wrote, and no log has it.
#[test]
fn a_log_has_no_tag() {
    let mut window = open(vault(|root| {
        new("A").login("nora").tagged("geheimwort").add(root);
        new("B").login("nora").add(root);
    }));
    window.vm.narrow(Some(Narrow::Tag("geheimwort".into())));
    window.refresh();
    assert_eq!(window.titles(), ["A"]);
    let printed = format!("{:?} {:?}", window.vm, window.list());
    assert!(!printed.contains("geheimwort"));
}

/// How the head marks what the list is narrowed to.
fn chosen(window: &Window) -> Vec<String> {
    let head = &window.list().head;
    let choices = head.kinds.iter().chain(&head.more);
    choices
        .filter(|choice| choice.chosen)
        .map(|choice| choice.word.to_string())
        .collect()
}

/// Whoever narrowed the list sees to what, and can show everything again, also
/// once every entry that is left has it. In the trash the deleted folders are
/// what comes back then.
#[test]
fn what_the_list_is_narrowed_to_always_has_its_sign() {
    for narrow in [Narrow::Tag("bank".into()), Narrow::Kind(ListKind::Web)] {
        let mut window = open(vault(|root| {
            new("Account")
                .url("https://bank.example")
                .tagged("bank")
                .add(root);
            new("Wi-Fi").password("x").add(root);
            folder(root, "Old", |_| {});
        }));
        window.vm.narrow(Some(narrow.clone()));
        window.refresh();
        let sign = chosen(&window);
        assert_eq!(sign.len(), 1);
        let network = window.delete("Wi-Fi");
        assert_eq!(window.titles(), ["Account"]);
        assert_eq!(chosen(&window), sign, "{narrow:?} outside a search");
        assert!(window.list().head.kinds[0].to.is_none(), "and the way back");

        let Place::Group(old) = window.folder("Old") else {
            panic!("no folder")
        };
        window
            .change(|document| document.delete_group(&old))
            .expect("deleted");
        window.delete("Account");
        window.go_to(Place::Trash);
        window.vm.narrow(Some(narrow.clone()));
        window.refresh();
        window
            .change(|document| document.delete_entry_permanent(network.as_str()))
            .expect("deleted");
        window.refresh();
        assert_eq!(window.lines(), ["Account"]);
        assert_eq!(chosen(&window), sign, "{narrow:?} in the trash");
        window.vm.narrow(None);
        window.refresh();
        assert_eq!(window.list().head.count, 2, "the folder is there again");
    }
}

/// Outside a search a choice that nothing in the place has any more is over.
/// Without a sign it would hide the next entry that comes.
#[test]
fn a_choice_that_nothing_has_any_more_is_over() {
    let mut window = open(vault(|root| {
        new("Account").tagged("bank").login("nora").add(root);
        new("Wi-Fi").password("x").add(root);
    }));
    window.vm.narrow(Some(Narrow::Tag("bank".into())));
    window.refresh();
    let account = window.delete("Account");
    assert_eq!(window.titles(), ["Wi-Fi"]);
    assert_eq!(window.vm.filter(), None);
    window
        .change(|document| document.restore_entry(account.as_str()))
        .expect("restored");
    window.refresh();
    assert_eq!(window.list().head.count, 2, "it hides nothing");
}

/// "All kinds" says how much it shows, in the trash with the folders.
#[test]
fn the_choice_of_everything_counts_the_deleted_folders() {
    let mut window = open(vault(|root| {
        new("Portal").url("https://portal.example").add(root);
        new("Wi-Fi").password("x").add(root);
        folder(root, "Old", |_| {});
    }));
    let Place::Group(old) = window.folder("Old") else {
        panic!("no folder")
    };
    window
        .change(|document| document.delete_group(&old))
        .expect("deleted");
    window.delete("Portal");
    window.delete("Wi-Fi");
    window.go_to(Place::Trash);
    let head = &window.list().head;
    assert_eq!((head.count, head.kinds[0].count), (3, 3));
}

/// Other programs write the tag that makes the star in their own way. It is a
/// star here, and no tag to choose.
#[test]
fn the_tag_of_the_star_is_no_choice_however_it_is_written() {
    for tag in ["Favorite", "favorite", "FAVORITE", " Favorite "] {
        let window = open(vault(|root| {
            new("Mail").login("nora").tagged(tag).add(root);
            new("Shop").login("nora").add(root);
        }));
        assert!(more(&window).is_empty(), "{tag:?}: {:?}", more(&window));
    }
}
