//! The command table checked against itself, the catalogues and GPUI's key
//! parser.

use std::collections::{BTreeSet, HashMap};

use gpui::Keystroke;

use super::Enablement::{Enabled, Hidden};
use super::*;
use crate::i18n::{Language, catalogue_text};

fn id(spec: &CommandSpec) -> &'static str {
    spec.id.as_str()
}

fn parsed(spec: &CommandSpec, key: &str) -> Keystroke {
    Keystroke::parse_with_os(key, gpui::OperatingSystem::Mac)
        .unwrap_or_else(|err| panic!("{}: `{key}` does not parse: {err:?}", id(spec)))
}

// ----------------------------------------------------------- names, words --

#[test]
fn ids_are_unique() {
    let mut ids = BTreeSet::new();
    let mut label_keys = BTreeSet::new();
    for spec in commands() {
        assert!(ids.insert(id(spec)), "{} is in the table twice", id(spec));
        assert!(
            label_keys.insert(spec.label_key),
            "{} is the label of two commands",
            spec.label_key
        );
        assert!(
            command(spec.id).is_some_and(|found| std::ptr::eq(found, spec)),
            "command({}) finds another row",
            id(spec)
        );
    }
}

#[test]
fn ids_name_an_area_and_a_verb() {
    let snake_case = |part: &str| {
        !part.is_empty()
            && part.starts_with(|c: char| c.is_ascii_lowercase())
            && part.chars().all(|c| c.is_ascii_lowercase() || c == '_')
    };
    for spec in commands() {
        let (area, verb) = id(spec)
            .split_once('.')
            .unwrap_or_else(|| panic!("{}: no area", id(spec)));
        assert!(
            snake_case(area) && snake_case(verb),
            "{}: ids are <area>.<verb> in snake_case",
            id(spec)
        );
        assert_eq!(
            spec.label_key,
            format!("action.{verb}.label"),
            "{}: the label key follows from the id",
            id(spec)
        );
    }
}

#[test]
fn every_label_key_exists() {
    // English only. A label without German reads the English text, as tr!
    // does, so a German check here could never fail.
    // every_key_has_both_languages in src/i18n/tests.rs fails for it.
    for spec in commands() {
        let text = catalogue_text(Language::English, spec.label_key);
        assert!(
            text.is_some_and(|text| !text.trim().is_empty()),
            "{}: `{}` has no text in locales/action.yml",
            id(spec),
            spec.label_key
        );
    }
}

#[test]
fn label_key_matches_label() {
    // `label` reads its key through tr!, which the key scans see; `label_key`
    // is the same key as text. A row whose two disagree would show one word
    // and be checked for another.
    for spec in commands() {
        let shown = (spec.label)().to_string();
        let keyed = catalogue_text(Language::English, spec.label_key);
        assert_eq!(
            Some(shown),
            keyed,
            "{}: `label` does not read `{}`",
            id(spec),
            spec.label_key
        );
    }
}

// ------------------------------------------------------------------ keys --

/// Keys with a name rather than a character, as GPUI writes them.
const NAMED_KEYS: &[&str] = &[
    "enter",
    "escape",
    "tab",
    "space",
    "backspace",
    "delete",
    "up",
    "down",
    "left",
    "right",
    "home",
    "end",
    "pageup",
    "pagedown",
];

#[test]
fn every_keystroke_parses() {
    for spec in commands() {
        for key in spec.keys {
            let keystroke = parsed(spec, key);
            // GPUI takes "shift-cmd-c" and "cmd-shift-c" alike. Writing each
            // key the one way GPUI writes it back keeps the table greppable
            // and the same as the keymap snapshot.
            assert_eq!(
                keystroke.unparse(gpui::OperatingSystem::Mac),
                *key,
                "{}: write `{key}` the way GPUI does",
                id(spec)
            );
            // The parser takes any word as a key name, so a misspelt one
            // would never fire.
            assert!(
                keystroke.key.chars().count() == 1 || NAMED_KEYS.contains(&keystroke.key.as_str()),
                "{}: `{key}` is no key GPUI knows",
                id(spec)
            );
        }
    }
}

#[test]
fn no_shortcut_takes_an_option_character() {
    // Option with a character key and without Cmd or Ctrl types a character
    // on Mac layouts: Option-L is @ on a German keyboard. A shortcut on it
    // would take that character away from every text field.
    for spec in commands() {
        for key in spec.keys {
            let keystroke = parsed(spec, key);
            let modifiers = keystroke.modifiers;
            let types_a_character = modifiers.alt
                && !modifiers.platform
                && !modifiers.control
                && keystroke.key.chars().count() == 1;
            assert!(
                !types_a_character,
                "{}: `{key}` takes an Option character",
                id(spec)
            );
        }
    }
}

