//! That nothing is built twice, and how long building takes.

use super::*;

/// `count` entries in folders of 50, a third of them SAP systems in lines
/// of three, the rest websites, servers, passwords, notes and a VPN each.
fn large(count: usize) -> VaultDocument {
    vault(|root| {
        for number in 0..count.div_ceil(50) {
            folder(root, &format!("Ordner {number:03}"), |folder| {
                new("Zugang VPN")
                    .login("nora")
                    .field("REMOTE_CLIENT", "GlobalProtect")
                    .add(folder);
                for entry in 1..50.min(count - number * 50) {
                    let title = format!("Eintrag {number} {entry}");
                    match entry % 9 {
                        0..=2 => {
                            let role = ["D", "Q", "P"][entry % 3];
                            let line = (b'A' + (entry / 9) as u8) as char;
                            new(&format!("N{line}{role} 100"))
                                .login("N.WEISS")
                                .server("host.example")
                                .field("SAP_CLIENT", "100")
                        }
                        3 => new(&title).login("root").url("ssh://host.example"),
                        4 => new(&title).password("pw"),
                        5 => new(&title).notes("Ein paar Zeilen Text."),
                        _ => new(&title)
                            .login("nora@example.org")
                            .url("https://portal.example/start"),
                    }
                    .add(folder);
                }
            });
        }
    })
}

/// What was built since `before`: index, sidebar, list, page.
fn since(window: &Window, before: Builds) -> [usize; 4] {
    let Builds {
        index,
        sidebar,
        list,
        page,
    } = window.vm.builds();
    [
        index - before.index,
        sidebar - before.sidebar,
        list - before.list,
        page - before.page,
    ]
}

#[test]
fn a_call_without_a_change_builds_nothing_with_5000_entries() {
    let mut window = open(large(5_000));
    assert_eq!(window.list().head.count, 5_000);
    let once = window.vm.builds();
    assert_eq!(since(&window, Builds::default()), [1, 1, 1, 1]);
    let (rows, places) = (
        Rc::clone(&window.list().items),
        Rc::clone(&window.vm.sidebar().expect("a sidebar").rows),
    );
    for second in 0..120 {
        window.around.now = now() + Duration::seconds(second);
        assert!(!window.refresh().any());
    }
    assert_eq!(window.vm.builds(), once);
    assert!(Rc::ptr_eq(&rows, &window.list().items));
    assert!(Rc::ptr_eq(
        &places,
        &window.vm.sidebar().expect("a sidebar").rows
    ));
}

#[test]
fn a_change_builds_what_it_touches_once_and_nothing_else() {
    let mut window = open(large(5_000));
    let mut built = |change: &mut dyn FnMut(&mut Window)| {
        let before = window.vm.builds();
        change(&mut window);
        window.refresh();
        window.refresh();
        since(&window, before)
    };
    let nothing = [0, 0, 0, 0];

    // Moving through the list is the page alone.
    assert_eq!(built(&mut |window| window.vm.step(1)), [0, 0, 0, 1]);
    assert_eq!(built(&mut |window| window.vm.step(1)), [0, 0, 0, 1]);

    // A copy: neither the entry's page nor its row says when it was used.
    let copy = &mut |window: &mut Window| {
        let key = window.vm.selected().expect("selected").clone();
        window.state.use_entry_for_test(key.as_str(), now());
    };
    assert_eq!(built(copy), nothing);

    // Showing a secret is a state the view asks for in each frame.
    let show = &mut |window: &mut Window| {
        let now = std::time::Instant::now();
        assert!(window.vm.reveal(FieldId::Password, RevealBy::Button, now));
    };
    assert_eq!(built(show), nothing);

    assert_eq!(
        built(&mut |window| window.vm.set_query("eintrag 7")),
        [0, 0, 1, 1]
    );
    assert_eq!(
        built(&mut |window| window.vm.set_query("eintrag 7 ")),
        nothing,
        "a space at the end is no other search"
    );
    assert_eq!(
        built(&mut |window| window.vm.narrow(Some(Narrow::Kind(ListKind::Web)))),
        [0, 0, 1, 1]
    );
    assert_eq!(
        built(&mut |window| window.vm.go_to(Place::Favorites)),
        [0, 1, 1, 1]
    );
    assert_eq!(
        built(&mut |window| window.vm.go_to(Place::Favorites)),
        nothing
    );

    // A change in the vault is everything, once.
    let star = &mut |window: &mut Window| {
        let id = window.state.document_for_test().snapshot().live_entries()[0]
            .id
            .clone();
        window
            .change(|document| document.toggle_starred(&id))
            .expect("starred");
    };
    assert_eq!(built(star), [1, 1, 1, 1]);

    let sync = &mut |window: &mut Window| {
        window
            .state
            .set_status_for_test(SaveStatus::Saved, SyncStatus::Syncing);
    };
    assert_eq!(built(sync), [0, 1, 0, 0], "the foot of the sidebar");

    assert_eq!(
        built(&mut |window| window.around.now = at(24, 0, 0)),
        [0, 0, 1, 1],
        "at midnight the days are counted anew"
    );
}

