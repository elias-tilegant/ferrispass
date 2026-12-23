//! The list: its order, its groups, its rows and its search.

use gpui::AppContext as _;

use super::*;

#[test]
fn a_folder_lists_the_way_in_then_lines_portals_servers_and_notes() {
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
                "[Portale]",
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

#[test]
fn all_entries_stand_by_folder_and_keep_the_order_inside() {
    in_german(|| {
        let window = open(consultant());
        assert_eq!(
            window.lines(),
            [
                "[Ohne Ordner]",
                "Postfach",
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
            ]
        );
        assert_eq!(window.list().head.name, "Alle Einträge");
        assert_eq!(window.list().head.count, 11);
    });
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
    assert_eq!(window.first_row("Wartungsfenster").second_line, None);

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
    assert!(lines.contains(&"Nordhafen AG · N.WEISS"), "{lines:?}");
    assert!(lines.contains(&"Brenner GmbH · NWEISS"), "{lines:?}");

    let used = window.key("Brenner GmbH/NHP 100");
    window.state.use_entry_for_test(used.as_str(), now());
    window.go_to(Place::RecentlyUsed);
    assert_eq!(
        window.first_row("NHP 100").second_line.as_deref(),
        Some("Brenner GmbH · NWEISS")
    );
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
fn a_search_lists_what_the_old_window_lists_in_the_same_order() {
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
        let old: Vec<String> = window
            .state
            .open_vault()
            .expect("open")
            .entries_in(&Place::AllItems, query)
            .into_iter()
            .map(|entry| entry.id.clone())
            .collect();
        let new: Vec<&str> = window.list().rows().map(|row| row.key.as_str()).collect();
        assert_eq!(new, old, "{query}");
        assert!(
            window
                .list()
                .items
                .iter()
                .all(|item| item.entry().is_some()),
            "a ranking has no groups"
        );
        found += new.len();
    }
    assert!(found > 30, "the comparison has something to compare");
}

/// The same comparison through the old window itself, typing and all.
#[gpui::test]
fn the_old_window_shows_the_same_rows_for_the_same_words(cx: &mut gpui::TestAppContext) {
    let window = open(consultant());
    let Window {
        state,
        mut vm,
        around,
    } = window;
    let state = cx.new(|_| state);
    for query in ["nhp", "nordhafen", "brenner nhp 100", "weiss", ""] {
        state.update(cx, |state, cx| {
            state.set_search_query(query, cx);
            let old: Vec<String> = state
                .vault_browser()
                .expect("open")
                .entries
                .iter()
                .map(|entry| entry.id.clone())
                .collect();
            vm.set_query(query);
            vm.refresh(state, &around);
            let mut new: Vec<String> = vm
                .list()
                .expect("a list")
                .rows()
                .map(|row| row.key.as_str().to_string())
                .collect();
            if query.is_empty() {
                // A place has an order of its own in the new window. The
                // entries are the same.
                let mut old = old.clone();
                old.sort();
                new.sort();
                assert_eq!(new, old);
            } else {
                assert_eq!(new, old, "{query}");
            }
        });
    }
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
                "Web 1",
                "Server 1",
                "Notizen 1"
            ]
        );
        assert_eq!(window.list().head.scope.as_deref(), Some("In Beratung"));

        window.vm.show_kind(Some(ListKind::Sap));
        window.refresh();
        assert_eq!(window.list().head.count, 4);
        assert!(window.list().rows().all(|row| row.kind == ListKind::Sap));
        assert_eq!(kinds(&window)[0], "Alle 8");
        assert_eq!(kinds(&window)[2], "SAP 4*", "the others keep their counts");
    });
}

/// "Nothing found" would be wrong while the search has matches of another
/// kind.
#[test]
fn a_chosen_kind_that_a_search_leaves_behind_hides_nothing() {
    let mut window = open(consultant());
    window.search("n");
    window.vm.show_kind(Some(ListKind::Server));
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
    assert_eq!(words(&window), ["All kinds", "Web", "Passwords", "Notes"]);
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

#[test]
fn a_private_vault_reads_as_well_as_a_consultants() {
    in_german(|| {
        let mut window = open(household());
        assert_eq!(
            window.lines(),
            [
                "[Ohne Ordner]",
                "Buchladen",
                "Mail",
                "[Familie]",
                "Filme",
                "WLAN zu Hause",
                "Alarmanlage",
                "[Finanzen]",
                "Sparkasse",
                "Kreditkarte",
            ]
        );
        assert_eq!(
            window.first_row("WLAN zu Hause").second_line.as_deref(),
            Some("Passwort")
        );
        assert_eq!(
            window.first_row("Filme").second_line.as_deref(),
            Some("filme.example")
        );
        assert_eq!(
            window.first_row("Alarmanlage").second_line,
            None,
            "nothing more is known, and nothing is claimed"
        );
        window.go_to_folder("Familie");
        assert_eq!(
            window.lines(),
            [
                "[Websites]",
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
            ["[Websites]", "Mail", "Musik", "[Passwörter]", "WLAN"]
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
            let mut said = String::new();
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
                said += &secrets::texts(&window.vm).join("\n");
            }
            window.search("no such thing");
            said += &secrets::texts(&window.vm).join("\n");
            for word in [
                "SAP", "Mandant", "Portal", "Kunde", "Customer", "Produkti", "Producti", "Netz",
                "network", "System",
            ] {
                assert!(!said.contains(word), "{word} in\n{said}");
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
        let vault = &window.vm.index.as_ref().expect("an index").vault;
        let name = |path: &str| window.row(path).accessible_name(vault).to_string();
        assert_eq!(
            name("Nordhafen AG/NHP 100"),
            "SAP-System NHP 100, Produktivsystem, Nordhafen AG, Mandant 100, N.WEISS, Beratung"
        );
        assert_eq!(
            name("Postfach"),
            "Web-Zugang Postfach, nora@example.org, Beratung"
        );
        let window = open(vault_with_expired());
        let vault = &window.vm.index.as_ref().expect("an index").vault;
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
    assert_eq!(heights(Density::Comfortable), (34., 46.));
    assert_eq!(heights(Density::Compact), (28., 28.));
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