/// Whatever is selected, a key shown on a surface runs one command there, and
/// a command that shows no keys has none or lost them to one that is offered.
#[test]
fn no_keystroke_collision_per_surface() {
    for selection in every_selection() {
        let kind = selection.map(|selection| selection.kind);
        let ctx = ctx(false, false, selection);
        for surface in [Surface::Panel, Surface::StatusMenu] {
            let mut taken: HashMap<Keystroke, &str> = HashMap::new();
            for (spec, _) in for_surface(surface, &ctx) {
                for key in keys_on(spec, kind) {
                    if let Some(other) = taken.insert(parsed(spec, key), id(spec)) {
                        let name = id(spec);
                        panic!("`{key}` on {surface:?} is taken twice: {other} and {name}");
                    }
                }
            }
            for (spec, _) in for_surface(surface, &ctx) {
                for key in spec.keys {
                    let key = parsed(spec, key);
                    assert!(taken.contains_key(&key), "{}, {ctx:?}", id(spec));
                }
            }
        }
    }
}

/// Commands that share their keys are one another's stand-ins on some kind of
/// entry, and no other two share any.
#[test]
fn only_the_copies_of_a_card_and_a_network_share_keys() {
    let mut shared = BTreeSet::new();
    let panel = |spec: &&CommandSpec| spec.surfaces.contains(&Surface::Panel);
    for spec in commands().iter().filter(panel) {
        for other in commands().iter().filter(panel) {
            let shares = spec.keys.iter().any(|key| other.keys.contains(key));
            if shares && id(spec) < id(other) {
                shared.insert((id(spec), id(other)));
            }
        }
    }
    let expected = [
        ("entry.copy_code", "entry.copy_security_code"),
        ("entry.copy_network", "entry.copy_number"),
        ("entry.copy_network", "entry.copy_username"),
        ("entry.copy_number", "entry.copy_username"),
        ("entry.copy_password", "entry.copy_pin"),
    ];
    assert_eq!(shared, BTreeSet::from(expected));
}

/// The keys of a card and of a network, and that a value without a key can
/// still be copied from the list.
#[test]
fn a_card_and_a_network_have_their_own_copies_under_the_known_keys() {
    let meant = |key: &str, kind: SelectedKind| -> &str {
        let ctx = ctx(false, false, Some(full(kind)));
        let mut offered = for_surface(Surface::Panel, &ctx);
        let found = offered.find(|(spec, _)| keys_on(spec, Some(kind)).contains(&key));
        found.map_or("-", |(spec, _)| id(spec))
    };
    let card = |pin, security_code| SelectedKind::Card { pin, security_code };
    for (kind, user, password, code) in [
        (
            SelectedKind::Web,
            "entry.copy_username",
            "entry.copy_password",
            "entry.copy_code",
        ),
        (
            SelectedKind::Wifi,
            "entry.copy_network",
            "entry.copy_password",
            "entry.copy_code",
        ),
        (
            card(true, true),
            "entry.copy_number",
            "entry.copy_pin",
            "entry.copy_security_code",
        ),
        // The key of a value the card has not got copies what it always does.
        (
            card(false, true),
            "entry.copy_number",
            "entry.copy_password",
            "entry.copy_security_code",
        ),
        (
            card(true, false),
            "entry.copy_number",
            "entry.copy_pin",
            "entry.copy_code",
        ),
    ] {
        assert_eq!(meant("cmd-c", kind), user, "{kind:?}");
        assert_eq!(meant("cmd-shift-c", kind), password, "{kind:?}");
        assert_eq!(meant("alt-cmd-c", kind), code, "{kind:?}");
        for (command, meant) in [
            (CommandId::ENTRY_COPY_USERNAME, user),
            (CommandId::ENTRY_COPY_PASSWORD, password),
            (CommandId::ENTRY_COPY_CODE, code),
        ] {
            assert_eq!(by_the_same_keys(command, kind).as_str(), meant, "{kind:?}");
            let picked = ctx(false, false, Some(full(kind)));
            assert_eq!(enablement(command, &picked), Enabled, "{kind:?}");
        }
        assert_eq!(meant("cmd-shift-l", kind), "entry.copy_url", "{kind:?}");
    }
}