#[test]
fn an_entry_that_expires_while_the_window_is_open_says_so() {
    let mut window = open(vault(|root| {
        new("WLAN").password("pw").expires(at(23, 11, 0)).add(root);
    }));
    window.pick("WLAN");
    assert_eq!(window.row("WLAN").state, Some(RowState::Expires));
    window.around.now = at(23, 10, 59);
    assert!(!window.refresh().any());
    window.around.now = at(23, 11, 0);
    let refreshed = window.refresh();
    assert!(refreshed.list && refreshed.page && !refreshed.sidebar);
    assert_eq!(window.row("WLAN").state, Some(RowState::Expired));
}

#[test]
fn another_language_words_everything_anew() {
    let mut window = open(household());
    assert_eq!(window.list().head.name, "All entries");
    in_german(|| {
        let refreshed = window.refresh();
        assert!(refreshed.sidebar && refreshed.list && refreshed.page);
        assert_eq!(window.list().head.name, "Alle Einträge");
        assert_eq!(window.vm.builds().index, 1, "the vault is the same");
    });
}

/// Run by hand in a release build, with `--ignored --nocapture`. It prints
/// the middle of 51 runs and asserts nothing: a machine under load says
/// little about the code.
#[test]
#[ignore = "a measurement, for a release build"]
fn measure_building_for_1000_and_5000_entries() {
    for count in [1_000, 5_000] {
        let mut window = open(large(count));
        let mut time = |name: &str, step: &mut dyn FnMut(&mut Window, usize)| {
            let mut runs: Vec<std::time::Duration> = (0..51)
                .map(|run| {
                    step(&mut window, run);
                    let start = std::time::Instant::now();
                    window.refresh();
                    start.elapsed()
                })
                .collect();
            runs.sort();
            println!(
                "{count} entries, {name}: {:.3} ms, longest {:.3} ms",
                runs[25].as_secs_f64() * 1e3,
                runs[50].as_secs_f64() * 1e3
            );
        };
        time("nothing changed", &mut |_, _| {});
        time("another entry", &mut |window, run| {
            window.vm.step(if run % 2 == 0 { 1 } else { -1 });
        });
        time("another place", &mut |window, run| {
            let place = if run % 2 == 0 {
                Place::Favorites
            } else {
                Place::AllItems
            };
            window.vm.go_to(place);
        });
        time("another search", &mut |window, run| {
            window
                .vm
                .set_query(if run % 2 == 0 { "eintrag" } else { "eintrag 7" });
        });
        time("the vault changed, everything anew", &mut |window, _| {
            window.vm.clear_search();
            let id = window.state.document_for_test().snapshot().live_entries()[0]
                .id
                .clone();
            window
                .change(|document| document.toggle_starred(&id))
                .expect("starred");
        });
    }
}

/// ```sh
/// cargo test --release --locked --lib measure_a_step_onto -- --ignored --nocapture
/// ```
#[test]
#[ignore = "measures time, run by hand in release"]
fn measure_a_step_onto_an_entry_of_a_big_folder() {
    let print = |what: &str, mut window: Window, titles: [&str; 2]| {
        let keys = titles.map(|title| window.key(title));
        let mut runs: Vec<std::time::Duration> = Vec::new();
        for _ in 0..11 {
            for (at, key) in keys.iter().enumerate() {
                window.vm.pick(key);
                let start = std::time::Instant::now();
                window.refresh();
                if at == 1 {
                    runs.push(start.elapsed());
                }
            }
        }
        runs.sort();
        println!(
            "{what}: {:.2} ms, longest {:.2} ms",
            runs[5].as_secs_f64() * 1e3,
            runs[10].as_secs_f64() * 1e3
        );
    };
    let system = |number: usize, title: String| {
        new(&title)
            .login("N.WEISS")
            .server(&format!("host{number}.example"))
            .field("SAP_CLIENT", "100")
    };
    let folder_with = |fill: &dyn Fn(&mut GroupMut<'_>)| {
        open(vault(|root| {
            folder(root, "Nordhafen AG", |folder| {
                new("Zugang VPN")
                    .login("nora")
                    .field("REMOTE_CLIENT", "GlobalProtect")
                    .add(folder);
                new("Notiz").notes("Eine Zeile.").add(folder);
                fill(folder);
            });
        }))
    };
    let vpn = ["Nordhafen AG/Notiz", "Nordhafen AG/Zugang VPN"];
    for count in [500, 2_000] {
        let names = folder_with(&|folder| {
            for number in 0..count - 2 {
                system(number, format!("System {number}")).add(folder);
            }
        });
        print(
            &format!("{count}, a VPN, each system with its name"),
            names,
            vpn,
        );
        let same = folder_with(&|folder| {
            for number in 0..count - 2 {
                system(number, "NHP 100".into()).add(folder);
            }
        });
        print(
            &format!("{count}, a VPN, all systems with one name"),
            same,
            vpn,
        );
        let line = folder_with(&|folder| {
            system(0, "NHP 100".into()).line("ERP").add(folder);
            for number in 1..count - 2 {
                system(number, "NHD 100".into()).line("ERP").add(folder);
            }
        });
        let of_the_line = ["Nordhafen AG/Notiz", "Nordhafen AG/NHP 100"];
        print(
            &format!("{count}, a system of one long line"),
            line,
            of_the_line,
        );
    }
}