#[test]
fn every_command_has_its_keys() {
    // Each command's keys, written out once more. The tests above check
    // that keys parse and do not collide, which a key that went missing or
    // changed would still pass. The keys are written the way GPUI writes
    // them back, as in the table.
    let agreed: &[(&str, &[&str])] = &[
        ("entry.primary", &["enter"]),
        // Return reaches these two through entry.primary.
        ("entry.sap_login", &[]),
        ("entry.open_website", &[]),
        // The key everyone presses without looking copies the harmless
        // value; the password takes Shift.
        ("entry.copy_username", &["cmd-c"]),
        ("entry.copy_password", &["cmd-shift-c"]),
        ("entry.copy_code", &["alt-cmd-c"]),
        // On a Wi-Fi network and on a card, in the place of those three.
        ("entry.copy_network", &["cmd-c"]),
        ("entry.copy_number", &["cmd-c"]),
        ("entry.copy_pin", &["cmd-shift-c"]),
        ("entry.copy_security_code", &["alt-cmd-c"]),
        ("entry.copy_url", &["cmd-shift-l"]),
        ("entry.open_url", &["alt-enter"]),
        ("entry.show_in_app", &["cmd-o"]),
        // What these change is the entry that is shown, or the folder the
        // keyboard is on. No menu has both.
        ("entry.edit", &["cmd-e"]),
        ("folder.rename", &["cmd-e"]),
        ("entry.to_trash", &["cmd-backspace"]),
        ("folder.folder_to_trash", &["cmd-backspace"]),
        ("entry.favorite", &["cmd-d"]),
        ("entry.type_elsewhere", &["cmd-shift-t"]),
        ("entry.duplicate", &[]),
        ("entry.move_entry", &[]),
        ("entry.hide_notice", &[]),
        ("trash.restore", &["enter"]),
        ("trash.delete_forever", &[]),
        ("folder.new_folder", &["cmd-shift-n"]),
        ("vault.show_vault", &[]),
        ("vault.unlock", &[]),
        ("vault.sign_in_vault", &[]),
        ("vault.sync_vault", &["cmd-r"]),
        ("vault.vault_settings", &[]),
        ("vault.new_vault", &[]),
        ("vault.open_vault_file", &[]),
        ("vault.add_sharepoint", &[]),
        ("app.new_entry", &["cmd-n"]),
        ("app.generate_password", &["alt-cmd-g"]),
        ("app.quick_access", &[]),
        ("app.open", &[]),
        ("app.sync_now", &[]),
        ("app.clear_copy", &[]),
        ("app.lock_all", &["cmd-l"]),
        ("app.settings", &["cmd-,"]),
        ("app.quit", &["cmd-q"]),
        ("panel.close", &["cmd-w", "escape"]),
    ];
    for spec in commands() {
        let keys = agreed
            .iter()
            .find(|(name, _)| *name == id(spec))
            .map(|(_, keys)| *keys)
            .unwrap_or_else(|| panic!("{}: not in the list of keys", id(spec)));
        assert_eq!(spec.keys, keys, "{}", id(spec));
    }
    for (name, _) in agreed {
        assert!(
            commands().iter().any(|spec| id(spec) == *name),
            "{name} is not in the table"
        );
    }
}

// --------------------------------------------------------------- secrets --

#[test]
fn touches_secret_needs_an_entry_target() {
    let guarded: Vec<&CommandSpec> = commands()
        .iter()
        .filter(|spec| spec.touches_secret)
        .collect();
    assert!(!guarded.is_empty(), "no command touches a secret");
    for spec in guarded {
        assert_eq!(
            spec.target,
            TargetKind::Entry,
            "{}: a command that touches a secret acts on the selected entry",
            id(spec)
        );
    }
}

#[test]
fn exactly_these_commands_touch_a_secret() {
    // Whoever runs a command decides by this flag how carefully to handle
    // it. A row that lost the flag would still pass the check above, so the
    // list names every one.
    let guarded: Vec<&str> = commands()
        .iter()
        .filter(|spec| spec.touches_secret)
        .map(id)
        .collect();
    assert_eq!(
        guarded,
        [
            "entry.primary",
            "entry.sap_login",
            "entry.copy_password",
            "entry.copy_code",
            // Not the name of a network, which every phone nearby lists.
            "entry.copy_number",
            "entry.copy_pin",
            "entry.copy_security_code",
            "entry.type_elsewhere",
        ]
    );
    // Return runs whichever main action the selected entry has, so it
    // touches a secret as soon as one of them does.
    let primary = command(CommandId::ENTRY_PRIMARY).expect("entry.primary is in the table");
    for kind in KINDS {
        let main = primary_command(&full(kind));
        if command(main).is_some_and(|spec| spec.touches_secret) {
            assert!(
                primary.touches_secret,
                "{} touches a secret and Return runs it",
                main.as_str()
            );
        }
    }
}

// ---------------------------------------------------------- availability --

const KINDS: [SelectedKind; 9] = [
    SelectedKind::Sap { production: false },
    SelectedKind::Sap { production: true },
    SelectedKind::Remote,
    SelectedKind::Wifi,
    FULL_CARD,
    SelectedKind::Card {
        pin: true,
        security_code: false,
    },
    SelectedKind::Card {
        pin: false,
        security_code: true,
    },
    SelectedKind::Card {
        pin: false,
        security_code: false,
    },
    SelectedKind::Web,
];
const FULL_CARD: SelectedKind = SelectedKind::Card {
    pin: true,
    security_code: true,
};
const URLS: [UrlKind; 3] = [UrlKind::Empty, UrlKind::Web, UrlKind::Other];
const BOTH: [bool; 2] = [false, true];

/// An entry of this kind with everything a command could ask for, selected
/// because it came first.
fn full(kind: SelectedKind) -> Selection {
    Selection {
        kind,
        explicit: false,
        url: UrlKind::Web,
        has_password: true,
        sap_connection: true,
        has_otp: true,
        has_username: true,
    }
}

fn ctx(locked: bool, query_empty: bool, selection: Option<Selection>) -> CommandCtx {
    CommandCtx {
        locked,
        query_empty,
        selection,
    }
}

/// The search is empty and the selected entry is a production system that is
/// selected only because it came first: the case the rule is about.
fn nobody_picked_it(ctx: &CommandCtx) -> bool {
    ctx.query_empty
        && ctx.selection.is_some_and(|selection| {
            selection.kind == SelectedKind::Sap { production: true } && !selection.explicit
        })
}

/// `Enabled` where the selected entry has what a command needs.
fn shown_if(applies: bool) -> Enablement {
    if applies { Enabled } else { Hidden }
}

/// Every selection the context can describe, and none.
fn every_selection() -> Vec<Option<Selection>> {
    let mut all = vec![None];
    for kind in KINDS {
        for explicit in BOTH {
            for url in URLS {
                for has_password in BOTH {
                    for sap_connection in BOTH {
                        for has_otp in BOTH {
                            for has_username in BOTH {
                                all.push(Some(Selection {
                                    kind,
                                    explicit,
                                    url,
                                    has_password,
                                    sap_connection,
                                    has_otp,
                                    has_username,
                                }));
                            }
                        }
                    }
                }
            }
        }
    }
    all
}

/// Every context: each selection, locked or not, with and without a search.
fn every_ctx() -> Vec<CommandCtx> {
    let mut all = Vec::new();
    for locked in BOTH {
        for query_empty in BOTH {
            for selection in every_selection() {
                all.push(ctx(locked, query_empty, selection));
            }
        }
    }
    all
}

fn enablement(command_id: CommandId, ctx: &CommandCtx) -> Enablement {
    let spec = command(command_id)
        .unwrap_or_else(|| panic!("{} is not in the table", command_id.as_str()));
    (spec.enabled)(ctx)
}

fn shown(surface: Surface, ctx: &CommandCtx) -> Vec<(&'static str, Enablement)> {
    for_surface(surface, ctx)
        .map(|(spec, enablement)| (id(spec), enablement))
        .collect()
}

fn entry_commands() -> Vec<&'static CommandSpec> {
    commands()
        .iter()
        .filter(|spec| spec.target == TargetKind::Entry)
        .collect()
}

#[test]
fn primary_action_by_kind() {
    for (kind, main) in [
        (
            SelectedKind::Sap { production: false },
            CommandId::ENTRY_SAP_LOGIN,
        ),
        (
            SelectedKind::Sap { production: true },
            CommandId::ENTRY_SAP_LOGIN,
        ),
        (SelectedKind::Web, CommandId::ENTRY_OPEN_WEBSITE),
        (SelectedKind::Remote, CommandId::ENTRY_COPY_PASSWORD),
        (SelectedKind::Wifi, CommandId::ENTRY_COPY_PASSWORD),
        (FULL_CARD, CommandId::ENTRY_COPY_NUMBER),
    ] {
        assert_eq!(primary_command(&full(kind)), main, "{kind:?}");
        assert_eq!(
            command(main).map(|spec| spec.target),
            Some(TargetKind::Entry)
        );
        // Picked from a search, the main action is there, and the other
        // kinds' main actions are not.
        let picked = ctx(false, false, Some(full(kind)));
        assert_eq!(enablement(main, &picked), Enabled, "{kind:?}");
        let sap = matches!(kind, SelectedKind::Sap { .. });
        let web = kind == SelectedKind::Web;
        assert_eq!(
            enablement(CommandId::ENTRY_SAP_LOGIN, &picked),
            if sap { Enabled } else { Hidden },
            "{kind:?}"
        );
        assert_eq!(
            enablement(CommandId::ENTRY_OPEN_WEBSITE, &picked),
            if web { Enabled } else { Hidden },
            "{kind:?}"
        );
    }
}

/// The main action promises only what the entry can do: signing in needs an
/// SAP system with a connection and a password, opening the website a web
/// login with an http or https address. A card always has a number to copy.
/// Everything else copies the password, or shows the entry in FerrisPass when
/// it has none.
#[test]
fn the_main_action_follows_from_what_the_entry_has() {
    for selection in every_selection().into_iter().flatten() {
        let Selection {
            kind,
            url,
            has_password,
            sap_connection,
            ..
        } = selection;
        let expected = match kind {
            SelectedKind::Sap { .. } if sap_connection && has_password => {
                CommandId::ENTRY_SAP_LOGIN
            }
            SelectedKind::Web if url == UrlKind::Web => CommandId::ENTRY_OPEN_WEBSITE,
            SelectedKind::Card { .. } => CommandId::ENTRY_COPY_NUMBER,
            _ if has_password => CommandId::ENTRY_COPY_PASSWORD,
            _ => CommandId::ENTRY_SHOW_IN_APP,
        };
        let main = primary_command(&selection);
        assert_eq!(main, expected, "{selection:?}");
        // The command it names is available, and of the two that only
        // Return reaches no other one is.
        let picked = ctx(false, false, Some(selection));
        assert_eq!(enablement(main, &picked), Enabled, "{selection:?}");
        for reached in [CommandId::ENTRY_SAP_LOGIN, CommandId::ENTRY_OPEN_WEBSITE] {
            assert_eq!(
                enablement(reached, &picked),
                if reached == main { Enabled } else { Hidden },
                "{}, {selection:?}",
                reached.as_str()
            );
        }
    }
}

#[test]
fn copy_password_needs_a_password() {
    // In every situation, Copy password is there exactly when the app is
    // unlocked and the selected entry has a password.
    for ctx in every_ctx() {
        let offered = !ctx.locked
            && ctx
                .selection
                .is_some_and(|selection| selection.has_password);
        assert_eq!(
            enablement(CommandId::ENTRY_COPY_PASSWORD, &ctx),
            shown_if(offered),
            "copy password, {ctx:?}"
        );
    }
}

#[test]
fn primary_label_names_the_main_action() {
    // With an entry in view, Return goes by the word of what it does there.
    for (kind, word) in [
        (
            SelectedKind::Sap { production: false },
            "action.sap_login.label",
        ),
        (
            SelectedKind::Sap { production: true },
            "action.sap_login.label",
        ),
        (SelectedKind::Web, "action.open_website.label"),
        (SelectedKind::Remote, "action.copy_password.label"),
        (SelectedKind::Wifi, "action.copy_password.label"),
        (FULL_CARD, "action.copy_number.label"),
    ] {
        assert_eq!(
            Some(primary_label(&full(kind)).to_string()),
            catalogue_text(Language::English, word),
            "{kind:?}"
        );
    }
    let bare = Selection {
        has_password: false,
        ..full(SelectedKind::Remote)
    };
    assert_eq!(
        Some(primary_label(&bare).to_string()),
        catalogue_text(Language::English, "action.show_in_app.label"),
    );
}

/// Copy user name and Copy network are harmless, but people press their key
/// without looking.
fn on_the_key_nobody_looks_at(spec: &CommandSpec) -> bool {
    [
        CommandId::ENTRY_COPY_USERNAME,
        CommandId::ENTRY_COPY_NETWORK,
    ]
    .contains(&spec.id)
}

/// Signing in to a production system asks, with and without a search and
/// whether or not the row was picked, as Return and under its own name.
#[test]
fn signing_in_to_a_production_system_always_asks() {
    for ctx in every_ctx() {
        let production = ctx
            .selection
            .filter(|selection| selection.kind == SelectedKind::Sap { production: true })
            .filter(|_| !ctx.locked);
        let by_return = production
            .is_some_and(|selection| primary_command(&selection) == CommandId::ENTRY_SAP_LOGIN);
        for (command, signs_in) in [
            (CommandId::ENTRY_PRIMARY, by_return),
            (CommandId::ENTRY_SAP_LOGIN, production.is_some()),
        ] {
            let asks = asks_first(command, &ctx) == Some(AsksFirst::SignIn);
            assert_eq!(asks, signs_in, "{}: {ctx:?}", command.as_str());
        }
    }
}

/// From an empty search every command in the table that touches a secret,
/// Copy user name, Copy network and Return, whatever it does, ask before they act on a
/// production system nobody picked. A new command that touches a secret is in
/// this loop without anyone adding it. The others never ask.
#[test]
fn every_secret_command_asks_on_a_production_system_nobody_picked() {
    let covered: Vec<&str> = commands()
        .iter()
        .filter(|spec| spec.touches_secret || on_the_key_nobody_looks_at(spec))
        .map(id)
        .collect();
    assert_eq!(
        covered,
        [
            "entry.primary",
            "entry.sap_login",
            "entry.copy_username",
            "entry.copy_password",
            "entry.copy_code",
            "entry.copy_network",
            "entry.copy_number",
            "entry.copy_pin",
            "entry.copy_security_code",
            "entry.type_elsewhere",
        ]
    );
    for ctx in every_ctx() {
        let unpicked = !ctx.locked && nobody_picked_it(&ctx);
        for spec in commands() {
            let asks = asks_first(spec.id, &ctx);
            if unpicked && covered.contains(&id(spec)) {
                assert!(asks.is_some(), "{}, {ctx:?}", id(spec));
            } else {
                // Any search lifts this part of the rule, and so does
                // picking the row. Only signing in is left.
                assert_ne!(asks, Some(AsksFirst::Unpicked), "{}, {ctx:?}", id(spec));
            }
        }
    }
}

/// The word of a command says what it does to the entry it is about.
#[test]
fn a_word_goes_with_what_the_command_is_about() {
    let word = |id, wording| {
        let spec = command(id).expect("a row of the table");
        label_for(spec, wording).to_string()
    };
    let plain = Wording::default();
    let starred = Wording {
        starred: true,
        ..plain
    };
    let off = Wording {
        trash_is_off: true,
        ..plain
    };
    assert_eq!(word(CommandId::ENTRY_FAVORITE, plain), "Add to favorites");
    assert_eq!(
        word(CommandId::ENTRY_FAVORITE, starred),
        "Remove from favorites"
    );
    for id in [CommandId::ENTRY_TO_TRASH, CommandId::FOLDER_TO_TRASH] {
        assert_eq!(word(id, plain), "Move to trash");
        // "Move to trash" would be a lie there.
        assert_eq!(word(id, off), word(CommandId::TRASH_DELETE_FOREVER, off));
    }
    for spec in commands() {
        if spec.id != CommandId::ENTRY_FAVORITE {
            assert_eq!(label_for(spec, plain), (spec.label)(), "{}", id(spec));
        }
    }
}

/// Nothing asks about an entry that is no production system, or while
/// everything is locked.
#[test]
fn only_a_production_system_is_asked_about() {
    for ctx in every_ctx() {
        let production = !ctx.locked
            && ctx
                .selection
                .is_some_and(|selection| selection.kind == SelectedKind::Sap { production: true });
        if !production {
            for spec in commands() {
                assert_eq!(asks_first(spec.id, &ctx), None, "{}, {ctx:?}", id(spec));
            }
        }
    }
}

/// The panel holds the same commands back until the row has been in view.
#[test]
fn the_same_commands_wait_for_the_row_to_be_in_view() {
    for spec in commands() {
        assert_eq!(
            spec.id.waits_for_the_row(),
            spec.touches_secret || on_the_key_nobody_looks_at(spec),
            "{}",
            id(spec)
        );
    }
    assert!(!CommandId::ENTRY_OPEN_WEBSITE.waits_for_the_row());
    assert!(!CommandId::ENTRY_COPY_URL.waits_for_the_row());
    assert!(!CommandId::ENTRY_SHOW_IN_APP.waits_for_the_row());
    assert!(CommandId("entry.not_in_the_table").waits_for_the_row());
}

#[test]
fn only_the_main_action_takes_return() {
    // Return runs the main action through entry.primary, which the rule for
    // production systems knows as Return. Any other command on plain Return
    // would take its own way. In the trash the main action is to restore,
    // which signs in to nothing.
    let enter =
        Keystroke::parse_with_os("enter", gpui::OperatingSystem::Mac).expect("enter parses");
    for spec in commands() {
        for key in spec.keys {
            if parsed(spec, key) == enter {
                assert!(
                    [CommandId::ENTRY_PRIMARY, CommandId::TRASH_RESTORE].contains(&spec.id),
                    "{} takes Return",
                    id(spec)
                );
            }
        }
    }
}

#[test]
fn every_disabled_reason_exists() {
    let mut reasons = BTreeSet::new();
    for ctx in every_ctx() {
        for spec in commands() {
            if let Enablement::Disabled(reason) = (spec.enabled)(&ctx) {
                reasons.insert(reason);
            }
        }
    }
    assert!(!reasons.is_empty(), "no command is ever disabled");
    for reason in reasons {
        for language in Language::ALL {
            let text = catalogue_text(language, reason)
                .unwrap_or_else(|| panic!("`{reason}` is not in locales/"));
            // A surface shows the reason as it is, with nothing to fill in.
            assert!(!text.contains("%{"), "`{reason}` has a placeholder");
        }
    }
}

#[test]
fn locked_hides_every_entry_command() {
    let entry_commands = entry_commands();
    assert!(!entry_commands.is_empty());
    for ctx in every_ctx().into_iter().filter(|ctx| ctx.locked) {
        for spec in &entry_commands {
            assert_eq!((spec.enabled)(&ctx), Hidden, "{} while locked", id(spec));
        }
        // What a locked panel still offers.
        assert_eq!(
            shown(Surface::Panel, &ctx),
            [
                ("app.open", Enabled),
                ("app.settings", Enabled),
                ("panel.close", Enabled)
            ],
            "{ctx:?}"
        );
    }
}

#[test]
fn no_selection_hides_every_entry_command() {
    for query_empty in BOTH {
        let nothing = ctx(false, query_empty, None);
        for spec in entry_commands() {
            assert_eq!((spec.enabled)(&nothing), Hidden, "{}", id(spec));
        }
        assert_eq!(
            shown(Surface::Panel, &nothing),
            [
                ("app.new_entry", Enabled),
                ("app.generate_password", Enabled),
                ("app.open", Enabled),
                ("app.lock_all", Enabled),
                ("app.settings", Enabled),
                ("panel.close", Enabled)
            ]
        );
    }
}

#[test]
fn copy_code_needs_otp() {
    for kind in KINDS {
        for has_otp in BOTH {
            let selection = Selection {
                has_otp,
                ..full(kind)
            };
            assert_eq!(
                enablement(
                    CommandId::ENTRY_COPY_CODE,
                    &ctx(false, false, Some(selection))
                ),
                if has_otp { Enabled } else { Hidden },
                "{kind:?}, one-time code {has_otp}"
            );
        }
    }
    // In every situation, Copy code is there exactly when the app is
    // unlocked and the selected entry has a one-time code.
    for ctx in every_ctx() {
        let offered = !ctx.locked && ctx.selection.is_some_and(|selection| selection.has_otp);
        assert_eq!(
            enablement(CommandId::ENTRY_COPY_CODE, &ctx),
            shown_if(offered),
            "copy code, {ctx:?}"
        );
    }
}

#[test]
fn copy_username_needs_a_user_name() {
    for kind in KINDS {
        for has_username in BOTH {
            let selection = Selection {
                has_username,
                ..full(kind)
            };
            assert_eq!(
                enablement(
                    CommandId::ENTRY_COPY_USERNAME,
                    &ctx(false, false, Some(selection))
                ),
                if has_username { Enabled } else { Hidden },
                "{kind:?}, user name {has_username}"
            );
        }
    }
    // In every situation, Copy user name is there exactly when the app is
    // unlocked and the selected entry has a user name.
    for ctx in every_ctx() {
        let offered = !ctx.locked
            && ctx
                .selection
                .is_some_and(|selection| selection.has_username);
        assert_eq!(
            enablement(CommandId::ENTRY_COPY_USERNAME, &ctx),
            shown_if(offered),
            "copy user name, {ctx:?}"
        );
    }
}

#[test]
fn open_url_needs_http_or_https() {
    for (url, kind) in [
        ("https://example.com", UrlKind::Web),
        ("http://example.com/login", UrlKind::Web),
        ("HTTPS://EXAMPLE.COM", UrlKind::Web),
        ("  https://example.com  ", UrlKind::Web),
        // Without a scheme it opens as https, as in the main window.
        ("github.com/login", UrlKind::Web),
        ("ftp://example.com", UrlKind::Other),
        // Other schemes with a host open another app: a file share, a
        // terminal, screen sharing. Only http and https are let through,
        // so a scheme nobody thought to list stays out as well.
        ("smb://fileserver/share", UrlKind::Other),
        ("ssh://host", UrlKind::Other),
        ("vnc://host", UrlKind::Other),
        ("javascript:alert(1)", UrlKind::Other),
        ("file:///etc/hosts", UrlKind::Other),
        ("mailto:it@example.com", UrlKind::Other),
        ("http://", UrlKind::Other),
        ("not an address", UrlKind::Other),
        ("//portal.example/team", UrlKind::Web),
        // A login and a share. macOS opens nothing for them, or the host
        // behind the `@`.
        ("CORP\\nora", UrlKind::Other),
        ("bank.example\\team", UrlKind::Other),
        ("\\\\files.example\\team", UrlKind::Other),
        ("bank.example\\@evil.example", UrlKind::Other),
        // A browser goes to the host behind the `@`.
        ("https://bank.example\t@evil.example", UrlKind::Other),
        ("https://bank.example   @evil.example", UrlKind::Other),
        ("https://portal.example/my file", UrlKind::Web),
        (
            &format!("https://bank.example/{}", "a".repeat(10_000)),
            UrlKind::Other,
        ),
        ("https://example.com\n", UrlKind::Web),
        ("", UrlKind::Empty),
        ("   ", UrlKind::Empty),
    ] {
        assert_eq!(UrlKind::of(url), kind, "{url:?}");
        let selection = Selection {
            url: UrlKind::of(url),
            ..full(SelectedKind::Web)
        };
        let picked = ctx(false, false, Some(selection));
        assert_eq!(
            enablement(CommandId::ENTRY_OPEN_URL, &picked),
            if kind == UrlKind::Web {
                Enabled
            } else {
                Hidden
            },
            "open {url:?}"
        );
        // Any address can be copied.
        assert_eq!(
            enablement(CommandId::ENTRY_COPY_URL, &picked),
            if kind == UrlKind::Empty {
                Hidden
            } else {
                Enabled
            },
            "copy {url:?}"
        );
    }
    // In every situation, Open address is there exactly when the app is
    // unlocked and the selected entry has an http or https address, and Copy
    // address exactly when it has any address. Picking the row, the search,
    // the kind of entry and what else it has change nothing about that.
    for ctx in every_ctx() {
        let web_address = ctx
            .selection
            .is_some_and(|selection| selection.url == UrlKind::Web);
        let offered = !ctx.locked && web_address;
        assert_eq!(
            enablement(CommandId::ENTRY_OPEN_URL, &ctx),
            if offered { Enabled } else { Hidden },
            "open, {ctx:?}"
        );
        let any_address = ctx
            .selection
            .is_some_and(|selection| selection.url != UrlKind::Empty);
        let copyable = !ctx.locked && any_address;
        assert_eq!(
            enablement(CommandId::ENTRY_COPY_URL, &ctx),
            if copyable { Enabled } else { Hidden },
            "copy address, {ctx:?}"
        );
    }
}

#[test]
fn status_menu_has_exactly_the_seven_items() {
    let seven = [
        ("app.quick_access", Enabled),
        ("app.open", Enabled),
        ("app.sync_now", Enabled),
        ("app.clear_copy", Enabled),
        ("app.lock_all", Enabled),
        ("app.settings", Enabled),
        ("app.quit", Enabled),
    ];
    for query_empty in BOTH {
        for selection in every_selection() {
            assert_eq!(
                shown(Surface::StatusMenu, &ctx(false, query_empty, selection)),
                seven
            );
        }
    }
    // Locked, there is nothing to lock, and a sync says what it waits for.
    let locked: Vec<(&str, Enablement)> = seven
        .into_iter()
        .filter(|(command_id, _)| *command_id != "app.lock_all")
        .map(|(command_id, enablement)| match command_id {
            "app.sync_now" => (
                command_id,
                Enablement::Disabled("menubar.sync.unlock_first"),
            ),
            _ => (command_id, enablement),
        })
        .collect();
    for selection in every_selection() {
        assert_eq!(
            shown(Surface::StatusMenu, &ctx(true, true, selection)),
            locked
        );
    }
}

#[test]
fn panel_more_lists_every_panel_command() {
    let panel: Vec<&str> = commands()
        .iter()
        .filter(|spec| spec.surfaces.contains(&Surface::Panel))
        .map(id)
        .collect();
    assert_eq!(
        panel,
        [
            "entry.primary",
            "entry.copy_username",
            "entry.copy_password",
            "entry.copy_code",
            "entry.copy_network",
            "entry.copy_number",
            "entry.copy_pin",
            "entry.copy_security_code",
            "entry.copy_url",
            "entry.open_url",
            "entry.show_in_app",
            "app.new_entry",
            "app.generate_password",
            "app.open",
            "app.lock_all",
            "app.settings",
            "panel.close",
        ]
    );
    // For an entry that has everything, the panel's list of all commands
    // offers every one of them, picked or not, with or without a search. Only
    // a new entry is left to the pages without one, and the copies of a card
    // and of a network to those. None is ever disabled: the list of all
    // commands has no word for why.
    for kind in KINDS {
        for explicit in BOTH {
            for query_empty in BOTH {
                let selection = Selection {
                    explicit,
                    ..full(kind)
                };
                let situation = ctx(false, query_empty, Some(selection));
                let listed = shown(Surface::Panel, &situation);
                let ids: Vec<&str> = listed.iter().map(|(command_id, _)| *command_id).collect();
                let with_an_entry: Vec<&str> = panel
                    .iter()
                    .copied()
                    .filter(|command_id| match *command_id {
                        "app.new_entry" => false,
                        "entry.copy_network" => kind == SelectedKind::Wifi,
                        "entry.copy_number" => matches!(kind, SelectedKind::Card { .. }),
                        "entry.copy_pin" => matches!(kind, SelectedKind::Card { pin: true, .. }),
                        "entry.copy_security_code" => {
                            matches!(
                                kind,
                                SelectedKind::Card {
                                    security_code: true,
                                    ..
                                }
                            )
                        }
                        _ => true,
                    })
                    .collect();
                assert_eq!(
                    ids, with_an_entry,
                    "{selection:?}, empty search {query_empty}"
                );
                for (command_id, enablement) in listed {
                    assert_eq!(enablement, Enabled, "{command_id}, {selection:?}");
                }
            }
        }
    }
}
